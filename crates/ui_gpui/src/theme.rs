//! Pure GPUI theme adapter & Zed-aligned typography primitives backed by `uwu_ui_core::theme`.

use gpui::{relative, rems, FontFallbacks, Hsla, Rems, Rgba, SharedString, Styled};
use uwu_ui_core::theme::{self, Rgba8};

/// GPUI-specialized theme where every token is pre-converted to [`gpui::Hsla`].
pub type GpuiTheme = theme::Theme<Hsla>;

/// Bundled Zed UI sans-serif font family (`IBM Plex Sans`, SIL OFL).
pub const UI_FONT_FAMILY: &str = "IBM Plex Sans";

/// Bundled Zed buffer/log monospace font family (`Lilex`, SIL OFL — Zed's default `.ZedMono`).
pub const BUFFER_FONT_FAMILY: &str = "Lilex";

/// Alias for [`BUFFER_FONT_FAMILY`] preserved for call-site clarity.
pub const MONO_FONT_FAMILY: &str = BUFFER_FONT_FAMILY;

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

/// Primary unified UI & log font size (`14px` @ 1x).
pub const FONT_SIZE_PRIMARY: f32 = 14.0;

/// Secondary unified chrome & metadata font size (`12px` @ 1x).
pub const FONT_SIZE_SECONDARY: f32 = 12.0;

/// Two-tier unified text scale (`14px` Primary, `12px` Secondary) relative to `1rem = 16px * zoom`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextSize {
    /// Primary heading / title size (`14px` @ 1x, distinguished by `FontWeight::SEMIBOLD`).
    Large,
    /// Primary UI text (`14px` @ 1x).
    #[default]
    Default,
    /// Secondary / compact UI controls & metadata (`12px` @ 1x).
    Small,
    /// Secondary micro captions & hints (`12px` @ 1x, distinguished by `theme.text.muted`).
    XSmall,
    /// Log buffer & code monospace (`14px` @ 1x).
    Buffer,
}

impl TextSize {
    /// Returns the exact logical pixel size at `1.0x` zoom (strictly 2 sizes: `14.0` or `12.0`).
    #[inline]
    pub const fn px_at_1x(self) -> f32 {
        match self {
            Self::Large | Self::Default | Self::Buffer => FONT_SIZE_PRIMARY,
            Self::Small | Self::XSmall => FONT_SIZE_SECONDARY,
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
    /// Applies bundled `IBM Plex Sans` + cross-platform UI fallbacks.
    #[inline]
    fn font_ui(mut self) -> Self {
        self.style().text.font_family = Some(SharedString::new_static(UI_FONT_FAMILY));
        self.style().text.font_fallbacks = Some(ui_font_fallbacks());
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

    /// Applies Zed's `LineHeightStyle::UiLabel` (`line_height: 1.0`) for sharp vertical centering
    /// inside buttons, tabs, badges, and keycaps.
    #[inline]
    fn ui_label_line_height(self) -> Self {
        self.line_height(relative(1.0))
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
