//! Pure GPUI Header Log Counter matching the egui differential oracle semantics.

use crate::components::ui::CountBadge;
use crate::theme::GpuiTheme;
use gpui::{div, AnyElement, IntoElement, ParentElement, Styled};
use uwu_ui_core::session::GuiSession;
use uwu_ui_core::state::ActiveTab;
use uwu_ui_core::theme::format_number;

/// Formatted counter display model and detailed diagnostic tooltip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogCounterModel {
    pub text: String,
    pub tooltip: String,
    pub is_filtering: bool,
}

/// Builds the counter text & tooltip matching `crates/ui_gui/src/views/header/counter.rs` semantics:
/// - Unfiltered / Raw: total ingested logs (`total_processed`), buffer usage, optional disk spill.
/// - Filtered: `total_matched` (with `+` when approximate), or `displayed/total` when truncated or approximate.
pub fn build_log_counter_model(session: &GuiSession) -> LogCounterModel {
    let query = session.view.search.query.trim();
    let is_filtering = session.view.active_tab == ActiveTab::Filtered && !query.is_empty();
    let status = if session.view.stream(session.view.active_tab).is_auto_scroll {
        "Live"
    } else {
        "Paused"
    };

    if is_filtering {
        let main = session.view.main_tab();
        let cached_len = main.stream.cached_logs.len();
        let raw_matched = main.total_matched();
        let total_matched = if raw_matched == 0 && cached_len > 0 {
            cached_len
        } else {
            raw_matched
        };
        let is_exact = main.is_count_exact();
        let total_label = if is_exact {
            format_number(total_matched)
        } else {
            format!("{}+", format_number(total_matched))
        };
        let text = if total_matched > cached_len || !is_exact {
            format!("{}/{}", format_number(cached_len), total_label)
        } else {
            total_label.clone()
        };
        let tooltip = format!(
            "Filter Query: \"{query}\" ({status})\n• Total Matched: {total_label}\n• Displayed: {} (Limit: {})",
            format_number(cached_len),
            format_number(session.session.display_limit()),
        );
        LogCounterModel {
            text,
            tooltip,
            is_filtering: true,
        }
    } else {
        let displayed = session
            .view
            .stream(session.view.active_tab)
            .cached_logs
            .len();
        let total_now = (session.session.engine.total_processed() as usize).max(displayed);
        let spilled = session.session.engine.total_spilled() as usize;
        let spill_line = if spilled > 0 {
            format!("\n• Disk Spill: {} logs", format_number(spilled))
        } else {
            String::new()
        };
        let stream_name = match session.view.active_tab {
            ActiveTab::Filtered => "Main Stream",
            ActiveTab::Unfiltered => "Raw Stream",
        };
        let tooltip = format!(
            "{stream_name} ({status})\n• Total Ingested: {}\n• In-Memory Buffer: {} / {}{spill_line}\n• Displayed: {}",
            format_number(total_now),
            format_number(session.session.engine.total_logs()),
            format_number(session.session.engine.max_capacity()),
            format_number(displayed),
        );
        LogCounterModel {
            text: format_number(total_now),
            tooltip,
            is_filtering: false,
        }
    }
}

/// Renders the pure GPUI flat log count badge inside a non-shrinking header slot.
pub fn render_log_counter(session: &GuiSession, theme: &GpuiTheme) -> AnyElement {
    let model = build_log_counter_model(session);
    let color = if model.is_filtering {
        theme.text.accent
    } else {
        theme.text.muted
    };

    div()
        .flex_shrink_0()
        .whitespace_nowrap()
        .child(
            CountBadge::new(model.text)
                .id("header-log-counter-badge")
                .flat()
                .text_color(color)
                .tooltip(model.tooltip)
                .render(theme),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use uwu_core_schema::{LogColor, LogEvent, LogFields};
    use uwu_core_workspace::{SourceConfig, SourceType, WorkspaceLocation, WorkspaceSession};
    use uwu_ui_core::theme::presets;

    fn sample_log(id: u64) -> LogEvent {
        LogEvent {
            id,
            timestamp: "2026-12-11 12:00:00".to_string(),
            timestamp_secs: Some(1_765_454_400.0),
            message: format!("msg {id}"),
            color: LogColor::Default,
            fields: LogFields::default(),
        }
    }

    #[tokio::test]
    async fn counter_formats_exact_truncated_and_raw_stream_models() {
        let cfg = SourceConfig {
            source_type: SourceType::Process,
            command_str: "echo hi".to_string(),
            file_path: String::new(),
            working_dir: "/tmp".to_string(),
            capacity: 1000,
            display_limit: 500,
        };
        let mut session = GuiSession::new(WorkspaceSession::new(
            "CounterTest",
            WorkspaceLocation::local("/tmp"),
            cfg,
        ));
        session.view.search.query = "level:warn".to_string();
        let qid = session.view.search.active_query_id;
        session.apply_search_results(qid, 2, vec![sample_log(1), sample_log(2)], true);

        let exact = build_log_counter_model(&session);
        assert!(exact.is_filtering);
        assert_eq!(exact.text, "2");

        session.apply_search_results(qid, 1200, vec![sample_log(1), sample_log(2)], true);
        let truncated = build_log_counter_model(&session);
        assert_eq!(truncated.text, "2/1,200");

        session.view.active_tab = ActiveTab::Unfiltered;
        let raw = build_log_counter_model(&session);
        assert!(!raw.is_filtering);
        assert!(raw.tooltip.contains("Raw Stream"));

        let theme = core_theme_to_gpui(&presets::nord_dimmed());
        let _el = render_log_counter(&session, &theme);
    }
}
