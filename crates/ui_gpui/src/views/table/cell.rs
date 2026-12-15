//! Pure GPUI Log Table cell extraction, ANSI + term highlighting & rendering (Stage 3).

use crate::theme::{ui_rem, GpuiTheme, StyledTypography};
use crate::views::table::TABLE_ROW_HEIGHT;
use gpui::{
    div, px, AnyElement, HighlightStyle, Hsla, IntoElement, ParentElement, Styled, StyledText,
};
use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;
use uwu_core_schema::{LogEvent, StandardField};
use uwu_ui_core::theme::parse_ansi_segments_with_palette;

/// A single styled text run produced by ANSI parsing + case-insensitive term highlighting.
#[derive(Debug, Clone, PartialEq)]
pub struct HighlightedSegment {
    pub text: String,
    pub color: Hsla,
    pub bg: Option<Hsla>,
}

/// Visual selection and highlight state for a rendered table cell.
#[derive(Debug, Clone, Copy, Default)]
pub struct CellRenderState {
    pub is_selected: bool,
    pub is_row_highlighted: bool,
}

fn flatten_newlines<'a>(raw: Cow<'a, str>) -> (Cow<'a, str>, Cow<'a, str>) {
    if raw.contains(['\r', '\n']) {
        let display = raw.replace("\r\n", " ↵ ").replace(['\r', '\n'], " ↵ ");
        (Cow::Owned(display), raw)
    } else {
        (raw.clone(), raw)
    }
}

/// Zero-allocation extraction of `(display_text, raw_value)` for a log table column.
///
/// Resolves canonical [`StandardField`] aliases (`timestamp`, `level`, `message`) and custom
/// fields via [`LogEvent::get_field_cow`], flattening `\r`/`\n` in the single-line display string
/// while preserving the untouched raw value for clipboard copy and filter actions.
pub fn extract_cell_content<'a>(
    event: &'a LogEvent,
    col_name: &str,
) -> (Cow<'a, str>, Cow<'a, str>) {
    let raw = match StandardField::from_alias(col_name) {
        Some(StandardField::Timestamp) => event.get_field_cow(col_name).or_else(|| {
            (!event.timestamp.is_empty()).then_some(Cow::Borrowed(event.timestamp.as_str()))
        }),
        Some(StandardField::Message) => event.get_field_cow(col_name).or_else(|| {
            (!event.message.is_empty()).then_some(Cow::Borrowed(event.message.as_str()))
        }),
        Some(StandardField::Level | StandardField::Id) | None => event.get_field_cow(col_name),
    };

    match raw {
        Some(cow) => flatten_newlines(cow),
        None => (Cow::Borrowed("-"), Cow::Borrowed("-")),
    }
}

/// Maps case-insensitive occurrences of `highlighted_terms` in `seg_text` to UTF-8 char-boundary
/// byte intervals inside `seg_text`, handling multi-byte Unicode characters whose lowercase form
/// differs in UTF-8 byte length (e.g., Turkish `İ`).
fn collect_merged_highlight_intervals(
    seg_text: &str,
    highlighted_terms: &HashSet<String>,
) -> Vec<(usize, usize)> {
    let mut intervals: Vec<(usize, usize)> = Vec::new();

    if seg_text.is_ascii() {
        let lower_text = seg_text.to_ascii_lowercase();
        for term in highlighted_terms {
            let term_clean = term.trim().to_lowercase();
            if term_clean.is_empty() || !term_clean.is_ascii() {
                continue;
            }
            for (pos, matched) in lower_text.match_indices(&term_clean) {
                intervals.push((pos, pos + matched.len()));
            }
        }
    } else {
        // Build lowercased string alongside char-boundary mapping back into `seg_text`.
        let mut lower_text = String::with_capacity(seg_text.len());
        let mut lower_byte_to_orig_start: Vec<usize> = Vec::with_capacity(seg_text.len() + 1);
        let mut lower_byte_to_orig_end: Vec<usize> = Vec::with_capacity(seg_text.len() + 1);

        for (orig_start, ch) in seg_text.char_indices() {
            let orig_end = orig_start + ch.len_utf8();
            for lc in ch.to_lowercase() {
                let lc_len = lc.len_utf8();
                lower_text.push(lc);
                for _ in 0..lc_len {
                    lower_byte_to_orig_start.push(orig_start);
                    lower_byte_to_orig_end.push(orig_end);
                }
            }
        }

        for term in highlighted_terms {
            let term_clean = term.trim().to_lowercase();
            if term_clean.is_empty() {
                continue;
            }
            for (pos, matched) in lower_text.match_indices(&term_clean) {
                if matched.is_empty() {
                    continue;
                }
                let end_pos = pos + matched.len() - 1;
                if let (Some(&orig_s), Some(&orig_e)) = (
                    lower_byte_to_orig_start.get(pos),
                    lower_byte_to_orig_end.get(end_pos),
                ) {
                    if orig_s < orig_e
                        && seg_text.is_char_boundary(orig_s)
                        && seg_text.is_char_boundary(orig_e)
                    {
                        intervals.push((orig_s, orig_e));
                    }
                }
            }
        }
    }

    if intervals.is_empty() {
        return intervals;
    }

    intervals.sort_by_key(|(s, _)| *s);
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(intervals.len());
    for (s, e) in intervals {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 {
                last.1 = last.1.max(e);
            } else {
                merged.push((s, e));
            }
        } else {
            merged.push((s, e));
        }
    }
    merged
}

/// Parses ANSI SGR escape sequences and overlays case-insensitive merged `highlighted_terms`
/// intervals using `theme.ansi` and `theme.log.term_highlight_*` tokens.
pub fn build_highlighted_segments(
    text: &str,
    default_color: Hsla,
    highlighted_terms: &HashSet<String>,
    theme: &GpuiTheme,
) -> Vec<HighlightedSegment> {
    if text.is_empty() {
        return Vec::new();
    }

    if highlighted_terms.is_empty() && !text.contains('\x1b') {
        return vec![HighlightedSegment {
            text: text.to_string(),
            color: default_color,
            bg: None,
        }];
    }

    let ansi_segments = parse_ansi_segments_with_palette(text, default_color, &theme.ansi);
    let mut out = Vec::with_capacity(ansi_segments.len());

    for (seg_text, seg_color) in ansi_segments {
        if seg_text.is_empty() {
            continue;
        }
        if highlighted_terms.is_empty() {
            out.push(HighlightedSegment {
                text: seg_text,
                color: seg_color,
                bg: None,
            });
            continue;
        }

        let merged = collect_merged_highlight_intervals(&seg_text, highlighted_terms);
        if merged.is_empty() {
            out.push(HighlightedSegment {
                text: seg_text,
                color: seg_color,
                bg: None,
            });
            continue;
        }

        let mut cur = 0;
        for (s, e) in merged {
            if s > cur {
                if let Some(slice) = seg_text.get(cur..s) {
                    out.push(HighlightedSegment {
                        text: slice.to_string(),
                        color: seg_color,
                        bg: None,
                    });
                }
            }
            if let Some(slice) = seg_text.get(s..e) {
                out.push(HighlightedSegment {
                    text: slice.to_string(),
                    color: theme.log.term_highlight_text,
                    bg: Some(theme.log.term_highlight_bg),
                });
            }
            cur = e;
        }

        if cur < seg_text.len() {
            if let Some(slice) = seg_text.get(cur..) {
                out.push(HighlightedSegment {
                    text: slice.to_string(),
                    color: seg_color,
                    bg: None,
                });
            }
        }
    }

    out
}

/// Renders a single-line ellipsis-safe log table cell with ANSI & search term highlights.
pub fn render_cell(
    event: &LogEvent,
    col_name: &str,
    row_color: Hsla,
    highlighted_terms: &HashSet<String>,
    state: CellRenderState,
    width: f32,
    theme: &GpuiTheme,
) -> AnyElement {
    let (display_text, _raw) = extract_cell_content(event, col_name);
    let cell_w = if width.is_finite() {
        width.max(1.0)
    } else {
        40.0
    };

    let std_field = StandardField::from_alias(col_name);
    let cell_color = if matches!(std_field, Some(StandardField::Timestamp))
        && event.color == uwu_core_schema::LogColor::Default
    {
        theme.text.muted
    } else {
        row_color
    };

    let mut cell = div()
        .w(px(cell_w))
        .min_w(px(cell_w))
        .max_w(px(cell_w))
        .h(ui_rem(TABLE_ROW_HEIGHT))
        .flex_shrink_0()
        .flex()
        .items_center()
        .px(px(8.0))
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .font_buffer()
        .text_buffer()
        .text_color(cell_color);

    if state.is_row_highlighted {
        cell = cell.bg(theme.log.row_highlight);
    } else if state.is_selected {
        cell = cell.bg(theme.log.row_selected);
    }

    // Zero-overhead fast path when there are no ANSI sequences or active term highlights.
    if highlighted_terms.is_empty() && !display_text.contains('\x1b') {
        return cell.child(display_text.into_owned()).into_any_element();
    }

    let segments = build_highlighted_segments(&display_text, cell_color, highlighted_terms, theme);
    if segments.is_empty() {
        return cell.into_any_element();
    }

    if segments.len() == 1 && segments[0].bg.is_none() && segments[0].color == cell_color {
        return cell.child(segments[0].text.clone()).into_any_element();
    }

    let mut plain = String::with_capacity(display_text.len());
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::with_capacity(segments.len());

    for seg in segments {
        let start = plain.len();
        plain.push_str(&seg.text);
        let end = plain.len();
        if end > start {
            highlights.push((
                start..end,
                HighlightStyle {
                    color: Some(seg.color),
                    background_color: seg.bg,
                    ..Default::default()
                },
            ));
        }
    }

    let styled = StyledText::new(plain).with_highlights(highlights);
    cell.child(styled).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use uwu_core_schema::{LogColor, LogFields};
    use uwu_ui_core::theme::presets;

    #[test]
    fn cell_highlights_preserve_multibyte_utf8_and_vietnamese_boundaries() {
        let theme = core_theme_to_gpui(&presets::nord_dimmed());
        let mut terms = HashSet::new();
        terms.insert("lỗi".to_string());
        terms.insert("kết nối".to_string());

        let text = "\x1b[31mCảnh báo:\x1b[0m LỖI kết nối tới máy chủ İstanbul";
        let segs = build_highlighted_segments(text, theme.text.primary, &terms, &theme);
        let joined: String = segs.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined, "Cảnh báo: LỖI kết nối tới máy chủ İstanbul");
        assert!(segs
            .iter()
            .any(|s| s.text == "LỖI" && s.bg == Some(theme.log.term_highlight_bg)));
        assert!(segs
            .iter()
            .any(|s| s.text == "kết nối" && s.bg == Some(theme.log.term_highlight_bg)));
    }

    #[test]
    fn extract_cell_content_flattens_crlf_and_resolves_standard_aliases() {
        let mut fields = LogFields::default();
        fields.insert("lvl".to_string(), serde_json::json!("WARN"));
        fields.insert("host".to_string(), serde_json::json!("edge-01"));
        let ev = LogEvent {
            id: 9,
            timestamp: "2026-12-11 10:00:00".to_string(),
            timestamp_secs: Some(1_765_447_200.0),
            message: "first\r\nsecond\rthird\nfourth".to_string(),
            color: LogColor::Yellow,
            fields,
        };

        let (disp, raw) = extract_cell_content(&ev, "message");
        assert!(!disp.contains('\r') && !disp.contains('\n'));
        assert!(raw.contains("\r\n"));
        assert_eq!(extract_cell_content(&ev, "level").0.as_ref(), "WARN");
        assert_eq!(extract_cell_content(&ev, "host").0.as_ref(), "edge-01");
        assert_eq!(extract_cell_content(&ev, "missing_col").0.as_ref(), "-");
    }
}
