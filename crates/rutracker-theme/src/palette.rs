use std::collections::BTreeMap;

use serde_json::Value;

use crate::color::Color;

#[derive(Debug, thiserror::Error)]
pub enum PaletteError {
    #[error("palette JSON is invalid: {0}")]
    Json(#[from] serde_json::Error),
    #[error("palette does not contain any colours")]
    Empty,
    #[error("palette version {0} is not supported")]
    UnsupportedVersion(u64),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PaletteVariant {
    colors: BTreeMap<String, Color>,
}

impl PaletteVariant {
    pub fn get(&self, role: &str) -> Option<Color> {
        self.colors.get(role).copied()
    }

    pub fn get_any(&self, roles: &[&str]) -> Option<Color> {
        roles.iter().find_map(|role| self.get(role))
    }

    pub fn insert(&mut self, role: impl Into<String>, color: Color) {
        self.colors.insert(role.into(), color);
    }

    pub fn contains(&self, role: &str) -> bool {
        self.colors.contains_key(role)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, Color)> {
        self.colors
            .iter()
            .map(|(key, value)| (key.as_str(), *value))
    }

    pub fn is_empty(&self) -> bool {
        self.colors.is_empty()
    }

    pub fn len(&self) -> usize {
        self.colors.len()
    }

    pub fn from_colors(colors: BTreeMap<String, Color>) -> Self {
        Self { colors }
    }

    /// Accept `#RRGGBB` values from a QML or GTK file.
    pub fn from_flat_pairs(pairs: impl IntoIterator<Item = (String, String)>) -> Self {
        let mut variant = Self::default();
        for (key, value) in pairs {
            if let Some(color) = Color::parse(&value) {
                variant.insert(normalize_key(&key), color);
            }
        }
        variant
    }
}

#[derive(Debug, Clone)]
pub struct Palette {
    pub version: u64,
    pub base: Option<String>,
    pub dark: PaletteVariant,
    pub light: Option<PaletteVariant>,
}

impl Palette {
    pub fn from_json_str(text: &str) -> Result<Self, PaletteError> {
        let value: Value = serde_json::from_str(text)?;
        Self::from_value(value)
    }

    pub fn from_value(value: Value) -> Result<Self, PaletteError> {
        let version = value.get("version").and_then(Value::as_u64).unwrap_or(1);
        if version > 2 {
            return Err(PaletteError::UnsupportedVersion(version));
        }
        let base = value.get("base").and_then(Value::as_str).map(str::to_owned);

        let dark_value = value.get("dark");
        let light_value = value.get("light");

        let mut dark = dark_value.map(parse_variant_value).unwrap_or_default();
        let mut light = light_value.map(parse_variant_value);

        if dark.is_empty() && light.as_ref().map(PaletteVariant::is_empty).unwrap_or(true) {
            // Matugen and `noctalia theme --theme-json` may return a flat token
            // map instead of `{ dark, light }`. Treat it as a dark palette and
            // derive a light variant so switching modes repaints the window.
            let flat = parse_variant_value(&value);
            if !flat.is_empty() {
                dark = flat;
                light = Some(light_variant_from_dark(&dark));
            }
        }

        if version < 2 {
            migrate_v1(&mut dark);
            if let Some(light) = light.as_mut() {
                migrate_v1(light);
            }
        }

        if dark.is_empty() {
            if let Some(light) = light.as_ref() {
                dark = light.clone();
            }
        }
        if dark.is_empty() {
            return Err(PaletteError::Empty);
        }
        if light.as_ref().map(PaletteVariant::is_empty).unwrap_or(true) {
            light = Some(light_variant_from_dark(&dark));
        }

        Ok(Self {
            version,
            base,
            dark,
            light,
        })
    }

    pub fn from_colors(colors: BTreeMap<String, Color>) -> Self {
        Self {
            version: 2,
            base: None,
            dark: PaletteVariant::from_colors(colors.clone()),
            light: Some(PaletteVariant::from_colors(colors)),
        }
    }

    pub fn from_variant(variant: PaletteVariant) -> Self {
        let light = light_variant_from_dark(&variant);
        Self {
            version: 2,
            base: None,
            dark: variant,
            light: Some(light),
        }
    }

    pub fn from_variants(dark: PaletteVariant, light: Option<PaletteVariant>) -> Self {
        let light = light
            .filter(|variant| !variant.is_empty())
            .unwrap_or_else(|| light_variant_from_dark(&dark));
        Self {
            version: 2,
            base: None,
            dark,
            light: Some(light),
        }
    }

    pub fn variant(&self, dark_mode: bool) -> &PaletteVariant {
        if dark_mode {
            &self.dark
        } else {
            self.light.as_ref().unwrap_or(&self.dark)
        }
    }

    pub fn has_light(&self) -> bool {
        self.light
            .as_ref()
            .map(|variant| !variant.is_empty())
            .unwrap_or(false)
    }

    pub fn merge_variant(&mut self, variant: PaletteVariant, dark_mode: bool) {
        if dark_mode {
            for (role, color) in variant.iter() {
                self.dark.insert(role.to_owned(), color);
            }
        } else {
            let light = self.light.get_or_insert_with(|| self.dark.clone());
            for (role, color) in variant.iter() {
                light.insert(role.to_owned(), color);
            }
        }
    }
}

/// Builds a light colour scheme from a single dark scheme.
///
/// Wallpaper generators such as Matugen and pywal usually emit only one
/// terminal palette. Without a derived light variant, selecting "light" would
/// keep the same dark surfaces and the theme switch would appear broken.
pub fn light_variant_from_dark(dark: &PaletteVariant) -> PaletteVariant {
    let base_surface = dark
        .get("surface")
        .or_else(|| dark.get("background"))
        .unwrap_or(Color::rgb(0x13, 0x13, 0x18));
    if base_surface.is_light() {
        return dark.clone();
    }

    let surface = base_surface.mix(Color::WHITE, 0.94);
    let on_surface = surface.mix(Color::BLACK, 0.86);
    let on_surface_variant = on_surface.mix(surface, 0.25);

    let mut light = PaletteVariant::default();
    light.insert("surface", surface);
    light.insert("on_surface", on_surface);
    light.insert("on_surface_variant", on_surface_variant);
    light.insert("background", surface);

    // Accent colours from a dark wallpaper palette are often pastel and lose
    // all contrast on a light background, so darken them until they are
    // readable while keeping the hue.
    for role in [
        "primary",
        "secondary",
        "tertiary",
        "error",
        "success",
        "warning",
        "seed",
    ] {
        if let Some(color) = dark.get(role) {
            let minimum = if role == "primary" { 3.2 } else { 2.6 };
            light.insert(role, ensure_contrast(color, surface, minimum));
        }
    }

    for (role, color) in dark.iter() {
        if role.starts_with("terminal_") {
            light.insert(role.to_owned(), color);
        }
    }

    light
}

fn ensure_contrast(mut color: Color, background: Color, minimum: f32) -> Color {
    for _ in 0..24 {
        if color.contrast_ratio(background) >= minimum {
            break;
        }
        color = color.darken(0.08);
    }
    color
}

fn parse_variant_value(value: &Value) -> PaletteVariant {
    let mut variant = PaletteVariant::default();
    let object = if let Some(colors) = value.get("colors").and_then(Value::as_object) {
        colors
    } else if let Some(colors) = value.get("palette").and_then(Value::as_object) {
        colors
    } else if let Some(object) = value.as_object() {
        object
    } else {
        return variant;
    };

    for (key, value) in object {
        if key == "version" || key == "base" || key == "dark" || key == "light" {
            continue;
        }
        if key == "terminal" {
            parse_terminal(value, &mut variant);
            continue;
        }
        if let Some(text) = value.as_str() {
            if let Some(color) = Color::parse(text) {
                variant.insert(normalize_key(key), color);
            }
        } else if value.is_object() {
            // Nested token maps such as `{ "surface": { "container": "#..." } }`
            // are uncommon, but Matugen configs sometimes wrap them. Flatten
            // only one extra level and keep the parent name as a prefix.
            if let Some(nested) = value.as_object() {
                let parent = normalize_key(key);
                for (child_key, child_value) in nested {
                    if let Some(text) = child_value.as_str() {
                        if let Some(color) = Color::parse(text) {
                            variant.insert(format!("{parent}_{}", normalize_key(child_key)), color);
                        }
                    }
                }
            }
        }
    }
    variant
}

fn parse_terminal(value: &Value, variant: &mut PaletteVariant) {
    let Some(object) = value.as_object() else {
        return;
    };
    for (key, value) in object {
        if let Some(text) = value.as_str() {
            if let Some(color) = Color::parse(text) {
                variant.insert(format!("terminal_{}", normalize_key(key)), color);
            }
            continue;
        }
        if let Some(group) = value.as_object() {
            let prefix = match key.as_str() {
                "normal" => "terminal_",
                "bright" => "terminal_bright_",
                other => {
                    // Unknown terminal sub-object; still expose its colours.
                    let _ = other;
                    "terminal_"
                }
            };
            for (name, value) in group {
                if let Some(text) = value.as_str() {
                    if let Some(color) = Color::parse(text) {
                        variant.insert(format!("{prefix}{}", normalize_key(name)), color);
                    }
                }
            }
        }
    }
}

fn migrate_v1(variant: &mut PaletteVariant) {
    let mut migrated = BTreeMap::new();
    for (key, color) in variant.iter() {
        let key = match key {
            "surface_variant" => "surface_container",
            "outline" => "outline_variant",
            "terminal_selection_fg" => "terminal_selection_fg",
            other => other,
        };
        migrated.insert(key.to_owned(), color);
    }
    variant.colors = migrated;
}

/// Normalise Noctalia, Matugen, GTK and QML colour names to snake_case roles.
pub fn normalize_key(raw: &str) -> String {
    let mut value = raw.trim().trim_start_matches("--").to_owned();
    if value.starts_with('m')
        && value
            .chars()
            .nth(1)
            .map(|ch| ch.is_ascii_uppercase())
            .unwrap_or(false)
    {
        value.remove(0);
    }
    if let Some(rest) = value.strip_prefix("m_") {
        value = rest.to_owned();
    }

    let mut output = String::with_capacity(value.len() + 4);
    let mut previous_underscore = false;
    for ch in value.chars() {
        let mapped = if ch.is_ascii_uppercase() {
            if !output.is_empty() && !previous_underscore {
                output.push('_');
            }
            previous_underscore = false;
            ch.to_ascii_lowercase()
        } else if ch == '-' || ch == ' ' {
            '_'
        } else {
            ch.to_ascii_lowercase()
        };
        if mapped == '_' {
            if !previous_underscore && !output.is_empty() {
                output.push('_');
            }
            previous_underscore = true;
        } else {
            output.push(mapped);
            previous_underscore = false;
        }
    }
    output.trim_matches('_').to_owned()
}

/// Extract colours from a QML file using `property color name: "#rrggbb"`.
/// Noctalia v4 stored a few theme schemes as QML; the parser is intentionally
/// tolerant so a partial file still contributes the colours it does define.
pub fn parse_qml_colors(text: &str) -> PaletteVariant {
    let mut pairs = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if !(line.contains("property color") || line.contains("readonly property color")) {
            continue;
        }
        let Some(colon) = line.find(':') else {
            continue;
        };
        let Some(property_start) = line.find("property color") else {
            continue;
        };
        let name = line[property_start + "property color".len()..colon]
            .trim()
            .trim_start_matches("readonly ")
            .trim();
        let value = line[colon + 1..]
            .trim()
            .trim_end_matches(';')
            .trim()
            .trim_matches('"')
            .trim_matches('\'');
        if !name.is_empty() && !value.is_empty() {
            pairs.push((name.to_owned(), value.to_owned()));
        }
    }
    PaletteVariant::from_flat_pairs(pairs)
}

#[cfg(test)]
mod tests {
    use super::*;

    const V2: &str = r##"{
      "version": 2,
      "base": "Monokai",
      "dark": {
        "primary": "#a6e22e",
        "on_primary": "#272822",
        "secondary": "#66d9ef",
        "on_secondary": "#272822",
        "tertiary": "#f92672",
        "on_tertiary": "#272822",
        "error": "#f92672",
        "on_error": "#272822",
        "surface": "#272822",
        "on_surface": "#f8f8f2",
        "surface_container": "#3e3d32",
        "on_surface_variant": "#a6e22e",
        "outline_variant": "#75715e",
        "shadow": "#272822",
        "hover": "#3a3a32",
        "on_hover": "#f8f8f2",
        "terminal": {
          "normal": { "green": "#a6e22e", "red": "#f92672" },
          "bright": { "green": "#b6f23e" }
        }
      },
      "light": {
        "primary": "#a6e22e",
        "surface": "#f8f8f2",
        "on_surface": "#272822"
      }
    }"##;

    #[test]
    fn parses_v2_palette() {
        let palette = Palette::from_json_str(V2).unwrap();
        assert_eq!(palette.version, 2);
        assert_eq!(palette.base.as_deref(), Some("Monokai"));
        let dark = palette.variant(true);
        assert_eq!(dark.get("primary"), Some(Color::rgb(0xa6, 0xe2, 0x2e)));
        assert_eq!(
            dark.get("surface_container"),
            Some(Color::rgb(0x3e, 0x3d, 0x32))
        );
        assert_eq!(
            dark.get("terminal_green"),
            Some(Color::rgb(0xa6, 0xe2, 0x2e))
        );
        assert_eq!(
            dark.get("terminal_bright_green"),
            Some(Color::rgb(0xb6, 0xf2, 0x3e))
        );
        assert!(palette.has_light());
        assert_eq!(
            palette.variant(false).get("surface"),
            Some(Color::rgb(0xf8, 0xf8, 0xf2))
        );
    }

    #[test]
    fn migrates_v1_names() {
        let json = r##"{
          "version": 1,
          "dark": {
            "mPrimary": "#d0bcff",
            "mSurface": "#141218",
            "mSurfaceVariant": "#49454f",
            "mOutline": "#938f99"
          }
        }"##;
        let palette = Palette::from_json_str(json).unwrap();
        let dark = palette.variant(true);
        assert_eq!(dark.get("primary"), Some(Color::rgb(0xd0, 0xbc, 0xff)));
        assert_eq!(
            dark.get("surface_container"),
            Some(Color::rgb(0x49, 0x45, 0x4f))
        );
        assert_eq!(
            dark.get("outline_variant"),
            Some(Color::rgb(0x93, 0x8f, 0x99))
        );
    }

    #[test]
    fn accepts_flat_token_maps() {
        let json = r##"{ "primary": "#112233", "onPrimary": "#ffffff", "surface": "#000000" }"##;
        let palette = Palette::from_json_str(json).unwrap();
        assert_eq!(
            palette.variant(false).get("primary"),
            palette.variant(true).get("primary")
        );
        assert_eq!(palette.variant(true).get("on_primary"), Some(Color::WHITE));
    }

    #[test]
    fn derives_a_light_variant_from_a_dark_flat_map() {
        let json = r##"{
          "primary": "#c4c0ff",
          "secondary": "#383569",
          "surface": "#131318",
          "on_surface": "#e5e1e9"
        }"##;
        let palette = Palette::from_json_str(json).unwrap();
        let dark = palette.variant(true);
        let light = palette.variant(false);
        assert!(!dark.get("surface").unwrap().is_light());
        let light_surface = light.get("surface").unwrap();
        assert!(light_surface.is_light());
        assert_ne!(
            dark.get("surface").unwrap().to_css(),
            light_surface.to_css()
        );
        let light_primary = light.get("primary").unwrap();
        assert!(light_primary.contrast_ratio(light_surface) >= 3.0);
    }

    #[test]
    fn normalizes_names() {
        assert_eq!(normalize_key("mOnPrimaryContainer"), "on_primary_container");
        assert_eq!(
            normalize_key("surfaceContainerHigh"),
            "surface_container_high"
        );
        assert_eq!(normalize_key("--window-bg-color"), "window_bg_color");
        assert_eq!(normalize_key("selection_fg"), "selection_fg");
    }

    #[test]
    fn parses_qml_properties() {
        let qml = r##"
          QtObject {
            property color mPrimary: "#a6e22e";
            readonly property color mOnSurface: "#f8f8f2";
            property int spacing: 4;
          }
        "##;
        let variant = parse_qml_colors(qml);
        assert_eq!(variant.get("primary"), Some(Color::rgb(0xa6, 0xe2, 0x2e)));
        assert_eq!(
            variant.get("on_surface"),
            Some(Color::rgb(0xf8, 0xf8, 0xf2))
        );
        assert_eq!(variant.len(), 2);
    }
}
