//! UI-agnostic 8-bit RGBA color representation and color manipulation utilities.

/// Compact 4-byte RGBA color value independent of any UI framework (`egui` or `gpui`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Rgba8(pub [u8; 4]);

impl Rgba8 {
    pub const TRANSPARENT: Self = Self([0, 0, 0, 0]);
    pub const WHITE: Self = Self([255, 255, 255, 255]);
    pub const BLACK: Self = Self([0, 0, 0, 255]);

    #[inline]
    pub const fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self([r, g, b, 255])
    }

    #[inline]
    pub const fn from_rgba_premultiplied(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self([r, g, b, a])
    }

    #[inline]
    pub const fn from_rgba_unmultiplied(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self([r, g, b, a])
    }

    #[inline]
    pub const fn r(self) -> u8 {
        self.0[0]
    }

    #[inline]
    pub const fn g(self) -> u8 {
        self.0[1]
    }

    #[inline]
    pub const fn b(self) -> u8 {
        self.0[2]
    }

    #[inline]
    pub const fn a(self) -> u8 {
        self.0[3]
    }

    #[inline]
    pub const fn to_array(self) -> [u8; 4] {
        self.0
    }
}

/// Parse chuỗi hex (hỗ trợ các định dạng #RGB, #RGBA, #RRGGBB, #RRGGBBAA) sang [`Rgba8`].
pub fn hex_to_color(hex: &str) -> Option<Rgba8> {
    let hex = hex.trim().trim_start_matches('#');
    match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            Some(Rgba8::from_rgb(r, g, b))
        }
        4 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            let a = u8::from_str_radix(&hex[3..4], 16).ok()? * 17;
            Some(Rgba8::from_rgba_premultiplied(r, g, b, a))
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(Rgba8::from_rgb(r, g, b))
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some(Rgba8::from_rgba_premultiplied(r, g, b, a))
        }
        _ => None,
    }
}

/// Chuyển đổi [`Rgba8`] sang chuỗi hex dạng `#rrggbb` hoặc `#rrggbbaa`.
pub fn color_to_hex(c: Rgba8) -> String {
    if c.a() == 255 {
        format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
    } else {
        format!("#{:02x}{:02x}{:02x}{:02x}", c.r(), c.g(), c.b(), c.a())
    }
}

/// Thay đổi độ mờ alpha (0..=255).
#[inline]
pub fn with_alpha(c: Rgba8, alpha: u8) -> Rgba8 {
    Rgba8::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

/// Thay đổi độ mờ opacity dạng float (0.0..=1.0).
#[inline]
pub fn with_opacity(c: Rgba8, opacity: f32) -> Rgba8 {
    let alpha = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    with_alpha(c, alpha)
}

/// Làm tối màu sắc theo tỷ lệ factor (0.0..=1.0).
pub fn darken(c: Rgba8, factor: f32) -> Rgba8 {
    let f = (1.0 - factor).clamp(0.0, 1.0);
    Rgba8::from_rgba_premultiplied(
        ((c.r() as f32) * f).round() as u8,
        ((c.g() as f32) * f).round() as u8,
        ((c.b() as f32) * f).round() as u8,
        c.a(),
    )
}

/// Làm sáng màu sắc theo tỷ lệ factor (0.0..=1.0).
pub fn lighten(c: Rgba8, factor: f32) -> Rgba8 {
    let f = factor.clamp(0.0, 1.0);
    Rgba8::from_rgba_premultiplied(
        ((c.r() as f32) + (255.0 - c.r() as f32) * f).round() as u8,
        ((c.g() as f32) + (255.0 - c.g() as f32) * f).round() as u8,
        ((c.b() as f32) + (255.0 - c.b() as f32) * f).round() as u8,
        c.a(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hex_conversion() {
        assert_eq!(
            hex_to_color("#14161f"),
            Some(Rgba8::from_rgb(0x14, 0x16, 0x1f))
        );
        assert_eq!(
            hex_to_color("14161f"),
            Some(Rgba8::from_rgb(0x14, 0x16, 0x1f))
        );
        assert_eq!(
            hex_to_color("#f0a"),
            Some(Rgba8::from_rgb(0xff, 0x00, 0xaa))
        );
        assert_eq!(
            hex_to_color("#14161f80"),
            Some(Rgba8::from_rgba_premultiplied(0x14, 0x16, 0x1f, 0x80))
        );
        assert_eq!(hex_to_color("#invalid"), None);
        assert_eq!(color_to_hex(Rgba8::from_rgb(0x14, 0x16, 0x1f)), "#14161f");
        assert_eq!(
            color_to_hex(Rgba8::from_rgba_premultiplied(0x14, 0x16, 0x1f, 0x80)),
            "#14161f80"
        );
    }

    #[test]
    fn test_color_transforms() {
        let base = Rgba8::from_rgb(100, 100, 100);
        assert_eq!(with_alpha(base, 128).a(), 128);
        assert_eq!(with_opacity(base, 0.5).a(), 128);
        assert_eq!(darken(base, 0.5), Rgba8::from_rgb(50, 50, 50));
        assert!(lighten(base, 0.5).r() > 150);
    }
}
