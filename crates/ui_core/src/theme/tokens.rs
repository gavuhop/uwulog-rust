//! Generic semantic theme token groups parameterized over color representation `C`.

use super::color::Rgba8;

/// Nhóm màu bề mặt phân tầng (Grounded / Elevated surfaces)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceColors<C = Rgba8> {
    pub base: C,
    pub mantle: C,
    pub crust: C,
    pub surface0: C,
    pub surface1: C,
}

impl<C: Copy> SurfaceColors<C> {
    pub fn map_colors<T>(&self, f: &impl Fn(C) -> T) -> SurfaceColors<T> {
        SurfaceColors {
            base: f(self.base),
            mantle: f(self.mantle),
            crust: f(self.crust),
            surface0: f(self.surface0),
            surface1: f(self.surface1),
        }
    }
}

/// Nhóm màu đường viền (Borders & Dividers)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BorderColors<C = Rgba8> {
    pub border: C,
    pub border_subtle: C,
    pub border_focused: C,
    pub border_selected: C,
}

impl<C: Copy> BorderColors<C> {
    pub fn map_colors<T>(&self, f: &impl Fn(C) -> T) -> BorderColors<T> {
        BorderColors {
            border: f(self.border),
            border_subtle: f(self.border_subtle),
            border_focused: f(self.border_focused),
            border_selected: f(self.border_selected),
        }
    }
}

/// Nhóm màu chữ (Typography)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextColors<C = Rgba8> {
    pub primary: C,
    pub muted: C,
    pub placeholder: C,
    pub accent: C,
}

impl<C: Copy> TextColors<C> {
    pub fn map_colors<T>(&self, f: &impl Fn(C) -> T) -> TextColors<T> {
        TextColors {
            primary: f(self.primary),
            muted: f(self.muted),
            placeholder: f(self.placeholder),
            accent: f(self.accent),
        }
    }
}

/// Nhóm màu bôi đen chọn văn bản (Text Selection)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionColors<C = Rgba8> {
    pub bg: C,
    pub stroke: C,
}

impl<C: Copy> SelectionColors<C> {
    pub fn map_colors<T>(&self, f: &impl Fn(C) -> T) -> SelectionColors<T> {
        SelectionColors {
            bg: f(self.bg),
            stroke: f(self.stroke),
        }
    }
}

/// Nhóm màu biểu thị trạng thái hệ thống (Status & Diagnostics)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusColors<C = Rgba8> {
    pub error: C,
    pub error_bg: C,
    pub warning: C,
    pub warning_bg: C,
    pub info: C,
    pub info_bg: C,
    pub debug: C,
    pub debug_bg: C,
    pub success: C,
    pub success_bg: C,
}

impl<C: Copy> StatusColors<C> {
    pub fn map_colors<T>(&self, f: &impl Fn(C) -> T) -> StatusColors<T> {
        StatusColors {
            error: f(self.error),
            error_bg: f(self.error_bg),
            warning: f(self.warning),
            warning_bg: f(self.warning_bg),
            info: f(self.info),
            info_bg: f(self.info_bg),
            debug: f(self.debug),
            debug_bg: f(self.debug_bg),
            success: f(self.success),
            success_bg: f(self.success_bg),
        }
    }
}

/// Nhóm màu chuyên biệt cho bảng hiển thị log stream (Log Table & Search Highlights)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogTableColors<C = Rgba8> {
    pub row_hover: C,
    pub row_selected: C,
    pub row_highlight: C,
    pub row_highlight_hover: C,
    pub term_highlight_bg: C,
    pub term_highlight_text: C,
}

impl<C: Copy> LogTableColors<C> {
    pub fn map_colors<T>(&self, f: &impl Fn(C) -> T) -> LogTableColors<T> {
        LogTableColors {
            row_hover: f(self.row_hover),
            row_selected: f(self.row_selected),
            row_highlight: f(self.row_highlight),
            row_highlight_hover: f(self.row_highlight_hover),
            term_highlight_bg: f(self.term_highlight_bg),
            term_highlight_text: f(self.term_highlight_text),
        }
    }
}

/// Nhóm màu các nút bấm hành động đặc thù (Action Controls)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlColors<C = Rgba8> {
    pub restart_bg: C,
    pub restart_border: C,
    pub stop_bg: C,
    pub stop_border: C,
    pub latched_bg: C,
    pub latched_border: C,
    pub unlatched_bg: C,
    pub unlatched_border: C,
}

impl<C: Copy> ControlColors<C> {
    pub fn map_colors<T>(&self, f: &impl Fn(C) -> T) -> ControlColors<T> {
        ControlColors {
            restart_bg: f(self.restart_bg),
            restart_border: f(self.restart_border),
            stop_bg: f(self.stop_bg),
            stop_border: f(self.stop_border),
            latched_bg: f(self.latched_bg),
            latched_border: f(self.latched_border),
            unlatched_bg: f(self.unlatched_bg),
            unlatched_border: f(self.unlatched_border),
        }
    }
}

/// 16 màu ANSI tiêu chuẩn cho luồng terminal log
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnsiColors<C = Rgba8> {
    pub black: C,
    pub red: C,
    pub green: C,
    pub yellow: C,
    pub blue: C,
    pub magenta: C,
    pub cyan: C,
    pub white: C,
    pub bright_black: C,
    pub bright_red: C,
    pub bright_green: C,
    pub bright_yellow: C,
    pub bright_blue: C,
    pub bright_magenta: C,
    pub bright_cyan: C,
    pub bright_white: C,
}

impl<C: Copy> AnsiColors<C> {
    pub fn map_colors<T>(&self, f: &impl Fn(C) -> T) -> AnsiColors<T> {
        AnsiColors {
            black: f(self.black),
            red: f(self.red),
            green: f(self.green),
            yellow: f(self.yellow),
            blue: f(self.blue),
            magenta: f(self.magenta),
            cyan: f(self.cyan),
            white: f(self.white),
            bright_black: f(self.bright_black),
            bright_red: f(self.bright_red),
            bright_green: f(self.bright_green),
            bright_yellow: f(self.bright_yellow),
            bright_blue: f(self.bright_blue),
            bright_magenta: f(self.bright_magenta),
            bright_cyan: f(self.bright_cyan),
            bright_white: f(self.bright_white),
        }
    }

    /// Lấy màu tương ứng từ mã ANSI SGR (30..=37 hoặc 90..=97)
    pub fn color_for_code(&self, code: u32, default_color: C) -> C {
        match code {
            0 | 39 => default_color,
            30 => self.black,
            31 => self.red,
            32 => self.green,
            33 => self.yellow,
            34 => self.blue,
            35 => self.magenta,
            36 => self.cyan,
            37 => self.white,
            90 => self.bright_black,
            91 => self.bright_red,
            92 => self.bright_green,
            93 => self.bright_yellow,
            94 => self.bright_blue,
            95 => self.bright_magenta,
            96 => self.bright_cyan,
            97 => self.bright_white,
            _ => default_color,
        }
    }
}
