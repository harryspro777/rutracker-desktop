use rutracker_theme::{ThemeLoader, ThemeMode, ThemeSettings, ThemeSource};

fn main() {
    let source = match std::env::args().nth(1).as_deref() {
        Some("noctalia") => ThemeSource::Noctalia,
        Some("matugen") => ThemeSource::Matugen,
        Some("gtk") => ThemeSource::Gtk,
        Some("pywal") => ThemeSource::Pywal,
        _ => ThemeSource::Auto,
    };

    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        let snapshot = ThemeLoader::new(ThemeSettings {
            mode,
            source,
            custom_file: None,
        })
        .load();
        println!(
            "{mode:?}: source={} ({}) surface={} on_surface={} primary={} container={}",
            snapshot.source_kind,
            snapshot.source,
            snapshot.tokens.surface,
            snapshot.tokens.on_surface,
            snapshot.tokens.primary,
            snapshot.tokens.surface_container
        );
    }
}
