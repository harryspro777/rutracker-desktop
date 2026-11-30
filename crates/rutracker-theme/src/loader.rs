use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::Utc;
use rutracker_core::{ThemeMode, ThemeSettings, ThemeSource};
use serde::Serialize;
use serde_json::Value;
use tracing::{debug, warn};

use crate::color::Color;
use crate::palette::{light_variant_from_dark, parse_qml_colors, Palette, PaletteVariant};
use crate::sources::{
    builtin_palette, detect_system_dark, gtk_palette, parse_gtk_css, parse_noctalia_lua,
    pywal_palette, NoctaliaConfig, ThemePaths,
};
use crate::tokens::{resolve, ThemeTokens};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeSnapshot {
    pub tokens: ThemeTokens,
    /// Resolved variant: `dark` or `light`.
    pub mode: String,
    /// Human-readable name shown in Settings.
    pub source: String,
    /// Stable identifier used by the UI and tests.
    pub source_kind: String,
    /// True only when the built-in Material fallback is used.
    pub fallback: bool,
    pub available_sources: Vec<String>,
    pub updated_at: i64,
    pub pure_black: bool,
}

impl ThemeSnapshot {
    pub fn is_dark(&self) -> bool {
        self.mode == "dark"
    }
}

#[derive(Debug, Clone)]
pub struct ThemeLoader {
    paths: ThemePaths,
    settings: ThemeSettings,
}

impl ThemeLoader {
    pub fn new(settings: ThemeSettings) -> Self {
        Self {
            paths: ThemePaths::discover(),
            settings,
        }
    }

    pub fn with_paths(settings: ThemeSettings, paths: ThemePaths) -> Self {
        Self { paths, settings }
    }

    pub fn paths(&self) -> &ThemePaths {
        &self.paths
    }

    pub fn settings(&self) -> &ThemeSettings {
        &self.settings
    }

    pub fn load(&self) -> ThemeSnapshot {
        let noctalia = NoctaliaConfig::load(&self.paths.noctalia_config_file());
        let dark = match self.settings.mode {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::Auto => detect_system_dark(&self.paths, noctalia.as_ref()),
        };
        let pure_black = dark
            && noctalia
                .as_ref()
                .and_then(|config| config.theme.pure_black_dark)
                .unwrap_or(false);

        let mut available = Vec::new();
        self.collect_available(noctalia.as_ref(), &mut available);

        let found = self.find_palette(noctalia.as_ref(), dark, &mut available);
        let (source_kind, source, mut variant) = match found {
            Some(value) => value,
            None => {
                debug!("no external theme source found; using MD3 fallback");
                (
                    "fallback".to_owned(),
                    "Резервная схема Material Design 3".to_owned(),
                    crate::tokens::baseline_variant(dark),
                )
            }
        };

        // A partial palette (for example a small Matugen token map) looks much
        // better when the missing surface roles are borrowed from GTK instead
        // of jumping straight to the purple MD3 baseline.
        if variant.get("surface").is_none() || variant.get("primary").is_none() {
            if let Some(gtk) = self.load_gtk(dark) {
                variant = merge_variants(&gtk, &variant);
            }
        }

        let tokens = resolve(&variant, dark, pure_black);
        ThemeSnapshot {
            tokens,
            mode: if dark { "dark".into() } else { "light".into() },
            source,
            source_kind: source_kind.clone(),
            fallback: source_kind == "fallback",
            available_sources: available,
            updated_at: Utc::now().timestamp(),
            pure_black,
        }
    }

    fn collect_available(&self, noctalia: Option<&NoctaliaConfig>, available: &mut Vec<String>) {
        if self.paths.noctalia_config_file().exists() {
            push_unique(available, "Noctalia · config.toml".into());
        }
        if let Some(path) = &self.settings.custom_file {
            let path = rutracker_core::paths::expand_path(path);
            if path.exists() {
                push_unique(available, format!("Файл темы · {}", file_name(&path)));
            }
        }
        if let Some(config) = noctalia {
            match config.source() {
                "custom" => {
                    if let Some(name) = &config.theme.custom_palette {
                        if self
                            .find_named_palette(&self.paths.noctalia_palette_dir(), name)
                            .is_some()
                        {
                            push_unique(available, format!("Noctalia · {name}"));
                        }
                    }
                }
                "community" => {
                    if let Some(name) = &config.theme.community_palette {
                        if self
                            .find_named_palette(&self.paths.community_palette_dir(), name)
                            .is_some()
                        {
                            push_unique(available, format!("Noctalia · {name} (сообщество)"));
                        }
                    }
                }
                "builtin" => {
                    let name = config.theme.builtin.as_deref().unwrap_or("Noctalia");
                    if builtin_palette(name, true).is_some() {
                        push_unique(available, format!("Noctalia · {name}"));
                    }
                }
                _ => {}
            }
        }
        if scan_files(&self.paths.noctalia_cache, 2, &["json", "qml"], 40)
            .iter()
            .any(|path| self.load_json_or_qml(path, true).is_some())
        {
            push_unique(available, "Noctalia · кэш палитры".into());
        }
        if self.load_noctalia_lua(true).is_some() {
            push_unique(available, "Noctalia · noctalia.lua".into());
        }
        if !matugen_json_candidates(&self.paths).is_empty() {
            push_unique(available, "Matugen · JSON".into());
        }
        if self.paths.gtk4_css.exists() || self.paths.gtk3_css.exists() {
            let label = if self
                .read_text(&self.paths.gtk4_css)
                .map(|text| text.to_ascii_lowercase().contains("matugen"))
                .unwrap_or(false)
            {
                "GTK 4 · Matugen"
            } else {
                "GTK 4 / GTK 3"
            };
            push_unique(available, label.into());
        }
        if self.paths.pywal_colors.exists() {
            push_unique(available, "pywal · colors.json".into());
        }
    }

    fn find_palette(
        &self,
        noctalia: Option<&NoctaliaConfig>,
        dark: bool,
        available: &mut Vec<String>,
    ) -> Option<(String, String, PaletteVariant)> {
        let preferred = match self.settings.source {
            ThemeSource::Auto => None,
            ThemeSource::Noctalia => self.find_noctalia(noctalia, dark),
            ThemeSource::Matugen => self.find_matugen(dark, available),
            ThemeSource::Gtk => self.find_gtk(dark),
            ThemeSource::Pywal => self.find_pywal(),
        };

        // An explicitly selected backend wins when it is available. If the
        // corresponding files are missing, fall back to the normal chain so
        // the application never gets stuck on the purple baseline.
        if preferred.is_some() {
            return preferred;
        }

        self.find_custom(dark)
            .or_else(|| self.find_noctalia(noctalia, dark))
            .or_else(|| self.find_matugen(dark, available))
            .or_else(|| self.find_gtk(dark))
            .or_else(|| self.find_pywal())
    }

    fn find_custom(&self, dark: bool) -> Option<(String, String, PaletteVariant)> {
        let custom = self.settings.custom_file.as_ref()?;
        let path = rutracker_core::paths::expand_path(custom);
        match self.load_custom_file(&path, dark) {
            Some(variant) => Some((
                "custom-file".into(),
                format!("Файл темы · {}", file_name(&path)),
                variant,
            )),
            None => {
                warn!(path = %path.display(), "custom theme file could not be parsed");
                None
            }
        }
    }

    fn find_noctalia(
        &self,
        noctalia: Option<&NoctaliaConfig>,
        dark: bool,
    ) -> Option<(String, String, PaletteVariant)> {
        if let Some(config) = noctalia {
            match config.source() {
                "custom" => {
                    if let Some(name) = &config.theme.custom_palette {
                        if let Some((palette, path)) =
                            self.find_named_palette(&self.paths.noctalia_palette_dir(), name)
                        {
                            debug!(path = %path.display(), "loaded Noctalia custom palette");
                            return Some((
                                "noctalia-custom".into(),
                                format!("Noctalia · {}", palette_name(&path, name)),
                                palette.variant(dark).clone(),
                            ));
                        }
                        warn!(name, "Noctalia custom palette is missing");
                    }
                }
                "community" => {
                    if let Some(name) = &config.theme.community_palette {
                        if let Some((palette, path)) =
                            self.find_named_palette(&self.paths.community_palette_dir(), name)
                        {
                            debug!(path = %path.display(), "loaded Noctalia community palette");
                            return Some((
                                "noctalia-community".into(),
                                format!("Noctalia · {} (сообщество)", palette_name(&path, name)),
                                palette.variant(dark).clone(),
                            ));
                        }
                        warn!(name, "Noctalia community palette is missing");
                    }
                }
                "builtin" => {
                    let name = config.theme.builtin.as_deref().unwrap_or("Noctalia");
                    if let Some(variant) = builtin_palette(name, dark) {
                        return Some((
                            "noctalia-builtin".into(),
                            format!("Noctalia · {name}"),
                            variant,
                        ));
                    }
                }
                _ => {}
            }
        }

        // Noctalia's Hyprland integration receives the active palette even when
        // the shell's own config does not point at a palette file.
        if let Some(variant) = self.load_noctalia_lua(dark) {
            return Some((
                "noctalia-lua".into(),
                "Noctalia · noctalia.lua".into(),
                variant,
            ));
        }

        // Wallpaper-derived palettes are resolved by the shell at runtime and
        // are not guaranteed to be written to the config directory.
        if let Some((variant, path)) = self.find_cached_palette(dark) {
            return Some((
                "noctalia-cache".into(),
                format!("Noctalia · {}", file_name(&path)),
                variant,
            ));
        }

        None
    }

    fn find_matugen(
        &self,
        dark: bool,
        available: &mut Vec<String>,
    ) -> Option<(String, String, PaletteVariant)> {
        if let Some((palette, path)) = self.find_matugen_json(dark) {
            push_unique(available, format!("Matugen · {}", file_name(&path)));
            return Some((
                "matugen-json".into(),
                format!("Matugen · {}", file_name(&path)),
                palette.variant(dark).clone(),
            ));
        }

        // Matugen commonly exports only GTK CSS, without a JSON palette.
        if self.gtk_has_matugen() {
            if let Some(variant) = self.load_gtk(dark) {
                return Some(("gtk".into(), self.gtk_label(), variant));
            }
        }

        None
    }

    fn find_gtk(&self, dark: bool) -> Option<(String, String, PaletteVariant)> {
        self.load_gtk(dark)
            .map(|variant| ("gtk".into(), self.gtk_label(), variant))
    }

    fn find_pywal(&self) -> Option<(String, String, PaletteVariant)> {
        self.load_pywal()
            .map(|variant| ("pywal".into(), "pywal · colors.json".into(), variant))
    }

    fn gtk_has_matugen(&self) -> bool {
        [&self.paths.gtk4_css, &self.paths.gtk3_css]
            .iter()
            .filter_map(|path| self.read_text(path))
            .any(|text| text.to_ascii_lowercase().contains("matugen"))
    }

    fn gtk_label(&self) -> String {
        if self.gtk_has_matugen() {
            "GTK 4 · Matugen".into()
        } else {
            "GTK 4 / GTK 3".into()
        }
    }

    fn find_cached_palette(&self, dark: bool) -> Option<(PaletteVariant, PathBuf)> {
        let mut candidates = Vec::new();
        for name in ["palette.json", "theme.json", "colors.json", "scheme.json"] {
            let path = self.paths.noctalia_cache.join(name);
            if path.exists() {
                candidates.push(path);
            }
        }
        candidates.extend(scan_files(
            &self.paths.noctalia_cache,
            2,
            &["json", "qml"],
            80,
        ));
        for path in candidates {
            if let Some(variant) = self.load_json_or_qml(&path, dark) {
                if variant.get("primary").is_some() || variant.get("surface").is_some() {
                    return Some((variant, path));
                }
            }
        }
        None
    }

    fn find_matugen_json(&self, dark: bool) -> Option<(Palette, PathBuf)> {
        for path in matugen_json_candidates(&self.paths) {
            if let Some(palette) = self.load_json_palette(&path) {
                if palette.variant(dark).len() >= 3 {
                    return Some((palette, path));
                }
            }
        }
        None
    }

    fn find_named_palette(&self, dir: &Path, name: &str) -> Option<(Palette, PathBuf)> {
        let name = name.trim().trim_end_matches(".json");
        if name.is_empty() {
            return None;
        }
        let direct = dir.join(format!("{name}.json"));
        if let Some(palette) = self.load_json_palette(&direct) {
            return Some((palette, direct));
        }
        let qml = dir.join(format!("{name}.qml"));
        if let Some(variant) = self.load_qml_file(&qml) {
            return Some((Palette::from_variant(variant), qml));
        }

        let normalized = normalize_palette_name(name);
        let entries = fs::read_dir(dir).ok()?;
        for entry in entries.flatten() {
            let path = entry.path();
            let stem = path.file_stem().and_then(|stem| stem.to_str())?;
            if normalize_palette_name(stem) != normalized {
                continue;
            }
            match path.extension().and_then(|extension| extension.to_str()) {
                Some("json") => {
                    if let Some(palette) = self.load_json_palette(&path) {
                        return Some((palette, path));
                    }
                }
                Some("qml") => {
                    if let Some(variant) = self.load_qml_file(&path) {
                        return Some((Palette::from_variant(variant), path));
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn load_custom_file(&self, path: &Path, dark: bool) -> Option<PaletteVariant> {
        match path.extension().and_then(|extension| extension.to_str()) {
            Some("json") => self
                .load_json_palette(path)
                .map(|palette| palette.variant(dark).clone()),
            Some("qml") => {
                let variant = self.load_qml_file(path)?;
                Some(if dark {
                    variant
                } else {
                    light_variant_from_dark(&variant)
                })
            }
            Some("css") => {
                let text = self.read_text(path)?;
                let variant = gtk_palette(&parse_gtk_css(&text, dark));
                (!variant.is_empty()).then_some(variant)
            }
            Some("lua") => {
                let text = self.read_text(path)?;
                let variant = parse_noctalia_lua(&text);
                if variant.is_empty() {
                    return None;
                }
                Some(if dark {
                    variant
                } else {
                    light_variant_from_dark(&variant)
                })
            }
            _ => {
                // Try JSON, QML, Lua and CSS.
                if let Some(palette) = self.load_json_palette(path) {
                    return Some(palette.variant(dark).clone());
                }
                if let Some(variant) = self.load_qml_file(path) {
                    return Some(if dark {
                        variant
                    } else {
                        light_variant_from_dark(&variant)
                    });
                }
                let text = self.read_text(path)?;
                let lua = parse_noctalia_lua(&text);
                if !lua.is_empty() {
                    return Some(if dark {
                        lua
                    } else {
                        light_variant_from_dark(&lua)
                    });
                }
                let variant = gtk_palette(&parse_gtk_css(&text, dark));
                (!variant.is_empty()).then_some(variant)
            }
        }
    }

    fn load_json_palette(&self, path: &Path) -> Option<Palette> {
        let text = self.read_text(path)?;
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            // Matugen's `colors.json` and pywal's `colors.json` use a terminal
            // palette shape (`special` + `colors.colorN`). Map those names onto
            // MD3 roles instead of treating them as unrelated flat tokens.
            if value.get("special").is_some() || value.get("colors").is_some() {
                let variant = pywal_palette(&value);
                if variant.get("surface").is_some() || variant.get("primary").is_some() {
                    return Some(Palette::from_variants(variant, None));
                }
            }
        }
        match Palette::from_json_str(&text) {
            Ok(palette) => Some(palette),
            Err(error) => {
                debug!(path = %path.display(), %error, "not a palette JSON file");
                None
            }
        }
    }

    fn load_json_or_qml(&self, path: &Path, dark: bool) -> Option<PaletteVariant> {
        match path.extension().and_then(|extension| extension.to_str()) {
            Some("json") => {
                let palette = self.load_json_palette(path)?;
                Some(palette.variant(dark).clone())
            }
            Some("qml") => {
                if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
                    let lower = name.to_ascii_lowercase();
                    if lower.contains("light") && dark {
                        return None;
                    }
                    if lower.contains("dark") && !dark {
                        return None;
                    }
                }
                let variant = self.load_qml_file(path)?;
                if dark {
                    Some(variant)
                } else {
                    Some(light_variant_from_dark(&variant))
                }
            }
            _ => None,
        }
    }

    fn load_qml_file(&self, path: &Path) -> Option<PaletteVariant> {
        let text = self.read_text(path)?;
        let variant = parse_qml_colors(&text);
        (!variant.is_empty()).then_some(variant)
    }

    fn load_gtk(&self, dark: bool) -> Option<PaletteVariant> {
        let mut result = PaletteVariant::default();
        for path in [&self.paths.gtk4_css, &self.paths.gtk3_css] {
            let Some(text) = self.read_text(path) else {
                continue;
            };
            let parsed = gtk_palette(&parse_gtk_css(&text, dark));
            if parsed.is_empty() {
                continue;
            }
            result = merge_variants(&result, &parsed);
        }
        (!result.is_empty()).then_some(result)
    }

    fn load_pywal(&self) -> Option<PaletteVariant> {
        let text = self.read_text(&self.paths.pywal_colors)?;
        let value: Value = serde_json::from_str(&text).ok()?;
        let variant = pywal_palette(&value);
        (!variant.is_empty()).then_some(variant)
    }

    fn load_noctalia_lua(&self, dark: bool) -> Option<PaletteVariant> {
        let text = self.read_text(&self.paths.noctalia_lua)?;
        let variant = parse_noctalia_lua(&text);
        if variant.is_empty() {
            return None;
        }
        Some(if dark {
            variant
        } else {
            light_variant_from_dark(&variant)
        })
    }

    fn read_text(&self, path: &Path) -> Option<String> {
        fs::read_to_string(path).ok()
    }
}

fn merge_variants(base: &PaletteVariant, overlay: &PaletteVariant) -> PaletteVariant {
    let mut result = base.clone();
    for (role, color) in overlay.iter() {
        result.insert(role.to_owned(), color);
    }
    result
}

fn push_unique(values: &mut Vec<String>, value: String) {
    if !values.contains(&value) {
        values.push(value);
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("theme")
        .to_owned()
}

fn palette_name(path: &Path, fallback: &str) -> String {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or(fallback)
        .to_owned()
}

fn normalize_palette_name(value: &str) -> String {
    value
        .trim()
        .trim_end_matches(".json")
        .trim_end_matches(".qml")
        .to_ascii_lowercase()
        .replace([' ', '_'], "-")
        .replace('é', "e")
}

fn matugen_json_candidates(paths: &ThemePaths) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    for dir in [&paths.matugen_config, &paths.matugen_cache] {
        for name in ["colors.json", "palette.json", "theme.json", "scheme.json"] {
            let path = dir.join(name);
            if path.exists() {
                candidates.push(path);
            }
        }
        candidates.extend(scan_files(dir, 3, &["json"], 60));
    }
    candidates.sort();
    candidates.dedup();
    candidates
}

/// Recursively collect files with the requested extensions, newest first.
/// Template and thumbnail directories are skipped because they can contain
/// thousands of unrelated files.
fn scan_files(root: &Path, max_depth: usize, extensions: &[&str], limit: usize) -> Vec<PathBuf> {
    fn walk(
        dir: &Path,
        depth: usize,
        max_depth: usize,
        extensions: &[&str],
        output: &mut Vec<PathBuf>,
        limit: usize,
    ) {
        if depth > max_depth || output.len() >= limit {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            if output.len() >= limit {
                return;
            }
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if path.is_dir() {
                if name.starts_with('.')
                    || matches!(
                        name.as_ref(),
                        "thumbnails" | "templates" | "assets" | "node_modules" | "target"
                    )
                {
                    continue;
                }
                walk(&path, depth + 1, max_depth, extensions, output, limit);
                continue;
            }
            let extension = path
                .extension()
                .and_then(|extension| extension.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if extensions.iter().any(|wanted| *wanted == extension) {
                output.push(path);
            }
        }
    }

    let mut files = Vec::new();
    walk(root, 0, max_depth, extensions, &mut files, limit);
    files.sort_by_key(|path| {
        fs::metadata(path)
            .and_then(|metadata| metadata.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH)
    });
    files.reverse();
    files
}

/// Expose the colour map for tests and integrations that want to inspect the
/// raw palette rather than the MD3 tokens.
pub fn palette_map(variant: &PaletteVariant) -> BTreeMap<String, Color> {
    variant
        .iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::ThemePaths;
    use std::fs;

    fn test_paths(root: &Path) -> ThemePaths {
        ThemePaths {
            home: root.to_path_buf(),
            config_home: root.join("config"),
            state_home: root.join("state"),
            cache_home: root.join("cache"),
            noctalia_config: root.join("config/noctalia"),
            noctalia_state: root.join("state/noctalia"),
            noctalia_cache: root.join("cache/noctalia"),
            noctalia_lua: root.join("config/hypr/noctalia.lua"),
            matugen_config: root.join("config/matugen"),
            matugen_cache: root.join("cache/matugen"),
            pywal_colors: root.join("cache/wal/colors.json"),
            gtk4_dir: root.join("config/gtk-4.0"),
            gtk3_dir: root.join("config/gtk-3.0"),
            gtk4_css: root.join("config/gtk-4.0/gtk.css"),
            gtk3_css: root.join("config/gtk-3.0/gtk.css"),
        }
    }

    #[test]
    fn loads_custom_noctalia_palette() {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        fs::create_dir_all(&paths.noctalia_config).unwrap();
        fs::write(
            paths.noctalia_config.join("config.toml"),
            "[theme]\nmode = \"dark\"\nsource = \"custom\"\ncustom_palette = \"Mine\"\n",
        )
        .unwrap();
        fs::create_dir_all(paths.noctalia_palette_dir()).unwrap();
        fs::write(
            paths.noctalia_palette_dir().join("Mine.json"),
            r##"{
              "version": 2,
              "dark": {
                "primary": "#a6e22e", "on_primary": "#272822",
                "surface": "#272822", "on_surface": "#f8f8f2",
                "surface_container": "#3e3d32", "on_surface_variant": "#a6e22e",
                "outline_variant": "#75715e", "terminal": { "normal": { "green": "#a6e22e" } }
              },
              "light": {
                "primary": "#6a8f1e", "on_primary": "#ffffff",
                "surface": "#f8f8f2", "on_surface": "#272822"
              }
            }"##,
        )
        .unwrap();

        let loader = ThemeLoader::with_paths(
            ThemeSettings {
                mode: ThemeMode::Dark,
                source: ThemeSource::Auto,
                custom_file: None,
            },
            paths,
        );
        let snapshot = loader.load();
        assert_eq!(snapshot.source_kind, "noctalia-custom");
        assert_eq!(snapshot.mode, "dark");
        assert_eq!(snapshot.tokens.primary, "#a6e22e");
        assert_eq!(snapshot.tokens.surface, "#272822");
        assert!(!snapshot.fallback);
        assert!(snapshot
            .available_sources
            .iter()
            .any(|s| s.contains("Mine")));
    }

    #[test]
    fn prefers_hyprland_lua_palette_over_matugen() {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        fs::create_dir_all(paths.noctalia_lua.parent().unwrap()).unwrap();
        fs::write(
            &paths.noctalia_lua,
            r#"
local primary = "rgb(bbdded)"
local surface = "rgb(121415)"
local on_surface = "rgb(e3e2e3)"
return { colors = { primary = primary, surface = surface, on_surface = on_surface } }
"#,
        )
        .unwrap();
        fs::create_dir_all(&paths.matugen_cache).unwrap();
        fs::write(
            paths.matugen_cache.join("colors.json"),
            r##"{"special":{"background":"#000000","foreground":"#ffffff"},"colors":{"color4":"#ff0000"}}"##,
        )
        .unwrap();

        let dark = ThemeLoader::with_paths(
            ThemeSettings {
                mode: ThemeMode::Dark,
                source: ThemeSource::Auto,
                custom_file: None,
            },
            paths.clone(),
        )
        .load();
        let light = ThemeLoader::with_paths(
            ThemeSettings {
                mode: ThemeMode::Light,
                source: ThemeSource::Auto,
                custom_file: None,
            },
            paths,
        )
        .load();

        assert_eq!(dark.source_kind, "noctalia-lua");
        assert_eq!(dark.tokens.primary, "#bbdded");
        assert_eq!(dark.tokens.surface, "#121415");
        assert_eq!(light.source_kind, "noctalia-lua");
        assert_ne!(dark.tokens.surface, light.tokens.surface);
    }

    #[test]
    fn loads_custom_noctalia_lua_file() {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        let custom = dir.path().join("noctalia.lua");
        fs::write(
            &custom,
            r#"
local primary = "rgb(bbdded)"
local surface = "rgb(121415)"
local on_surface = "rgb(e3e2e3)"
return { colors = { primary = primary, surface = surface, on_surface = on_surface } }
"#,
        )
        .unwrap();

        let dark = ThemeLoader::with_paths(
            ThemeSettings {
                mode: ThemeMode::Dark,
                source: ThemeSource::Auto,
                custom_file: Some(custom.to_string_lossy().into_owned()),
            },
            paths.clone(),
        )
        .load();
        let light = ThemeLoader::with_paths(
            ThemeSettings {
                mode: ThemeMode::Light,
                source: ThemeSource::Auto,
                custom_file: Some(custom.to_string_lossy().into_owned()),
            },
            paths,
        )
        .load();

        assert_eq!(dark.source_kind, "custom-file");
        assert_eq!(dark.tokens.primary, "#bbdded");
        assert_eq!(dark.tokens.surface, "#121415");
        assert_eq!(light.source_kind, "custom-file");
        assert_ne!(dark.tokens.surface, light.tokens.surface);
    }

    #[test]
    fn falls_back_when_no_sources_exist() {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        let loader = ThemeLoader::with_paths(
            ThemeSettings {
                mode: ThemeMode::Light,
                source: ThemeSource::Auto,
                custom_file: None,
            },
            paths,
        );
        let snapshot = loader.load();
        assert_eq!(snapshot.source_kind, "fallback");
        assert!(snapshot.fallback);
        assert_eq!(snapshot.mode, "light");
        assert_eq!(snapshot.tokens.primary, "#6750a4");
    }

    #[test]
    fn loads_matugen_gtk_css() {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        fs::create_dir_all(&paths.gtk4_dir).unwrap();
        fs::write(
            &paths.gtk4_css,
            r##"
            /* GTK colors generated with Matugen */
            @media (prefers-color-scheme: dark) {
              @define-color accent_bg_color #d0bcff;
              @define-color accent_fg_color #381e72;
              @define-color window_bg_color #141218;
              @define-color window_fg_color #e6e0e9;
              @define-color card_bg_color #211f26;
              @define-color destructive_bg_color #93000a;
            }
            @media (prefers-color-scheme: light) {
              @define-color accent_bg_color #6750a4;
              @define-color accent_fg_color #ffffff;
              @define-color window_bg_color #fef7ff;
              @define-color window_fg_color #1d1b20;
            }
            "##,
        )
        .unwrap();
        let loader = ThemeLoader::with_paths(
            ThemeSettings {
                mode: ThemeMode::Dark,
                source: ThemeSource::Auto,
                custom_file: None,
            },
            paths,
        );
        let snapshot = loader.load();
        assert_eq!(snapshot.source_kind, "gtk");
        assert_eq!(snapshot.tokens.primary, "#d0bcff");
        assert_eq!(snapshot.tokens.surface, "#141218");
        assert!(snapshot.source.contains("Matugen"));
    }

    #[test]
    fn matugen_terminal_palette_changes_between_modes() {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        fs::create_dir_all(&paths.matugen_cache).unwrap();
        fs::write(
            paths.matugen_cache.join("colors.json"),
            r##"{
              "checksum": ":)",
              "special": { "background": "#131318", "foreground": "#e5e1e9", "cursor": "#c4c0ff" },
              "colors": {
                "color0": "#131318", "color1": "#e5cffb", "color2": "#c0bbe5",
                "color3": "#f1b2d1", "color4": "#c4c0ff", "color5": "#eab9d1",
                "color6": "#383569", "color7": "#c8c5d0", "color8": "#47464f",
                "color9": "#c4c0ff", "color10": "#9e95d8", "color11": "#e987b7",
                "color12": "#948dff", "color13": "#de92b7", "color14": "#3b3781",
                "color15": "#e5e1e9"
              }
            }"##,
        )
        .unwrap();

        let dark = ThemeLoader::with_paths(
            ThemeSettings {
                mode: ThemeMode::Dark,
                source: ThemeSource::Auto,
                custom_file: None,
            },
            paths.clone(),
        )
        .load();
        let light = ThemeLoader::with_paths(
            ThemeSettings {
                mode: ThemeMode::Light,
                source: ThemeSource::Auto,
                custom_file: None,
            },
            paths,
        )
        .load();

        assert_eq!(dark.source_kind, "matugen-json");
        assert_eq!(light.source_kind, "matugen-json");
        assert_eq!(dark.tokens.surface, "#131318");
        assert_ne!(dark.tokens.surface, light.tokens.surface);
        assert_ne!(dark.tokens.on_surface, light.tokens.on_surface);
        assert_ne!(dark.tokens.primary, light.tokens.primary);
    }

    #[test]
    fn explicit_light_mode_uses_light_variant() {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        fs::create_dir_all(&paths.noctalia_config).unwrap();
        fs::write(
            paths.noctalia_config.join("config.toml"),
            "[theme]\nsource = \"builtin\"\nbuiltin = \"Catppuccin\"\nmode = \"light\"\n",
        )
        .unwrap();
        let loader = ThemeLoader::with_paths(
            ThemeSettings {
                mode: ThemeMode::Auto,
                source: ThemeSource::Auto,
                custom_file: None,
            },
            paths,
        );
        let snapshot = loader.load();
        assert_eq!(snapshot.mode, "light");
        assert_eq!(snapshot.source_kind, "noctalia-builtin");
        assert_eq!(snapshot.tokens.primary, "#8839ef");
    }

    #[test]
    fn explicit_matugen_source_wins_over_noctalia_and_custom_file() {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        fs::create_dir_all(paths.noctalia_lua.parent().unwrap()).unwrap();
        fs::write(
            &paths.noctalia_lua,
            r#"
local primary = "rgb(bbdded)"
local surface = "rgb(121415)"
local on_surface = "rgb(e3e2e3)"
"#,
        )
        .unwrap();
        fs::create_dir_all(&paths.matugen_cache).unwrap();
        fs::write(
            paths.matugen_cache.join("colors.json"),
            r##"{
              "version": 2,
              "dark": {
                "primary": "#ff00aa", "on_primary": "#000000",
                "surface": "#111111", "on_surface": "#eeeeee"
              },
              "light": {
                "primary": "#aa0077", "on_primary": "#ffffff",
                "surface": "#fafafa", "on_surface": "#111111"
              }
            }"##,
        )
        .unwrap();

        let snapshot = ThemeLoader::with_paths(
            ThemeSettings {
                mode: ThemeMode::Dark,
                source: ThemeSource::Matugen,
                custom_file: Some(paths.noctalia_lua.to_string_lossy().into_owned()),
            },
            paths,
        )
        .load();

        assert_eq!(snapshot.source_kind, "matugen-json");
        assert_eq!(snapshot.tokens.primary, "#ff00aa");
        assert_eq!(snapshot.tokens.surface, "#111111");
    }
}
