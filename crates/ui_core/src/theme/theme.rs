//! Generic Theme struct shared across `egui` (`Theme<Color32>`) and `gpui` (`Theme<Hsla>`).

use super::color::Rgba8;
use super::tokens::*;

/// Chế độ hiển thị giao diện (sáng hoặc tối)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Appearance {
    Dark,
    Light,
}

impl Appearance {
    pub fn is_dark(&self) -> bool {
        matches!(self, Self::Dark)
    }

    pub fn is_light(&self) -> bool {
        matches!(self, Self::Light)
    }
}

/// Một bộ Theme hoàn chỉnh định nghĩa toàn bộ diện mạo ứng dụng, tham số hóa theo kiểu màu `C`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme<C = Rgba8> {
    pub id: String,
    pub name: String,
    pub appearance: Appearance,
    pub surfaces: SurfaceColors<C>,
    pub borders: BorderColors<C>,
    pub text: TextColors<C>,
    pub selection: SelectionColors<C>,
    pub status: StatusColors<C>,
    pub log: LogTableColors<C>,
    pub controls: ControlColors<C>,
    pub ansi: AnsiColors<C>,
}

impl<C: Copy> Theme<C> {
    /// Chuyển đổi toàn bộ bảng màu sang một kiểu màu đích `T` (ví dụ `egui::Color32` hoặc `gpui::Hsla`).
    pub fn map_colors<T>(&self, f: impl Fn(C) -> T) -> Theme<T> {
        Theme {
            id: self.id.clone(),
            name: self.name.clone(),
            appearance: self.appearance,
            surfaces: self.surfaces.map_colors(&f),
            borders: self.borders.map_colors(&f),
            text: self.text.map_colors(&f),
            selection: self.selection.map_colors(&f),
            status: self.status.map_colors(&f),
            log: self.log.map_colors(&f),
            controls: self.controls.map_colors(&f),
            ansi: self.ansi.map_colors(&f),
        }
    }

    /// Ánh xạ enum [`uwu_core_schema::LogColor`] sang màu tương ứng trong Theme.
    pub fn log_color(&self, color: uwu_core_schema::LogColor) -> C {
        match color {
            uwu_core_schema::LogColor::Red => self.status.error,
            uwu_core_schema::LogColor::Yellow => self.status.warning,
            uwu_core_schema::LogColor::Green => self.status.info,
            uwu_core_schema::LogColor::Gray => self.status.debug,
            uwu_core_schema::LogColor::Default => self.text.primary,
        }
    }
}

impl Theme<Rgba8> {
    /// Trả về mã màu nền tiêu đề Window DWM (Windows 10/11) theo định dạng COLORREF (`0x00BBGGRR`).
    pub fn dwm_caption_color(&self) -> u32 {
        let c = self.surfaces.mantle;
        ((c.b() as u32) << 16) | ((c.g() as u32) << 8) | (c.r() as u32)
    }

    /// Trả về mã màu chữ tiêu đề Window DWM (Windows 10/11) theo định dạng COLORREF (`0x00BBGGRR`).
    pub fn dwm_text_color(&self) -> u32 {
        let c = self.text.primary;
        ((c.b() as u32) << 16) | ((c.g() as u32) << 8) | (c.r() as u32)
    }
}
