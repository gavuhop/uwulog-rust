//! Embedded SVG `AssetSource` and `gpui::Svg` helpers for pure GPUI rendering.

use crate::{lookup_icon_svg_bytes, IconName, ICON_ASSET_PATHS};
use gpui::{AssetSource, Result, SharedString, Svg};
use std::borrow::Cow;

/// Compile-time embedded SVG icon asset provider for `gpui::Application::with_assets(...)`.
#[derive(Debug, Default, Clone, Copy)]
pub struct UwuIconAssets;

impl AssetSource for UwuIconAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(lookup_icon_svg_bytes(path).map(Cow::Borrowed))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let prefix = path.trim_end_matches('/');
        let items = ICON_ASSET_PATHS
            .iter()
            .filter(|asset_path| {
                if prefix.is_empty() {
                    true
                } else {
                    asset_path.starts_with(prefix)
                }
            })
            .map(|asset_path| SharedString::from(*asset_path))
            .collect();
        Ok(items)
    }
}

/// Constructs a `gpui::Svg` element pointing to the embedded asset path for `icon`.
#[inline]
pub fn gpui_svg(icon: IconName) -> Svg {
    gpui::svg().path(icon.path())
}
