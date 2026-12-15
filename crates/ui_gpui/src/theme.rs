//! Pure GPUI theme adapter & Zed-aligned typography primitives backed by `uwu_ui_core::theme`.

use gpui::{
    relative, rems, Font, FontFallbacks, FontFeatures, FontStyle, FontWeight, Hsla, Rems, Rgba,
    SharedString, Styled,
};
use std::sync::Arc;
use uwu_ui_core::theme::{self, Rgba8};

/// GPUI-specialized theme where every token is pre-converted to [`gpui::Hsla`].
pub type GpuiTheme = theme::Theme<Hsla>;

/// Bundled Zed UI sans-serif font family (`IBM Plex Sans`, SIL OFL).
pub const UI_FONT_FAMILY: &str = "IBM Plex Sans";

/// Bundled Zed buffer/log monospace font family (`Lilex`, SIL OFL — Zed's default `.ZedMono`).
pub const BUFFER_FONT_FAMILY: &str = "Lilex";

/// Alias for [`BUFFER_FONT_FAMILY`] preserved for call-site clarity.
pub const MONO_FONT_FAMILY: &str = BUFFER_FONT_FAMILY;

/// Zed-aligned UI OpenType font features (`calt = 0` disables contextual alternates/ligatures
/// in UI chrome, matching Zed's `"ui_font_features": { "calt": false }`).
#[inline]
pub fn ui_font_features() -> FontFeatures {
    FontFeatures(Arc::new(vec![("calt".to_string(), 0)]))
}

/// Complete Zed-aligned UI [`gpui::Font`] (`IBM Plex Sans`, `calt: false`, OS platform fallbacks,
/// `FontWeight::NORMAL`).
#[inline]
pub fn ui_font() -> Font {
    Font {
        family: SharedString::new_static(UI_FONT_FAMILY),
        features: ui_font_features(),
        fallbacks: None,
        weight: FontWeight::NORMAL,
        style: FontStyle::Normal,
    }
}

/// Complete Zed-aligned buffer/log monospace [`gpui::Font`] (`Lilex` + monospace fallback stack).
#[inline]
pub fn buffer_font() -> Font {
    Font {
        family: SharedString::new_static(BUFFER_FONT_FAMILY),
        features: FontFeatures::default(),
        fallbacks: Some(mono_font_fallbacks()),
        weight: FontWeight::NORMAL,
        style: FontStyle::Normal,
    }
}

/// Ordered cross-platform UI sans-serif fallback stack beneath bundled `IBM Plex Sans`.
#[inline]
pub fn ui_font_fallbacks() -> FontFallbacks {
    FontFallbacks::from_fonts(vec![
        ".SystemUIFont".to_string(),
        "Inter".to_string(),
        "Adwaita Sans".to_string(),
        "Noto Sans".to_string(),
        "Segoe UI".to_string(),
    ])
}

/// Ordered cross-platform monospace fallback stack beneath bundled `Lilex`.
#[inline]
pub fn mono_font_fallbacks() -> FontFallbacks {
    FontFallbacks::from_fonts(vec![
        "JetBrains Mono".to_string(),
        "Noto Sans Mono".to_string(),
        "DejaVu Sans Mono".to_string(),
        "Liberation Mono".to_string(),
        "Source Code Pro".to_string(),
        "SF Mono".to_string(),
        "Menlo".to_string(),
        "Cascadia Mono".to_string(),
        "Consolas".to_string(),
    ])
}

/// Large UI heading / modal title font size (`16px` @ 1x, `1.0rem`), matching Zed's `TextSize::Large`.
pub const FONT_SIZE_LARGE: f32 = 16.0;

/// Primary UI sans-serif font size (`14px` @ 1x, `0.875rem`), matching Zed's `TextSize::Default`.
pub const FONT_SIZE_PRIMARY: f32 = 14.0;

/// Monospace table/log buffer font size (`14px` @ 1x).
pub const FONT_SIZE_BUFFER: f32 = 14.0;

/// Secondary annotation / subtitle / hint font size (`12px` @ 1x, `0.75rem`), matching Zed's `TextSize::Small`.
pub const FONT_SIZE_SECONDARY: f32 = 12.0;

/// Extra-small micro badge / caption font size (`10px` @ 1x, `0.625rem`), matching Zed's `TextSize::XSmall`.
pub const FONT_SIZE_XSMALL: f32 = 10.0;

/// Four-tier Zed-aligned UI text scale (`16px`, `14px`, `12px`, `10px`) + `14px` buffer monospace,
/// relative to `1rem = 16px * zoom`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextSize {
    /// Large heading / modal title size (`16px` @ 1x, distinguished by size rather than bold weight).
    Large,
    /// Primary UI text (`14px` @ 1x).
    #[default]
    Default,
    /// Secondary annotations, subtitles, and hints (`12px` @ 1x).
    Small,
    /// Extra-small micro captions & badges (`10px` @ 1x).
    XSmall,
    /// Log buffer & code monospace (`14px` @ 1x).
    Buffer,
}

impl TextSize {
    /// Returns the exact logical pixel size at `1.0x` zoom (`16`, `14`, `12`, `10`, or `14` buffer).
    #[inline]
    pub const fn px_at_1x(self) -> f32 {
        match self {
            Self::Large => FONT_SIZE_LARGE,
            Self::Default => FONT_SIZE_PRIMARY,
            Self::Small => FONT_SIZE_SECONDARY,
            Self::XSmall => FONT_SIZE_XSMALL,
            Self::Buffer => FONT_SIZE_BUFFER,
        }
    }

    /// Returns the zoom-aware [`gpui::Rems`] length for this scale tier.
    #[inline]
    pub fn rems(self) -> Rems {
        ui_rem(self.px_at_1x())
    }
}

/// Zed-style [`gpui::Styled`] extension methods for UI & buffer typography without clobbering
/// `FontWeight` or `FontStyle`.
pub trait StyledTypography: Styled + Sized {
    /// Applies bundled `IBM Plex Sans` + `calt: false` + OS platform fallbacks without clobbering
    /// `FontWeight` or `FontStyle`.
    #[inline]
    fn font_ui(mut self) -> Self {
        self.style().text.font_family = Some(SharedString::new_static(UI_FONT_FAMILY));
        self.style().text.font_features = Some(ui_font_features());
        self.style().text.font_fallbacks = None;
        self
    }

    /// Applies bundled `Lilex` (`.ZedMono`) + cross-platform monospace fallbacks.
    #[inline]
    fn font_buffer(mut self) -> Self {
        self.style().text.font_family = Some(SharedString::new_static(BUFFER_FONT_FAMILY));
        self.style().text.font_fallbacks = Some(mono_font_fallbacks());
        self
    }

    /// Sets text size to [`TextSize::Large`] (`16px` @ 1x).
    #[inline]
    fn text_ui_lg(self) -> Self {
        self.text_size(TextSize::Large.rems())
    }

    /// Sets text size to [`TextSize::Default`] (`14px` @ 1x).
    #[inline]
    fn text_ui(self) -> Self {
        self.text_size(TextSize::Default.rems())
    }

    /// Sets text size to [`TextSize::Small`] (`12px` @ 1x).
    #[inline]
    fn text_ui_sm(self) -> Self {
        self.text_size(TextSize::Small.rems())
    }

    /// Sets text size to [`TextSize::XSmall`] (`10px` @ 1x).
    #[inline]
    fn text_ui_xs(self) -> Self {
        self.text_size(TextSize::XSmall.rems())
    }

    /// Sets text size to [`TextSize::Buffer`] (`13.5px` @ 1x).
    #[inline]
    fn text_buffer(self) -> Self {
        self.text_size(TextSize::Buffer.rems())
    }

    /// Applies a balanced UI label line height (`line_height: 1.45`) for clean vertical centering
    /// inside buttons, tabs, badges, menu rows, and keycaps without clipping descenders (`g`, `p`, `y`).
    ///
    /// Both bundled fonts (`IBM Plex Sans` and `Lilex`) have `(hhea_asc - hhea_desc) / UPM = 1.30`,
    /// and GPUI's `Style::overflow_mask` clips Y to `bounds` even for `overflow_x_hidden()`.
    /// Using `1.45` guarantees `>= 1px` vertical clearance above/below glyph metrics.
    #[inline]
    fn ui_label_line_height(self) -> Self {
        self.line_height(relative(1.45))
    }
}

impl<E: Styled> StyledTypography for E {}

/// Applies the bundled `Lilex` monospace font family and fallback stack onto any GPUI [`Styled`]
/// element without overwriting its font weight or style.
#[inline]
pub fn with_mono_font<E: Styled>(el: E) -> E {
    el.font_buffer()
}

/// Converts a logical pixel size at `1.0x` zoom into [`gpui::Rems`] relative to the `16px`
/// base rem size so `window.set_rem_size(px(16.0 * zoom_factor))` scales UI elements uniformly.
#[inline]
pub fn ui_rem(px_at_1x: f32) -> Rems {
    rems(px_at_1x / 16.0)
}

/// Converts an 8-bit [`Rgba8`] color into a [`gpui::Hsla`] color.
#[inline]
pub fn rgba8_to_hsla(c: Rgba8) -> Hsla {
    Rgba {
        r: f32::from(c.r()) / 255.0,
        g: f32::from(c.g()) / 255.0,
        b: f32::from(c.b()) / 255.0,
        a: f32::from(c.a()) / 255.0,
    }
    .into()
}

/// Converts a UI-agnostic [`uwu_ui_core::theme::Theme`] into a [`GpuiTheme`].
#[inline]
pub fn core_theme_to_gpui(core: &theme::Theme) -> GpuiTheme {
    core.map_colors(rgba8_to_hsla)
}

/// Returns the currently active theme converted for GPUI rendering.
pub fn active_gpui_theme() -> GpuiTheme {
    core_theme_to_gpui(&theme::active())
}

/// Switches the active theme in the shared registry and returns the new [`GpuiTheme`] if found.
pub fn switch_gpui_theme(id: &str) -> Option<GpuiTheme> {
    if theme::set_active_theme_id(id) {
        Some(active_gpui_theme())
    } else {
        None
    }
}

/// Global GPUI theme stored in `App` globals so `RenderOnce` components can resolve the active theme.
#[derive(Clone)]
pub struct GlobalGpuiTheme(pub GpuiTheme);

impl gpui::Global for GlobalGpuiTheme {}

/// Resolves the active [`GpuiTheme`] from `App` globals, falling back to [`active_gpui_theme()`].
pub fn theme_from_cx(cx: &gpui::App) -> GpuiTheme {
    cx.try_global::<GlobalGpuiTheme>()
        .map(|g| g.0.clone())
        .unwrap_or_else(active_gpui_theme)
}

/// Zed-style convenience trait allowing any GPUI view/component with `&App` or `&Context<T>`
/// to resolve the active [`GpuiTheme`] directly via `cx.theme()`.
pub trait ActiveTheme {
    fn theme(&self) -> GpuiTheme;
}

impl ActiveTheme for gpui::App {
    #[inline]
    fn theme(&self) -> GpuiTheme {
        theme_from_cx(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zed_four_tier_text_size_scale_matches_rem_spec() {
        assert_eq!(TextSize::Large.px_at_1x(), 16.0);
        assert_eq!(TextSize::Default.px_at_1x(), 14.0);
        assert_eq!(TextSize::Small.px_at_1x(), 12.0);
        assert_eq!(TextSize::XSmall.px_at_1x(), 10.0);
        assert_eq!(TextSize::Buffer.px_at_1x(), 14.0);

        assert_eq!(TextSize::Large.rems(), rems(1.0));
        assert_eq!(TextSize::Default.rems(), rems(14.0 / 16.0));
        assert_eq!(TextSize::Small.rems(), rems(0.75));
        assert_eq!(TextSize::XSmall.rems(), rems(0.625));
        assert_eq!(TextSize::Buffer.rems(), rems(14.0 / 16.0));
    }

    #[test]
    fn ui_font_matches_zed_defaults() {
        let font = ui_font();
        assert_eq!(font.family.as_ref(), UI_FONT_FAMILY);
        assert_eq!(font.weight, FontWeight::NORMAL);
        assert_eq!(font.style, FontStyle::Normal);
        assert!(font.fallbacks.is_none());
        assert_eq!(font.features.0.as_slice(), &[("calt".to_string(), 0)]);
    }

    #[test]
    fn buffer_font_uses_lilex_with_mono_fallbacks() {
        let font = buffer_font();
        assert_eq!(font.family.as_ref(), BUFFER_FONT_FAMILY);
        assert_eq!(font.weight, FontWeight::NORMAL);
        assert!(font.fallbacks.is_some());
    }
}
