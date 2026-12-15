//! UI-agnostic theme schema, presets, registry, loader, and ANSI parsing.

pub mod ansi;
pub mod color;
pub mod loader;
pub mod presets;
pub mod registry;
pub mod schema;
#[allow(clippy::module_inception)]
pub mod theme;
pub mod tokens;
pub mod utils;

pub use ansi::parse_ansi_segments_with_palette;
pub use color::{color_to_hex, darken, hex_to_color, lighten, with_alpha, with_opacity, Rgba8};
pub use loader::*;
pub use presets::*;
pub use registry::{ThemeRegistry, STANDARD_ORDER};
pub use schema::*;
pub use theme::{Appearance, Theme};
pub use tokens::*;
pub use utils::format_number;

use std::sync::{Arc, LazyLock, RwLock};

static THEME_REGISTRY: LazyLock<RwLock<ThemeRegistry>> =
    LazyLock::new(|| RwLock::new(ThemeRegistry::new()));

#[inline]
fn registry_read() -> std::sync::RwLockReadGuard<'static, ThemeRegistry> {
    THEME_REGISTRY.read().unwrap_or_else(|e| e.into_inner())
}

#[inline]
fn registry_write() -> std::sync::RwLockWriteGuard<'static, ThemeRegistry> {
    THEME_REGISTRY.write().unwrap_or_else(|e| e.into_inner())
}

/// Lấy tham chiếu bất biến tới Core Theme (`Theme<Rgba8>`) đang được kích hoạt hiện tại.
pub fn active() -> Arc<Theme> {
    registry_read().active()
}

/// Chuyển đổi active theme trong registry theo ID (trả về `true` nếu tồn tại).
pub fn set_active_theme_id(id: &str) -> bool {
    registry_write().set_active(id)
}

/// Đăng ký theme mới vào global ThemeRegistry.
pub fn register_theme(theme: Theme) {
    registry_write().register(theme);
}

/// Lấy danh sách toàn bộ theme có sẵn.
pub fn list_themes() -> Vec<Arc<Theme>> {
    registry_read().list()
}

/// Lấy theme theo ID từ registry nếu đã tồn tại.
pub fn get_theme(id: &str) -> Option<Arc<Theme>> {
    registry_read().get(id)
}

/// Lấy danh sách các preset có sẵn của hệ thống.
pub fn list_builtin_themes() -> Vec<Arc<Theme>> {
    registry_read().list_builtin()
}

/// Lấy danh sách các theme tùy biến nạp từ bên ngoài.
pub fn list_custom_themes() -> Vec<Arc<Theme>> {
    registry_read().list_custom()
}

/// Kiểm tra xem theme ID có phải preset có sẵn hay không.
pub fn is_builtin_theme(id: &str) -> bool {
    registry_read().is_builtin(id)
}

/// Process-wide test synchronization mutex for tests that mutate or assert against
/// the shared [`THEME_REGISTRY`] in parallel.
#[doc(hidden)]
pub static THEME_TEST_MUTEX: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_active_theme_id_updates_shared_registry_across_threads() {
        let _guard = THEME_TEST_MUTEX
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let original = active().id.clone();

        assert!(set_active_theme_id("tokyo-night"));
        let cross_thread_id = std::thread::spawn(|| active().id.clone())
            .join()
            .expect("background thread should read shared THEME_REGISTRY");
        assert_eq!(cross_thread_id, "tokyo-night");

        assert!(!set_active_theme_id("nonexistent-theme-id"));
        assert_eq!(active().id, "tokyo-night");

        assert!(set_active_theme_id(&original));
        assert_eq!(active().id, original);
    }
}
