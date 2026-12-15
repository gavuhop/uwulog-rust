//! Pure GPUI TextInput primitive with UTF-8/IME-safe editing & Filter DSL syntax highlighting.

use crate::theme::{ui_rem, GpuiTheme, StyledTypography};
use gpui::{
    canvas, div, px, transparent_black, AnyElement, App, Bounds, ClickEvent, Hsla,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, SharedString,
    StatefulInteractiveElement, Styled, Window,
};
use std::ops::Range;
use uwu_icons::{gpui_svg, IconName};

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

fn render_caret(theme: &GpuiTheme) -> AnyElement {
    div()
        .flex_shrink_0()
        .w(px(1.5))
        .h(ui_rem(14.0))
        .bg(theme.text.accent)
        .into_any_element()
}

fn render_styled_runs(
    text: &str,
    spans: &[DslHighlightSpan],
    selection: Option<Range<usize>>,
    marked: Option<Range<usize>>,
    caret_pos: Option<usize>,
    scroll_offset_x: f32,
    theme: &GpuiTheme,
) -> AnyElement {
    let mut boundaries = vec![0usize, text.len()];
    for sp in spans {
        if text.is_char_boundary(sp.range.start) {
            boundaries.push(sp.range.start);
        }
        if text.is_char_boundary(sp.range.end) {
            boundaries.push(sp.range.end);
        }
    }
    if let Some(ref sel) = selection {
        if text.is_char_boundary(sel.start) {
            boundaries.push(sel.start);
        }
        if text.is_char_boundary(sel.end) {
            boundaries.push(sel.end);
        }
    }
    if let Some(ref mk) = marked {
        if text.is_char_boundary(mk.start) {
            boundaries.push(mk.start);
        }
        if text.is_char_boundary(mk.end) {
            boundaries.push(mk.end);
        }
    }
    if let Some(pos) = caret_pos {
        if text.is_char_boundary(pos) {
            boundaries.push(pos);
        }
    }
    boundaries.sort_unstable();
    boundaries.dedup();

    let mut strip = div()
        .flex_shrink_0()
        .whitespace_nowrap()
        .flex()
        .items_center();

    if scroll_offset_x > 0.0 {
        strip = strip.ml(px(-scroll_offset_x));
    }

    if caret_pos == Some(0) {
        strip = strip.child(render_caret(theme));
    }

    for window in boundaries.windows(2) {
        let start = window[0];
        let end = window[1];
        if start >= end {
            continue;
        }
        let Some(slice) = text.get(start..end) else {
            continue;
        };

        let token_kind = spans
            .iter()
            .find(|sp| sp.range.start <= start && end <= sp.range.end)
            .map(|sp| sp.kind)
            .unwrap_or(DslTokenKind::Plain);
        let fg = dsl_token_color(token_kind, theme);

        let in_selection = selection
            .as_ref()
            .is_some_and(|sel| sel.start <= start && end <= sel.end);
        let in_marked = marked
            .as_ref()
            .is_some_and(|mk| mk.start <= start && end <= mk.end);

        let mut seg = div()
            .flex_shrink_0()
            .whitespace_nowrap()
            .text_color(fg)
            .child(slice.to_string());

        if in_selection {
            seg = seg.bg(theme.selection.bg);
        } else if in_marked {
            seg = seg
                .bg(theme.surfaces.surface1)
                .border_b_1()
                .border_color(theme.text.accent);
        }

        strip = strip.child(seg);

        if caret_pos == Some(end) {
            strip = strip.child(render_caret(theme));
        }
    }

    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .flex()
        .items_center()
        .child(strip)
        .into_any_element()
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
        let border_color = if focused {
            theme.borders.border_focused
        } else if self.bordered {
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
            let mut empty_row = div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .flex()
                .items_center();
            if focused {
                empty_row = empty_row.child(render_caret(theme));
            }
            if let Some(hint) = self.placeholder {
                empty_row = empty_row.child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(theme.text.placeholder)
                        .child(hint),
                );
            }
            empty_row.into_any_element()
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
            let spans = [DslHighlightSpan {
                range: 0..masked.len(),
                kind: DslTokenKind::Plain,
            }];
            render_styled_runs(
                &masked,
                &spans,
                selection,
                marked,
                caret_pos,
                scroll_offset_x,
                theme,
            )
        } else {
            let spans = if self.dsl_highlighted {
                tokenize_filter_dsl(state.text())
            } else {
                vec![DslHighlightSpan {
                    range: 0..state.text().len(),
                    kind: DslTokenKind::Plain,
                }]
            };
            let selection = if focused { state.selection() } else { None };
            let marked = if focused { state.marked_range() } else { None };
            let caret_pos = if focused && selection.is_none() {
                Some(state.cursor())
            } else {
                None
            };
            render_styled_runs(
                state.text(),
                &spans,
                selection,
                marked,
                caret_pos,
                scroll_offset_x,
                theme,
            )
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
}
