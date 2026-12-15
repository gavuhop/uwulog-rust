use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Default UI zoom scale factor (`1.0` = 100%).
pub const DEFAULT_UI_ZOOM_FACTOR: f32 = 1.0;
/// Minimum allowed UI zoom scale factor (`0.6` = 60%).
pub const MIN_UI_ZOOM_FACTOR: f32 = 0.6;
/// Maximum allowed UI zoom scale factor (`2.5` = 250%).
pub const MAX_UI_ZOOM_FACTOR: f32 = 2.5;

/// Clamps and normalizes a UI zoom factor to `[MIN_UI_ZOOM_FACTOR, MAX_UI_ZOOM_FACTOR]`
/// rounded to 2 decimal places so serialized JSON remains clean (e.g. `1.2`).
pub fn normalize_zoom_factor(factor: f32) -> f32 {
    if !factor.is_finite() {
        return DEFAULT_UI_ZOOM_FACTOR;
    }
    let clamped = factor.clamp(MIN_UI_ZOOM_FACTOR, MAX_UI_ZOOM_FACTOR);
    (clamped * 100.0).round() / 100.0
}

/// App-level user preferences persisted to `settings.json` (Zed-style flat overrides).
///
/// Only non-default user overrides are serialized; omitted fields resolve to their defaults.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct AppSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui_zoom_factor: Option<f32>,
    #[serde(skip)]
    storage_path: Option<PathBuf>,
}

impl AppSettings {
    /// Returns the default path for `settings.json` alongside `workspaces.json`.
    pub fn get_storage_path() -> PathBuf {
        #[cfg(target_os = "windows")]
        {
            if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
                return PathBuf::from(local_app_data)
                    .join("uwulog")
                    .join("settings.json");
            }
        }

        if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
            return PathBuf::from(home)
                .join(".config")
                .join("uwulog")
                .join("settings.json");
        }

        PathBuf::from("settings.json")
    }

    /// Loads settings from the default `settings.json` path, falling back to defaults on error.
    pub fn load() -> Self {
        Self::load_from_path(Self::get_storage_path())
    }

    /// Loads settings from a specific path, normalizing persisted values and falling back cleanly.
    pub fn load_from_path(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let mut settings = (|| {
            let content = fs::read_to_string(&path).ok()?;
            let mut loaded = serde_json::from_str::<AppSettings>(&content).ok()?;
            if let Some(zoom) = loaded.ui_zoom_factor {
                loaded.set_zoom_factor(zoom);
            }
            Some(loaded)
        })()
        .unwrap_or_default();

        settings.storage_path = Some(path);
        settings
    }

    /// Returns the bound storage path, if any.
    pub fn storage_path(&self) -> Option<&Path> {
        self.storage_path.as_deref()
    }

    /// Binds a storage path for [`Self::save`].
    pub fn set_storage_path(&mut self, path: impl Into<PathBuf>) {
        self.storage_path = Some(path.into());
    }

    /// Returns the validated, clamped UI zoom factor (defaulting to `1.0`).
    pub fn effective_zoom_factor(&self) -> f32 {
        self.ui_zoom_factor
            .map(normalize_zoom_factor)
            .unwrap_or(DEFAULT_UI_ZOOM_FACTOR)
    }

    /// Updates `ui_zoom_factor` with clamping and 2-decimal rounding.
    ///
    /// Resets the override to `None` when equal to [`DEFAULT_UI_ZOOM_FACTOR`] so default values
    /// stay omitted from `settings.json`. Returns the normalized effective zoom factor.
    pub fn set_zoom_factor(&mut self, factor: f32) -> f32 {
        let normalized = normalize_zoom_factor(factor);
        if (normalized - DEFAULT_UI_ZOOM_FACTOR).abs() < 0.001 {
            self.ui_zoom_factor = None;
            DEFAULT_UI_ZOOM_FACTOR
        } else {
            self.ui_zoom_factor = Some(normalized);
            normalized
        }
    }

    /// Updates the persisted theme ID.
    pub fn set_theme(&mut self, theme_id: impl Into<String>) {
        let id = theme_id.into();
        if id.trim().is_empty() {
            self.theme = None;
        } else {
            self.theme = Some(id);
        }
    }

    /// Persists settings to the bound storage path (no-op if no path is bound).
    pub fn save(&self) -> Result<()> {
        let Some(path) = self.storage_path.as_deref() else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let json = serde_json::to_string_pretty(self)?;
        fs::write(path, json)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_zoom_factor_clamps_and_rounds_cleanly() {
        assert_eq!(normalize_zoom_factor(f32::NAN), DEFAULT_UI_ZOOM_FACTOR);
        assert_eq!(normalize_zoom_factor(f32::INFINITY), DEFAULT_UI_ZOOM_FACTOR);
        assert_eq!(normalize_zoom_factor(0.1), MIN_UI_ZOOM_FACTOR);
        assert_eq!(normalize_zoom_factor(4.0), MAX_UI_ZOOM_FACTOR);
        assert_eq!(normalize_zoom_factor(1.20000005), 1.2);
        assert_eq!(normalize_zoom_factor(0.89999998), 0.9);
    }

    #[test]
    fn app_settings_roundtrip_and_omits_default_zoom_override() {
        let temp_dir =
            std::env::temp_dir().join(format!("uwulog_app_settings_test_{}", uuid::Uuid::new_v4()));
        let path = temp_dir.join("settings.json");

        let mut settings = AppSettings::default();
        settings.set_storage_path(&path);
        settings.set_theme("tokyo-night");
        assert_eq!(settings.set_zoom_factor(1.3000001), 1.3);
        settings.save().expect("save settings");

        let raw = fs::read_to_string(&path).expect("read settings.json");
        assert!(raw.contains("\"theme\": \"tokyo-night\""));
        assert!(raw.contains("\"ui_zoom_factor\": 1.3"));

        let loaded = AppSettings::load_from_path(&path);
        assert_eq!(loaded.theme.as_deref(), Some("tokyo-night"));
        assert_eq!(loaded.effective_zoom_factor(), 1.3);

        // Resetting zoom to 1.0 clears the override from JSON
        let mut reset = loaded;
        assert_eq!(reset.set_zoom_factor(1.0), 1.0);
        assert_eq!(reset.ui_zoom_factor, None);
        reset.save().expect("save reset settings");

        let raw_reset = fs::read_to_string(&path).expect("read reset settings.json");
        assert!(!raw_reset.contains("ui_zoom_factor"));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn app_settings_load_clamps_hand_edited_out_of_range_zoom() {
        let temp_dir = std::env::temp_dir().join(format!(
            "uwulog_app_settings_clamp_test_{}",
            uuid::Uuid::new_v4()
        ));
        let path = temp_dir.join("settings.json");
        fs::create_dir_all(&temp_dir).expect("create temp dir");
        fs::write(&path, r#"{ "ui_zoom_factor": 9.5 }"#).expect("write hand-edited json");

        let loaded = AppSettings::load_from_path(&path);
        assert_eq!(loaded.effective_zoom_factor(), MAX_UI_ZOOM_FACTOR);

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
