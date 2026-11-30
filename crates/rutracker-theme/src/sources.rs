use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use crate::color::Color;
use crate::palette::{normalize_key, PaletteVariant};

/// All well-known locations the theme resolver consults. Environment
/// variables are honoured because Noctalia itself uses `NOCTALIA_CONFIG_HOME`
/// and `NOCTALIA_STATE_HOME`.
#[derive(Debug, Clone)]
pub struct ThemePaths {
    pub home: PathBuf,
    pub config_home: PathBuf,
    pub state_home: PathBuf,
    pub cache_home: PathBuf,
    pub noctalia_config: PathBuf,
    pub noctalia_state: PathBuf,
    pub noctalia_cache: PathBuf,
    /// Palette exported by Noctalia for Hyprland.
    pub noctalia_lua: PathBuf,
    pub matugen_config: PathBuf,
    pub matugen_cache: PathBuf,
    pub pywal_colors: PathBuf,
    pub gtk4_dir: PathBuf,
    pub gtk3_dir: PathBuf,
    pub gtk4_css: PathBuf,
    pub gtk3_css: PathBuf,
}

impl ThemePaths {
    pub fn discover() -> Self {
        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        let config_home = env_dir("XDG_CONFIG_HOME", &home, ".config");
        let state_home = env_dir("XDG_STATE_HOME", &home, ".local/state");
        let cache_home = env_dir("XDG_CACHE_HOME", &home, ".cache");

        let noctalia_config = env::var_os("NOCTALIA_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| config_home.join("noctalia"));
        let noctalia_state = env::var_os("NOCTALIA_STATE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| state_home.join("noctalia"));
        let noctalia_cache = env::var_os("NOCTALIA_CACHE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| cache_home.join("noctalia"));

        let matugen_config = config_home.join("matugen");
        let matugen_cache = cache_home.join("matugen");
        let pywal_colors = cache_home.join("wal/colors.json");
        let noctalia_lua = config_home.join("hypr/noctalia.lua");
        let gtk4_dir = config_home.join("gtk-4.0");
        let gtk3_dir = config_home.join("gtk-3.0");

        Self {
            home,
            config_home,
            state_home,
            cache_home,
            noctalia_config,
            noctalia_state,
            noctalia_cache,
            noctalia_lua,
            matugen_config,
            matugen_cache,
            pywal_colors,
            gtk4_css: gtk4_dir.join("gtk.css"),
            gtk3_css: gtk3_dir.join("gtk.css"),
            gtk4_dir,
            gtk3_dir,
        }
    }

    pub fn noctalia_config_file(&self) -> PathBuf {
        self.noctalia_config.join("config.toml")
    }

    pub fn noctalia_palette_dir(&self) -> PathBuf {
        self.noctalia_config.join("palettes")
    }

    pub fn community_palette_dir(&self) -> PathBuf {
        self.noctalia_state.join("community-palettes")
    }

    pub fn gtk_settings_file(&self) -> PathBuf {
        self.gtk4_dir.join("settings.ini")
    }
}

fn env_dir(variable: &str, home: &Path, fallback: &str) -> PathBuf {
    env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(fallback))
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct NoctaliaConfig {
    pub theme: NoctaliaThemeConfig,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct NoctaliaThemeConfig {
    pub mode: Option<String>,
    pub source: Option<String>,
    pub builtin: Option<String>,
    pub community_palette: Option<String>,
    pub custom_palette: Option<String>,
    pub pure_black_dark: Option<bool>,
}

impl NoctaliaConfig {
    pub fn load(path: &Path) -> Option<Self> {
        let text = fs::read_to_string(path).ok()?;
        toml::from_str(&text).ok()
    }

    pub fn mode_is_light(&self) -> Option<bool> {
        match self.theme.mode.as_deref() {
            Some("light") => Some(false),
            Some("dark") => Some(true),
            _ => None,
        }
    }

    pub fn source(&self) -> &str {
        self.theme.source.as_deref().unwrap_or("builtin")
    }
}

/// Detect the desktop dark-mode preference without pulling in GTK bindings.
/// Noctalia's config wins; then the GTK settings file, then `gsettings`, and
/// finally the local clock (Noctalia's `auto` uses sunrise/sunset).
pub fn detect_system_dark(paths: &ThemePaths, noctalia: Option<&NoctaliaConfig>) -> bool {
    if let Some(light) = noctalia.and_then(NoctaliaConfig::mode_is_light) {
        return light;
    }

    for settings in [
        paths.gtk4_dir.join("settings.ini"),
        paths.gtk3_dir.join("settings.ini"),
    ] {
        if let Ok(text) = fs::read_to_string(settings) {
            for line in text.lines() {
                let line = line.trim().to_ascii_lowercase();
                if line.starts_with("gtk-application-prefer-dark-theme") {
                    if line.ends_with("true") || line.ends_with("=1") {
                        return true;
                    }
                    if line.ends_with("false") || line.ends_with("=0") {
                        return false;
                    }
                }
            }
        }
    }

    if let Ok(output) = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
    {
        let text = String::from_utf8_lossy(&output.stdout);
        if text.contains("prefer-dark") {
            return true;
        }
        if text.contains("prefer-light") {
            return false;
        }
    }

    if let Ok(theme) = env::var("GTK_THEME") {
        if theme.to_ascii_lowercase().contains("dark") {
            return true;
        }
    }

    // Noctalia falls back to the light palette during the day when its
    // sunrise/sunset schedule cannot be resolved.
    let hour = chrono::Local::now().format("%H").to_string();
    hour.parse::<u32>()
        .map(|hour| !(7..19).contains(&hour))
        .unwrap_or(true)
}

/// Parse `@define-color name value;` rules, including `@media` blocks. GTK's
/// generated file usually contains both light and dark variants, so only the
/// matching block (plus global definitions) is used.
pub fn parse_gtk_css(text: &str, dark_mode: bool) -> PaletteVariant {
    let mut raw: BTreeMap<String, String> = BTreeMap::new();
    let mut media: Vec<(Option<bool>, i32)> = Vec::new();

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if media.is_empty() && trimmed.starts_with("@media") {
            let mode = if trimmed.contains("prefers-color-scheme: dark") {
                Some(true)
            } else if trimmed.contains("prefers-color-scheme: light") {
                Some(false)
            } else {
                None
            };
            let balance = brace_balance(trimmed);
            if balance > 0 {
                media.push((mode, balance));
            }
            continue;
        }

        let active = media
            .last()
            .map(|(mode, _)| mode.map(|dark| dark == dark_mode).unwrap_or(true))
            .unwrap_or(true);
        if active {
            if let Some(rest) = trimmed.strip_prefix("@define-color") {
                if let Some((name, value)) = rest.trim().split_once(char::is_whitespace) {
                    let name = normalize_key(name.trim());
                    let value = value.trim().trim_end_matches(';').trim();
                    if !name.is_empty() && !value.is_empty() {
                        raw.insert(name, value.to_owned());
                    }
                }
            }
        }

        if let Some((_, balance)) = media.last_mut() {
            *balance += brace_balance(trimmed);
            if *balance <= 0 {
                media.pop();
            }
        }
    }

    resolve_css_variables(&raw)
}

fn brace_balance(line: &str) -> i32 {
    let opens = line.chars().filter(|ch| *ch == '{').count() as i32;
    let closes = line.chars().filter(|ch| *ch == '}').count() as i32;
    opens - closes
}

fn resolve_css_variables(raw: &BTreeMap<String, String>) -> PaletteVariant {
    let mut resolved: BTreeMap<String, Color> = BTreeMap::new();
    for _ in 0..8 {
        let mut changed = false;
        for (name, value) in raw {
            if resolved.contains_key(name) {
                continue;
            }
            let value = value.trim();
            let color = if let Some(reference) = value.strip_prefix('@') {
                resolved.get(&normalize_key(reference)).copied()
            } else if value.starts_with('@') {
                None
            } else {
                Color::parse(value)
            };
            if let Some(color) = color {
                resolved.insert(name.clone(), color);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    PaletteVariant::from_colors(resolved)
}

/// Translate GTK/libadwaita colour names into the roles used by the token
/// builder. This is the path used on most Arch systems where Matugen writes
/// `~/.config/gtk-4.0/gtk.css`.
pub fn gtk_palette(gtk: &PaletteVariant) -> PaletteVariant {
    let mut out = PaletteVariant::default();
    let mut map = |role: &str, candidates: &[&str]| {
        if let Some(color) = gtk.get_any(candidates) {
            out.insert(role, color);
        }
    };

    map(
        "surface",
        &[
            "window_bg_color",
            "theme_bg_color",
            "view_bg_color",
            "background_color",
        ],
    );
    map(
        "on_surface",
        &[
            "window_fg_color",
            "theme_fg_color",
            "view_fg_color",
            "foreground_color",
        ],
    );
    map(
        "surface_container",
        &[
            "card_bg_color",
            "headerbar_bg_color",
            "theme_base_color",
            "popover_bg_color",
            "secondary_sidebar_bg_color",
        ],
    );
    map(
        "surface_container_low",
        &[
            "sidebar_bg_color",
            "secondary_sidebar_bg_color",
            "window_bg_color",
        ],
    );
    map(
        "surface_container_high",
        &["dialog_bg_color", "popover_bg_color", "headerbar_bg_color"],
    );
    map(
        "surface_container_highest",
        &[
            "surface_container_highest",
            "popover_bg_color",
            "dialog_bg_color",
        ],
    );
    map(
        "on_surface_variant",
        &[
            "on_surface_variant",
            "popover_fg_color",
            "secondary_sidebar_fg_color",
            "window_fg_color",
        ],
    );
    map(
        "primary",
        &[
            "accent_bg_color",
            "accent_color",
            "theme_selected_bg_color",
            "link_color",
        ],
    );
    map(
        "on_primary",
        &["accent_fg_color", "theme_selected_fg_color", "accent_color"],
    );
    map(
        "secondary",
        &["accent_color", "link_color", "accent_bg_color"],
    );
    map("on_secondary", &["accent_fg_color", "accent_color"]);
    map("tertiary", &["success_color", "accent_color", "link_color"]);
    map("on_tertiary", &["accent_fg_color", "window_bg_color"]);
    map(
        "error",
        &["destructive_color", "error_color", "destructive_bg_color"],
    );
    map(
        "on_error",
        &["destructive_fg_color", "error_fg_color", "window_bg_color"],
    );
    map(
        "outline",
        &["outline", "borders", "border_color", "window_fg_color"],
    );
    map(
        "outline_variant",
        &["outline_variant", "borders", "border_color", "outline"],
    );
    map(
        "hover",
        &[
            "accent_hover_color",
            "sidebar_row_active_bg_color",
            "hover_color",
        ],
    );
    map(
        "on_hover",
        &["on_hover", "window_fg_color", "accent_fg_color"],
    );
    map("success", &["success_color", "success_bg_color"]);
    map("seed", &["success_color", "success_bg_color"]);
    map("shadow", &["shade_color", "shadow_color"]);
    map(
        "inverse_surface",
        &["inverse_surface", "popover_bg_color", "dialog_bg_color"],
    );
    map(
        "inverse_on_surface",
        &["inverse_on_surface", "popover_fg_color"],
    );
    map("inverse_primary", &["inverse_primary", "accent_color"]);

    for (role, _) in gtk.iter() {
        if let Some(color) = gtk.get(role) {
            out.insert(role.to_owned(), color);
        }
    }
    out
}

/// Parse the palette that Noctalia writes for Hyprland in
/// `~/.config/hypr/noctalia.lua`.
///
/// Noctalia does not expose a general CLI palette dump, but its Hyprland
/// integration receives the active colours. The generated file contains
/// `local primary = "rgb(bbdded)"` declarations and a `colors = { ... }`
/// table. Both forms are accepted so the app follows the live desktop palette
/// instead of relying on unrelated Matugen/GTK leftovers.
pub fn parse_noctalia_lua(text: &str) -> PaletteVariant {
    let mut locals: BTreeMap<String, Color> = BTreeMap::new();
    let mut variant = PaletteVariant::default();

    for raw_line in text.lines() {
        let line = raw_line.trim();
        let Some(rest) = line.strip_prefix("local ") else {
            continue;
        };
        let Some((name, value)) = rest.split_once('=') else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() || name.contains(char::is_whitespace) {
            continue;
        }
        let value = value.trim().trim_end_matches(';').trim();
        let Some(color) = lua_color_value(value, &locals) else {
            continue;
        };
        let role = normalize_key(name);
        locals.insert(name.to_owned(), color);
        if !role.is_empty() && role != "function" {
            variant.insert(role, color);
        }
    }

    if let Some(block) = lua_colors_table(text) {
        for raw_line in block.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with("--") {
                continue;
            }
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            let name = name.trim();
            if name.is_empty() {
                continue;
            }
            let value = value.trim().trim_end_matches(',').trim();
            if let Some(color) = lua_color_value(value, &locals) {
                variant.insert(normalize_key(name), color);
            }
        }
    }

    variant
}

fn lua_color_value(value: &str, locals: &BTreeMap<String, Color>) -> Option<Color> {
    let value = value.trim();
    if let Some(color) = locals.get(value) {
        return Some(*color);
    }
    let unquoted = value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .or_else(|| {
            value
                .strip_prefix('\'')
                .and_then(|rest| rest.strip_suffix('\''))
        })
        .unwrap_or(value);
    Color::parse(unquoted)
}

fn lua_colors_table(text: &str) -> Option<&str> {
    let index = text.find("colors")?;
    let after = &text[index + "colors".len()..];
    let brace_offset = after.find('{')?;
    // Only accept `colors = {`; a mention in a comment or a function name is
    // not a palette table.
    if !after[..brace_offset].contains('=') {
        return None;
    }
    let start = index + "colors".len() + brace_offset;
    let mut depth = 0usize;
    for (offset, ch) in text[start..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(&text[start + 1..start + offset]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Parse `~/.cache/wal/colors.json` (pywal / wallust compatible).
pub fn pywal_palette(value: &Value) -> PaletteVariant {
    let mut out = PaletteVariant::default();
    let special = value.get("special").and_then(Value::as_object);
    let colors = value.get("colors").and_then(Value::as_object);

    let get = |name: &str| -> Option<Color> {
        special
            .and_then(|object| object.get(name))
            .and_then(Value::as_str)
            .and_then(Color::parse)
    };
    let indexed = |index: usize| -> Option<Color> {
        colors
            .and_then(|object| object.get(&format!("color{index}")))
            .and_then(Value::as_str)
            .and_then(Color::parse)
    };

    let surface = get("background").or_else(|| indexed(0));
    let on_surface = get("foreground").or_else(|| indexed(7));
    if let Some(color) = surface {
        out.insert("surface", color);
    }
    if let Some(color) = on_surface {
        out.insert("on_surface", color);
    }
    if let Some(color) = indexed(4).or_else(|| indexed(6)) {
        out.insert("primary", color);
    }
    if let Some(color) = indexed(0).or(surface) {
        out.insert("on_primary", color);
    }
    if let Some(color) = indexed(6) {
        out.insert("secondary", color);
    }
    if let Some(color) = indexed(5) {
        out.insert("tertiary", color);
    }
    if let Some(color) = indexed(1) {
        out.insert("error", color);
    }
    if let Some(color) = indexed(8) {
        out.insert("surface_container", color);
        out.insert("outline_variant", color);
    }
    if let Some(color) = indexed(7) {
        out.insert("on_surface_variant", color);
    }
    if let Some(color) = indexed(8) {
        out.insert("outline", color);
    }
    if let Some(color) = indexed(2) {
        out.insert("success", color);
        out.insert("seed", color);
    }
    if let Some(color) = get("cursor") {
        out.insert("on_hover", color);
    }

    for index in 0..16 {
        if let Some(color) = indexed(index) {
            out.insert(format!("terminal_color{index}"), color);
        }
    }
    out
}

/// Approximate palettes for Noctalia's bundled themes. Noctalia does not write
/// built-in palettes to disk, so these values keep the desktop visually
/// consistent when `[theme] source = "builtin"`.
pub fn builtin_palette(name: &str, dark_mode: bool) -> Option<PaletteVariant> {
    let key = name
        .trim()
        .to_ascii_lowercase()
        .replace(' ', "-")
        .replace('é', "e");
    let pairs: &[(&str, &str)] = match (key.as_str(), dark_mode) {
        ("noctalia", true) => &[
            ("primary", "#f5d76e"),
            ("on_primary", "#2b2200"),
            ("secondary", "#a6b8ff"),
            ("on_secondary", "#101a3d"),
            ("tertiary", "#8ee6c8"),
            ("on_tertiary", "#00382b"),
            ("error", "#ffb4ab"),
            ("on_error", "#690005"),
            ("surface", "#0b1021"),
            ("on_surface", "#e6e9f5"),
            ("surface_container", "#151c33"),
            ("on_surface_variant", "#aeb6d0"),
            ("outline_variant", "#3a4460"),
            ("hover", "#1b2440"),
            ("on_hover", "#e6e9f5"),
            ("shadow", "#000000"),
            ("terminal_green", "#8ee6c8"),
        ],
        ("noctalia", false) => &[
            ("primary", "#6b5a00"),
            ("on_primary", "#ffffff"),
            ("secondary", "#4156a3"),
            ("on_secondary", "#ffffff"),
            ("tertiary", "#006b58"),
            ("on_tertiary", "#ffffff"),
            ("error", "#ba1a1a"),
            ("on_error", "#ffffff"),
            ("surface", "#f7f8ff"),
            ("on_surface", "#11162a"),
            ("surface_container", "#e9ecf8"),
            ("on_surface_variant", "#4b526b"),
            ("outline_variant", "#b7bed3"),
            ("hover", "#dfe4f4"),
            ("on_hover", "#11162a"),
            ("shadow", "#000000"),
            ("terminal_green", "#006b58"),
        ],
        ("catppuccin", true) => &[
            ("primary", "#cba6f7"),
            ("on_primary", "#1e1e2e"),
            ("secondary", "#89b4fa"),
            ("on_secondary", "#1e1e2e"),
            ("tertiary", "#f5c2e7"),
            ("on_tertiary", "#1e1e2e"),
            ("error", "#f38ba8"),
            ("on_error", "#1e1e2e"),
            ("surface", "#1e1e2e"),
            ("on_surface", "#cdd6f4"),
            ("surface_container", "#313244"),
            ("on_surface_variant", "#a6adc8"),
            ("outline_variant", "#6c7086"),
            ("hover", "#45475a"),
            ("on_hover", "#cdd6f4"),
            ("shadow", "#11111b"),
            ("terminal_green", "#a6e3a1"),
        ],
        ("catppuccin", false) => &[
            ("primary", "#8839ef"),
            ("on_primary", "#ffffff"),
            ("secondary", "#1e66f5"),
            ("on_secondary", "#ffffff"),
            ("tertiary", "#ea76cb"),
            ("on_tertiary", "#ffffff"),
            ("error", "#d20f39"),
            ("on_error", "#ffffff"),
            ("surface", "#eff1f5"),
            ("on_surface", "#4c4f69"),
            ("surface_container", "#e6e9ef"),
            ("on_surface_variant", "#6c6f85"),
            ("outline_variant", "#9ca0b0"),
            ("hover", "#dce0e8"),
            ("on_hover", "#4c4f69"),
            ("shadow", "#dce0e8"),
            ("terminal_green", "#40a02b"),
        ],
        ("dracula", true) => &[
            ("primary", "#bd93f9"),
            ("on_primary", "#282a36"),
            ("secondary", "#8be9fd"),
            ("on_secondary", "#282a36"),
            ("tertiary", "#ff79c6"),
            ("on_tertiary", "#282a36"),
            ("error", "#ff5555"),
            ("on_error", "#282a36"),
            ("surface", "#282a36"),
            ("on_surface", "#f8f8f2"),
            ("surface_container", "#44475a"),
            ("on_surface_variant", "#bfbfbf"),
            ("outline_variant", "#6272a4"),
            ("hover", "#4d5066"),
            ("on_hover", "#f8f8f2"),
            ("shadow", "#191a21"),
            ("terminal_green", "#50fa7b"),
        ],
        ("dracula", false) => &[
            ("primary", "#644ac9"),
            ("on_primary", "#ffffff"),
            ("secondary", "#036a96"),
            ("on_secondary", "#ffffff"),
            ("tertiary", "#a3144d"),
            ("on_tertiary", "#ffffff"),
            ("error", "#cb3a2a"),
            ("on_error", "#ffffff"),
            ("surface", "#fffbeb"),
            ("on_surface", "#1f1f1f"),
            ("surface_container", "#f3ead3"),
            ("on_surface_variant", "#5f5f5f"),
            ("outline_variant", "#b8b0a0"),
            ("hover", "#e9dfc6"),
            ("on_hover", "#1f1f1f"),
            ("shadow", "#cfc6ae"),
            ("terminal_green", "#14710a"),
        ],
        ("nord", true) => &[
            ("primary", "#88c0d0"),
            ("on_primary", "#2e3440"),
            ("secondary", "#81a1c1"),
            ("on_secondary", "#2e3440"),
            ("tertiary", "#b48ead"),
            ("on_tertiary", "#2e3440"),
            ("error", "#bf616a"),
            ("on_error", "#2e3440"),
            ("surface", "#2e3440"),
            ("on_surface", "#eceff4"),
            ("surface_container", "#3b4252"),
            ("on_surface_variant", "#d8dee9"),
            ("outline_variant", "#4c566a"),
            ("hover", "#434c5e"),
            ("on_hover", "#eceff4"),
            ("shadow", "#242933"),
            ("terminal_green", "#a3be8c"),
        ],
        ("nord", false) => &[
            ("primary", "#5e81ac"),
            ("on_primary", "#ffffff"),
            ("secondary", "#4c6a92"),
            ("on_secondary", "#ffffff"),
            ("tertiary", "#8a5a7d"),
            ("on_tertiary", "#ffffff"),
            ("error", "#a33a44"),
            ("on_error", "#ffffff"),
            ("surface", "#eceff4"),
            ("on_surface", "#2e3440"),
            ("surface_container", "#e5e9f0"),
            ("on_surface_variant", "#4c566a"),
            ("outline_variant", "#aab3c0"),
            ("hover", "#d8dee9"),
            ("on_hover", "#2e3440"),
            ("shadow", "#c2c9d3"),
            ("terminal_green", "#4f7a45"),
        ],
        ("gruvbox", true) => &[
            ("primary", "#fabd2f"),
            ("on_primary", "#282828"),
            ("secondary", "#83a598"),
            ("on_secondary", "#282828"),
            ("tertiary", "#d3869b"),
            ("on_tertiary", "#282828"),
            ("error", "#fb4934"),
            ("on_error", "#282828"),
            ("surface", "#282828"),
            ("on_surface", "#ebdbb2"),
            ("surface_container", "#3c3836"),
            ("on_surface_variant", "#a89984"),
            ("outline_variant", "#665c54"),
            ("hover", "#504945"),
            ("on_hover", "#ebdbb2"),
            ("shadow", "#1d2021"),
            ("terminal_green", "#b8bb26"),
        ],
        ("gruvbox", false) => &[
            ("primary", "#b57614"),
            ("on_primary", "#ffffff"),
            ("secondary", "#427b58"),
            ("on_secondary", "#ffffff"),
            ("tertiary", "#8f3f71"),
            ("on_tertiary", "#ffffff"),
            ("error", "#9d0006"),
            ("on_error", "#ffffff"),
            ("surface", "#fbf1c7"),
            ("on_surface", "#3c3836"),
            ("surface_container", "#f2e5bc"),
            ("on_surface_variant", "#665c54"),
            ("outline_variant", "#bdae93"),
            ("hover", "#ebdbb2"),
            ("on_hover", "#3c3836"),
            ("shadow", "#d5c4a1"),
            ("terminal_green", "#79740e"),
        ],
        ("tokyo-night", true) | ("tokyonight", true) => &[
            ("primary", "#7aa2f7"),
            ("on_primary", "#1a1b26"),
            ("secondary", "#bb9af7"),
            ("on_secondary", "#1a1b26"),
            ("tertiary", "#7dcfff"),
            ("on_tertiary", "#1a1b26"),
            ("error", "#f7768e"),
            ("on_error", "#1a1b26"),
            ("surface", "#1a1b26"),
            ("on_surface", "#c0caf5"),
            ("surface_container", "#24283b"),
            ("on_surface_variant", "#a9b1d6"),
            ("outline_variant", "#414868"),
            ("hover", "#2f3549"),
            ("on_hover", "#c0caf5"),
            ("shadow", "#15161e"),
            ("terminal_green", "#9ece6a"),
        ],
        ("tokyo-night", false) | ("tokyonight", false) => &[
            ("primary", "#2e7de9"),
            ("on_primary", "#ffffff"),
            ("secondary", "#624c83"),
            ("on_secondary", "#ffffff"),
            ("tertiary", "#007197"),
            ("on_tertiary", "#ffffff"),
            ("error", "#c64343"),
            ("on_error", "#ffffff"),
            ("surface", "#e1e2e7"),
            ("on_surface", "#1a1b26"),
            ("surface_container", "#d4d6dd"),
            ("on_surface_variant", "#3760bf"),
            ("outline_variant", "#a8aecb"),
            ("hover", "#c4c8e1"),
            ("on_hover", "#1a1b26"),
            ("shadow", "#b6b9c8"),
            ("terminal_green", "#587539"),
        ],
        ("ayu", true) => &[
            ("primary", "#ffcc66"),
            ("on_primary", "#0b0e14"),
            ("secondary", "#5ccfe6"),
            ("on_secondary", "#0b0e14"),
            ("tertiary", "#d4bfff"),
            ("on_tertiary", "#0b0e14"),
            ("error", "#f07178"),
            ("on_error", "#0b0e14"),
            ("surface", "#0b0e14"),
            ("on_surface", "#bfbdb6"),
            ("surface_container", "#131721"),
            ("on_surface_variant", "#8a9199"),
            ("outline_variant", "#2d3640"),
            ("hover", "#1c212b"),
            ("on_hover", "#bfbdb6"),
            ("shadow", "#01040a"),
            ("terminal_green", "#aad94c"),
        ],
        ("ayu", false) => &[
            ("primary", "#fa8d3e"),
            ("on_primary", "#ffffff"),
            ("secondary", "#0e7490"),
            ("on_secondary", "#ffffff"),
            ("tertiary", "#6c5ce7"),
            ("on_tertiary", "#ffffff"),
            ("error", "#d9534f"),
            ("on_error", "#ffffff"),
            ("surface", "#fafafa"),
            ("on_surface", "#242936"),
            ("surface_container", "#eaeef4"),
            ("on_surface_variant", "#5c6773"),
            ("outline_variant", "#c2c9d3"),
            ("hover", "#dfe5ee"),
            ("on_hover", "#242936"),
            ("shadow", "#d1d7df"),
            ("terminal_green", "#6c9e18"),
        ],
        ("eldritch", true) => &[
            ("primary", "#37f499"),
            ("on_primary", "#0d0c15"),
            ("secondary", "#04d1f9"),
            ("on_secondary", "#0d0c15"),
            ("tertiary", "#a48cf2"),
            ("on_tertiary", "#0d0c15"),
            ("error", "#f16c7f"),
            ("on_error", "#0d0c15"),
            ("surface", "#0d0c15"),
            ("on_surface", "#ebfafa"),
            ("surface_container", "#212337"),
            ("on_surface_variant", "#a1a4c0"),
            ("outline_variant", "#323449"),
            ("hover", "#2a2c40"),
            ("on_hover", "#ebfafa"),
            ("shadow", "#05040a"),
            ("terminal_green", "#37f499"),
        ],
        ("eldritch", false) => &[
            ("primary", "#0a8f5a"),
            ("on_primary", "#ffffff"),
            ("secondary", "#006b82"),
            ("on_secondary", "#ffffff"),
            ("tertiary", "#6246b8"),
            ("on_tertiary", "#ffffff"),
            ("error", "#c23a4e"),
            ("on_error", "#ffffff"),
            ("surface", "#f4f4f9"),
            ("on_surface", "#1f1f2e"),
            ("surface_container", "#e7e7f0"),
            ("on_surface_variant", "#4d4f6a"),
            ("outline_variant", "#b9bad0"),
            ("hover", "#dedeea"),
            ("on_hover", "#1f1f2e"),
            ("shadow", "#cecedd"),
            ("terminal_green", "#0a8f5a"),
        ],
        ("kanagawa", true) => &[
            ("primary", "#7e9cd8"),
            ("on_primary", "#1f1f28"),
            ("secondary", "#7fb4ca"),
            ("on_secondary", "#1f1f28"),
            ("tertiary", "#957fb8"),
            ("on_tertiary", "#1f1f28"),
            ("error", "#e82424"),
            ("on_error", "#1f1f28"),
            ("surface", "#1f1f28"),
            ("on_surface", "#dcd7ba"),
            ("surface_container", "#2a2a37"),
            ("on_surface_variant", "#c8c093"),
            ("outline_variant", "#54546d"),
            ("hover", "#363646"),
            ("on_hover", "#dcd7ba"),
            ("shadow", "#16161d"),
            ("terminal_green", "#98bb6c"),
        ],
        ("kanagawa", false) => &[
            ("primary", "#4d699b"),
            ("on_primary", "#ffffff"),
            ("secondary", "#3f7d8c"),
            ("on_secondary", "#ffffff"),
            ("tertiary", "#624c83"),
            ("on_tertiary", "#ffffff"),
            ("error", "#b33a3a"),
            ("on_error", "#ffffff"),
            ("surface", "#f2ecbc"),
            ("on_surface", "#1f1f28"),
            ("surface_container", "#e5dfb0"),
            ("on_surface_variant", "#545464"),
            ("outline_variant", "#b3ad85"),
            ("hover", "#ded8a9"),
            ("on_hover", "#1f1f28"),
            ("shadow", "#c9c398"),
            ("terminal_green", "#4d7a3a"),
        ],
        ("rose-pine", true) | ("rosepine", true) => &[
            ("primary", "#c4a7e7"),
            ("on_primary", "#191724"),
            ("secondary", "#9ccfd8"),
            ("on_secondary", "#191724"),
            ("tertiary", "#ebbcba"),
            ("on_tertiary", "#191724"),
            ("error", "#eb6f92"),
            ("on_error", "#191724"),
            ("surface", "#191724"),
            ("on_surface", "#e0def4"),
            ("surface_container", "#26233a"),
            ("on_surface_variant", "#908caa"),
            ("outline_variant", "#524f67"),
            ("hover", "#2f2b45"),
            ("on_hover", "#e0def4"),
            ("shadow", "#111019"),
            ("terminal_green", "#9ccfd8"),
        ],
        ("rose-pine", false) | ("rosepine", false) => &[
            ("primary", "#907aa9"),
            ("on_primary", "#ffffff"),
            ("secondary", "#56949f"),
            ("on_secondary", "#ffffff"),
            ("tertiary", "#b4637a"),
            ("on_tertiary", "#ffffff"),
            ("error", "#b4637a"),
            ("on_error", "#ffffff"),
            ("surface", "#faf4ed"),
            ("on_surface", "#575279"),
            ("surface_container", "#f2e9e1"),
            ("on_surface_variant", "#797593"),
            ("outline_variant", "#cecacd"),
            ("hover", "#f4ede8"),
            ("on_hover", "#575279"),
            ("shadow", "#dfd8d0"),
            ("terminal_green", "#286983"),
        ],
        _ => return None,
    };

    let mut variant = PaletteVariant::default();
    for (role, value) in pairs {
        if let Some(color) = Color::parse(value) {
            variant.insert(*role, color);
        }
    }
    Some(variant)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gtk_media_blocks() {
        let css = r#"
            @define-color accent_bg_color #112233;
            @media (prefers-color-scheme: light) {
              @define-color window_bg_color #ffffff;
              @define-color window_fg_color #111111;
              @define-color accent_bg_color #665a69;
            }
            @media (prefers-color-scheme: dark) {
              @define-color window_bg_color #141218;
              @define-color window_fg_color #e6e0e9;
              @define-color accent_bg_color #d0bcff;
              @define-color accent_fg_color @window_fg_color;
            }
        "#;
        let dark = parse_gtk_css(css, true);
        assert_eq!(dark.get("window_bg_color"), Some(Color::rgb(20, 18, 24)));
        assert_eq!(
            dark.get("accent_bg_color"),
            Some(Color::rgb(0xd0, 0xbc, 0xff))
        );
        assert_eq!(
            dark.get("accent_fg_color"),
            Some(Color::rgb(0xe6, 0xe0, 0xe9))
        );
        let light = parse_gtk_css(css, false);
        assert_eq!(light.get("window_bg_color"), Some(Color::WHITE));
        assert_eq!(
            light.get("accent_bg_color"),
            Some(Color::rgb(0x66, 0x5a, 0x69))
        );
    }

    #[test]
    fn maps_gtk_names_to_roles() {
        let mut gtk = PaletteVariant::default();
        gtk.insert("window_bg_color", Color::rgb(1, 2, 3));
        gtk.insert("window_fg_color", Color::rgb(250, 250, 250));
        gtk.insert("accent_bg_color", Color::rgb(200, 100, 50));
        gtk.insert("accent_fg_color", Color::rgb(0, 0, 0));
        let mapped = gtk_palette(&gtk);
        assert_eq!(mapped.get("surface"), Some(Color::rgb(1, 2, 3)));
        assert_eq!(mapped.get("primary"), Some(Color::rgb(200, 100, 50)));
        assert_eq!(mapped.get("on_primary"), Some(Color::BLACK));
    }

    #[test]
    fn parses_noctalia_hyprland_lua() {
        let lua = r#"
-- Generated by Noctalia

local primary = "rgb(bbdded)"
local surface = "rgb(121415)"
local on_surface = "rgb(e3e2e3)"
local secondary = "rgb(bcc8cf)"
local on_secondary = "rgb(263238)"
local error = "rgb(ffb4ab)"
local on_error = "rgb(690005)"

local function apply_theme()
    hl.config({ general = { col = { active_border = primary } } })
end

return {
    colors = {
        primary = primary,
        surface = surface,
        on_surface = on_surface,
        secondary = secondary,
        on_secondary = on_secondary,
        error = error,
        on_error = on_error,
    },
    apply_theme = apply_theme
}
"#;
        let palette = parse_noctalia_lua(lua);
        assert_eq!(palette.get("primary"), Some(Color::rgb(0xbb, 0xdd, 0xed)));
        assert_eq!(palette.get("surface"), Some(Color::rgb(0x12, 0x14, 0x15)));
        assert_eq!(
            palette.get("on_surface"),
            Some(Color::rgb(0xe3, 0xe2, 0xe3))
        );
        assert_eq!(palette.get("on_error"), Some(Color::rgb(0x69, 0x00, 0x05)));
        assert_eq!(palette.get("apply_theme"), None);
    }

    #[test]
    fn parses_pywal_colors() {
        let value: Value = serde_json::from_str(
            r##"{
              "special": { "background": "#101010", "foreground": "#eeeeee" },
              "colors": {
                "color0": "#101010", "color1": "#ff5555", "color2": "#50fa7b",
                "color3": "#f1fa8c", "color4": "#bd93f9", "color5": "#ff79c6",
                "color6": "#8be9fd", "color7": "#f8f8f2", "color8": "#44475a",
                "color9": "#ff5555", "color10": "#50fa7b", "color11": "#f1fa8c",
                "color12": "#bd93f9", "color13": "#ff79c6", "color14": "#8be9fd",
                "color15": "#ffffff"
              }
            }"##,
        )
        .unwrap();
        let palette = pywal_palette(&value);
        assert_eq!(palette.get("surface"), Some(Color::rgb(0x10, 0x10, 0x10)));
        assert_eq!(palette.get("primary"), Some(Color::rgb(0xbd, 0x93, 0xf9)));
        assert_eq!(palette.get("success"), Some(Color::rgb(0x50, 0xfa, 0x7b)));
        assert_eq!(
            palette.get("terminal_color15"),
            Some(Color::rgb(0xff, 0xff, 0xff))
        );
    }

    #[test]
    fn builtin_noctalia_has_both_modes() {
        assert!(builtin_palette("Noctalia", true).is_some());
        assert!(builtin_palette("Noctalia", false).is_some());
        assert!(builtin_palette("Unknown", true).is_none());
    }
}
