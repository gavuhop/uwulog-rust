//! Text selection state, UTF-8 word/line helpers, and highlight merging
//! for the Pure GPUI Log Detail Inspector.

use crate::views::table::cell::HighlightedSegment;
use gpui::{App, HighlightStyle, Hsla, Pixels, Point, TextLayout, Window};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

/// Callback invoked when the user presses left-mouse-down on a selectable text item.
pub type SelectablePointerDownCallback =
    Rc<dyn Fn(String, String, Point<Pixels>, usize, bool, &mut Window, &mut App) + 'static>;

/// Read-only selection snapshot + hooks passed into detail field/text-box renderers.
#[derive(Clone)]
pub struct SelectableTextContext {
    pub active_item_id: Option<String>,
    pub selected_range: Option<Range<usize>>,
    pub layouts: InspectorLayoutRegistry,
    pub on_pointer_down: SelectablePointerDownCallback,
}

impl SelectableTextContext {
    /// Returns the active selection range if it belongs to `item_id`.
    pub fn range_for(&self, item_id: &str) -> Option<Range<usize>> {
        if self.active_item_id.as_deref() == Some(item_id) {
            self.selected_range.clone()
        } else {
            None
        }
    }
}

/// Drag granularity for manual text selection inside the Log Detail Inspector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SelectionDragMode {
    #[default]
    Char,
    Word,
    All,
}

/// Shared registry of already-prepainted [`TextLayout`] instances keyed by selectable item ID.
pub type InspectorLayoutRegistry = Rc<RefCell<HashMap<String, TextLayout>>>;

/// Tracks the active single-item text selection inside [`super::DetailInspectorView`].
#[derive(Default)]
pub struct InspectorSelectionState {
    bound_log_id: Option<u64>,
    active_item_id: Option<String>,
    active_text: String,
    anchor: usize,
    head: usize,
    word_anchor_range: Option<Range<usize>>,
    is_dragging: bool,
    drag_mode: SelectionDragMode,
    layouts: InspectorLayoutRegistry,
}

impl InspectorSelectionState {
    /// Returns the shared registry of prepainted [`TextLayout`] handles.
    pub fn layouts(&self) -> InspectorLayoutRegistry {
        Rc::clone(&self.layouts)
    }

    /// Resets selection and stale layout handles whenever the inspected log changes.
    pub fn sync_log_id(&mut self, log_id: Option<u64>) {
        if self.bound_log_id != log_id {
            self.bound_log_id = log_id;
            self.clear();
            self.layouts.borrow_mut().clear();
        }
    }

    /// Clears the active selection and drag state (preserving prepainted layouts for the same log).
    pub fn clear(&mut self) {
        self.active_item_id = None;
        self.active_text.clear();
        self.anchor = 0;
        self.head = 0;
        self.word_anchor_range = None;
        self.is_dragging = false;
        self.drag_mode = SelectionDragMode::Char;
    }

    /// Clears the active selection if it belongs to `item_id` (e.g. toggling Raw/Beauty payload).
    pub fn clear_item(&mut self, item_id: &str) {
        if self.active_item_id.as_deref() == Some(item_id) {
            self.clear();
        }
        self.layouts.borrow_mut().remove(item_id);
    }

    /// Returns whether the user is currently dragging a mouse selection.
    pub fn is_dragging(&self) -> bool {
        self.is_dragging
    }

    /// Returns the ID of the currently active/focused selectable item, if any.
    pub fn active_item_id(&self) -> Option<&str> {
        self.active_item_id.as_deref()
    }

    /// Returns the normalized non-empty UTF-8 byte selection range for `item_id`.
    pub fn selected_range(&self, item_id: &str) -> Option<Range<usize>> {
        if self.active_item_id.as_deref() != Some(item_id) {
            return None;
        }
        let start = clamp_char_boundary(&self.active_text, self.anchor.min(self.head));
        let end = clamp_char_boundary(&self.active_text, self.anchor.max(self.head));
        (start < end).then_some(start..end)
    }

    /// Returns the currently selected non-empty text slice, if any.
    pub fn selected_text(&self) -> Option<&str> {
        let item_id = self.active_item_id.as_deref()?;
        let range = self.selected_range(item_id)?;
        self.active_text.get(range)
    }

    /// Resolves a window-space pointer position to a clamped UTF-8 byte index inside `item_id`.
    pub fn byte_index_for_position(&self, item_id: &str, text: &str, pos: Point<Pixels>) -> usize {
        let layouts = self.layouts.borrow();
        let Some(layout) = layouts.get(item_id) else {
            return 0;
        };
        let raw_idx = match layout.index_for_position(pos) {
            Ok(idx) | Err(idx) => idx,
        };
        clamp_char_boundary(text, raw_idx)
    }

    /// Starts a new selection or extends an existing one on left mouse-down.
    ///
    /// - `click_count == 1`: character drag (or `Shift+Click` extension on the same item)
    /// - `click_count == 2`: word selection + word-granularity drag
    /// - `click_count >= 3`: select entire item
    pub fn begin_pointer_selection(
        &mut self,
        item_id: impl Into<String>,
        text: impl Into<String>,
        pos: Point<Pixels>,
        click_count: usize,
        shift_held: bool,
    ) {
        let item_id = item_id.into();
        let text = text.into();
        let idx = self.byte_index_for_position(&item_id, &text, pos);
        let same_item =
            self.active_item_id.as_deref() == Some(item_id.as_str()) && self.active_text == text;

        self.active_item_id = Some(item_id);
        self.active_text = text;

        if click_count >= 3 {
            self.anchor = 0;
            self.head = self.active_text.len();
            self.word_anchor_range = None;
            self.drag_mode = SelectionDragMode::All;
            self.is_dragging = true;
            return;
        }

        if click_count == 2 {
            let word = word_bounds_at(&self.active_text, idx);
            self.anchor = word.start;
            self.head = word.end;
            self.word_anchor_range = Some(word);
            self.drag_mode = SelectionDragMode::Word;
            self.is_dragging = true;
            return;
        }

        self.word_anchor_range = None;
        self.drag_mode = SelectionDragMode::Char;
        if shift_held && same_item {
            self.head = idx;
        } else {
            self.anchor = idx;
            self.head = idx;
        }
        self.is_dragging = true;
    }

    /// Updates the active drag selection from a window-space pointer move position.
    /// Returns `true` if the selection changed.
    pub fn update_pointer_selection(&mut self, pos: Point<Pixels>) -> bool {
        if !self.is_dragging {
            return false;
        }
        let Some(item_id) = self.active_item_id.clone() else {
            self.is_dragging = false;
            return false;
        };
        if self.drag_mode == SelectionDragMode::All {
            return false;
        }

        let idx = self.byte_index_for_position(&item_id, &self.active_text, pos);
        let prev = (self.anchor, self.head);

        match self.drag_mode {
            SelectionDragMode::Char => {
                self.head = idx;
            }
            SelectionDragMode::Word => {
                let current_word = word_bounds_at(&self.active_text, idx);
                let anchor_word = self
                    .word_anchor_range
                    .clone()
                    .unwrap_or_else(|| word_bounds_at(&self.active_text, self.anchor));
                if current_word.start < anchor_word.start {
                    self.anchor = anchor_word.end;
                    self.head = current_word.start;
                } else {
                    self.anchor = anchor_word.start;
                    self.head = current_word.end;
                }
            }
            SelectionDragMode::All => {}
        }

        prev != (self.anchor, self.head)
    }

    /// Finishes an active pointer drag.
    pub fn end_pointer_selection(&mut self) -> bool {
        if self.is_dragging {
            self.is_dragging = false;
            true
        } else {
            false
        }
    }

    /// Selects the entire text of the currently active item (`Ctrl+A` / `Cmd+A`).
    pub fn select_all_active(&mut self) -> bool {
        if self.active_item_id.is_none() || self.active_text.is_empty() {
            return false;
        }
        self.anchor = 0;
        self.head = self.active_text.len();
        self.word_anchor_range = None;
        self.is_dragging = false;
        true
    }
}

/// Clamps `byte_idx` to the nearest valid UTF-8 character boundary at or before `byte_idx`.
pub fn clamp_char_boundary(text: &str, byte_idx: usize) -> usize {
    let mut idx = byte_idx.min(text.len());
    while idx > 0 && !text.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Word,
    Whitespace,
    Punctuation,
}

fn classify_char(ch: char) -> CharClass {
    if ch.is_alphanumeric() || ch == '_' {
        CharClass::Word
    } else if ch.is_whitespace() {
        CharClass::Whitespace
    } else {
        CharClass::Punctuation
    }
}

/// Computes the UTF-8 byte range of the word/token at `byte_idx` for double-click selection.
pub fn word_bounds_at(text: &str, byte_idx: usize) -> Range<usize> {
    if text.is_empty() {
        return 0..0;
    }

    let clamped = clamp_char_boundary(text, byte_idx);
    let target_start = if clamped < text.len() {
        clamped
    } else {
        text.char_indices().next_back().map_or(0, |(i, _)| i)
    };
    let Some(target_char) = text[target_start..].chars().next() else {
        return 0..0;
    };
    let target_class = classify_char(target_char);

    let mut start = target_start;
    for (idx, ch) in text[..target_start].char_indices().rev() {
        if classify_char(ch) == target_class {
            start = idx;
        } else {
            break;
        }
    }

    let mut end = target_start + target_char.len_utf8();
    for (rel_idx, ch) in text[end..].char_indices() {
        if classify_char(ch) == target_class {
            end += ch.len_utf8();
            let _ = rel_idx;
        } else {
            break;
        }
    }

    start..end
}

/// Normalizes CRLF/CR line endings to LF so plain display text and byte offsets remain consistent.
pub fn normalize_display_newlines(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Builds the plain concatenated string and non-overlapping GPUI [`HighlightStyle`] runs
/// from ANSI/term `segments`, overlaying `selection_range` with `selection_bg`.
pub fn merge_selection_highlight(
    segments: Vec<HighlightedSegment>,
    selection_range: Option<Range<usize>>,
    selection_bg: Hsla,
) -> (String, Vec<(Range<usize>, HighlightStyle)>) {
    let total_len: usize = segments.iter().map(|s| s.text.len()).sum();
    let mut full_text = String::with_capacity(total_len);
    let mut seg_spans: Vec<(Range<usize>, Hsla, Option<Hsla>)> = Vec::with_capacity(segments.len());

    for seg in segments {
        let start = full_text.len();
        full_text.push_str(&seg.text);
        let end = full_text.len();
        if start < end {
            seg_spans.push((start..end, seg.color, seg.bg));
        }
    }

    let norm_sel = selection_range.and_then(|range| {
        let start = clamp_char_boundary(&full_text, range.start);
        let end = clamp_char_boundary(&full_text, range.end);
        (start < end).then_some(start..end)
    });

    let mut highlights: Vec<(Range<usize>, HighlightStyle)> =
        Vec::with_capacity(seg_spans.len() + 2);

    for (span, color, bg) in seg_spans {
        let Some(ref sel) = norm_sel else {
            highlights.push((
                span,
                HighlightStyle {
                    color: Some(color),
                    background_color: bg,
                    ..Default::default()
                },
            ));
            continue;
        };

        // No overlap with selection
        if span.end <= sel.start || span.start >= sel.end {
            highlights.push((
                span,
                HighlightStyle {
                    color: Some(color),
                    background_color: bg,
                    ..Default::default()
                },
            ));
            continue;
        }

        // Prefix before selection
        if span.start < sel.start {
            highlights.push((
                span.start..sel.start,
                HighlightStyle {
                    color: Some(color),
                    background_color: bg,
                    ..Default::default()
                },
            ));
        }

        // Overlapping selected slice
        let ov_start = span.start.max(sel.start);
        let ov_end = span.end.min(sel.end);
        if ov_start < ov_end {
            highlights.push((
                ov_start..ov_end,
                HighlightStyle {
                    color: Some(color),
                    background_color: Some(selection_bg),
                    ..Default::default()
                },
            ));
        }

        // Suffix after selection
        if span.end > sel.end {
            highlights.push((
                sel.end..span.end,
                HighlightStyle {
                    color: Some(color),
                    background_color: bg,
                    ..Default::default()
                },
            ));
        }
    }

    (full_text, highlights)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_bounds_handles_ascii_punctuation_and_utf8() {
        let text = "req_id=abc-123 tiếng_việt!";
        let req_pos = text.find("id").unwrap();
        assert_eq!(&text[word_bounds_at(text, req_pos)], "req_id");

        let eq_pos = text.find('=').unwrap();
        assert_eq!(&text[word_bounds_at(text, eq_pos)], "=");

        let vn_pos = text.find("việt").unwrap();
        assert_eq!(&text[word_bounds_at(text, vn_pos)], "tiếng_việt");
    }

    #[test]
    fn merge_selection_highlight_splits_segments_cleanly_without_overlap() {
        let c1 = Hsla {
            h: 0.1,
            s: 0.5,
            l: 0.5,
            a: 1.0,
        };
        let c2 = Hsla {
            h: 0.5,
            s: 0.5,
            l: 0.5,
            a: 1.0,
        };
        let term_bg = Hsla {
            h: 0.2,
            s: 0.8,
            l: 0.4,
            a: 0.3,
        };
        let sel_bg = Hsla {
            h: 0.6,
            s: 0.9,
            l: 0.5,
            a: 0.4,
        };

        let segments = vec![
            HighlightedSegment {
                text: "hello ".to_string(),
                color: c1,
                bg: None,
            },
            HighlightedSegment {
                text: "world".to_string(),
                color: c2,
                bg: Some(term_bg),
            },
        ];

        let (full, runs) = merge_selection_highlight(segments, Some(2..8), sel_bg);
        assert_eq!(full, "hello world");
        assert_eq!(runs.len(), 4);
        assert_eq!(runs[0].0, 0..2);
        assert_eq!(runs[0].1.background_color, None);
        assert_eq!(runs[1].0, 2..6);
        assert_eq!(runs[1].1.background_color, Some(sel_bg));
        assert_eq!(runs[1].1.color, Some(c1));
        assert_eq!(runs[2].0, 6..8);
        assert_eq!(runs[2].1.background_color, Some(sel_bg));
        assert_eq!(runs[2].1.color, Some(c2));
        assert_eq!(runs[3].0, 8..11);
        assert_eq!(runs[3].1.background_color, Some(term_bg));
    }
}
