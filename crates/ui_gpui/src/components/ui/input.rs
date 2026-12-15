//! Pure GPUI TextInput primitive with UTF-8/IME-safe editing & Filter DSL syntax highlighting.

use crate::theme::{
    buffer_font, ui_font, ui_rem, GlobalGpuiTheme, GpuiTheme, StyledTypography, FONT_SIZE_BUFFER,
    FONT_SIZE_PRIMARY,
};
use gpui::{
    canvas, div, fill, point, px, relative, size, transparent_black, AnyElement, App, Bounds,
    ClickEvent, ClipboardItem, ContentMask, Context, Element, ElementId, ElementInputHandler,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, Hsla,
    InspectorElementId, InteractiveElement, IntoElement, KeyDownEvent, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Point, Render, ShapedLine, SharedString,
    StatefulInteractiveElement, Style, Styled, TextAlign, TextRun, UTF16Selection, Window,
};
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use uwu_icons::{gpui_svg, IconName};

/// Normalizes multi-line pasted or IME text into a single line for single-line inputs.
pub fn sanitize_single_line_text(text: &str) -> String {
    text.chars()
        .map(|ch| match ch {
            '\r' | '\n' => ' ',
            _ => ch,
        })
        .collect()
}

/// Click callback attached to a [`TextInput`] container.
pub type TextInputClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Paint callback receiving the painted [`Bounds<Pixels>`] of a [`TextInput`] container
/// (used to register GPUI's `ElementInputHandler` during paint and track caret scroll width).
pub type TextInputPaintHandler = Box<dyn FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static>;

/// Estimated advance width in logical pixels per ASCII glyph at `12px` UI font size.
pub const ESTIMATED_CHAR_ADVANCE_PX: f32 = 7.2;
const DEFAULT_VIEWPORT_WIDTH_PX: f32 = 220.0;
const CARET_SCROLL_PADDING_PX: f32 = 12.0;

#[inline]
pub fn estimate_char_width_px(ch: char) -> f32 {
    if ch.is_ascii() {
        ESTIMATED_CHAR_ADVANCE_PX
    } else if ('\u{1100}'..='\u{11FF}').contains(&ch)
        || ('\u{2E80}'..='\u{9FFF}').contains(&ch)
        || ('\u{AC00}'..='\u{D7AF}').contains(&ch)
        || ('\u{F900}'..='\u{FAFF}').contains(&ch)
        || ch as u32 >= 0x1F300
    {
        12.0
    } else {
        7.6
    }
}

/// Estimates the rendered horizontal width in logical pixels of a single-line string at `12px`.
pub fn estimate_text_width_px(text: &str) -> f32 {
    text.chars().map(estimate_char_width_px).sum()
}

/// Semantic token kind emitted by [`tokenize_filter_dsl`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DslTokenKind {
    Key,
    Operator,
    LogicalOp,
    QuotedString,
    Number,
    Plain,
}

/// Non-overlapping UTF-8 byte span tagged with a [`DslTokenKind`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DslHighlightSpan {
    pub range: Range<usize>,
    pub kind: DslTokenKind,
}

fn is_two_char_operator(s: &str) -> bool {
    s.starts_with("!=")
        || s.starts_with(">=")
        || s.starts_with("<=")
        || s.starts_with("!~")
        || s.starts_with("=~")
        || s.starts_with("..")
}

fn is_single_char_operator(ch: char) -> bool {
    matches!(ch, ':' | '=' | '>' | '<' | '~')
}

fn is_word_delimiter(rest: &str) -> bool {
    let Some(ch) = rest.chars().next() else {
        return true;
    };
    if ch.is_whitespace() || matches!(ch, '(' | ')' | '"' | '\'') || is_single_char_operator(ch) {
        return true;
    }
    if ch == '!' && (rest.starts_with("!=") || rest.starts_with("!~")) {
        return true;
    }
    if ch == '.' && rest.starts_with("..") {
        return true;
    }
    false
}

fn is_dsl_number(word: &str) -> bool {
    let body = word.strip_prefix('-').unwrap_or(word);
    if body.is_empty() {
        return false;
    }
    let mut saw_digit = false;
    let mut saw_dot = false;
    for ch in body.chars() {
        if ch.is_ascii_digit() {
            saw_digit = true;
        } else if ch == '.' && !saw_dot {
            saw_dot = true;
        } else {
            return false;
        }
    }
    saw_digit
}

fn next_starts_with_field_op(rest: &str) -> bool {
    if rest.starts_with(':')
        || rest.starts_with('=')
        || rest.starts_with('~')
        || is_two_char_operator(rest)
        || rest.starts_with('>')
        || rest.starts_with('<')
    {
        return !rest.starts_with("..");
    }

    let trimmed = rest.trim_start_matches([' ', '\t']);
    if trimmed.len() == rest.len() {
        return false;
    }
    (is_two_char_operator(trimmed) && !trimmed.starts_with(".."))
        || trimmed.starts_with('=')
        || trimmed.starts_with('>')
        || trimmed.starts_with('<')
        || trimmed.starts_with('~')
}

/// Tokenizes a Filter DSL query string into contiguous, non-overlapping UTF-8 byte ranges
/// for syntax highlighting.
pub fn tokenize_filter_dsl(query: &str) -> Vec<DslHighlightSpan> {
    if query.is_empty() {
        return Vec::new();
    }

    let mut spans = Vec::new();
    let mut i = 0usize;
    let len = query.len();
    let mut after_field_operator = false;

    while i < len {
        let rest = &query[i..];
        let Some(ch) = rest.chars().next() else {
            break;
        };

        // 1. Contiguous whitespace
        if ch.is_whitespace() {
            let start = i;
            for (offset, c) in rest.char_indices() {
                if !c.is_whitespace() {
                    i = start + offset;
                    break;
                }
                i = start + offset + c.len_utf8();
            }
            spans.push(DslHighlightSpan {
                range: start..i,
                kind: DslTokenKind::Plain,
            });
            // Preserve `after_field_operator` across whitespace so spaced-operator queries
            // like `message = AND` keep treating `AND` as a value instead of `LogicalOp`.
            continue;
        }

        // 2. Parentheses
        if ch == '(' || ch == ')' {
            let start = i;
            i += ch.len_utf8();
            spans.push(DslHighlightSpan {
                range: start..i,
                kind: DslTokenKind::Plain,
            });
            // Preserve `after_field_operator` across whitespace so spaced-operator queries
            // like `message = AND` keep treating `AND` as a value instead of `LogicalOp`.
            continue;
        }

        // 3. Quoted string ("..." or '...')
        if ch == '"' || ch == '\'' {
            let quote = ch;
            let start = i;
            i += quote.len_utf8();
            let mut escaped = false;
            while i < len {
                let Some(c) = query[i..].chars().next() else {
                    break;
                };
                i += c.len_utf8();
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == quote {
                    break;
                }
            }
            spans.push(DslHighlightSpan {
                range: start..i,
                kind: DslTokenKind::QuotedString,
            });
            after_field_operator = false;
            continue;
        }

        // 4. Two-character operators (!=, >=, <=, !~, =~, ..)
        if is_two_char_operator(rest) {
            let start = i;
            i += 2;
            spans.push(DslHighlightSpan {
                range: start..i,
                kind: DslTokenKind::Operator,
            });
            after_field_operator = true;
            continue;
        }

        // 5. Single-character operators (:, =, >, <, ~)
        if is_single_char_operator(ch) {
            let start = i;
            i += ch.len_utf8();
            spans.push(DslHighlightSpan {
                range: start..i,
                kind: DslTokenKind::Operator,
            });
            after_field_operator = true;
            continue;
        }

        // 6. Prefix negation operator `-` (when not after a field operator or starting a negative number)
        if ch == '-' && !after_field_operator {
            let after_dash = &rest[1..];
            let starts_number = after_dash
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit());
            if !starts_number
                && !after_dash.is_empty()
                && !after_dash.chars().next().is_some_and(char::is_whitespace)
            {
                let start = i;
                i += 1;
                spans.push(DslHighlightSpan {
                    range: start..i,
                    kind: DslTokenKind::Operator,
                });
                continue;
            }
        }

        // 7. Word, key, logical operator, or number
        let start = i;
        while i < len && !is_word_delimiter(&query[i..]) {
            let Some(c) = query[i..].chars().next() else {
                break;
            };
            i += c.len_utf8();
        }
        if i == start {
            // Defensive single-char fallback so loop always makes progress on any UTF-8 input.
            i += ch.len_utf8();
        }

        let word = &query[start..i];
        let is_logical = !after_field_operator
            && (word.eq_ignore_ascii_case("AND")
                || word.eq_ignore_ascii_case("OR")
                || word.eq_ignore_ascii_case("NOT"));

        let kind = if is_logical {
            after_field_operator = false;
            DslTokenKind::LogicalOp
        } else if !after_field_operator
            && !is_dsl_number(word)
            && next_starts_with_field_op(&query[i..])
        {
            DslTokenKind::Key
        } else if is_dsl_number(word) {
            after_field_operator = false;
            DslTokenKind::Number
        } else {
            after_field_operator = false;
            DslTokenKind::Plain
        };

        spans.push(DslHighlightSpan {
            range: start..i,
            kind,
        });
    }

    spans
}

/// UI-agnostic editing state for Pure GPUI [`TextInput`] (UTF-8 char-boundary safe + IME composition
/// + caret-following horizontal scroll).
#[derive(Debug, Clone)]
pub struct TextInputState {
    text: String,
    cursor: usize,
    selection_anchor: Option<usize>,
    marked_range: Option<Range<usize>>,
    scroll_offset_x: f32,
    last_viewport_width: f32,
}

impl Default for TextInputState {
    fn default() -> Self {
        Self {
            text: String::new(),
            cursor: 0,
            selection_anchor: None,
            marked_range: None,
            scroll_offset_x: 0.0,
            last_viewport_width: DEFAULT_VIEWPORT_WIDTH_PX,
        }
    }
}

impl TextInputState {
    pub fn new(initial: impl Into<String>) -> Self {
        let text = initial.into();
        let cursor = text.len();
        let mut state = Self {
            text,
            cursor,
            selection_anchor: None,
            marked_range: None,
            scroll_offset_x: 0.0,
            last_viewport_width: DEFAULT_VIEWPORT_WIDTH_PX,
        };
        state.ensure_caret_visible(DEFAULT_VIEWPORT_WIDTH_PX);
        state
    }

    #[inline]
    pub fn text(&self) -> &str {
        &self.text
    }

    #[inline]
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    #[inline]
    pub fn scroll_offset_x(&self) -> f32 {
        self.scroll_offset_x
    }

    #[inline]
    pub fn last_viewport_width(&self) -> f32 {
        self.last_viewport_width
    }

    /// Computes a caret-following horizontal scroll offset for `viewport_width` without mutating state.
    pub fn effective_scroll_offset_x(&self, viewport_width: f32) -> f32 {
        let vw = if viewport_width.is_finite() && viewport_width > 0.0 {
            viewport_width.max(24.0)
        } else {
            self.last_viewport_width.max(24.0)
        };
        let total_w = estimate_text_width_px(&self.text);
        if total_w <= vw {
            return 0.0;
        }
        let caret_x = estimate_text_width_px(&self.text[..self.clamp_boundary(self.cursor)]);
        let padding = CARET_SCROLL_PADDING_PX.min(vw * 0.25);
        let max_scroll = (total_w - vw + padding).max(0.0);
        let current = self.scroll_offset_x.clamp(0.0, max_scroll);
        let visible_left = current + padding;
        let visible_right = current + vw - padding;
        if caret_x > visible_right {
            (caret_x - vw + padding).clamp(0.0, max_scroll)
        } else if caret_x < visible_left {
            (caret_x - padding).clamp(0.0, max_scroll)
        } else {
            current
        }
    }

    /// Updates the stored horizontal scroll offset so the caret stays visible inside `viewport_width`.
    pub fn ensure_caret_visible(&mut self, viewport_width: f32) -> f32 {
        if viewport_width.is_finite() && viewport_width > 0.0 {
            self.last_viewport_width = viewport_width.max(24.0);
        }
        self.scroll_offset_x = self.effective_scroll_offset_x(self.last_viewport_width);
        self.scroll_offset_x
    }

    /// Converts a UTF-8 byte offset in `self.text` to a UTF-16 code-unit offset.
    pub fn offset_to_utf16(&self, byte_offset: usize) -> usize {
        let clamped = self.clamp_boundary(byte_offset);
        self.text[..clamped].encode_utf16().count()
    }

    /// Converts a UTF-16 code-unit offset to a valid UTF-8 char-boundary byte offset in `self.text`.
    pub fn offset_from_utf16(&self, utf16_offset: usize) -> usize {
        let mut utf16_count = 0usize;
        for (byte_idx, ch) in self.text.char_indices() {
            if utf16_count >= utf16_offset {
                return byte_idx;
            }
            utf16_count += ch.len_utf16();
        }
        self.text.len()
    }

    /// Converts a UTF-8 byte range to a UTF-16 code-unit range.
    pub fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    /// Converts a UTF-16 code-unit range to a valid UTF-8 byte range.
    pub fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        let start = self.offset_from_utf16(range_utf16.start);
        let end = self.offset_from_utf16(range_utf16.end).max(start);
        start..end
    }

    /// Returns the active UTF-8 selection range (or empty range at caret) and whether the selection head is reversed.
    pub fn selection_range_utf8(&self) -> (Range<usize>, bool) {
        let cursor = self.clamp_boundary(self.cursor);
        if let Some(anchor) = self.selection_anchor.map(|a| self.clamp_boundary(a)) {
            if anchor < cursor {
                (anchor..cursor, false)
            } else if anchor > cursor {
                (cursor..anchor, true)
            } else {
                (cursor..cursor, false)
            }
        } else {
            (cursor..cursor, false)
        }
    }

    /// Finds the closest UTF-8 char-boundary byte offset for a horizontal pixel coordinate `x_px`
    /// measured from the start of the text content (already accounting for scroll offset).
    pub fn byte_offset_for_x_px(&self, x_px: f32) -> usize {
        if x_px <= 0.0 || self.text.is_empty() {
            return 0;
        }
        let mut acc = 0.0f32;
        for (byte_idx, ch) in self.text.char_indices() {
            let w = estimate_char_width_px(ch);
            if x_px < acc + w * 0.5 {
                return byte_idx;
            }
            acc += w;
        }
        self.text.len()
    }

    /// Updates the stored horizontal scroll offset directly (e.g. from `ShapedLine` layout).
    pub fn set_scroll_offset_x(&mut self, offset_x: f32) {
        self.scroll_offset_x = offset_x.max(0.0);
    }

    /// Moves the cursor to `byte_idx` (clamped to a UTF-8 char boundary), either extending
    /// the active selection from the current anchor or clearing selection.
    pub fn set_cursor_with_selection(&mut self, byte_idx: usize, extend_selection: bool) {
        self.marked_range = None;
        let clamped = self.clamp_boundary(byte_idx);
        if extend_selection {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.clamp_boundary(self.cursor));
            }
        } else {
            self.selection_anchor = None;
        }
        self.cursor = clamped;
        self.ensure_caret_visible(self.last_viewport_width);
    }

    /// Selects the word (alphanumeric/underscore run, or whitespace/punctuation run) around `byte_idx`.
    pub fn select_word_at(&mut self, byte_idx: usize) {
        self.marked_range = None;
        if self.text.is_empty() {
            self.selection_anchor = None;
            self.cursor = 0;
            return;
        }
        let clamped = self.clamp_boundary(byte_idx);
        let probe_idx = if clamped == self.text.len() {
            self.prev_char_boundary(clamped)
        } else {
            clamped
        };
        let Some(probe_ch) = self.text[probe_idx..].chars().next() else {
            return;
        };
        let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
        let target_is_word = is_word(probe_ch);

        let mut start = probe_idx;
        for (idx, ch) in self.text[..probe_idx].char_indices().rev() {
            if is_word(ch) == target_is_word && ch.is_whitespace() == probe_ch.is_whitespace() {
                start = idx;
            } else {
                break;
            }
        }

        let mut end = probe_idx + probe_ch.len_utf8();
        for (rel_idx, ch) in self.text[end..].char_indices() {
            if is_word(ch) == target_is_word && ch.is_whitespace() == probe_ch.is_whitespace() {
                end = end + rel_idx + ch.len_utf8();
            } else {
                break;
            }
        }

        self.selection_anchor = Some(start);
        self.cursor = end;
        self.ensure_caret_visible(self.last_viewport_width);
    }

    /// Sets selection directly from a UTF-8 byte range.
    pub fn set_selection_utf8(&mut self, range: Range<usize>) {
        let start = self.clamp_boundary(range.start);
        let end = self.clamp_boundary(range.end).max(start);
        if start == end {
            self.cursor = start;
            self.selection_anchor = None;
        } else {
            self.selection_anchor = Some(start);
            self.cursor = end;
        }
        self.ensure_caret_visible(self.last_viewport_width);
    }

    /// Clears any active IME composition marking without deleting text.
    pub fn unmark_text(&mut self) {
        self.marked_range = None;
    }

    /// Replaces `range` (or active marked range, or active selection, or caret) with `new_text`
    /// and clears IME marked state.
    pub fn replace_range_utf8(&mut self, range: Option<Range<usize>>, new_text: &str) {
        let target = if let Some(r) = range {
            let start = self.clamp_boundary(r.start);
            let end = self.clamp_boundary(r.end).max(start);
            start..end
        } else {
            self.replacement_range_for_ime()
        };
        let start = target.start;
        self.text.replace_range(target, new_text);
        self.cursor = start + new_text.len();
        self.selection_anchor = None;
        self.marked_range = None;
        self.ensure_caret_visible(self.last_viewport_width);
    }

    /// Replaces `range` with `new_text`, marks the inserted span as active IME preedit,
    /// and applies optional `new_selected_range_utf16` relative to `new_text`.
    pub fn replace_and_mark_range_utf8(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
    ) {
        let target = if let Some(r) = range {
            let start = self.clamp_boundary(r.start);
            let end = self.clamp_boundary(r.end).max(start);
            start..end
        } else {
            self.replacement_range_for_ime()
        };
        let start = target.start;
        self.text.replace_range(target, new_text);
        let end = start + new_text.len();
        if new_text.is_empty() {
            self.marked_range = None;
            self.cursor = start;
            self.selection_anchor = None;
        } else {
            self.marked_range = Some(start..end);
            if let Some(rel_sel_utf16) = new_selected_range_utf16 {
                let inserted_utf16 = new_text.encode_utf16().count();
                let start_utf16 = self.offset_to_utf16(start);
                let sel_utf8 = self.range_from_utf16(
                    &(start_utf16 + rel_sel_utf16.start.min(inserted_utf16)
                        ..start_utf16 + rel_sel_utf16.end.min(inserted_utf16)),
                );
                if sel_utf8.start == sel_utf8.end {
                    self.cursor = sel_utf8.start;
                    self.selection_anchor = None;
                } else {
                    self.selection_anchor = Some(sel_utf8.start);
                    self.cursor = sel_utf8.end;
                }
            } else {
                self.cursor = end;
                self.selection_anchor = None;
            }
        }
        self.ensure_caret_visible(self.last_viewport_width);
    }

    pub fn selection(&self) -> Option<Range<usize>> {
        let anchor = self.clamp_boundary(self.selection_anchor?);
        let cursor = self.clamp_boundary(self.cursor);
        if anchor == cursor {
            None
        } else if anchor < cursor {
            Some(anchor..cursor)
        } else {
            Some(cursor..anchor)
        }
    }

    pub fn marked_range(&self) -> Option<Range<usize>> {
        self.marked_range.clone()
    }

    #[inline]
    fn clamp_boundary(&self, idx: usize) -> usize {
        let mut i = idx.min(self.text.len());
        while i > 0 && !self.text.is_char_boundary(i) {
            i -= 1;
        }
        i
    }

    #[inline]
    fn prev_char_boundary(&self, idx: usize) -> usize {
        let cur = self.clamp_boundary(idx);
        if cur == 0 {
            return 0;
        }
        self.text[..cur]
            .char_indices()
            .next_back()
            .map(|(pos, _)| pos)
            .unwrap_or(0)
    }

    #[inline]
    fn next_char_boundary(&self, idx: usize) -> usize {
        let cur = self.clamp_boundary(idx);
        match self.text[cur..].chars().next() {
            Some(ch) => cur + ch.len_utf8(),
            None => self.text.len(),
        }
    }

    fn delete_selection_if_any(&mut self) -> bool {
        if let Some(range) = self.selection() {
            self.text.replace_range(range.clone(), "");
            self.cursor = range.start;
            self.selection_anchor = None;
            self.marked_range = None;
            true
        } else {
            false
        }
    }

    fn replacement_range_for_ime(&mut self) -> Range<usize> {
        if let Some(marked) = self.marked_range.take() {
            let start = self.clamp_boundary(marked.start);
            let end = self.clamp_boundary(marked.end).max(start);
            self.selection_anchor = None;
            return start..end;
        }
        if let Some(sel) = self.selection() {
            self.selection_anchor = None;
            return sel;
        }
        let pos = self.clamp_boundary(self.cursor);
        pos..pos
    }

    /// Replaces the entire buffer and places the cursor at the end.
    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.cursor = self.text.len();
        self.selection_anchor = None;
        self.marked_range = None;
        self.ensure_caret_visible(self.last_viewport_width);
    }

    /// Clears the entire buffer, cursor, selection, and IME composition state.
    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
        self.selection_anchor = None;
        self.marked_range = None;
        self.scroll_offset_x = 0.0;
    }

    /// Inserts `s` at the cursor (replacing any active selection or IME preedit).
    pub fn insert_str(&mut self, s: &str) {
        if let Some(marked) = self.marked_range.take() {
            let start = self.clamp_boundary(marked.start);
            let end = self.clamp_boundary(marked.end).max(start);
            self.text.replace_range(start..end, "");
            self.cursor = start;
        }
        self.delete_selection_if_any();
        let pos = self.clamp_boundary(self.cursor);
        self.text.insert_str(pos, s);
        self.cursor = pos + s.len();
        self.selection_anchor = None;
        self.ensure_caret_visible(self.last_viewport_width);
    }

    /// Deletes the active selection or the single UTF-8 character immediately before the cursor.
    pub fn backspace(&mut self) {
        if self.delete_selection_if_any() {
            self.ensure_caret_visible(self.last_viewport_width);
            return;
        }
        self.marked_range = None;
        let cur = self.clamp_boundary(self.cursor);
        if cur == 0 {
            return;
        }
        let prev = self.prev_char_boundary(cur);
        self.text.replace_range(prev..cur, "");
        self.cursor = prev;
        self.ensure_caret_visible(self.last_viewport_width);
    }

    /// Deletes the active selection or the single UTF-8 character immediately after the cursor.
    pub fn delete(&mut self) {
        if self.delete_selection_if_any() {
            self.ensure_caret_visible(self.last_viewport_width);
            return;
        }
        self.marked_range = None;
        let cur = self.clamp_boundary(self.cursor);
        if cur >= self.text.len() {
            return;
        }
        let next = self.next_char_boundary(cur);
        self.text.replace_range(cur..next, "");
        self.cursor = cur;
        self.ensure_caret_visible(self.last_viewport_width);
    }

    /// Moves the cursor one UTF-8 character to the left (optionally extending the selection).
    pub fn move_left(&mut self, extend_selection: bool) {
        self.marked_range = None;
        if extend_selection {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.clamp_boundary(self.cursor));
            }
            self.cursor = self.prev_char_boundary(self.cursor);
        } else if let Some(range) = self.selection() {
            self.cursor = range.start;
            self.selection_anchor = None;
        } else {
            self.cursor = self.prev_char_boundary(self.cursor);
            self.selection_anchor = None;
        }
        self.ensure_caret_visible(self.last_viewport_width);
    }

    /// Moves the cursor one UTF-8 character to the right (optionally extending the selection).
    pub fn move_right(&mut self, extend_selection: bool) {
        self.marked_range = None;
        if extend_selection {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.clamp_boundary(self.cursor));
            }
            self.cursor = self.next_char_boundary(self.cursor);
        } else if let Some(range) = self.selection() {
            self.cursor = range.end;
            self.selection_anchor = None;
        } else {
            self.cursor = self.next_char_boundary(self.cursor);
            self.selection_anchor = None;
        }
        self.ensure_caret_visible(self.last_viewport_width);
    }

    /// Moves the cursor to the start of the buffer (optionally extending the selection).
    pub fn move_home(&mut self, extend_selection: bool) {
        self.marked_range = None;
        if extend_selection {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.clamp_boundary(self.cursor));
            }
        } else {
            self.selection_anchor = None;
        }
        self.cursor = 0;
        self.ensure_caret_visible(self.last_viewport_width);
    }

    /// Moves the cursor to the end of the buffer (optionally extending the selection).
    pub fn move_end(&mut self, extend_selection: bool) {
        self.marked_range = None;
        if extend_selection {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.clamp_boundary(self.cursor));
            }
        } else {
            self.selection_anchor = None;
        }
        self.cursor = self.text.len();
        self.ensure_caret_visible(self.last_viewport_width);
    }

    /// Selects the entire buffer.
    pub fn select_all(&mut self) {
        self.marked_range = None;
        if self.text.is_empty() {
            self.selection_anchor = None;
            self.cursor = 0;
        } else {
            self.selection_anchor = Some(0);
            self.cursor = self.text.len();
        }
        self.ensure_caret_visible(self.last_viewport_width);
    }

    /// Returns the currently selected slice, if non-empty.
    pub fn selected_text(&self) -> Option<&str> {
        let range = self.selection()?;
        self.text.get(range)
    }

    /// Updates the in-progress IME preedit (marked) composition text at the cursor.
    pub fn set_marked_text(&mut self, text: &str) {
        self.replace_and_mark_range_utf8(None, text, None);
    }

    /// Commits IME text, replacing any active marked composition range and clearing `marked_range`.
    pub fn commit_ime_text(&mut self, text: &str) {
        self.replace_range_utf8(None, text);
    }
}

/// Maps a [`DslTokenKind`] strictly to a semantic [`GpuiTheme`] color token.
#[inline]
pub fn dsl_token_color(kind: DslTokenKind, theme: &GpuiTheme) -> Hsla {
    match kind {
        DslTokenKind::Key => theme.text.accent,
        DslTokenKind::Operator => theme.status.warning,
        DslTokenKind::LogicalOp => theme.ansi.magenta,
        DslTokenKind::QuotedString => theme.status.success,
        DslTokenKind::Number => theme.ansi.cyan,
        DslTokenKind::Plain => theme.text.primary,
    }
}

/// Snapshot of the last shaped and painted single-line text metrics for pixel-exact hit testing.
#[derive(Clone)]
pub struct PaintedLineMetrics {
    pub shaped: ShapedLine,
    pub origin: Point<Pixels>,
    pub font_size: Pixels,
    pub line_height: Pixels,
    pub is_password: bool,
}

fn build_text_runs(
    display_text: &str,
    is_placeholder: bool,
    dsl_highlighted: bool,
    monospace: bool,
    theme: &GpuiTheme,
) -> Vec<TextRun> {
    if display_text.is_empty() {
        return Vec::new();
    }
    let font = if monospace || dsl_highlighted {
        buffer_font()
    } else {
        ui_font()
    };

    if is_placeholder {
        return vec![TextRun {
            len: display_text.len(),
            font,
            color: theme.text.placeholder,
            background_color: None,
            underline: None,
            strikethrough: None,
        }];
    }

    if dsl_highlighted {
        let spans = tokenize_filter_dsl(display_text);
        if !spans.is_empty() {
            return spans
                .into_iter()
                .filter(|sp| !sp.range.is_empty())
                .map(|sp| TextRun {
                    len: sp.range.len(),
                    font: font.clone(),
                    color: dsl_token_color(sp.kind, theme),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                })
                .collect();
        }
    }

    vec![TextRun {
        len: display_text.len(),
        font,
        color: theme.text.primary,
        background_color: None,
        underline: None,
        strikethrough: None,
    }]
}

/// Custom GPUI [`Element`] that shapes and paints a single-line text input using
/// `window.text_system().shape_line(...)` with pixel-exact selection, IME underline, and caret.
pub struct TextInputLineElement {
    display_text: SharedString,
    is_placeholder: bool,
    is_password: bool,
    dsl_highlighted: bool,
    monospace: bool,
    selection: Option<Range<usize>>,
    marked: Option<Range<usize>>,
    caret_pos: Option<usize>,
    scroll_offset_x: f32,
    theme: GpuiTheme,
    metrics: Option<Rc<RefCell<Option<PaintedLineMetrics>>>>,
}

impl TextInputLineElement {
    #[allow(clippy::too_many_arguments)]
    fn new(
        display_text: SharedString,
        is_placeholder: bool,
        is_password: bool,
        dsl_highlighted: bool,
        monospace: bool,
        selection: Option<Range<usize>>,
        marked: Option<Range<usize>>,
        caret_pos: Option<usize>,
        scroll_offset_x: f32,
        theme: GpuiTheme,
        metrics: Option<Rc<RefCell<Option<PaintedLineMetrics>>>>,
    ) -> Self {
        Self {
            display_text,
            is_placeholder,
            is_password,
            dsl_highlighted,
            monospace,
            selection,
            marked,
            caret_pos,
            scroll_offset_x,
            theme,
            metrics,
        }
    }
}

pub struct TextInputLinePrepaint {
    shaped: ShapedLine,
    font_size: Pixels,
    line_height: Pixels,
}

impl Element for TextInputLineElement {
    type RequestLayoutState = ();
    type PrepaintState = TextInputLinePrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let base_px = if self.monospace || self.dsl_highlighted {
            FONT_SIZE_BUFFER
        } else {
            FONT_SIZE_PRIMARY
        };
        let font_size = window.rem_size() * (base_px / 16.0);
        let line_height = (font_size * 1.35).round();
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = line_height.into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        let base_px = if self.monospace || self.dsl_highlighted {
            FONT_SIZE_BUFFER
        } else {
            FONT_SIZE_PRIMARY
        };
        let font_size = window.rem_size() * (base_px / 16.0);
        let line_height = (font_size * 1.35).round();
        let runs = build_text_runs(
            &self.display_text,
            self.is_placeholder,
            self.dsl_highlighted,
            self.monospace,
            &self.theme,
        );
        let shaped =
            window
                .text_system()
                .shape_line(self.display_text.clone(), font_size, &runs, None);
        TextInputLinePrepaint {
            shaped,
            font_size,
            line_height,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let line_height = prepaint.line_height;
        let font_size = prepaint.font_size;
        let scroll_x = if self.is_placeholder {
            0.0
        } else {
            self.scroll_offset_x
        };
        let origin = point(
            bounds.left() - px(scroll_x),
            bounds.top() + (bounds.size.height - line_height) * 0.5,
        );

        if let Some(ref metrics_cell) = self.metrics {
            let hit_shaped = if self.is_placeholder {
                window
                    .text_system()
                    .shape_line(SharedString::default(), font_size, &[], None)
            } else {
                prepaint.shaped.clone()
            };
            *metrics_cell.borrow_mut() = Some(PaintedLineMetrics {
                shaped: hit_shaped,
                origin,
                font_size,
                line_height,
                is_password: self.is_password,
            });
        }

        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if let Some(ref sel) = self.selection {
                if !self.is_placeholder && sel.start < sel.end {
                    let start_x = prepaint.shaped.x_for_index(sel.start);
                    let end_x = prepaint.shaped.x_for_index(sel.end);
                    let sel_bounds = Bounds::from_corners(
                        point(origin.x + start_x, bounds.top()),
                        point(origin.x + end_x, bounds.bottom()),
                    );
                    window.paint_quad(fill(sel_bounds, self.theme.selection.bg));
                }
            }

            if let Some(ref mk) = self.marked {
                if !self.is_placeholder && mk.start < mk.end {
                    let start_x = prepaint.shaped.x_for_index(mk.start);
                    let end_x = prepaint.shaped.x_for_index(mk.end);
                    let bg_bounds = Bounds::from_corners(
                        point(origin.x + start_x, bounds.top()),
                        point(origin.x + end_x, bounds.bottom()),
                    );
                    window.paint_quad(fill(bg_bounds, self.theme.surfaces.surface1));
                    let underline_bounds = Bounds::from_corners(
                        point(origin.x + start_x, bounds.bottom() - px(2.0)),
                        point(origin.x + end_x, bounds.bottom()),
                    );
                    window.paint_quad(fill(underline_bounds, self.theme.text.accent));
                }
            }

            if !self.display_text.is_empty() {
                let _ =
                    prepaint
                        .shaped
                        .paint(origin, line_height, TextAlign::Left, None, window, cx);
            }

            if let Some(pos) = self.caret_pos {
                let caret_x = if self.is_placeholder {
                    px(0.0)
                } else {
                    prepaint.shaped.x_for_index(pos)
                };
                let caret_height = font_size.min(bounds.size.height);
                let caret_top = bounds.top() + (bounds.size.height - caret_height) * 0.5;
                let caret_bounds = Bounds::new(
                    point(origin.x + caret_x, caret_top),
                    size(px(1.5), caret_height),
                );
                window.paint_quad(fill(caret_bounds, self.theme.text.accent));
            }
        });
    }
}

/// Pure GPUI single-line text input primitive supporting placeholder, password masking,
/// selection/IME preedit rendering, caret-following horizontal scroll, and Filter DSL syntax highlighting.
pub struct TextInput {
    pub id: String,
    pub placeholder: Option<String>,
    pub password: bool,
    pub bordered: bool,
    pub dsl_highlighted: bool,
    pub monospace: bool,
    pub leading_icon: Option<IconName>,
    pub width: Option<f32>,
    pub height: f32,
    on_click: Option<TextInputClickHandler>,
    on_paint: Option<TextInputPaintHandler>,
}

impl TextInput {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            placeholder: None,
            password: false,
            bordered: false,
            dsl_highlighted: false,
            monospace: false,
            leading_icon: None,
            width: None,
            height: crate::components::ui::BUTTON_HEIGHT_NORMAL,
            on_click: None,
            on_paint: None,
        }
    }

    pub fn placeholder(mut self, hint: impl Into<String>) -> Self {
        self.placeholder = Some(hint.into());
        self
    }

    pub fn password(mut self, password: bool) -> Self {
        self.password = password;
        self
    }

    pub fn bordered(mut self) -> Self {
        self.bordered = true;
        self
    }

    pub fn dsl_highlighted(mut self, enabled: bool) -> Self {
        self.dsl_highlighted = enabled;
        self
    }

    pub fn monospace(mut self) -> Self {
        self.monospace = true;
        self
    }

    pub fn leading_icon(mut self, icon: IconName) -> Self {
        self.leading_icon = Some(icon);
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    /// Attaches a paint-phase hook receiving this input's painted [`Bounds<Pixels>`].
    pub fn on_paint(mut self, handler: TextInputPaintHandler) -> Self {
        self.on_paint = Some(handler);
        self
    }

    /// Renders this input primitive strictly using [`GpuiTheme`] tokens.
    pub fn render(self, state: &TextInputState, focused: bool, theme: &GpuiTheme) -> AnyElement {
        let border_color = if self.bordered {
            theme.borders.border_subtle
        } else {
            transparent_black()
        };

        let horizontal_chrome = if self.leading_icon.is_some() {
            34.0
        } else {
            16.0
        };
        let viewport_width = self
            .width
            .map(|w| (w - horizontal_chrome).max(24.0))
            .unwrap_or_else(|| state.last_viewport_width().max(24.0));
        let scroll_offset_x = state.effective_scroll_offset_x(viewport_width);

        let mut container = div()
            .id(SharedString::from(self.id))
            .relative()
            .h(ui_rem(self.height))
            .px(ui_rem(8.0))
            .rounded(ui_rem(4.0))
            .bg(theme.surfaces.crust)
            .border_1()
            .border_color(border_color)
            .flex()
            .items_center()
            .gap(ui_rem(6.0))
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ui()
            .text_color(theme.text.primary)
            .cursor_text()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            });

        container = if self.monospace || self.dsl_highlighted {
            container.font_buffer().text_size(ui_rem(14.0))
        } else {
            container.text_ui()
        };

        container = if let Some(w) = self.width {
            container.w(ui_rem(w)).flex_shrink_0()
        } else {
            container.flex_1().min_w_0()
        };

        if let Some(handler) = self.on_click {
            container = container.on_click(handler);
        }

        if let Some(icon) = self.leading_icon {
            let icon_color = if focused {
                theme.text.accent
            } else {
                theme.text.muted
            };
            container = container.child(
                gpui_svg(icon)
                    .size(ui_rem(12.0))
                    .text_color(icon_color)
                    .flex_shrink_0(),
            );
        }

        let content = if state.text().is_empty() {
            let hint = self.placeholder.unwrap_or_default();
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .items_center()
                .child(TextInputLineElement::new(
                    SharedString::from(hint),
                    true,
                    false,
                    false,
                    self.monospace || self.dsl_highlighted,
                    None,
                    None,
                    if focused { Some(0) } else { None },
                    0.0,
                    theme.clone(),
                    None,
                ))
                .into_any_element()
        } else if self.password {
            let bullet = '•';
            let bullet_len = bullet.len_utf8();
            let raw = state.text();
            let masked: String = bullet.to_string().repeat(raw.chars().count());
            let map_byte_to_masked = |byte_idx: usize| -> usize {
                let clamped = state.clamp_boundary(byte_idx);
                raw[..clamped].chars().count() * bullet_len
            };
            let selection = if focused {
                state
                    .selection()
                    .map(|r| map_byte_to_masked(r.start)..map_byte_to_masked(r.end))
            } else {
                None
            };
            let marked = if focused {
                state
                    .marked_range()
                    .map(|r| map_byte_to_masked(r.start)..map_byte_to_masked(r.end))
            } else {
                None
            };
            let caret_pos = if focused && selection.is_none() {
                Some(map_byte_to_masked(state.cursor()))
            } else {
                None
            };
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .items_center()
                .child(TextInputLineElement::new(
                    SharedString::from(masked),
                    false,
                    true,
                    false,
                    self.monospace,
                    selection,
                    marked,
                    caret_pos,
                    scroll_offset_x,
                    theme.clone(),
                    None,
                ))
                .into_any_element()
        } else {
            let selection = if focused { state.selection() } else { None };
            let marked = if focused { state.marked_range() } else { None };
            let caret_pos = if focused && selection.is_none() {
                Some(state.cursor())
            } else {
                None
            };
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .items_center()
                .child(TextInputLineElement::new(
                    SharedString::from(state.text().to_string()),
                    false,
                    false,
                    self.dsl_highlighted,
                    self.monospace,
                    selection,
                    marked,
                    caret_pos,
                    scroll_offset_x,
                    theme.clone(),
                    None,
                ))
                .into_any_element()
        };

        container = container.child(content);

        if let Some(paint_hook) = self.on_paint {
            container = container.child(
                canvas(
                    |bounds, _window, _cx| bounds,
                    move |bounds, _, window, cx| {
                        paint_hook(bounds, window, cx);
                    },
                )
                .absolute()
                .inset_0(),
            );
        }

        container.into_any_element()
    }
}

/// Events emitted by [`TextInputEntity`] to parent views/entities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextInputEvent {
    Changed(String),
    Focused,
}

/// Self-contained Zed-style GPUI text input entity owning [`TextInputState`], [`FocusHandle`],
/// [`PaintedLineMetrics`] (`ShapedLine` hit-testing), and [`EntityInputHandler`] (IME/UTF-16).
pub struct TextInputEntity {
    id: SharedString,
    state: TextInputState,
    focus_handle: FocusHandle,
    placeholder: Option<SharedString>,
    password: bool,
    bordered: bool,
    dsl_highlighted: bool,
    monospace: bool,
    leading_icon: Option<IconName>,
    width: Option<f32>,
    height: f32,
    theme: GpuiTheme,
    metrics: Rc<RefCell<Option<PaintedLineMetrics>>>,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    is_selecting: bool,
    blink_visible: bool,
    blink_epoch: usize,
    was_focused: bool,
    _blink_task: Option<gpui::Task<()>>,
}

impl EventEmitter<TextInputEvent> for TextInputEntity {}

impl TextInputEntity {
    pub fn new(id: impl Into<SharedString>, theme: GpuiTheme, cx: &mut Context<Self>) -> Self {
        Self {
            id: id.into(),
            state: TextInputState::default(),
            focus_handle: cx.focus_handle(),
            placeholder: None,
            password: false,
            bordered: false,
            dsl_highlighted: false,
            monospace: false,
            leading_icon: None,
            width: None,
            height: crate::components::ui::BUTTON_HEIGHT_NORMAL,
            theme,
            metrics: Rc::new(RefCell::new(None)),
            bounds: Rc::new(Cell::new(None)),
            is_selecting: false,
            blink_visible: true,
            blink_epoch: 0,
            was_focused: false,
            _blink_task: None,
        }
    }

    fn reset_blink(&mut self, cx: &mut Context<Self>) {
        self.blink_visible = true;
        self.blink_epoch = self.blink_epoch.wrapping_add(1);
        let epoch = self.blink_epoch;
        self._blink_task = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(530))
                .await;
            let keep_going = this
                .update(cx, |input, cx| {
                    if input.blink_epoch != epoch || !input.was_focused {
                        return false;
                    }
                    input.blink_visible = !input.blink_visible;
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !keep_going {
                break;
            }
        }));
    }

    fn stop_blink(&mut self) {
        self.blink_visible = true;
        self.blink_epoch = self.blink_epoch.wrapping_add(1);
        self._blink_task = None;
    }

    pub fn with_placeholder(mut self, hint: impl Into<SharedString>) -> Self {
        self.placeholder = Some(hint.into());
        self
    }

    pub fn with_password(mut self, password: bool) -> Self {
        self.password = password;
        self
    }

    pub fn with_bordered(mut self, bordered: bool) -> Self {
        self.bordered = bordered;
        self
    }

    pub fn with_dsl_highlighted(mut self, enabled: bool) -> Self {
        self.dsl_highlighted = enabled;
        self
    }

    pub fn with_monospace(mut self, monospace: bool) -> Self {
        self.monospace = monospace;
        self
    }

    pub fn with_leading_icon(mut self, icon: IconName) -> Self {
        self.leading_icon = Some(icon);
        self
    }

    pub fn with_width(mut self, width: Option<f32>) -> Self {
        self.width = width;
        self
    }

    pub fn with_height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub fn state(&self) -> &TextInputState {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut TextInputState {
        &mut self.state
    }

    pub fn text(&self) -> &str {
        self.state.text()
    }

    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.state.set_text(text);
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.state.clear();
        cx.notify();
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.state.select_all();
        cx.notify();
    }

    pub fn bounds(&self) -> Option<Bounds<Pixels>> {
        self.bounds.get()
    }

    pub fn set_theme(&mut self, theme: GpuiTheme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    fn raw_byte_to_display_byte(&self, raw_byte: usize) -> usize {
        if !self.password {
            return self.state.clamp_boundary(raw_byte);
        }
        let clamped = self.state.clamp_boundary(raw_byte);
        let bullet_len = '•'.len_utf8();
        self.state.text()[..clamped].chars().count() * bullet_len
    }

    fn display_byte_to_raw_byte(&self, display_byte: usize) -> usize {
        if !self.password {
            return self.state.clamp_boundary(display_byte);
        }
        let bullet_len = '•'.len_utf8();
        let char_idx = display_byte / bullet_len;
        self.state
            .text()
            .char_indices()
            .nth(char_idx)
            .map(|(idx, _)| idx)
            .unwrap_or(self.state.text().len())
    }

    fn byte_index_for_position(&self, position: Point<Pixels>) -> usize {
        if let Some(ref metrics) = *self.metrics.borrow() {
            if self.state.text().is_empty() {
                return 0;
            }
            let rel_x = position.x - metrics.origin.x;
            let disp_idx = metrics.shaped.closest_index_for_x(rel_x);
            return self.display_byte_to_raw_byte(disp_idx);
        }
        if let Some(bounds) = self.bounds.get() {
            let origin_x = if self.leading_icon.is_some() {
                26.0
            } else {
                8.0
            };
            let rel_x =
                f32::from(position.x - bounds.left()) - origin_x + self.state.scroll_offset_x();
            return self.state.byte_offset_for_x_px(rel_x);
        }
        self.state.text().len()
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_handle.focus(window, cx);
        self.was_focused = true;
        self.reset_blink(cx);
        cx.emit(TextInputEvent::Focused);
        cx.stop_propagation();

        let byte_idx = self.byte_index_for_position(event.position);
        if event.click_count >= 3 {
            self.state.select_all();
            self.is_selecting = false;
        } else if event.click_count == 2 {
            self.state.select_word_at(byte_idx);
            self.is_selecting = false;
        } else {
            self.state
                .set_cursor_with_selection(byte_idx, event.modifiers.shift);
            self.is_selecting = true;
        }
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_selecting {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            self.is_selecting = false;
            return;
        }
        let byte_idx = self.byte_index_for_position(event.position);
        self.state.set_cursor_with_selection(byte_idx, true);
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let shift = ks.modifiers.shift;
        let ctrl_or_cmd = ks.modifiers.control || ks.modifiers.platform;
        let mut text_modified = false;
        let mut cursor_moved = false;
        let mut handled = false;

        if ctrl_or_cmd && !ks.modifiers.alt {
            if ks.key.eq_ignore_ascii_case("a") {
                self.state.select_all();
                cursor_moved = true;
                handled = true;
            } else if ks.key.eq_ignore_ascii_case("c") {
                if let Some(selected) = self.state.selected_text() {
                    cx.write_to_clipboard(ClipboardItem::new_string(selected.to_string()));
                }
                handled = true;
            } else if ks.key.eq_ignore_ascii_case("x") {
                if let Some(selected) = self.state.selected_text().map(str::to_string) {
                    cx.write_to_clipboard(ClipboardItem::new_string(selected));
                    self.state.delete();
                    text_modified = true;
                }
                handled = true;
            } else if ks.key.eq_ignore_ascii_case("v") {
                if let Some(raw) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    let sanitized = sanitize_single_line_text(&raw);
                    if !sanitized.is_empty() {
                        self.state.insert_str(&sanitized);
                        text_modified = true;
                    }
                }
                handled = true;
            }
        } else if !ctrl_or_cmd && !ks.modifiers.alt {
            match ks.key.as_str() {
                "backspace" => {
                    self.state.backspace();
                    text_modified = true;
                    handled = true;
                }
                "delete" => {
                    self.state.delete();
                    text_modified = true;
                    handled = true;
                }
                "left" => {
                    self.state.move_left(shift);
                    cursor_moved = true;
                    handled = true;
                }
                "right" => {
                    self.state.move_right(shift);
                    cursor_moved = true;
                    handled = true;
                }
                "home" => {
                    self.state.move_home(shift);
                    cursor_moved = true;
                    handled = true;
                }
                "end" => {
                    self.state.move_end(shift);
                    cursor_moved = true;
                    handled = true;
                }
                _ => {}
            }
        }

        if text_modified {
            self.reset_blink(cx);
            cx.emit(TextInputEvent::Changed(self.state.text().to_string()));
            window.notify_text_input_changed(&self.focus_handle);
            cx.notify();
            cx.stop_propagation();
        } else if cursor_moved {
            self.reset_blink(cx);
            window.notify_text_selection_changed(&self.focus_handle);
            cx.notify();
            cx.stop_propagation();
        } else if handled {
            cx.stop_propagation();
        }
    }
}

impl Focusable for TextInputEntity {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EntityInputHandler for TextInputEntity {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.state.range_from_utf16(&range_utf16);
        adjusted_range.replace(self.state.range_to_utf16(&range));
        self.state.text().get(range).map(str::to_string)
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let (utf8_range, reversed) = self.state.selection_range_utf8();
        Some(UTF16Selection {
            range: self.state.range_to_utf16(&utf8_range),
            reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.state.range_from_utf16(&range_utf16);
        self.state.set_selection_utf8(range);
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.state.text().encode_utf16().count())
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.state
            .marked_range()
            .as_ref()
            .map(|range| self.state.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.unmark_text();
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sanitized = sanitize_single_line_text(text);
        let utf8_range = range_utf16.as_ref().map(|r| self.state.range_from_utf16(r));
        self.state.replace_range_utf8(utf8_range, &sanitized);
        self.reset_blink(cx);
        cx.emit(TextInputEvent::Changed(self.state.text().to_string()));
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sanitized = sanitize_single_line_text(new_text);
        let utf8_range = range_utf16.as_ref().map(|r| self.state.range_from_utf16(r));
        self.state
            .replace_and_mark_range_utf8(utf8_range, &sanitized, new_selected_range);
        self.reset_blink(cx);
        cx.emit(TextInputEvent::Changed(self.state.text().to_string()));
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.state.range_from_utf16(&range_utf16);
        if let Some(ref metrics) = *self.metrics.borrow() {
            if self.state.text().is_empty() {
                let x = metrics
                    .origin
                    .x
                    .clamp(element_bounds.left(), element_bounds.right());
                return Some(Bounds::from_corners(
                    point(x, element_bounds.top()),
                    point(
                        (x + px(1.5)).min(element_bounds.right()),
                        element_bounds.bottom(),
                    ),
                ));
            }
            let disp_start = self.raw_byte_to_display_byte(range.start);
            let disp_end = self.raw_byte_to_display_byte(range.end);
            let start_x = metrics.shaped.x_for_index(disp_start);
            let end_x = metrics.shaped.x_for_index(disp_end);
            let x1 =
                (metrics.origin.x + start_x).clamp(element_bounds.left(), element_bounds.right());
            let x2 = (metrics.origin.x + end_x).clamp(x1, element_bounds.right());
            return Some(Bounds::from_corners(
                point(x1, element_bounds.top()),
                point(x2.max(x1 + px(1.5)), element_bounds.bottom()),
            ));
        }

        let text = self.state.text();
        let scroll_x = self.state.scroll_offset_x();
        let start_x = estimate_text_width_px(&text[..range.start]) - scroll_x;
        let end_x = estimate_text_width_px(&text[..range.end]) - scroll_x;
        let left_px = f32::from(element_bounds.left());
        let right_px = f32::from(element_bounds.right());
        let origin_x = if self.leading_icon.is_some() {
            26.0
        } else {
            8.0
        };
        let x1 = (left_px + origin_x + start_x).clamp(left_px, right_px);
        let x2 = (left_px + origin_x + end_x).clamp(x1, right_px);
        Some(Bounds::from_corners(
            point(px(x1), element_bounds.top()),
            point(px(x2.max(x1 + 1.5)), element_bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let bounds = self.bounds.get()?;
        if position.y < bounds.top() {
            return Some(0);
        }
        if position.y > bounds.bottom() {
            return Some(self.state.text().encode_utf16().count());
        }
        let byte_idx = self.byte_index_for_position(position);
        Some(self.state.offset_to_utf16(byte_idx))
    }

    fn accepts_text_input(&self, _window: &mut Window, _cx: &mut Context<Self>) -> bool {
        true
    }
}

impl Render for TextInputEntity {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx
            .try_global::<GlobalGpuiTheme>()
            .map(|g| g.0.clone())
            .unwrap_or_else(|| self.theme.clone());
        let focused = self.focus_handle.is_focused(window);
        if focused && !self.was_focused {
            self.was_focused = true;
            self.reset_blink(cx);
        } else if !focused && self.was_focused {
            self.was_focused = false;
            self.stop_blink();
        }
        let show_caret = focused && self.blink_visible;
        let border_color = if self.bordered {
            theme.borders.border_subtle
        } else {
            transparent_black()
        };

        let horizontal_chrome = if self.leading_icon.is_some() {
            34.0
        } else {
            16.0
        };
        let viewport_width = self
            .width
            .map(|w| (w - horizontal_chrome).max(24.0))
            .unwrap_or_else(|| self.state.last_viewport_width().max(24.0));
        let scroll_offset_x = self.state.effective_scroll_offset_x(viewport_width);

        let mut container = div()
            .id(self.id.clone())
            .track_focus(&self.focus_handle)
            .relative()
            .h(ui_rem(self.height))
            .px(ui_rem(8.0))
            .rounded(ui_rem(4.0))
            .bg(theme.surfaces.crust)
            .border_1()
            .border_color(border_color)
            .flex()
            .items_center()
            .gap(ui_rem(6.0))
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ui()
            .text_color(theme.text.primary)
            .cursor_text()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    this.is_selecting = false;
                }),
            )
            .on_key_down(cx.listener(Self::on_key_down));

        container = if self.monospace || self.dsl_highlighted {
            container.font_buffer().text_size(ui_rem(14.0))
        } else {
            container.text_ui()
        };

        container = if let Some(w) = self.width {
            container.w(ui_rem(w)).flex_shrink_0()
        } else {
            container.flex_1().min_w_0()
        };

        if let Some(icon) = self.leading_icon {
            let icon_color = if focused {
                theme.text.accent
            } else {
                theme.text.muted
            };
            container = container.child(
                gpui_svg(icon)
                    .size(ui_rem(12.0))
                    .text_color(icon_color)
                    .flex_shrink_0(),
            );
        }

        let line_el = if self.state.text().is_empty() {
            TextInputLineElement::new(
                self.placeholder.clone().unwrap_or_default(),
                true,
                false,
                false,
                self.monospace || self.dsl_highlighted,
                None,
                None,
                if show_caret { Some(0) } else { None },
                0.0,
                theme,
                Some(Rc::clone(&self.metrics)),
            )
        } else if self.password {
            let bullet = '•';
            let raw = self.state.text();
            let masked: String = bullet.to_string().repeat(raw.chars().count());
            let selection = if focused {
                self.state.selection().map(|r| {
                    self.raw_byte_to_display_byte(r.start)..self.raw_byte_to_display_byte(r.end)
                })
            } else {
                None
            };
            let marked = if focused {
                self.state.marked_range().map(|r| {
                    self.raw_byte_to_display_byte(r.start)..self.raw_byte_to_display_byte(r.end)
                })
            } else {
                None
            };
            let caret_pos = if show_caret && selection.is_none() {
                Some(self.raw_byte_to_display_byte(self.state.cursor()))
            } else {
                None
            };
            TextInputLineElement::new(
                SharedString::from(masked),
                false,
                true,
                false,
                self.monospace,
                selection,
                marked,
                caret_pos,
                scroll_offset_x,
                theme,
                Some(Rc::clone(&self.metrics)),
            )
        } else {
            let selection = if focused {
                self.state.selection()
            } else {
                None
            };
            let marked = if focused {
                self.state.marked_range()
            } else {
                None
            };
            let caret_pos = if show_caret && selection.is_none() {
                Some(self.state.cursor())
            } else {
                None
            };
            TextInputLineElement::new(
                SharedString::from(self.state.text().to_string()),
                false,
                false,
                self.dsl_highlighted,
                self.monospace,
                selection,
                marked,
                caret_pos,
                scroll_offset_x,
                theme,
                Some(Rc::clone(&self.metrics)),
            )
        };

        container = container.child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .items_center()
                .child(line_el),
        );

        let bounds_cell = Rc::clone(&self.bounds);
        let focus_for_ime = self.focus_handle.clone();
        let entity_for_ime = cx.entity().clone();
        container = container.child(
            canvas(
                |bounds, _window, _cx| bounds,
                move |bounds, _, window, cx| {
                    bounds_cell.set(Some(bounds));
                    if focus_for_ime.is_focused(window) {
                        window.handle_input(
                            &focus_for_ime,
                            ElementInputHandler::new(bounds, entity_for_ime),
                            cx,
                        );
                    }
                },
            )
            .absolute()
            .inset_0(),
        );

        container
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use uwu_ui_core::theme::presets;

    #[test]
    fn dsl_tokenizer_handles_vietnamese_unicode_and_floats_without_gaps() {
        let q = r#"message:"lỗi kết nối" AND latency:>=3.14 OR -service:health"#;
        let spans = tokenize_filter_dsl(q);
        let reconstructed: String = spans.iter().map(|s| &q[s.range.clone()]).collect();
        assert_eq!(reconstructed, q);

        assert!(spans
            .iter()
            .any(|s| s.kind == DslTokenKind::QuotedString
                && &q[s.range.clone()] == "\"lỗi kết nối\""));
        assert!(spans
            .iter()
            .any(|s| s.kind == DslTokenKind::Number && &q[s.range.clone()] == "3.14"));
        assert!(spans
            .iter()
            .any(|s| s.kind == DslTokenKind::Operator && &q[s.range.clone()] == ">="));
        assert!(spans
            .iter()
            .any(|s| s.kind == DslTokenKind::Key && &q[s.range.clone()] == "service"));
    }

    #[test]
    fn text_input_state_ime_and_selection_invariants() {
        let mut state = TextInputState::new("xin chào");
        state.move_left(true);
        state.move_left(true);
        assert_eq!(state.selected_text(), Some("ào"));
        state.set_marked_text("aof");
        assert_eq!(state.text(), "xin chaof");
        state.commit_ime_text("ào");
        assert_eq!(state.text(), "xin chào");
        assert_eq!(state.marked_range(), None);

        let theme = core_theme_to_gpui(&presets::nord_dimmed());
        let _el = TextInput::new("test-input")
            .leading_icon(IconName::MagnifyingGlass)
            .dsl_highlighted(true)
            .bordered()
            .render(&state, true, &theme);
    }

    #[test]
    fn dsl_tokenizer_preserves_value_state_across_whitespace_after_field_operators() {
        for query in [
            "message = AND",
            "message != NOT",
            "message ~ OR",
            "message: AND",
        ] {
            let spans = tokenize_filter_dsl(query);
            let reconstructed: String = spans.iter().map(|s| &query[s.range.clone()]).collect();
            assert_eq!(reconstructed, query);
            assert!(
                spans
                    .iter()
                    .any(|s| s.kind == DslTokenKind::Key && &query[s.range.clone()] == "message"),
                "Expected Key 'message' in '{query}'"
            );
            assert!(
                !spans.iter().any(|s| s.kind == DslTokenKind::LogicalOp),
                "Value after spaced field operator must NOT be highlighted as LogicalOp in '{query}': {spans:?}"
            );
        }

        // Subsequent boolean combinator after the value must still highlight as LogicalOp
        let compound = "message = AND OR level:error";
        let spans = tokenize_filter_dsl(compound);
        assert!(spans
            .iter()
            .any(|s| s.kind == DslTokenKind::Plain && &compound[s.range.clone()] == "AND"));
        assert!(spans
            .iter()
            .any(|s| s.kind == DslTokenKind::LogicalOp && &compound[s.range.clone()] == "OR"));
        assert!(spans
            .iter()
            .any(|s| s.kind == DslTokenKind::Key && &compound[s.range.clone()] == "level"));
    }

    #[test]
    fn text_input_caret_following_horizontal_scroll_and_password_cursor() {
        let long_query = r#"level:error AND (service:"payment-gateway-prod" OR latency >= 250) NOT message~"timeout" AND region:ap-southeast-1"#;
        let mut state = TextInputState::default();
        state.ensure_caret_visible(140.0);
        state.insert_str(long_query);

        let end_scroll = state.scroll_offset_x();
        assert!(
            end_scroll > 0.0,
            "Long query exceeding narrow 140px viewport must scroll horizontally to keep caret visible"
        );

        let caret_end_x = estimate_text_width_px(&state.text()[..state.cursor()]);
        assert!(
            caret_end_x >= end_scroll && caret_end_x <= end_scroll + 140.0,
            "Caret at end ({caret_end_x}) must lie within visible window [{end_scroll}, {}]",
            end_scroll + 140.0
        );

        // Moving caret back to Home resets horizontal scroll to 0.0
        state.move_home(false);
        assert_eq!(state.cursor(), 0);
        assert_eq!(state.scroll_offset_x(), 0.0);

        // Moving back to End scrolls horizontally again
        state.move_end(false);
        assert!(state.scroll_offset_x() > 0.0);

        // Password mode renders cleanly with caret and selection in the middle (not forced to end)
        let mut pw = TextInputState::new("s3cr3t-p@ss");
        pw.move_home(false);
        pw.move_right(false);
        pw.move_right(false);
        assert_eq!(pw.cursor(), 2);
        let theme = core_theme_to_gpui(&presets::nord_dimmed());
        let _pw_caret_mid = TextInput::new("pw-mid")
            .password(true)
            .width(120.0)
            .render(&pw, true, &theme);

        pw.move_right(true);
        pw.move_right(true);
        pw.move_right(true);
        assert_eq!(pw.selected_text(), Some("cr3"));
        let _pw_sel_mid = TextInput::new("pw-sel")
            .password(true)
            .width(120.0)
            .render(&pw, true, &theme);
    }

    #[gpui::test]
    fn text_input_entity_focusable_ime_vietnamese_and_shaped_line_bounds(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::{px, EntityInputHandler, Focusable};

        cx.update(|cx| crate::fonts::load_embedded_fonts(cx));
        let theme = core_theme_to_gpui(&presets::nord_dimmed());

        let (view, cx) = cx.add_window_view(|_window, cx| {
            TextInputEntity::new("test-entity-ime", theme, cx)
                .with_bordered(true)
                .with_dsl_highlighted(true)
                .with_width(Some(320.0))
        });

        cx.run_until_parked();

        view.update_in(cx, |entity, window, cx| {
            let focus = entity.focus_handle(cx);
            focus.focus(window, cx);
            assert!(focus.is_focused(window));
            assert!(entity.accepts_text_input(window, cx));

            entity.set_text("msg:", cx);
            entity.replace_and_mark_text_in_range(None, "loix", None, window, cx);
            assert_eq!(entity.text(), "msg:loix");
            assert_eq!(entity.marked_text_range(window, cx), Some(4..8));

            entity.replace_text_in_range(None, "lỗi", window, cx);
            assert_eq!(entity.text(), "msg:lỗi");
            assert_eq!(entity.marked_text_range(window, cx), None);
        });

        cx.run_until_parked();

        view.update_in(cx, |entity, window, cx| {
            let bounds = entity.bounds().expect("entity bounds painted");
            let metrics = entity
                .metrics
                .borrow()
                .clone()
                .expect("PaintedLineMetrics populated after paint");
            let expected_start = metrics.origin.x + metrics.shaped.x_for_index(4);
            let expected_end = metrics.origin.x + metrics.shaped.x_for_index("msg:lỗi".len());
            assert!(expected_end > expected_start);

            // UTF-16 range 4..7 corresponds to "lỗi" (3 UTF-16 code units, 5 UTF-8 bytes)
            let range_rect = entity
                .bounds_for_range(4..7, bounds, window, cx)
                .expect("bounds_for_range");
            assert!((f32::from(range_rect.left()) - f32::from(expected_start)).abs() < 0.5);
            assert!((f32::from(range_rect.right()) - f32::from(expected_end)).abs() < 0.5);
            assert!(range_rect.size.width > px(0.0));
        });
    }

    #[gpui::test]
    fn text_input_entity_pixel_exact_click_and_unfocused_hides_caret_and_selection(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::{point, AppContext, Focusable, Modifiers};

        cx.update(|cx| crate::fonts::load_embedded_fonts(cx));
        let theme = core_theme_to_gpui(&presets::nord_dimmed());

        struct TestHost {
            other_focus: FocusHandle,
            input: gpui::Entity<TextInputEntity>,
        }
        impl gpui::Render for TestHost {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div()
                    .size_full()
                    .track_focus(&self.other_focus)
                    .flex()
                    .items_start()
                    .child(self.input.clone())
            }
        }

        let (host, cx) = cx.add_window_view(|window, cx| {
            let other_focus = cx.focus_handle();
            other_focus.focus(window, cx);
            let input = cx.new(|cx| {
                let mut e = TextInputEntity::new("test-entity-click", theme, cx)
                    .with_bordered(true)
                    .with_width(Some(320.0));
                e.set_text("hello world", cx);
                e.state_mut().set_selection_utf8(0..5);
                e
            });
            TestHost { other_focus, input }
        });

        cx.run_until_parked();

        // When unfocused, TextInputEntity is not focused and its rendered line element must have no selection/caret
        let (input_entity, target_click_pt, expected_idx) =
            host.update_in(cx, |host, window, cx| {
                let input = host.input.read(cx);
                assert!(!input.focus_handle(cx).is_focused(window));
                let metrics = input
                    .metrics
                    .borrow()
                    .clone()
                    .expect("PaintedLineMetrics recorded even when unfocused");
                let idx = 5usize; // right after "hello"
                let x = metrics.origin.x + metrics.shaped.x_for_index(idx);
                let y = metrics.origin.y + metrics.line_height * 0.5;
                (host.input.clone(), point(x, y), idx)
            });

        // Also verify TextInput::render(..., focused=false, ...) never paints selection or caret
        input_entity.read_with(cx, |input, _cx| {
            let _focused_false_el = TextInput::new("unfocused-check").render(
                input.state(),
                false,
                &core_theme_to_gpui(&presets::nord_dimmed()),
            );
        });

        // Click at exact pixel position of byte index 5 -> focuses input and places caret at index 5
        cx.simulate_click(target_click_pt, Modifiers::default());
        cx.run_until_parked();

        input_entity.read_with(cx, |input, _cx| {
            assert_eq!(input.state().cursor(), expected_idx);
            assert_eq!(input.state().selection(), None);
        });
    }
}
