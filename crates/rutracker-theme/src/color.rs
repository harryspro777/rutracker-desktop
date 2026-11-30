use std::fmt;

/// A small, dependency-free sRGB colour used for palette blending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const BLACK: Self = Self::rgb(0, 0, 0);
    pub const WHITE: Self = Self::rgb(255, 255, 255);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Parse the colour syntaxes found in Noctalia palettes, Matugen output,
    /// pywal files and GTK CSS: `#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA`,
    /// `rgb(...)`, `rgba(...)` and a handful of CSS names.
    pub fn parse(input: &str) -> Option<Self> {
        let value = input.trim();
        if value.is_empty() {
            return None;
        }

        if let Some(hex) = value.strip_prefix('#') {
            return Self::parse_hex(hex);
        }

        let lower = value.to_ascii_lowercase();
        if let Some(rest) = lower
            .strip_prefix("rgba(")
            .or_else(|| lower.strip_prefix("rgb("))
        {
            let rest = rest.trim_end_matches(')').trim();
            // Noctalia's Hyprland generator writes `rgb(bbdded)` — the hex
            // digits are packed without `#` or commas.
            if !rest.contains(',') && !rest.contains('/') && !rest.contains(' ') {
                if let Some(color) = Self::parse_hex(rest) {
                    return Some(color);
                }
            }
            let mut parts = rest
                .split([',', '/', ' '])
                .filter(|part| !part.trim().is_empty());
            let r = parse_channel(parts.next()?)?;
            let g = parse_channel(parts.next()?)?;
            let b = parse_channel(parts.next()?)?;
            let a = match parts.next() {
                Some(alpha) => parse_alpha(alpha)?,
                None => 255,
            };
            return Some(Self::rgba(r, g, b, a));
        }

        match lower.as_str() {
            "white" => Some(Self::WHITE),
            "black" => Some(Self::BLACK),
            "transparent" => Some(Self::rgba(0, 0, 0, 0)),
            "red" => Some(Self::rgb(255, 0, 0)),
            "green" => Some(Self::rgb(0, 128, 0)),
            "blue" => Some(Self::rgb(0, 0, 255)),
            "gray" | "grey" => Some(Self::rgb(128, 128, 128)),
            _ => None,
        }
    }

    fn parse_hex(hex: &str) -> Option<Self> {
        let hex = hex.trim();
        let digits: Vec<u8> = hex
            .chars()
            .map(|ch| ch.to_digit(16).map(|value| value as u8))
            .collect::<Option<Vec<_>>>()?;
        match digits.len() {
            3 => Some(Self::rgb(digits[0] * 17, digits[1] * 17, digits[2] * 17)),
            4 => Some(Self::rgba(
                digits[0] * 17,
                digits[1] * 17,
                digits[2] * 17,
                digits[3] * 17,
            )),
            6 => Some(Self::rgb(
                digits[0] * 16 + digits[1],
                digits[2] * 16 + digits[3],
                digits[4] * 16 + digits[5],
            )),
            8 => Some(Self::rgba(
                digits[0] * 16 + digits[1],
                digits[2] * 16 + digits[3],
                digits[4] * 16 + digits[5],
                digits[6] * 16 + digits[7],
            )),
            _ => None,
        }
    }

    /// Linear interpolation in sRGB space. Good enough for MD3 tonal surfaces
    /// and considerably cheaper than converting through Lab.
    pub fn mix(self, other: Self, amount: f32) -> Self {
        let amount = amount.clamp(0.0, 1.0);
        let lerp = |a: u8, b: u8| -> u8 {
            (a as f32 + (b as f32 - a as f32) * amount)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Self {
            r: lerp(self.r, other.r),
            g: lerp(self.g, other.g),
            b: lerp(self.b, other.b),
            a: lerp(self.a, other.a),
        }
    }

    pub fn darken(self, amount: f32) -> Self {
        self.mix(Self::BLACK, amount)
    }

    pub fn lighten(self, amount: f32) -> Self {
        self.mix(Self::WHITE, amount)
    }

    pub fn with_alpha(self, alpha: f32) -> Self {
        Self {
            a: (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
            ..self
        }
    }

    pub fn opaque(self) -> Self {
        Self { a: 255, ..self }
    }

    pub fn relative_luminance(self) -> f32 {
        let channel = |value: u8| -> f32 {
            let value = value as f32 / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(self.r) + 0.7152 * channel(self.g) + 0.0722 * channel(self.b)
    }

    pub fn contrast_ratio(self, other: Self) -> f32 {
        let a = self.relative_luminance();
        let b = other.relative_luminance();
        let (light, dark) = if a >= b { (a, b) } else { (b, a) };
        (light + 0.05) / (dark + 0.05)
    }

    pub fn is_light(self) -> bool {
        self.relative_luminance() > 0.5
    }

    pub fn to_css(self) -> String {
        if self.a == 255 {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!(
                "rgba({}, {}, {}, {:.3})",
                self.r,
                self.g,
                self.b,
                self.a as f32 / 255.0
            )
        }
    }
}

impl fmt::Display for Color {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_css())
    }
}

fn parse_channel(value: &str) -> Option<u8> {
    let value = value.trim();
    if let Some(percent) = value.strip_suffix('%') {
        let percent: f32 = percent.parse().ok()?;
        return Some((percent / 100.0 * 255.0).round().clamp(0.0, 255.0) as u8);
    }
    value
        .parse::<f32>()
        .ok()
        .map(|value| value.round().clamp(0.0, 255.0) as u8)
}

fn parse_alpha(value: &str) -> Option<u8> {
    let value = value.trim();
    if let Some(percent) = value.strip_suffix('%') {
        let percent: f32 = percent.parse().ok()?;
        return Some((percent / 100.0 * 255.0).round().clamp(0.0, 255.0) as u8);
    }
    let parsed: f32 = value.parse().ok()?;
    let alpha = if parsed > 1.0 { parsed / 255.0 } else { parsed };
    Some((alpha.clamp(0.0, 1.0) * 255.0).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_hex_forms() {
        assert_eq!(Color::parse("#fff"), Some(Color::WHITE));
        assert_eq!(Color::parse("#ffffffff"), Some(Color::WHITE));
        assert_eq!(Color::parse("#6750A4"), Some(Color::rgb(103, 80, 164)));
        assert_eq!(
            Color::parse("#6750A480"),
            Some(Color::rgba(103, 80, 164, 128))
        );
        assert_eq!(Color::parse("#nope"), None);
    }

    #[test]
    fn parses_rgb_and_names() {
        assert_eq!(
            Color::parse("rgb(10, 20, 30)"),
            Some(Color::rgb(10, 20, 30))
        );
        assert_eq!(
            Color::parse("rgba(10,20,30,0.5)"),
            Some(Color::rgba(10, 20, 30, 128))
        );
        // Noctalia's Hyprland template emits `rgb(bbdded)`.
        assert_eq!(
            Color::parse("rgb(bbdded)"),
            Some(Color::rgb(0xbb, 0xdd, 0xed))
        );
        assert_eq!(Color::parse("white"), Some(Color::WHITE));
    }

    #[test]
    fn mixes_and_formats() {
        let mixed = Color::rgb(0, 0, 0).mix(Color::rgb(255, 255, 255), 0.5);
        assert_eq!(mixed, Color::rgb(128, 128, 128));
        assert_eq!(mixed.to_css(), "#808080");
        assert_eq!(
            Color::rgb(1, 2, 3).with_alpha(0.5).to_css(),
            "rgba(1, 2, 3, 0.502)"
        );
    }

    #[test]
    fn contrast_is_symmetric() {
        let ratio = Color::WHITE.contrast_ratio(Color::BLACK);
        assert!((ratio - 21.0).abs() < 0.1);
        assert_eq!(ratio, Color::BLACK.contrast_ratio(Color::WHITE));
    }
}
