//! Multiline composer input for GPUI 0.2.2.
//!
//! GPUI 0.2.2 has no built-in text input, so this module implements the one
//! custom element the chat app needs: UTF-8 storage with UTF-16 IME offsets,
//! grapheme-aware movement, selection, clipboard actions, and a 1–3 line
//! auto-growing layout. `Enter` submits; `Shift+Enter` inserts a newline.

use std::ops::Range;
use std::sync::Arc;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, FocusHandle, Focusable, GlobalElementId, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, SharedString, Style,
    TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine, actions, div, fill,
    point, prelude::*, px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation;

use openui_gpui_ui::ActiveTheme;

actions!(
    openui_composer,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        MoveUp,
        MoveDown,
        Paste,
        Cut,
        Copy,
        Submit,
        InsertNewline
    ]
);

/// Called when the composer submits, with the trimmed text.
type SubmitHandler = Arc<dyn Fn(String, &mut Window, &mut App) + 'static>;

/// One logical line after soft wrapping: the shaped line plus where it starts.
struct LaidOutLine {
    wrapped: WrappedLine,
    /// Byte offset of this logical line in the displayed source text.
    text_start: usize,
    /// First visual row of this logical line in the content space.
    row_start: usize,
    /// Number of visual rows (soft wraps + 1).
    rows: usize,
}

/// A retained multiline composer input.
pub struct ComposerInput {
    focus_handle: FocusHandle,
    content: String,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_bounds: Option<Bounds<Pixels>>,
    last_lines: Vec<LaidOutLine>,
    /// First visual row shown by the three-row multiline window.
    visible_start: usize,
    /// Text width measured on the last paint, used to count wrapped rows during
    /// the next layout pass.
    wrap_width: Option<Pixels>,
    line_height: Pixels,
    scroll_x: Pixels,
    is_selecting: bool,
    on_submit: Option<SubmitHandler>,
    secure: bool,
    single_line: bool,
    id: SharedString,
}

impl ComposerInput {
    /// Creates an empty input.
    pub fn new(cx: &mut Context<'_, Self>, placeholder: impl Into<SharedString>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            content: String::new(),
            placeholder: placeholder.into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_bounds: None,
            last_lines: Vec::new(),
            visible_start: 0,
            wrap_width: None,
            line_height: px(22.),
            scroll_x: px(0.),
            is_selecting: false,
            on_submit: None,
            secure: false,
            single_line: false,
            id: "composer-input".into(),
        }
    }

    /// Sets the element id (settings inputs share this component).
    pub fn set_id(&mut self, id: impl Into<SharedString>) {
        self.id = id.into();
    }

    /// Installs the submit callback (Enter).
    pub fn set_on_submit(&mut self, callback: impl Fn(String, &mut Window, &mut App) + 'static) {
        self.on_submit = Some(Arc::new(callback));
    }

    /// Updates the placeholder text.
    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<'_, Self>,
    ) {
        self.placeholder = placeholder.into();
        cx.notify();
    }

    /// Replaces the content.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<'_, Self>) {
        self.content.clear();
        self.content.push_str(text);
        self.selected_range = self.content.len()..self.content.len();
        self.selection_reversed = false;
        self.marked_range = None;
        self.scroll_x = px(0.);
        cx.notify();
    }

    /// The current content.
    pub fn text(&self) -> &str {
        &self.content
    }

    /// Empties the input.
    pub fn clear(&mut self, cx: &mut Context<'_, Self>) {
        self.content.clear();
        self.selected_range = 0..0;
        self.selection_reversed = false;
        self.marked_range = None;
        self.scroll_x = px(0.);
        cx.notify();
    }

    /// Masks the display (for API keys). Editing still operates on the value.
    pub fn set_secure(&mut self, secure: bool) {
        self.secure = secure;
    }

    /// Restricts the input to one line.
    pub fn set_single_line(&mut self, single_line: bool) {
        self.single_line = single_line;
    }

    /// Whether the input currently holds focus.
    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window)
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<'_, Self>) {
        let offset = floor_boundary(&self.content, offset);
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<'_, Self>) {
        let offset = floor_boundary(&self.content, offset);
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        cx.notify();
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(index, _)| (index < offset).then_some(index))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(index, _)| (index > offset).then_some(index))
            .unwrap_or(self.content.len())
    }

    fn line_start(&self, offset: usize) -> usize {
        self.content[..floor_boundary(&self.content, offset)]
            .rfind('\n')
            .map_or(0, |index| index + 1)
    }

    fn line_end(&self, offset: usize) -> usize {
        let offset = floor_boundary(&self.content, offset);
        self.content[offset..]
            .find('\n')
            .map_or(self.content.len(), |index| offset + index)
    }

    fn upwards(&mut self, cx: &mut Context<'_, Self>) {
        if self.single_line {
            self.move_to(0, cx);
            return;
        }
        let cursor = self.cursor_offset();
        let start = self.line_start(cursor);
        if start == 0 {
            self.move_to(0, cx);
            return;
        }
        let column = cursor - start;
        let previous_start = self.line_start(start - 1);
        let previous_end = self.line_end(previous_start);
        self.move_to((previous_start + column).min(previous_end), cx);
    }

    fn downwards(&mut self, cx: &mut Context<'_, Self>) {
        if self.single_line {
            self.move_to(self.content.len(), cx);
            return;
        }
        let cursor = self.cursor_offset();
        let start = self.line_start(cursor);
        let end = self.line_end(cursor);
        if end >= self.content.len() {
            self.move_to(self.content.len(), cx);
            return;
        }
        let column = cursor - start;
        let next_start = end + 1;
        let next_end = self.line_end(next_start);
        self.move_to((next_start + column).min(next_end), cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.selected_range.is_empty() {
            let cursor = self.cursor_offset();
            self.selected_range = self.previous_boundary(cursor)..cursor;
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.selected_range.is_empty() {
            let cursor = self.cursor_offset();
            self.selected_range = cursor..self.next_boundary(cursor);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<'_, Self>) {
        if self.selected_range.is_empty() {
            let cursor = self.cursor_offset();
            self.move_to(self.previous_boundary(cursor), cx);
        } else {
            self.move_to(self.selected_range.start, cx);
        }
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<'_, Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.end, cx);
        }
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<'_, Self>) {
        let cursor = self.cursor_offset();
        self.select_to(self.previous_boundary(cursor), cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<'_, Self>) {
        let cursor = self.cursor_offset();
        self.select_to(self.next_boundary(cursor), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<'_, Self>) {
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;
        cx.notify();
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<'_, Self>) {
        let cursor = self.cursor_offset();
        self.move_to(self.line_start(cursor), cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<'_, Self>) {
        let cursor = self.cursor_offset();
        self.move_to(self.line_end(cursor), cx);
    }

    fn move_up(&mut self, _: &MoveUp, _: &mut Window, cx: &mut Context<'_, Self>) {
        self.upwards(cx);
    }

    fn move_down(&mut self, _: &MoveDown, _: &mut Window, cx: &mut Context<'_, Self>) {
        self.downwards(cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let text = if self.single_line {
                text.replace(['\n', '\r'], " ")
            } else {
                text.replace("\r\n", "\n").replace('\r', "\n")
            };
            self.replace_text_in_range(None, &text, window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_owned(),
            ));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_owned(),
            ));
            self.replace_text_in_range(None, "", window, cx);
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(callback) = self.on_submit.clone() else {
            return;
        };
        let text = self.content.trim().to_owned();
        if !self.single_line {
            if text.is_empty() {
                return;
            }
            self.content.clear();
            self.selected_range = 0..0;
            self.selection_reversed = false;
            self.marked_range = None;
            self.scroll_x = px(0.);
            cx.notify();
        }
        callback(text, window, cx);
    }

    fn on_submit_action(&mut self, _: &Submit, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.submit(window, cx);
    }

    fn insert_newline(
        &mut self,
        _: &InsertNewline,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.single_line {
            self.submit(window, cx);
        } else {
            self.replace_text_in_range(None, "\n", window, cx);
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        window.focus(&self.focus_handle);
        self.is_selecting = true;
        let index = self.index_for_mouse_position(event.position);
        if event.modifiers.shift {
            self.select_to(index, cx);
        } else {
            self.move_to(index, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<'_, Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.is_selecting {
            let index = self.index_for_mouse_position(event.position);
            self.select_to(index, cx);
        }
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        let Some(bounds) = self.last_bounds else {
            return self.content.len();
        };
        if self.last_lines.is_empty() {
            return 0;
        }
        let line_height = self.line_height;
        let content_y = position.y - bounds.top() + line_height * self.visible_start as f32;
        let line = self
            .last_lines
            .iter()
            .find(|line| content_y < line_height * (line.row_start + line.rows) as f32)
            .or_else(|| self.last_lines.last());
        let Some(line) = line else {
            return self.content.len();
        };
        let local_y = (content_y - line_height * line.row_start as f32).max(px(0.));
        let x = position.x - bounds.left() + self.scroll_x;
        let local = match line
            .wrapped
            .closest_index_for_position(point(x, local_y), line_height)
        {
            Ok(index) | Err(index) => index,
        };
        (line.text_start + local).min(self.content.len())
    }

    fn line_for_offset(&self, offset: usize) -> Option<&LaidOutLine> {
        self.last_lines
            .iter()
            .rev()
            .find(|line| offset >= line.text_start)
            .or_else(|| self.last_lines.first())
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        offset_from_utf16_in(&self.content, offset)
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        offset_to_utf16_in(&self.content, offset)
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }
}

impl Focusable for ComposerInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EntityInputHandler for ComposerInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        let start = floor_boundary(&self.content, range.start.min(self.content.len()));
        let end = floor_boundary(&self.content, range.end.min(self.content.len())).max(start);
        let mut next = String::with_capacity(self.content.len() + new_text.len() - (end - start));
        next.push_str(&self.content[..start]);
        next.push_str(new_text);
        next.push_str(&self.content[end..]);
        self.content = next;
        let cursor = start + new_text.len();
        self.selected_range = cursor..cursor;
        self.selection_reversed = false;
        self.marked_range = None;
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        let start = floor_boundary(&self.content, range.start.min(self.content.len()));
        let end = floor_boundary(&self.content, range.end.min(self.content.len())).max(start);
        let mut next = String::with_capacity(self.content.len() + new_text.len() - (end - start));
        next.push_str(&self.content[..start]);
        next.push_str(new_text);
        next.push_str(&self.content[end..]);
        self.content = next;
        self.marked_range = (!new_text.is_empty()).then_some(start..start + new_text.len());
        self.selected_range = new_selected_range_utf16
            .map(|range| {
                let local_start = offset_from_utf16_in(new_text, range.start);
                let local_end = offset_from_utf16_in(new_text, range.end);
                start + local_start..start + local_end
            })
            .unwrap_or_else(|| {
                let cursor = start + new_text.len();
                cursor..cursor
            });
        self.selection_reversed = false;
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range_utf16);
        let line = self.line_for_offset(range.start)?;
        let line_end = line.text_start + line.wrapped.len();
        let local_start = range
            .start
            .saturating_sub(line.text_start)
            .min(line.wrapped.len());
        let local_end = range
            .end
            .saturating_sub(line.text_start)
            .min(line.wrapped.len());
        let start = line
            .wrapped
            .position_for_index(local_start, self.line_height)?;
        let end = line
            .wrapped
            .position_for_index(local_end, self.line_height)
            .unwrap_or(start);
        let row = line.row_start + (start.y / self.line_height) as usize;
        if row < self.visible_start || row >= self.visible_start.saturating_add(3) {
            return None;
        }
        let top = bounds.top() + self.line_height * (row - self.visible_start) as f32;
        let x = start.x - self.scroll_x;
        let x_end = if local_end >= line.wrapped.len() || range.end > line_end {
            end.x + px(2.) - self.scroll_x
        } else {
            end.x - self.scroll_x
        };
        Some(Bounds::from_corners(
            point(bounds.left() + x, top),
            point(
                bounds.left() + x_end.max(x + px(1.)),
                top + self.line_height,
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<usize> {
        let index = self.index_for_mouse_position(point);
        Some(self.offset_to_utf16(index))
    }
}

/// The first visible visual row and how many to show.
///
/// Multiline input grows to three rows; once the wrapped content is taller,
/// the window follows the caret so the current row stays visible.
fn visible_row_window(total_rows: usize, cursor_row: usize, single_line: bool) -> (usize, usize) {
    if single_line {
        return (0, 1);
    }
    let total = total_rows.max(1);
    let count = 3.min(total);
    if total <= count {
        return (0, count);
    }
    let start = cursor_row
        .min(total - 1)
        .saturating_sub(count - 1)
        .min(total - count);
    (start, count)
}

/// Keeps the single-line caret inside the visible width.
fn horizontal_scroll(
    current: Pixels,
    cursor_x: Pixels,
    visible: Pixels,
    max_scroll: Pixels,
) -> Pixels {
    let mut next = current;
    if cursor_x - next > visible {
        next = cursor_x - visible;
    }
    if cursor_x < next {
        next = cursor_x;
    }
    next.clamp(px(0.), max_scroll)
}

fn floor_boundary(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn offset_from_utf16_in(text: &str, offset: usize) -> usize {
    let mut utf8 = 0;
    let mut utf16 = 0;
    for character in text.chars() {
        if utf16 >= offset {
            break;
        }
        utf16 += character.len_utf16();
        utf8 += character.len_utf8();
    }
    utf8
}

fn offset_to_utf16_in(text: &str, offset: usize) -> usize {
    let mut utf16 = 0;
    let mut utf8 = 0;
    for character in text.chars() {
        if utf8 >= offset {
            break;
        }
        utf8 += character.len_utf8();
        utf16 += character.len_utf16();
    }
    utf16
}

struct PrepaintState {
    lines: Vec<LaidOutLine>,
    cursor: Option<PaintQuad>,
    selections: Vec<PaintQuad>,
    line_height: Pixels,
    scroll_x: Pixels,
    visible_start: usize,
}

/// The custom text element painted by [`ComposerInput`].
struct ComposerElement {
    input: Entity<ComposerInput>,
}

impl IntoElement for ComposerElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for ComposerElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let input = self.input.read(cx);
        let line_height = window.line_height();
        let rows = if input.single_line {
            1
        } else if let Some(width) = input.wrap_width {
            // The previous paint knows the text width. Count soft-wrapped rows
            // with the real font so the element can grow before this frame.
            let source_text = if input.content.is_empty() {
                String::new()
            } else if input.secure {
                "*".repeat(input.content.chars().count())
            } else {
                input.content.clone()
            };
            if source_text.is_empty() {
                1
            } else {
                let style = window.text_style();
                let font_size = style.font_size.to_pixels(window.rem_size());
                let run = TextRun {
                    len: source_text.len(),
                    font: style.font(),
                    color: style.color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                window
                    .text_system()
                    .shape_text(source_text.into(), font_size, &[run], Some(width), None)
                    .map(|lines| {
                        lines
                            .iter()
                            .map(|line| line.wrap_boundaries().len() + 1)
                            .sum::<usize>()
                    })
                    .unwrap_or(1)
                    .clamp(1, 3)
            }
        } else {
            input.content.split('\n').count().clamp(1, 3)
        };
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = (line_height * rows).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = window.line_height();
        let color = if input.content.is_empty() {
            style.color.opacity(0.42)
        } else {
            style.color
        };
        let selection = input.selected_range.clone();
        let cursor_offset = input.cursor_offset();
        let marked = input.marked_range.clone();
        let source_text = if input.content.is_empty() {
            input.placeholder.to_string()
        } else if input.secure {
            "*".repeat(input.content.chars().count())
        } else {
            input.content.clone()
        };
        let wrap_width = (bounds.size.width - px(4.)).max(px(1.));
        let wrap = (!input.single_line).then_some(wrap_width);

        // Shape every logical line, soft-wrapping to the field width. The
        // resulting rows are the unit for height, clipping and caret motion.
        let mut lines = Vec::new();
        let mut row_start = 0;
        let mut text_offset = 0;
        for text in source_text.split('\n') {
            let line_start = text_offset;
            let run = TextRun {
                len: text.len(),
                font: style.font(),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let runs = if let Some(marked) = &marked {
                let line_end = line_start + text.len();
                let local_start = marked.start.clamp(line_start, line_end) - line_start;
                let local_end = marked.end.clamp(line_start, line_end) - line_start;
                if local_start < local_end {
                    vec![
                        TextRun {
                            len: local_start,
                            ..run.clone()
                        },
                        TextRun {
                            len: local_end - local_start,
                            underline: Some(UnderlineStyle {
                                color: Some(color),
                                thickness: px(1.),
                                wavy: false,
                            }),
                            ..run.clone()
                        },
                        TextRun {
                            len: text.len() - local_end,
                            ..run
                        },
                    ]
                    .into_iter()
                    .filter(|run| run.len > 0)
                    .collect()
                } else {
                    vec![run]
                }
            } else {
                vec![run]
            }
            .into_iter()
            .filter(|run| run.len > 0)
            .collect::<Vec<_>>();

            let mut shaped = window
                .text_system()
                .shape_text(text.to_string().into(), font_size, &runs, wrap, None)
                .unwrap_or_default();
            let wrapped = shaped.pop().unwrap_or_else(|| {
                let mut empty = window
                    .text_system()
                    .shape_text(SharedString::default(), font_size, &runs, wrap, None)
                    .unwrap_or_default();
                empty.pop().unwrap_or_default()
            });
            let rows = wrapped.wrap_boundaries().len() + 1;
            lines.push(LaidOutLine {
                wrapped,
                text_start: line_start,
                row_start,
                rows,
            });
            row_start += rows;
            text_offset += text.len() + 1;
        }
        let total_rows = row_start.max(1);

        let cursor_line = lines
            .iter()
            .rev()
            .find(|line| cursor_offset >= line.text_start)
            .or_else(|| lines.first());
        let (cursor_row, cursor_pos) = match cursor_line {
            Some(line) => {
                let local = cursor_offset
                    .saturating_sub(line.text_start)
                    .min(line.wrapped.len());
                let pos = line
                    .wrapped
                    .position_for_index(local, line_height)
                    .unwrap_or_default();
                (line.row_start + (pos.y / line_height) as usize, pos)
            }
            None => (
                0,
                Point {
                    x: px(0.),
                    y: px(0.),
                },
            ),
        };
        let (visible_start, visible_rows) =
            visible_row_window(total_rows, cursor_row, input.single_line);

        let mut scroll_x = px(0.);
        if input.single_line && !input.content.is_empty() {
            let visible = (bounds.size.width - px(4.)).max(px(1.));
            let max_scroll = lines
                .first()
                .map(|line| (line.wrapped.width() - visible).max(px(0.)))
                .unwrap_or(px(0.));
            scroll_x = horizontal_scroll(input.scroll_x, cursor_pos.x, visible, max_scroll);
        }

        let mut selections = Vec::new();
        if !selection.is_empty() {
            for line in &lines {
                let len = line.wrapped.len();
                let line_end = line.text_start + len;
                let local_start = selection.start.saturating_sub(line.text_start).min(len);
                let local_end = selection.end.saturating_sub(line.text_start).min(len);
                let covers_newline = selection.start <= line_end && selection.end > line_end;
                if local_start >= local_end && !covers_newline {
                    continue;
                }
                let start = line
                    .wrapped
                    .position_for_index(local_start, line_height)
                    .unwrap_or_default();
                let end = line
                    .wrapped
                    .position_for_index(local_end, line_height)
                    .unwrap_or(start);
                let first_row = (start.y / line_height) as usize;
                let last_row = if covers_newline {
                    line.rows.saturating_sub(1)
                } else {
                    (end.y / line_height) as usize
                };
                let width = line.wrapped.width();
                for row in first_row..=last_row.min(line.rows.saturating_sub(1)) {
                    let global_row = line.row_start + row;
                    if global_row < visible_start
                        || global_row >= visible_start.saturating_add(visible_rows)
                    {
                        continue;
                    }
                    let left = if row == first_row { start.x } else { px(0.) };
                    let right = if row == last_row {
                        if covers_newline {
                            end.x.max(width) + px(2.)
                        } else {
                            end.x
                        }
                    } else {
                        width
                    };
                    if right <= left {
                        continue;
                    }
                    let top = bounds.top() + line_height * (global_row - visible_start) as f32;
                    selections.push(fill(
                        Bounds::from_corners(
                            point(bounds.left() + left - scroll_x, top),
                            point(bounds.left() + right - scroll_x, top + line_height),
                        ),
                        style.color.opacity(0.12),
                    ));
                }
            }
        }

        let cursor = if selection.is_empty()
            && cursor_row >= visible_start
            && cursor_row < visible_start.saturating_add(visible_rows)
        {
            let top = bounds.top() + line_height * (cursor_row - visible_start) as f32;
            Some(fill(
                Bounds::new(
                    point(bounds.left() + cursor_pos.x - scroll_x, top + px(1.)),
                    size(px(2.), line_height - px(2.)),
                ),
                style.color,
            ))
        } else {
            None
        };

        PrepaintState {
            lines,
            cursor,
            selections,
            line_height,
            scroll_x,
            visible_start,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        for quad in prepaint.selections.drain(..) {
            window.paint_quad(quad);
        }
        for line in &prepaint.lines {
            let line_end = line.row_start + line.rows;
            let visible_end = prepaint.visible_start.saturating_add(3);
            if line_end <= prepaint.visible_start || line.row_start >= visible_end {
                continue;
            }
            let y = bounds.top()
                + prepaint.line_height * (line.row_start as f32 - prepaint.visible_start as f32);
            line.wrapped
                .paint(
                    point(bounds.left() - prepaint.scroll_x, y),
                    prepaint.line_height,
                    TextAlign::Left,
                    Some(bounds),
                    window,
                    cx,
                )
                .ok();
        }
        if focus_handle.is_focused(window) {
            if let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        }
        let lines = std::mem::take(&mut prepaint.lines);
        let scroll_x = prepaint.scroll_x;
        let visible_start = prepaint.visible_start;
        let wrap_width = (bounds.size.width - px(4.)).max(px(1.));
        self.input.update(cx, |input, _| {
            let single_line = input.single_line;
            input.last_lines = lines;
            input.last_bounds = Some(bounds);
            input.line_height = prepaint.line_height;
            input.scroll_x = scroll_x;
            input.visible_start = visible_start;
            input.wrap_width = (!single_line).then_some(wrap_width);
        });
    }
}

impl Render for ComposerInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        div()
            .id(self.id.clone())
            .key_context("ComposerInput")
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .overflow_hidden()
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::move_up))
            .on_action(cx.listener(Self::move_down))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::on_submit_action))
            .on_action(cx.listener(Self::insert_newline))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .w_full()
            .text_size(px(15.))
            .line_height(px(22.))
            .text_color(if focused {
                cx.openui_theme().text.neutral_primary
            } else {
                cx.openui_theme().text.neutral_secondary
            })
            .child(ComposerElement { input: cx.entity() })
    }
}

#[cfg(test)]
mod tests {
    use super::{ComposerInput, horizontal_scroll, visible_row_window};
    use gpui::px;

    #[test]
    fn single_line_caret_scrolls_horizontally_inside_the_field() {
        // Caret beyond the right edge scrolls just enough to reveal it.
        assert_eq!(
            horizontal_scroll(px(0.), px(900.), px(500.), px(1_000.)),
            px(400.)
        );
        // Moving the caret back left reveals the start again.
        assert_eq!(
            horizontal_scroll(px(400.), px(100.), px(500.), px(1_000.)),
            px(100.)
        );
        // Never scroll past the end of the text.
        assert_eq!(
            horizontal_scroll(px(0.), px(2_000.), px(500.), px(500.)),
            px(500.)
        );
        // Never scroll to a negative offset.
        assert_eq!(
            horizontal_scroll(px(0.), px(0.), px(500.), px(500.)),
            px(0.)
        );
    }

    #[gpui::test]
    fn long_single_line_soft_wraps_into_visual_rows(cx: &mut gpui::TestAppContext) {
        use openui_gpui_ui::{OpenUiTheme, ThemeMode};

        cx.update(|cx| OpenUiTheme::init(cx, ThemeMode::Light));
        let (view, cx) = cx.add_window_view(|_, cx| ComposerInput::new(cx, ""));
        cx.run_until_parked();
        view.update(cx, |input, cx| {
            input.set_text(&"word ".repeat(200), cx);
        });
        cx.run_until_parked();
        let total_rows = view.read_with(cx, |input, _| {
            input.last_lines.iter().map(|line| line.rows).sum::<usize>()
        });
        assert!(
            total_rows > 3,
            "a long single line wraps into many visual rows (got {total_rows})"
        );
    }

    #[test]
    fn multiline_composer_shows_at_most_three_lines_and_follows_the_cursor() {
        assert_eq!(visible_row_window(1, 0, false), (0, 1));
        assert_eq!(visible_row_window(2, 1, false), (0, 2));
        assert_eq!(visible_row_window(3, 2, false), (0, 3));
        // More than three lines: keep the caret on the bottom visible row.
        assert_eq!(visible_row_window(5, 0, false), (0, 3));
        assert_eq!(visible_row_window(5, 2, false), (0, 3));
        assert_eq!(visible_row_window(5, 3, false), (1, 3));
        assert_eq!(visible_row_window(5, 4, false), (2, 3));
        // Single-line fields never grow.
        assert_eq!(visible_row_window(4, 3, true), (0, 1));
    }
}
