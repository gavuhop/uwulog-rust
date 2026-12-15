//! Zed-aligned `Label` & `Headline` typography primitives for consistent UI chrome rendering.

use crate::theme::{theme_from_cx, GpuiTheme, StyledTypography, TextSize};
use gpui::{
    div, relative, App, FontWeight, Hsla, IntoElement, ParentElement, RenderOnce, SharedString,
    Styled, Window,
};

/// Semantic size tiers for [`Label`], matching Zed's 4-tier `LabelSize` scale (`16/14/12/10px` @ 1x).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LabelSize {
    /// Large UI label (`16px` @ 1x).
    Large,
    /// Primary UI label (`14px` @ 1x).
    #[default]
    Default,
    /// Secondary / compact UI label (`12px` @ 1x).
    Small,
    /// Extra-small micro badge / caption (`10px` @ 1x).
    XSmall,
}

impl LabelSize {
    #[inline]
    pub const fn text_size(self) -> TextSize {
        match self {
            Self::Large => TextSize::Large,
            Self::Default => TextSize::Default,
            Self::Small => TextSize::Small,
            Self::XSmall => TextSize::XSmall,
        }
    }
}

/// Semantic color slots for [`Label`], resolved from [`GpuiTheme`] tokens.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum LabelColor {
    /// Primary foreground (`theme.text.primary`).
    #[default]
    Primary,
    /// Muted foreground (`theme.text.muted`).
    Muted,
    /// Disabled / placeholder foreground (`theme.text.placeholder`).
    Disabled,
    /// Accent foreground (`theme.text.accent`).
    Accent,
    /// Success foreground (`theme.status.success`).
    Success,
    /// Warning foreground (`theme.status.warning`).
    Warning,
    /// Error foreground (`theme.status.error`).
    Error,
    /// Explicit token color override.
    Custom(Hsla),
}

impl LabelColor {
    #[inline]
    pub fn resolve(self, theme: &GpuiTheme) -> Hsla {
        match self {
            Self::Primary => theme.text.primary,
            Self::Muted => theme.text.muted,
            Self::Disabled => theme.text.placeholder,
            Self::Accent => theme.text.accent,
            Self::Success => theme.status.success,
            Self::Warning => theme.status.warning,
            Self::Error => theme.status.error,
            Self::Custom(color) => color,
        }
    }
}

/// Line-height policy for [`Label`], mirroring Zed's `LineHeightStyle`.
///
/// Both bundled fonts (`IBM Plex Sans` and `Lilex`) have `(hhea_asc - hhea_desc) / UPM = 1.30`,
/// and GPUI's `Style::overflow_mask` clips both X and Y to the element bounds whenever
/// `overflow_x_hidden()` (used by `.truncate()`) is active. Both variants stay safely above
/// `1.30` so descenders (`g`, `y`, `p`, `q`, `j`) and tall accents are never clipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineHeightStyle {
    /// Comfortable reading line height (`1.5`) for multi-line descriptions, subtitles, and body text.
    #[default]
    TextLabel,
    /// Single-line UI label height (`1.45`) for crisp vertical centering alongside icons inside
    /// fixed-height menu items, buttons, tabs, and badges without clipping descenders.
    UiLabel,
}

impl LineHeightStyle {
    #[inline]
    pub fn factor(self) -> f32 {
        match self {
            Self::TextLabel => 1.5,
            Self::UiLabel => 1.45,
        }
    }
}

/// Zed-style standardized text label primitive.
#[derive(IntoElement)]
pub struct Label {
    text: SharedString,
    size: LabelSize,
    color: LabelColor,
    weight: Option<FontWeight>,
    line_height_style: LineHeightStyle,
    italic: bool,
    single_line: bool,
    truncate: bool,
    buffer_font: bool,
}

impl Label {
    /// Creates a new [`Label`] with `LabelSize::Default`, `LabelColor::Primary`, and `TextLabel`
    /// line height.
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            size: LabelSize::Default,
            color: LabelColor::Primary,
            weight: None,
            line_height_style: LineHeightStyle::TextLabel,
            italic: false,
            single_line: false,
            truncate: false,
            buffer_font: false,
        }
    }

    #[inline]
    pub fn size(mut self, size: LabelSize) -> Self {
        self.size = size;
        self
    }

    #[inline]
    pub fn color(mut self, color: LabelColor) -> Self {
        self.color = color;
        self
    }

    #[inline]
    pub fn weight(mut self, weight: FontWeight) -> Self {
        self.weight = Some(weight);
        self
    }

    #[inline]
    pub fn line_height_style(mut self, style: LineHeightStyle) -> Self {
        self.line_height_style = style;
        self
    }

    #[inline]
    pub fn italic(mut self) -> Self {
        self.italic = true;
        self
    }

    #[inline]
    pub fn single_line(mut self) -> Self {
        self.single_line = true;
        self
    }

    /// Truncates overflowing text with an ellipsis (`…`) on a single line.
    #[inline]
    pub fn truncate(mut self) -> Self {
        self.truncate = true;
        self
    }

    /// Renders this label with the bundled `Lilex` monospace buffer font.
    #[inline]
    pub fn buffer_font(mut self) -> Self {
        self.buffer_font = true;
        self
    }
}

impl RenderOnce for Label {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = theme_from_cx(cx);
        let mut el = div()
            .text_size(self.size.text_size().rems())
            .line_height(relative(self.line_height_style.factor()))
            .text_color(self.color.resolve(&theme));

        if self.buffer_font {
            el = el.font_buffer();
        }
        if let Some(weight) = self.weight {
            el = el.font_weight(weight);
        }
        if self.italic {
            el = el.italic();
        }
        if self.truncate {
            el = el
                .min_w_0()
                .overflow_x_hidden()
                .whitespace_nowrap()
                .text_ellipsis();
        } else if self.single_line {
            el = el.whitespace_nowrap();
        }

        el.child(self.text)
    }
}

/// Zed-style heading primitive for modal titles and primary section headers (`16px` Regular,
/// distinguished by size rather than bold weight, matching Zed's `Headline`).
#[derive(IntoElement)]
pub struct Headline {
    text: SharedString,
    size: LabelSize,
    color: LabelColor,
}

impl Headline {
    /// Creates a new [`Headline`] (`16px` @ 1x, normal weight, `theme.text.primary`).
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            size: LabelSize::Large,
            color: LabelColor::Primary,
        }
    }

    #[inline]
    pub fn size(mut self, size: LabelSize) -> Self {
        self.size = size;
        self
    }

    #[inline]
    pub fn color(mut self, color: LabelColor) -> Self {
        self.color = color;
        self
    }
}

impl RenderOnce for Headline {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = theme_from_cx(cx);
        div()
            .font_ui()
            .text_size(self.size.text_size().rems())
            .line_height(relative(1.35))
            .text_color(self.color.resolve(&theme))
            .child(self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::active_gpui_theme;

    #[test]
    fn label_size_maps_to_four_tier_text_scale() {
        assert_eq!(LabelSize::Large.text_size().px_at_1x(), 16.0);
        assert_eq!(LabelSize::Default.text_size().px_at_1x(), 14.0);
        assert_eq!(LabelSize::Small.text_size().px_at_1x(), 12.0);
        assert_eq!(LabelSize::XSmall.text_size().px_at_1x(), 10.0);
    }

    #[test]
    fn label_color_resolves_theme_tokens() {
        let theme = active_gpui_theme();
        assert_eq!(LabelColor::Primary.resolve(&theme), theme.text.primary);
        assert_eq!(LabelColor::Muted.resolve(&theme), theme.text.muted);
        assert_eq!(LabelColor::Disabled.resolve(&theme), theme.text.placeholder);
        assert_eq!(LabelColor::Accent.resolve(&theme), theme.text.accent);
        assert_eq!(LabelColor::Success.resolve(&theme), theme.status.success);
        assert_eq!(LabelColor::Warning.resolve(&theme), theme.status.warning);
        assert_eq!(LabelColor::Error.resolve(&theme), theme.status.error);
    }

    #[test]
    fn line_height_styles_match_spec() {
        assert_eq!(LineHeightStyle::TextLabel.factor(), 1.5);
        assert_eq!(LineHeightStyle::UiLabel.factor(), 1.45);
        assert!(LineHeightStyle::UiLabel.factor() > 1.30);
        assert!(LineHeightStyle::TextLabel.factor() > 1.30);
    }
}
