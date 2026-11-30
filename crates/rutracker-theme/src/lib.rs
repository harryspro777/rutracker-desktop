//! Theme discovery for Noctalia Shell v5, Matugen, pywal and GTK.
//!
//! The module intentionally has no UI dependencies. It resolves the best
//! available palette, maps it onto Material Design 3 colour roles, and exposes
//! a `notify` based watcher so the frontend can be repainted without restarting
//! the application.

pub mod color;
pub mod loader;
pub mod palette;
pub mod sources;
pub mod tokens;
pub mod watch;

pub use loader::{ThemeLoader, ThemeSnapshot};
pub use palette::{Palette, PaletteVariant};
pub use sources::{NoctaliaConfig, NoctaliaThemeConfig, ThemePaths};
pub use tokens::ThemeTokens;
pub use watch::{watch_targets, ThemeWatcher, WatchTarget};

/// Re-exported so the Tauri shell does not need a direct `rutracker-core`
/// dependency just to talk about theme modes.
pub use rutracker_core::{ThemeMode, ThemeSettings, ThemeSource};
