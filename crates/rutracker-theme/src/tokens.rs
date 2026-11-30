use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::color::Color;
use crate::palette::PaletteVariant;

/// Material Design 3 colour roles consumed by the frontend as CSS variables.
/// Every value is a CSS colour string so palettes with translucent state layers
/// can be passed through unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeTokens {
    pub primary: String,
    pub on_primary: String,
    pub primary_container: String,
    pub on_primary_container: String,
    pub secondary: String,
    pub on_secondary: String,
    pub secondary_container: String,
    pub on_secondary_container: String,
    pub tertiary: String,
    pub on_tertiary: String,
    pub tertiary_container: String,
    pub on_tertiary_container: String,
    pub error: String,
    pub on_error: String,
    pub error_container: String,
    pub on_error_container: String,
    pub surface: String,
    pub on_surface: String,
    pub surface_variant: String,
    pub on_surface_variant: String,
    pub surface_dim: String,
    pub surface_bright: String,
    pub surface_container_lowest: String,
    pub surface_container_low: String,
    pub surface_container: String,
    pub surface_container_high: String,
    pub surface_container_highest: String,
    pub outline: String,
    pub outline_variant: String,
    pub shadow: String,
    pub scrim: String,
    pub inverse_surface: String,
    pub inverse_on_surface: String,
    pub inverse_primary: String,
    pub surface_tint: String,
    pub hover: String,
    pub on_hover: String,
    pub seed: String,
    pub on_seed: String,
    pub success: String,
    pub on_success: String,
    pub warning: String,
    pub on_warning: String,
}

impl ThemeTokens {
    pub fn from_colors(colors: &BTreeMap<&'static str, Color>) -> Self {
        let value = |key: &str| colors.get(key).copied().unwrap_or(Color::BLACK).to_css();
        Self {
            primary: value("primary"),
            on_primary: value("on_primary"),
            primary_container: value("primary_container"),
            on_primary_container: value("on_primary_container"),
            secondary: value("secondary"),
            on_secondary: value("on_secondary"),
            secondary_container: value("secondary_container"),
            on_secondary_container: value("on_secondary_container"),
            tertiary: value("tertiary"),
            on_tertiary: value("on_tertiary"),
            tertiary_container: value("tertiary_container"),
            on_tertiary_container: value("on_tertiary_container"),
            error: value("error"),
            on_error: value("on_error"),
            error_container: value("error_container"),
            on_error_container: value("on_error_container"),
            surface: value("surface"),
            on_surface: value("on_surface"),
            surface_variant: value("surface_variant"),
            on_surface_variant: value("on_surface_variant"),
            surface_dim: value("surface_dim"),
            surface_bright: value("surface_bright"),
            surface_container_lowest: value("surface_container_lowest"),
            surface_container_low: value("surface_container_low"),
            surface_container: value("surface_container"),
            surface_container_high: value("surface_container_high"),
            surface_container_highest: value("surface_container_highest"),
            outline: value("outline"),
            outline_variant: value("outline_variant"),
            shadow: value("shadow"),
            scrim: value("scrim"),
            inverse_surface: value("inverse_surface"),
            inverse_on_surface: value("inverse_on_surface"),
            inverse_primary: value("inverse_primary"),
            surface_tint: value("surface_tint"),
            hover: value("hover"),
            on_hover: value("on_hover"),
            seed: value("seed"),
            on_seed: value("on_seed"),
            success: value("success"),
            on_success: value("on_success"),
            warning: value("warning"),
            on_warning: value("on_warning"),
        }
    }

    pub fn fallback(dark: bool) -> Self {
        resolve(&baseline_variant(dark), dark, false)
    }
}

/// Map a palette variant onto the complete MD3 token set, deriving missing
/// container and state-layer roles from the colours that are present.
pub fn resolve(variant: &PaletteVariant, dark: bool, pure_black_dark: bool) -> ThemeTokens {
    let baseline = baseline_variant(dark);
    let get = |role: &str| variant.get(role).or_else(|| baseline.get(role));

    let mut surface = get("surface").unwrap_or(if dark {
        Color::rgb(20, 18, 24)
    } else {
        Color::rgb(254, 247, 255)
    });
    if dark && pure_black_dark {
        surface = Color::BLACK;
    }
    let on_surface = readable(
        get("on_surface").unwrap_or(if dark { Color::WHITE } else { Color::BLACK }),
        surface,
        4.5,
    );
    let on_surface_variant = readable(
        variant
            .get("on_surface_variant")
            .unwrap_or_else(|| on_surface.mix(surface, 0.25)),
        surface,
        3.0,
    );
    let outline_variant = variant
        .get("outline_variant")
        .or_else(|| variant.get("outline"))
        .unwrap_or_else(|| on_surface_variant.mix(surface, 0.72));
    let outline = variant
        .get("outline")
        .unwrap_or_else(|| on_surface_variant.mix(surface, 0.45));

    let primary = get("primary").unwrap_or(if dark {
        Color::rgb(0xd0, 0xbc, 0xff)
    } else {
        Color::rgb(0x67, 0x50, 0xa4)
    });
    let on_primary = readable(
        get("on_primary").unwrap_or_else(|| contrast_text(primary)),
        primary,
        4.5,
    );
    let secondary = variant
        .get("secondary")
        .unwrap_or_else(|| primary.mix(surface, 0.35));
    let on_secondary = readable(
        get("on_secondary").unwrap_or_else(|| contrast_text(secondary)),
        secondary,
        4.5,
    );
    let tertiary = variant
        .get("tertiary")
        .unwrap_or_else(|| secondary.mix(primary, 0.35));
    let on_tertiary = readable(
        get("on_tertiary").unwrap_or_else(|| contrast_text(tertiary)),
        tertiary,
        4.5,
    );
    let error = get("error").unwrap_or(if dark {
        Color::rgb(0xf2, 0xb8, 0xb5)
    } else {
        Color::rgb(0xb3, 0x26, 0x1e)
    });
    let on_error = readable(
        get("on_error").unwrap_or_else(|| contrast_text(error)),
        error,
        4.5,
    );

    let surface_container = variant
        .get("surface_container")
        .or_else(|| variant.get("surface_variant"))
        .unwrap_or_else(|| surface.mix(on_surface, if dark { 0.08 } else { 0.05 }));
    let surface_container_low = variant
        .get("surface_container_low")
        .unwrap_or_else(|| surface.mix(surface_container, 0.55));
    let surface_container_high = variant
        .get("surface_container_high")
        .unwrap_or_else(|| surface_container.mix(on_surface, if dark { 0.06 } else { 0.04 }));
    let surface_container_highest = variant
        .get("surface_container_highest")
        .unwrap_or_else(|| surface_container_high.mix(on_surface, if dark { 0.06 } else { 0.04 }));
    let mut surface_container_lowest =
        variant.get("surface_container_lowest").unwrap_or_else(|| {
            if dark {
                surface.darken(0.25)
            } else {
                surface.mix(Color::WHITE, 0.6)
            }
        });
    let mut surface_dim = variant
        .get("surface_dim")
        .unwrap_or_else(|| surface.darken(if dark { 0.18 } else { 0.05 }));
    if dark && pure_black_dark {
        surface_container_lowest = Color::BLACK;
        surface_dim = Color::BLACK;
    }
    let surface_bright = variant
        .get("surface_bright")
        .unwrap_or_else(|| surface.lighten(if dark { 0.12 } else { 0.06 }));

    let primary_container = variant.get("primary_container").unwrap_or_else(|| {
        if dark {
            primary.mix(surface, 0.62)
        } else {
            primary.mix(surface, 0.82)
        }
    });
    let on_primary_container = readable(
        variant.get("on_primary_container").unwrap_or_else(|| {
            if dark {
                primary.lighten(0.15)
            } else {
                primary.darken(0.42)
            }
        }),
        primary_container,
        4.5,
    );
    let secondary_container = variant.get("secondary_container").unwrap_or_else(|| {
        if dark {
            secondary.mix(surface, 0.65)
        } else {
            secondary.mix(surface, 0.84)
        }
    });
    let on_secondary_container = readable(
        variant.get("on_secondary_container").unwrap_or_else(|| {
            if dark {
                secondary.lighten(0.15)
            } else {
                secondary.darken(0.42)
            }
        }),
        secondary_container,
        4.5,
    );
    let tertiary_container = variant.get("tertiary_container").unwrap_or_else(|| {
        if dark {
            tertiary.mix(surface, 0.65)
        } else {
            tertiary.mix(surface, 0.84)
        }
    });
    let on_tertiary_container = readable(
        variant.get("on_tertiary_container").unwrap_or_else(|| {
            if dark {
                tertiary.lighten(0.15)
            } else {
                tertiary.darken(0.42)
            }
        }),
        tertiary_container,
        4.5,
    );
    let error_container = variant.get("error_container").unwrap_or_else(|| {
        if dark {
            error.mix(surface, 0.62)
        } else {
            error.mix(surface, 0.82)
        }
    });
    let on_error_container = readable(
        variant.get("on_error_container").unwrap_or_else(|| {
            if dark {
                error.lighten(0.15)
            } else {
                error.darken(0.42)
            }
        }),
        error_container,
        4.5,
    );

    let seed = variant
        .get("seed")
        .or_else(|| variant.get("terminal_green"))
        .or_else(|| variant.get("success"))
        .or_else(|| baseline.get("seed"))
        .unwrap_or(if dark {
            Color::rgb(0x7b, 0xd8, 0x8f)
        } else {
            Color::rgb(0x2e, 0x7d, 0x32)
        });
    let success = variant
        .get("success")
        .or_else(|| variant.get("terminal_green"))
        .or_else(|| baseline.get("success"))
        .unwrap_or(seed);
    let warning = variant
        .get("warning")
        .or_else(|| baseline.get("warning"))
        .unwrap_or(if dark {
            Color::rgb(0xff, 0xd1, 0x66)
        } else {
            Color::rgb(0x7a, 0x59, 0x00)
        });
    let on_seed = readable(
        variant
            .get("on_seed")
            .unwrap_or_else(|| contrast_text(seed)),
        seed,
        4.5,
    );
    let on_success = readable(
        variant
            .get("on_success")
            .unwrap_or_else(|| contrast_text(success)),
        success,
        4.5,
    );
    let on_warning = readable(
        variant
            .get("on_warning")
            .unwrap_or_else(|| contrast_text(warning)),
        warning,
        4.5,
    );

    let hover = variant
        .get("hover")
        .unwrap_or_else(|| surface.mix(primary, if dark { 0.14 } else { 0.08 }));
    let on_hover = readable(variant.get("on_hover").unwrap_or(on_surface), hover, 4.5);
    let inverse_surface = get("inverse_surface").unwrap_or_else(|| on_surface.mix(surface, 0.08));
    let inverse_on_surface = readable(
        variant
            .get("inverse_on_surface")
            .unwrap_or_else(|| surface.mix(on_surface, 0.08)),
        inverse_surface,
        4.5,
    );
    let inverse_primary =
        get("inverse_primary").unwrap_or_else(|| primary.mix(inverse_surface, 0.35));
    let surface_tint = variant.get("surface_tint").unwrap_or(primary);
    let shadow = variant.get("shadow").unwrap_or(Color::BLACK);
    let scrim = variant.get("scrim").unwrap_or(Color::BLACK);

    let mut colors = BTreeMap::new();
    colors.insert("primary", primary);
    colors.insert("on_primary", on_primary);
    colors.insert("primary_container", primary_container);
    colors.insert("on_primary_container", on_primary_container);
    colors.insert("secondary", secondary);
    colors.insert("on_secondary", on_secondary);
    colors.insert("secondary_container", secondary_container);
    colors.insert("on_secondary_container", on_secondary_container);
    colors.insert("tertiary", tertiary);
    colors.insert("on_tertiary", on_tertiary);
    colors.insert("tertiary_container", tertiary_container);
    colors.insert("on_tertiary_container", on_tertiary_container);
    colors.insert("error", error);
    colors.insert("on_error", on_error);
    colors.insert("error_container", error_container);
    colors.insert("on_error_container", on_error_container);
    colors.insert("surface", surface);
    colors.insert("on_surface", on_surface);
    colors.insert("surface_variant", surface_container);
    colors.insert("on_surface_variant", on_surface_variant);
    colors.insert("surface_dim", surface_dim);
    colors.insert("surface_bright", surface_bright);
    colors.insert("surface_container_lowest", surface_container_lowest);
    colors.insert("surface_container_low", surface_container_low);
    colors.insert("surface_container", surface_container);
    colors.insert("surface_container_high", surface_container_high);
    colors.insert("surface_container_highest", surface_container_highest);
    colors.insert("outline", outline);
    colors.insert("outline_variant", outline_variant);
    colors.insert("shadow", shadow);
    colors.insert("scrim", scrim);
    colors.insert("inverse_surface", inverse_surface);
    colors.insert("inverse_on_surface", inverse_on_surface);
    colors.insert("inverse_primary", inverse_primary);
    colors.insert("surface_tint", surface_tint);
    colors.insert("hover", hover);
    colors.insert("on_hover", on_hover);
    colors.insert("seed", seed);
    colors.insert("on_seed", on_seed);
    colors.insert("success", success);
    colors.insert("on_success", on_success);
    colors.insert("warning", warning);
    colors.insert("on_warning", on_warning);

    ThemeTokens::from_colors(&colors)
}

fn readable(color: Color, background: Color, minimum: f32) -> Color {
    if color.contrast_ratio(background) >= minimum {
        color
    } else {
        contrast_text(background)
    }
}

fn contrast_text(background: Color) -> Color {
    if background.is_light() {
        Color::BLACK
    } else {
        Color::WHITE
    }
}

/// Material Design 3 baseline schemes. They are used when no theme source can
/// be found and as the source of individual missing roles.
pub fn baseline_variant(dark: bool) -> PaletteVariant {
    let pairs: &[(&str, &str)] = if dark {
        &[
            ("primary", "#d0bcff"),
            ("on_primary", "#381e72"),
            ("primary_container", "#4f378b"),
            ("on_primary_container", "#eaddff"),
            ("secondary", "#ccc2dc"),
            ("on_secondary", "#332d41"),
            ("secondary_container", "#4a4458"),
            ("on_secondary_container", "#e8def8"),
            ("tertiary", "#efb8c8"),
            ("on_tertiary", "#492532"),
            ("tertiary_container", "#633b48"),
            ("on_tertiary_container", "#ffd8e4"),
            ("error", "#f2b8b5"),
            ("on_error", "#601410"),
            ("error_container", "#8c1d18"),
            ("on_error_container", "#f9dedc"),
            ("surface", "#141218"),
            ("on_surface", "#e6e0e9"),
            ("surface_container", "#211f26"),
            ("on_surface_variant", "#cac4d0"),
            ("surface_container_lowest", "#0f0d13"),
            ("surface_container_low", "#1d1b20"),
            ("surface_container_high", "#2b2930"),
            ("surface_container_highest", "#36343b"),
            ("surface_dim", "#141218"),
            ("surface_bright", "#3b383e"),
            ("outline", "#938f99"),
            ("outline_variant", "#49454f"),
            ("shadow", "#000000"),
            ("scrim", "#000000"),
            ("inverse_surface", "#e6e0e9"),
            ("inverse_on_surface", "#313033"),
            ("inverse_primary", "#6750a4"),
            ("surface_tint", "#d0bcff"),
            ("hover", "#2b2930"),
            ("on_hover", "#e6e0e9"),
            ("seed", "#7bd88f"),
            ("on_seed", "#003912"),
            ("success", "#7bd88f"),
            ("on_success", "#003912"),
            ("warning", "#ffd166"),
            ("on_warning", "#3d2e00"),
        ]
    } else {
        &[
            ("primary", "#6750a4"),
            ("on_primary", "#ffffff"),
            ("primary_container", "#eaddff"),
            ("on_primary_container", "#21005d"),
            ("secondary", "#625b71"),
            ("on_secondary", "#ffffff"),
            ("secondary_container", "#e8def8"),
            ("on_secondary_container", "#1d192b"),
            ("tertiary", "#7d5260"),
            ("on_tertiary", "#ffffff"),
            ("tertiary_container", "#ffd8e4"),
            ("on_tertiary_container", "#31111d"),
            ("error", "#b3261e"),
            ("on_error", "#ffffff"),
            ("error_container", "#f9dedc"),
            ("on_error_container", "#410e0b"),
            ("surface", "#fef7ff"),
            ("on_surface", "#1d1b20"),
            ("surface_container", "#f3edf7"),
            ("on_surface_variant", "#49454f"),
            ("surface_container_lowest", "#ffffff"),
            ("surface_container_low", "#f7f2fa"),
            ("surface_container_high", "#ece6f0"),
            ("surface_container_highest", "#e6e0e9"),
            ("surface_dim", "#ded8e1"),
            ("surface_bright", "#fef7ff"),
            ("outline", "#79747e"),
            ("outline_variant", "#cac4d0"),
            ("shadow", "#000000"),
            ("scrim", "#000000"),
            ("inverse_surface", "#313033"),
            ("inverse_on_surface", "#f4eff4"),
            ("inverse_primary", "#d0bcff"),
            ("surface_tint", "#6750a4"),
            ("hover", "#ece6f0"),
            ("on_hover", "#1d1b20"),
            ("seed", "#2e7d32"),
            ("on_seed", "#ffffff"),
            ("success", "#2e7d32"),
            ("on_success", "#ffffff"),
            ("warning", "#7a5900"),
            ("on_warning", "#ffffff"),
        ]
    };

    PaletteVariant::from_flat_pairs(
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned())),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_dark_has_required_tokens() {
        let tokens = ThemeTokens::fallback(true);
        assert_eq!(tokens.primary, "#d0bcff");
        assert_eq!(tokens.surface, "#141218");
        assert_eq!(tokens.surface_container_lowest, "#0f0d13");
        assert!(tokens.on_surface.starts_with('#'));
        assert!(tokens.seed.starts_with('#'));
    }

    #[test]
    fn fallback_light_is_light() {
        let tokens = ThemeTokens::fallback(false);
        assert_eq!(tokens.primary, "#6750a4");
        assert_eq!(tokens.surface, "#fef7ff");
    }

    #[test]
    fn derives_missing_roles_from_partial_palette() {
        let mut variant = PaletteVariant::default();
        variant.insert("primary", Color::rgb(0xa6, 0xe2, 0x2e));
        variant.insert("surface", Color::rgb(0x27, 0x28, 0x22));
        variant.insert("on_surface", Color::rgb(0xf8, 0xf8, 0xf2));
        let tokens = resolve(&variant, true, false);
        assert_eq!(tokens.primary, "#a6e22e");
        assert_eq!(tokens.surface, "#272822");
        assert!(tokens.surface_container.starts_with('#'));
        assert!(tokens.primary_container.starts_with('#'));
        assert!(tokens.outline.starts_with('#'));
        assert_ne!(tokens.on_surface, "#000000");
    }

    #[test]
    fn pure_black_replaces_backgrounds() {
        let mut variant = PaletteVariant::default();
        variant.insert("surface", Color::rgb(0x10, 0x10, 0x10));
        let tokens = resolve(&variant, true, true);
        assert_eq!(tokens.surface, "#000000");
        assert_eq!(tokens.surface_container_lowest, "#000000");
        assert_eq!(tokens.surface_dim, "#000000");
    }

    #[test]
    fn text_roles_meet_contrast() {
        let tokens = ThemeTokens::fallback(true);
        let on_surface = Color::parse(&tokens.on_surface).unwrap();
        let surface = Color::parse(&tokens.surface).unwrap();
        assert!(on_surface.contrast_ratio(surface) >= 4.5);
        let on_primary = Color::parse(&tokens.on_primary).unwrap();
        let primary = Color::parse(&tokens.primary).unwrap();
        assert!(on_primary.contrast_ratio(primary) >= 4.5);
    }
}
