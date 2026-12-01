use gpui::{
    actions, div, fill, point, prelude::*, px, relative, rgba, size, App, Bounds, ClipboardItem,
    Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, GlobalElementId, Hsla, KeyBinding, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine,
    SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, Window,
};
use std::ops::{Deref, DerefMut, Range};
use unicode_segmentation::UnicodeSegmentation;

actions!(
    text_input,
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
        Paste,
        Cut,
        Copy,
        Submit,
        Cancel,
    ]
);

/// Events emitted by TextInput upon key submission or cancellation
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextInputEvent {
    Submit,
    Cancel,
    Change,
}

/// Registers OS-standard keybindings scoped to the `TextInput` key context
pub fn register_keybindings(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, Some("TextInput")),
        KeyBinding::new("delete", Delete, Some("TextInput")),
        KeyBinding::new("left", Left, Some("TextInput")),
        KeyBinding::new("right", Right, Some("TextInput")),
        KeyBinding::new("shift-left", SelectLeft, Some("TextInput")),
        KeyBinding::new("shift-right", SelectRight, Some("TextInput")),
        KeyBinding::new("home", Home, Some("TextInput")),
        KeyBinding::new("end", End, Some("TextInput")),
        KeyBinding::new("ctrl-a", SelectAll, Some("TextInput")),
        KeyBinding::new("cmd-a", SelectAll, Some("TextInput")),
        KeyBinding::new("ctrl-c", Copy, Some("TextInput")),
        KeyBinding::new("cmd-c", Copy, Some("TextInput")),
        KeyBinding::new("ctrl-v", Paste, Some("TextInput")),
        KeyBinding::new("cmd-v", Paste, Some("TextInput")),
        KeyBinding::new("ctrl-x", Cut, Some("TextInput")),
        KeyBinding::new("cmd-x", Cut, Some("TextInput")),
        KeyBinding::new("enter", Submit, Some("TextInput")),
        KeyBinding::new("escape", Cancel, Some("TextInput")),
    ]);
}

/// Converts a UTF-16 range relative to a string slice `s` into a byte offset range `Range<usize>`,
/// ensuring the resulting range aligns with valid UTF-8 character boundaries.
pub fn utf16_range_to_utf8_in_str(s: &str, range_utf16: &Range<usize>) -> Range<usize> {
    let mut utf8_start = 0;
    let mut utf8_end = 0;
    let mut utf16_count = 0;

    for ch in s.chars() {
        if utf16_count < range_utf16.start {
            utf8_start += ch.len_utf8();
        }
        if utf16_count < range_utf16.end {
            utf8_end += ch.len_utf8();
        }
        utf16_count += ch.len_utf16();
    }
    if utf16_count < range_utf16.end {
        utf8_end = s.len();
    }
    utf8_start..utf8_end
}

/// Clamps a byte range to valid UTF-8 character boundaries within `content`.
/// Handles empty content (`0..0`), inverted ranges (`start > end`), out-of-bounds offsets,
/// and interior character offsets.
pub fn clamp_range_to_char_boundaries(content: &str, range: Range<usize>) -> Range<usize> {
    if content.is_empty() {
        return 0..0;
    }
    let (raw_start, raw_end) = if range.start <= range.end {
        (range.start, range.end)
    } else {
        (range.end, range.start)
    };

    if raw_start == raw_end {
        let clamped = content.floor_char_boundary(raw_start);
        clamped..clamped
    } else {
        let start = content.floor_char_boundary(raw_start);
        let end = content.ceil_char_boundary(raw_end).max(start);
        start..end
    }
}

/// Removes the uncommitted IME preedit `marked_range` slice from `content` and returns `(new_content, cursor_utf8_offset)`.
pub fn strip_marked_range_from_content(
    content: &str,
    marked_range: Range<usize>,
) -> (String, usize) {
    let clamped = clamp_range_to_char_boundaries(content, marked_range);
    let stripped = format!("{}{}", &content[..clamped.start], &content[clamped.end..]);
    (stripped, clamped.start)
}

/// Computes theme-aware placeholder text color from the active foreground text color.
#[inline]
pub fn placeholder_color(foreground: Hsla) -> Hsla {
    foreground.opacity(0.45)
}

#[inline]
fn map_offset_through_deletion(pos: usize, del_start: usize, del_end: usize) -> usize {
    if pos <= del_start {
        pos
    } else if pos >= del_end {
        pos - (del_end - del_start)
    } else {
        del_start
    }
}

impl EventEmitter<TextInputEvent> for TextInput {}

/// Pure, GPUI-context-free editing and IME composition state backing [`TextInput`].
#[derive(Clone, Debug)]
pub struct TextInputState {
    pub content: SharedString,
    pub selected_range: Range<usize>,
    pub selection_reversed: bool,
    pub pivot: usize,
    pub marked_range: Option<Range<usize>>,
}

impl Default for TextInputState {
    fn default() -> Self {
        Self {
            content: "".into(),
            selected_range: 0..0,
            selection_reversed: false,
            pivot: 0,
            marked_range: None,
        }
    }
}

impl TextInputState {
    pub(crate) fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    pub(crate) fn cancel_ime_preedit(&mut self) -> bool {
        let Some(marked) = self.marked_range.take() else {
            return false;
        };
        let (stripped, cursor) = strip_marked_range_from_content(&self.content, marked);
        self.content = stripped.into();
        self.selected_range = cursor..cursor;
        self.pivot = cursor;
        self.selection_reversed = false;
        true
    }

    /// Commits any active IME preedit in place, clearing `marked_range` and moving the cursor to its end.
    pub(crate) fn commit_ime_preedit(&mut self) -> bool {
        let Some(marked) = self.marked_range.take() else {
            return false;
        };
        let clamped = clamp_range_to_char_boundaries(&self.content, marked);
        self.selected_range = clamped.end..clamped.end;
        self.pivot = clamped.end;
        self.selection_reversed = false;
        true
    }

    /// Updates cursor and selection state for a mouse-down event while preserving `pivot` on Shift-click.
    pub(crate) fn handle_mouse_down_state(
        &mut self,
        index: usize,
        click_count: usize,
        shift: bool,
    ) {
        if click_count == 2 {
            self.select_word_state(index);
        } else if click_count >= 3 {
            self.select_all_state();
        } else if shift {
            self.select_to_state(index);
        } else {
            self.move_cursor_state(index);
        }
    }

    pub(crate) fn move_cursor_state(&mut self, offset: usize) {
        let offset = self.content.floor_char_boundary(offset);
        self.selected_range = offset..offset;
        self.pivot = offset;
        self.selection_reversed = false;
        self.marked_range = None;
    }

    pub(crate) fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(idx, _)| (idx < offset).then_some(idx))
            .unwrap_or(0)
    }

    pub(crate) fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(idx, _)| (idx > offset).then_some(idx))
            .unwrap_or(self.content.len())
    }

    pub(crate) fn select_to_state(&mut self, offset: usize) {
        let offset = self.content.floor_char_boundary(offset);
        let pivot = self.content.floor_char_boundary(self.pivot);
        if offset < pivot {
            self.selected_range = offset..pivot;
            self.selection_reversed = true;
        } else {
            self.selected_range = pivot..offset;
            self.selection_reversed = false;
        }
        self.marked_range = None;
    }

    pub(crate) fn select_word_state(&mut self, offset: usize) -> bool {
        self.marked_range = None;
        if self.content.is_empty() {
            return false;
        }
        self.selected_range = find_word_range_at(&self.content, offset);
        self.pivot = self.selected_range.start;
        self.selection_reversed = false;
        true
    }

    pub(crate) fn select_all_state(&mut self) {
        self.selected_range = 0..self.content.len();
        self.pivot = 0;
        self.selection_reversed = false;
        self.marked_range = None;
    }

    pub(crate) fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;

        for ch in self.content.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }

        utf8_offset
    }

    pub(crate) fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;

        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }

        utf16_offset
    }

    pub(crate) fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    pub(crate) fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    pub(crate) fn replace_text_state(&mut self, range_utf16: Option<Range<usize>>, new_text: &str) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        let clamped = clamp_range_to_char_boundaries(&self.content, range);
        let start = clamped.start;
        let end = clamped.end;

        self.content = (self.content[0..start].to_owned() + new_text + &self.content[end..]).into();
        let new_cursor = start + new_text.len();
        self.selected_range = new_cursor..new_cursor;
        self.pivot = new_cursor;
        self.selection_reversed = false;
        self.marked_range.take();
    }

    pub(crate) fn replace_and_mark_state(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        let clamped = clamp_range_to_char_boundaries(&self.content, range);
        let start = clamped.start;
        let end = clamped.end;

        self.content = (self.content[0..start].to_owned() + new_text + &self.content[end..]).into();

        if !new_text.is_empty() {
            self.marked_range = Some(start..start + new_text.len());
        } else {
            self.marked_range = None;
        }

        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|r| utf16_range_to_utf8_in_str(new_text, r))
            .map(|new_r| (start + new_r.start)..(start + new_r.end))
            .unwrap_or_else(|| (start + new_text.len())..(start + new_text.len()));
        let sel_clamped =
            clamp_range_to_char_boundaries(&self.content, self.selected_range.clone());
        self.selected_range = sel_clamped;
        self.pivot = self.selected_range.start;
        self.selection_reversed = false;
    }

    fn delete_marked_range_step(&mut self, forward: bool) -> bool {
        let Some(marked) = self.marked_range.clone() else {
            return false;
        };
        let m = clamp_range_to_char_boundaries(&self.content, marked);
        let sel = clamp_range_to_char_boundaries(&self.content, self.selected_range.clone());
        let (del_start, del_end) = if !sel.is_empty() {
            (sel.start, sel.end)
        } else {
            let s_start = sel.start;
            if forward {
                (s_start, self.next_boundary(s_start))
            } else {
                (self.previous_boundary(s_start), s_start)
            }
        };
        if del_start >= del_end {
            return false;
        }
        self.content = (self.content[..del_start].to_owned() + &self.content[del_end..]).into();
        self.selected_range = del_start..del_start;
        self.pivot = del_start;
        self.selection_reversed = false;
        let new_m_start = map_offset_through_deletion(m.start, del_start, del_end);
        let new_m_end = map_offset_through_deletion(m.end, del_start, del_end);
        self.marked_range = (new_m_start < new_m_end).then_some(new_m_start..new_m_end);
        true
    }

    fn delete_step_state(&mut self, forward: bool) -> bool {
        if self.marked_range.is_some() {
            return self.delete_marked_range_step(forward);
        }
        if self.selected_range.is_empty() {
            let target = if forward {
                self.next_boundary(self.cursor_offset())
            } else {
                self.previous_boundary(self.cursor_offset())
            };
            self.select_to_state(target);
        }
        if self.selected_range.is_empty() {
            return false;
        }
        self.replace_text_state(None, "");
        true
    }

    pub(crate) fn backspace_state(&mut self) -> bool {
        self.delete_step_state(false)
    }

    pub(crate) fn delete_state(&mut self) -> bool {
        self.delete_step_state(true)
    }
}

/// A native-grade GPUI text input component supporting full OS IME (Hangul/CJK),
/// selection, clipboard, and horizontal scrolling.
pub struct TextInput {
    pub focus_handle: FocusHandle,
    pub placeholder: SharedString,
    pub state: TextInputState,
    pub last_layout: Option<ShapedLine>,
    pub last_bounds: Option<Bounds<Pixels>>,
    pub is_selecting: bool,
    pub scroll_offset: Pixels,
}

impl Deref for TextInput {
    type Target = TextInputState;

    fn deref(&self) -> &Self::Target {
        &self.state
    }
}

impl DerefMut for TextInput {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.state
    }
}

impl TextInput {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            placeholder: placeholder.into(),
            state: TextInputState::default(),
            last_layout: None,
            last_bounds: None,
            is_selecting: false,
            scroll_offset: px(0.0),
        }
    }

    pub fn text(&self) -> String {
        self.content.to_string()
    }

    /// Cancels active IME preedit composition, stripping any uncommitted slice from `content`
    /// and repositioning the cursor to the start of the preedit range.
    pub fn cancel_ime_preedit(&mut self) -> bool {
        self.state.cancel_ime_preedit()
    }

    /// Commits any active IME preedit in place, clearing `marked_range` and moving the cursor to its end.
    pub fn commit_ime_preedit(&mut self) -> bool {
        self.state.commit_ime_preedit()
    }

    pub fn set_text(&mut self, new_text: &str, cx: &mut Context<Self>) {
        self.content = new_text.to_string().into();
        let len = self.content.len();
        self.selected_range = len..len;
        self.selection_reversed = false;
        self.pivot = len;
        self.marked_range = None;
        self.last_layout = None;
        self.scroll_offset = px(0.0);
        cx.emit(TextInputEvent::Change);
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.set_text("", cx);
    }

    /// Selects the entire input text content and clears any active IME preedit range.
    pub fn select_all_text(&mut self, cx: &mut Context<Self>) {
        self.select_all_state();
        cx.notify();
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.state.move_cursor_state(offset);
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.state.select_to_state(offset);
        cx.notify();
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.state.previous_boundary(offset)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.state.next_boundary(offset)
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        let rel_x = (position.x - bounds.left() + self.scroll_offset).max(px(0.0));
        line.closest_index_for_x(rel_x).min(self.content.len())
    }

    // Action Handlers
    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.start, cx);
        }
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), cx);
        } else {
            self.move_to(self.selected_range.end, cx);
        }
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx);
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
    }

    fn handle_delete_action(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked_range.is_some() {
            let changed = if forward {
                self.state.delete_state()
            } else {
                self.state.backspace_state()
            };
            if changed {
                self.last_layout = None;
                cx.emit(TextInputEvent::Change);
                cx.notify();
            }
            return;
        }
        if self.selected_range.is_empty() {
            let target = if forward {
                self.next_boundary(self.cursor_offset())
            } else {
                self.previous_boundary(self.cursor_offset())
            };
            self.select_to(target, cx);
        }
        if self.selected_range.is_empty() && self.marked_range.is_none() {
            return;
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        self.handle_delete_action(false, window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        self.handle_delete_action(true, window, cx);
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle);
        self.is_selecting = true;
        let index = self.index_for_mouse_position(event.position);
        self.state
            .handle_mouse_down_state(index, event.click_count, event.modifiers.shift);
        cx.notify();
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _cx: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            let index = self.index_for_mouse_position(event.position);
            self.select_to(index, cx);
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(clipboard) = cx.read_from_clipboard() {
            if let Some(text) = clipboard.text() {
                let clean = text.replace(['\r', '\n'], "");
                self.replace_text_in_range(None, &clean, window, cx);
            }
        }
    }

    fn copy(&mut self, _: &Copy, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            let clamped =
                clamp_range_to_char_boundaries(&self.content, self.selected_range.clone());
            if !clamped.is_empty() {
                let text = self.content[clamped].to_string();
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            let clamped =
                clamp_range_to_char_boundaries(&self.content, self.selected_range.clone());
            if !clamped.is_empty() {
                let text = self.content[clamped.clone()].to_string();
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.selected_range = clamped;
                self.replace_text_in_range(None, "", window, cx);
            }
        }
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        let start = range.start.min(self.content.len());
        let end = range.end.min(self.content.len());
        if start <= end
            && self.content.is_char_boundary(start)
            && self.content.is_char_boundary(end)
        {
            Some(self.content[start..end].to_string())
        } else {
            None
        }
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.replace_text_state(range_utf16, new_text);
        self.last_layout = None;
        cx.emit(TextInputEvent::Change);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state
            .replace_and_mark_state(range_utf16, new_text, new_selected_range_utf16);
        self.last_layout = None;
        cx.emit(TextInputEvent::Change);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let last_layout = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        Some(Bounds::from_corners(
            point(
                bounds.left() + last_layout.x_for_index(range.start) - self.scroll_offset,
                bounds.top(),
            ),
            point(
                bounds.left() + last_layout.x_for_index(range.end) - self.scroll_offset,
                bounds.bottom(),
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        if self.content.is_empty() {
            return Some(0);
        }
        let bounds = self.last_bounds?;
        let last_layout = self.last_layout.as_ref()?;
        let rel_x = point.x - bounds.left() + self.scroll_offset;
        let utf8_index = last_layout.closest_index_for_x(rel_x);
        let safe_utf8_index = self
            .content
            .floor_char_boundary(utf8_index.min(self.content.len()));
        Some(self.offset_to_utf16(safe_utf8_index))
    }
}

pub struct TextElement {
    input: Entity<TextInput>,
}

pub struct PrepaintState {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
    scroll_offset: Pixels,
}

impl PrepaintState {
    /// Consumes pre-painted text state and returns layout/quad parts when a shaped line is present.
    pub fn into_paint_parts(
        self,
    ) -> Option<(ShapedLine, Option<PaintQuad>, Option<PaintQuad>, Pixels)> {
        let line = self.line?;
        Some((line, self.cursor, self.selection, self.scroll_offset))
    }
}

impl IntoElement for TextElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextElement {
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
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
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
        let content = input.content.clone();
        let selected_range = input.selected_range.clone();
        let cursor = input.cursor_offset();
        let style = window.text_style();

        let is_placeholder = content.is_empty();
        let (display_text, text_color) = if is_placeholder {
            (input.placeholder.clone(), placeholder_color(style.color))
        } else {
            (content, style.color)
        };

        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };

        let runs = if !is_placeholder {
            if let Some(marked_range) = input.marked_range.as_ref() {
                let clamped = clamp_range_to_char_boundaries(&display_text, marked_range.clone());
                vec![
                    TextRun {
                        len: clamped.start,
                        ..run.clone()
                    },
                    TextRun {
                        len: clamped.end.saturating_sub(clamped.start),
                        underline: Some(UnderlineStyle {
                            color: Some(run.color),
                            thickness: px(1.5),
                            wavy: false,
                        }),
                        ..run.clone()
                    },
                    TextRun {
                        len: display_text.len().saturating_sub(clamped.end),
                        ..run
                    },
                ]
                .into_iter()
                .filter(|r| r.len > 0)
                .collect()
            } else {
                vec![run]
            }
        } else {
            vec![run]
        };

        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);

        let cursor_x = line.x_for_index(cursor);
        let viewport_w = bounds.size.width;
        let margin = compute_scroll_margin(viewport_w);
        let mut scroll = input.scroll_offset;

        if cursor_x - scroll < margin {
            scroll = (cursor_x - margin).max(px(0.0));
        } else if cursor_x - scroll > viewport_w - margin {
            scroll = cursor_x - viewport_w + margin;
        }

        let max_scroll = (line.width - viewport_w + margin).max(px(0.0));
        if scroll > max_scroll {
            scroll = max_scroll;
        }

        let (selection, cursor_quad) = if selected_range.is_empty() {
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(bounds.left() + cursor_x - scroll, bounds.top()),
                        size(px(2.0), bounds.bottom() - bounds.top()),
                    ),
                    style.color,
                )),
            )
        } else {
            let sel_start = line.x_for_index(selected_range.start);
            let sel_end = line.x_for_index(selected_range.end);
            let min_x = sel_start.min(sel_end);
            let max_x = sel_start.max(sel_end);
            (
                Some(fill(
                    Bounds::from_corners(
                        point(bounds.left() + min_x - scroll, bounds.top()),
                        point(bounds.left() + max_x - scroll, bounds.bottom()),
                    ),
                    rgba(0x3388ff44),
                )),
                Some(fill(
                    Bounds::new(
                        point(bounds.left() + cursor_x - scroll, bounds.top()),
                        size(px(2.0), bounds.bottom() - bounds.top()),
                    ),
                    style.color,
                )),
            )
        };

        PrepaintState {
            line: Some(line),
            cursor: cursor_quad,
            selection,
            scroll_offset: scroll,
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

        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection);
        }

        let Some((line, cursor, _selection, scroll)) = std::mem::replace(
            prepaint,
            PrepaintState {
                line: None,
                cursor: None,
                selection: None,
                scroll_offset: prepaint.scroll_offset,
            },
        )
        .into_paint_parts() else {
            return;
        };
        let origin = point(bounds.origin.x - scroll, bounds.origin.y);
        let _ = line.paint(origin, window.line_height(), window, cx);

        if focus_handle.is_focused(window) {
            if let Some(cursor) = cursor {
                window.paint_quad(cursor);
            }
        }

        self.input.update(cx, |input, _cx| {
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
            input.scroll_offset = scroll;
        });
    }
}

impl Render for TextInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .w_full()
            .h_full()
            .key_context("TextInput")
            .track_focus(&self.focus_handle(cx))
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
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(|this, _: &Submit, _window, cx| {
                // If IME is currently composing syllables (e.g. Korean Hangul), commit preedit only without submitting modal
                if this.commit_ime_preedit() {
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                cx.emit(TextInputEvent::Submit);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &Cancel, _window, cx| {
                // If IME is composing, Escape cancels the active preedit block without closing the parent modal
                if this.cancel_ime_preedit() {
                    cx.emit(TextInputEvent::Change);
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                this.marked_range = None;
                cx.emit(TextInputEvent::Cancel);
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .child(TextElement { input: cx.entity() })
    }
}

/// Computes horizontal scroll margin scaled for narrow inputs (`<= 28px`, capped at 20% of width).
#[inline]
pub(crate) fn compute_scroll_margin(viewport_w: Pixels) -> Pixels {
    (viewport_w * 0.2).min(px(28.0))
}

/// Finds the UTF-8 word boundary range for word selection at a byte offset using Unicode Annex #29.
/// Guaranteed to align to valid char boundaries on multi-byte UTF-8 sequences (Korean, CJK, Emoji).
pub fn find_word_range_at(content: &str, offset: usize) -> Range<usize> {
    if content.is_empty() {
        return 0..0;
    }
    let offset = offset.min(content.len());
    let mut target_range = 0..content.len();

    let segments: Vec<(usize, &str)> = content.split_word_bound_indices().collect();
    for (i, &(start, word)) in segments.iter().enumerate() {
        let end = start + word.len();
        if offset >= start && offset <= end {
            let is_whitespace = word.chars().all(|c| c.is_whitespace());
            if is_whitespace {
                // If offset lands exactly on the boundary between word and whitespace, prefer selecting the word
                if offset == start && i > 0 {
                    let (prev_start, prev_word) = segments[i - 1];
                    if !prev_word.chars().all(|c| c.is_whitespace()) {
                        target_range = prev_start..start;
                        break;
                    }
                } else if offset == end && i + 1 < segments.len() {
                    let (next_start, next_word) = segments[i + 1];
                    if !next_word.chars().all(|c| c.is_whitespace()) {
                        target_range = next_start..next_start + next_word.len();
                        break;
                    }
                }
            }
            target_range = start..end;
            if offset < end || is_whitespace {
                break;
            }
        }
    }
    target_range
}

#[cfg(test)]
#[allow(clippy::reversed_empty_ranges)]
mod tests {
    use super::*;

    #[test]
    fn test_text_input_events_variants() {
        let submit = TextInputEvent::Submit;
        let cancel = TextInputEvent::Cancel;
        let change = TextInputEvent::Change;
        assert_ne!(submit, cancel);
        assert_ne!(submit, change);
        assert_eq!(submit, TextInputEvent::Submit);
        assert_eq!(cancel, TextInputEvent::Cancel);
        assert_eq!(change, TextInputEvent::Change);
    }

    #[test]
    fn test_ime_composition_marked_range_semantics() {
        let mut state = TextInputState::default();

        // 1. Insert committed ASCII prefix
        state.replace_text_state(None, "prefix ");
        assert_eq!(state.content.as_ref(), "prefix ");
        assert!(state.marked_range.is_none());
        assert_eq!(state.selected_range, 7..7);

        // 2. Start Hangul IME preedit composition and verify UTF-8 / UTF-16 range consistency
        state.replace_and_mark_state(None, "가나", Some(0..2));
        assert_eq!(state.content.as_ref(), "prefix 가나");
        assert_eq!(state.marked_range, Some(7..13));
        assert_eq!(state.selected_range, 7..13);
        assert_eq!(state.range_to_utf16(&(7..13)), 7..9);
        assert_eq!(state.range_to_utf16(&state.selected_range), 7..9);

        // 3. Cancel active IME preedit (Escape): strips uncommitted slice, second cancel is a no-op
        assert!(state.cancel_ime_preedit());
        assert!(state.marked_range.is_none());
        assert_eq!(state.content.as_ref(), "prefix ");
        assert_eq!(state.selected_range, 7..7);
        assert_eq!(state.pivot, 7);
        assert!(!state.cancel_ime_preedit());

        // 4. Re-enter preedit and commit final Hangul text
        state.replace_and_mark_state(None, "한", None);
        assert_eq!(state.content.as_ref(), "prefix 한");
        assert_eq!(state.marked_range, Some(7..10));

        state.replace_text_state(None, "한글");
        assert!(state.marked_range.is_none());
        assert_eq!(state.content.as_ref(), "prefix 한글");
        assert_eq!(state.selected_range, 13..13);
    }

    #[test]
    fn test_find_word_range_korean_cjk_emoji_no_panic() {
        let content = "안녕하세요 로그 분석";
        // Korean characters are 3 bytes each.
        // "안녕하세요" = 15 bytes (0..15)
        // " " = 1 byte (15..16)
        // "로그" = 6 bytes (16..22)
        // " " = 1 byte (22..23)
        // "분석" = 6 bytes (23..29)

        // Test offset in middle of first word
        let r1 = find_word_range_at(content, 6);
        assert_eq!(r1, 0..15);
        assert_eq!(&content[r1], "안녕하세요");

        // Test offset at boundary between first word and space
        let r_bound = find_word_range_at(content, 15);
        assert_eq!(r_bound, 0..15);
        assert_eq!(&content[r_bound], "안녕하세요");

        // Test offset in middle of second word
        let r2 = find_word_range_at(content, 19);
        assert_eq!(r2, 16..22);
        assert_eq!(&content[r2], "로그");

        // Test offset in middle of third word
        let r3 = find_word_range_at(content, 26);
        assert_eq!(r3, 23..29);
        assert_eq!(&content[r3], "분석");

        // Fuzz every single byte offset: every result must be a valid char boundary without panic!
        for offset in 0..=content.len() {
            let r = find_word_range_at(content, offset);
            assert!(content.is_char_boundary(r.start));
            assert!(content.is_char_boundary(r.end));
            assert!(r.start <= r.end);
            let _slice = &content[r];
        }

        // Test Japanese and Emoji
        let jp_emoji = "こんにちは 世界 🚀🦀";
        for offset in 0..=jp_emoji.len() {
            let r = find_word_range_at(jp_emoji, offset);
            assert!(jp_emoji.is_char_boundary(r.start));
            assert!(jp_emoji.is_char_boundary(r.end));
            let _slice = &jp_emoji[r];
        }
    }

    #[test]
    fn test_find_word_range_ascii_and_whitespace() {
        let text = "hello   world";
        let r_hello = find_word_range_at(text, 2);
        assert_eq!(&text[r_hello], "hello");

        // Inside whitespace
        let r_spaces = find_word_range_at(text, 6);
        assert_eq!(&text[r_spaces], "   ");

        let r_world = find_word_range_at(text, 10);
        assert_eq!(&text[r_world], "world");

        // Empty string
        assert_eq!(find_word_range_at("", 0), 0..0);
    }

    #[test]
    fn test_utf16_range_to_utf8_in_str_mixed_ascii_and_cjk() {
        let text = "Hello 한국어 🚀 World";
        // "Hello " = 6 bytes, 6 UTF-16 code units
        // "한국어" = 9 bytes (3 UTF-8 chars, 3 bytes each), 3 UTF-16 code units
        // " " = 1 byte, 1 UTF-16 code unit
        // "🚀" = 4 bytes (1 UTF-8 char, 4 bytes), 2 UTF-16 code units (surrogate pair)
        // " World" = 6 bytes, 6 UTF-16 code units

        // UTF-16 range for "한국어": start at 6, end at 9 (len 3)
        let r_korean = utf16_range_to_utf8_in_str(text, &(6..9));
        assert_eq!(r_korean, 6..15);
        assert_eq!(&text[r_korean], "한국어");

        // UTF-16 range for "🚀": start at 10, end at 12 (len 2 UTF-16 code units)
        let r_rocket = utf16_range_to_utf8_in_str(text, &(10..12));
        assert_eq!(r_rocket, 16..20);
        assert_eq!(&text[r_rocket], "🚀");

        // Test every possible UTF-16 slice: must always align to valid UTF-8 char boundaries
        let total_utf16 = text.encode_utf16().count();
        for start_u16 in 0..=total_utf16 {
            for end_u16 in start_u16..=total_utf16 {
                let r_utf8 = utf16_range_to_utf8_in_str(text, &(start_u16..end_u16));
                assert!(text.is_char_boundary(r_utf8.start));
                assert!(text.is_char_boundary(r_utf8.end));
                assert!(r_utf8.start <= r_utf8.end);
            }
        }
    }

    #[test]
    fn test_clamp_range_to_char_boundaries_empty_content() {
        assert_eq!(clamp_range_to_char_boundaries("", 0..0), 0..0);
        assert_eq!(clamp_range_to_char_boundaries("", 0..5), 0..0);
        assert_eq!(clamp_range_to_char_boundaries("", 10..2), 0..0);
        assert_eq!(clamp_range_to_char_boundaries("", 10..10), 0..0);
    }

    #[test]
    fn test_clamp_range_to_char_boundaries_ascii() {
        let text = "hello world";
        assert_eq!(clamp_range_to_char_boundaries(text, 0..5), 0..5);
        assert_eq!(clamp_range_to_char_boundaries(text, 5..0), 0..5);
        assert_eq!(clamp_range_to_char_boundaries(text, 3..3), 3..3);
        assert_eq!(clamp_range_to_char_boundaries(text, 0..100), 0..11);
        assert_eq!(clamp_range_to_char_boundaries(text, 50..60), 11..11);
        assert_eq!(clamp_range_to_char_boundaries(text, 60..50), 11..11);
    }

    #[test]
    fn test_clamp_range_to_char_boundaries_korean_hangul_mid_char_slices() {
        let text = "안녕하세요";
        // '안' = 0..3, '녕' = 3..6, '하' = 6..9, '세' = 9..12, '요' = 12..15
        assert_eq!(clamp_range_to_char_boundaries(text, 1..2), 0..3);
        assert_eq!(&text[clamp_range_to_char_boundaries(text, 1..2)], "안");

        // Inverted range inside '안'
        assert_eq!(clamp_range_to_char_boundaries(text, 2..1), 0..3);

        // Collapsed cursor inside '안'
        assert_eq!(clamp_range_to_char_boundaries(text, 1..1), 0..0);
        assert_eq!(clamp_range_to_char_boundaries(text, 2..2), 0..0);

        // Range spanning mid-char to mid-char across characters
        assert_eq!(clamp_range_to_char_boundaries(text, 1..4), 0..6);
        assert_eq!(&text[clamp_range_to_char_boundaries(text, 1..4)], "안녕");

        assert_eq!(clamp_range_to_char_boundaries(text, 4..8), 3..9);
        assert_eq!(&text[clamp_range_to_char_boundaries(text, 4..8)], "녕하");

        assert_eq!(clamp_range_to_char_boundaries(text, 5..13), 3..15);
        assert_eq!(
            &text[clamp_range_to_char_boundaries(text, 5..13)],
            "녕하세요"
        );

        // Boundary edges and out of bounds
        assert_eq!(clamp_range_to_char_boundaries(text, 14..20), 12..15);
        assert_eq!(clamp_range_to_char_boundaries(text, 20..30), 15..15);
    }

    #[test]
    fn test_clamp_range_to_char_boundaries_japanese_kana_kanji() {
        let text = "日本語テスト";
        // '日' = 0..3, '本' = 3..6, '語' = 6..9, 'テ' = 9..12, 'ス' = 12..15, 'ト' = 15..18
        assert_eq!(clamp_range_to_char_boundaries(text, 1..2), 0..3);
        assert_eq!(&text[clamp_range_to_char_boundaries(text, 1..2)], "日");

        assert_eq!(clamp_range_to_char_boundaries(text, 4..5), 3..6);
        assert_eq!(&text[clamp_range_to_char_boundaries(text, 4..5)], "本");

        assert_eq!(clamp_range_to_char_boundaries(text, 7..11), 6..12);
        assert_eq!(&text[clamp_range_to_char_boundaries(text, 7..11)], "語テ");

        assert_eq!(clamp_range_to_char_boundaries(text, 10..16), 9..18);
        assert_eq!(
            &text[clamp_range_to_char_boundaries(text, 10..16)],
            "テスト"
        );

        // Inverted
        assert_eq!(clamp_range_to_char_boundaries(text, 11..7), 6..12);
    }

    #[test]
    fn test_clamp_range_to_char_boundaries_chinese_hanzi() {
        let text = "北京欢迎你";
        // '北' = 0..3, '京' = 3..6, '欢' = 6..9, '迎' = 9..12, '你' = 12..15
        assert_eq!(clamp_range_to_char_boundaries(text, 2..8), 0..9);
        assert_eq!(&text[clamp_range_to_char_boundaries(text, 2..8)], "北京欢");

        assert_eq!(clamp_range_to_char_boundaries(text, 1..1), 0..0);

        assert_eq!(clamp_range_to_char_boundaries(text, 8..14), 6..15);
        assert_eq!(&text[clamp_range_to_char_boundaries(text, 8..14)], "欢迎你");
    }

    #[test]
    fn test_clamp_range_to_char_boundaries_emojis_4bytes() {
        let text = "🚀🦀🎉🔥";
        // '🚀' = 0..4, '🦀' = 4..8, '🎉' = 8..12, '🔥' = 12..16
        assert_eq!(clamp_range_to_char_boundaries(text, 1..3), 0..4);
        assert_eq!(&text[clamp_range_to_char_boundaries(text, 1..3)], "🚀");

        assert_eq!(clamp_range_to_char_boundaries(text, 2..7), 0..8);
        assert_eq!(&text[clamp_range_to_char_boundaries(text, 2..7)], "🚀🦀");

        assert_eq!(clamp_range_to_char_boundaries(text, 6..10), 4..12);
        assert_eq!(&text[clamp_range_to_char_boundaries(text, 6..10)], "🦀🎉");

        // Collapsed cursors inside 4-byte emojis
        assert_eq!(clamp_range_to_char_boundaries(text, 2..2), 0..0);
        assert_eq!(clamp_range_to_char_boundaries(text, 7..7), 4..4);

        assert_eq!(clamp_range_to_char_boundaries(text, 10..15), 8..16);
        assert_eq!(&text[clamp_range_to_char_boundaries(text, 10..15)], "🎉🔥");

        // Inverted
        assert_eq!(clamp_range_to_char_boundaries(text, 7..2), 0..8);
    }

    #[test]
    fn test_clamp_range_to_char_boundaries_mixed_complex() {
        let text = "Log분석: 🚀 오류(Error 500)発生! 再試行中...";
        // Slice inside Korean '분' (3..6)
        let r1 = clamp_range_to_char_boundaries(text, 4..5);
        assert_eq!(&text[r1], "분");

        // Slice spanning Korean, colon, space, emoji
        let r2 = clamp_range_to_char_boundaries(text, 5..14);
        assert!(text.is_char_boundary(r2.start));
        assert!(text.is_char_boundary(r2.end));
        let _ = &text[r2];
    }

    #[test]
    fn test_clamp_range_to_char_boundaries_exhaustive_fuzz() {
        let samples = [
            "LogAnalysis GPU",
            "대한민국로그분석기",
            "ログ解析ツールこんにちは",
            "日志分析工具欢迎使用",
            "🚀🦀🔥🎉⭐✨",
            "2026-11-08 [오류] 🚀 Exception in 端末: 接続失敗 (Retry #3) 🔥",
        ];

        for sample in samples {
            let len = sample.len();
            for start in 0..=len + 8 {
                for end in 0..=len + 8 {
                    let clamped = clamp_range_to_char_boundaries(sample, start..end);
                    assert!(
                        clamped.start <= clamped.end,
                        "Range must be monotonic: {:?}",
                        clamped
                    );
                    assert!(
                        clamped.end <= len,
                        "End bound must not exceed len {}: {:?}",
                        len,
                        clamped
                    );
                    assert!(
                        sample.is_char_boundary(clamped.start),
                        "Start must be char boundary in '{}' at {}",
                        sample,
                        clamped.start
                    );
                    assert!(
                        sample.is_char_boundary(clamped.end),
                        "End must be char boundary in '{}' at {}",
                        sample,
                        clamped.end
                    );
                    // Safe slicing invariant: must never panic!
                    let slice = &sample[clamped];
                    assert!(slice.len() <= len);
                }
            }
        }
    }

    #[test]
    fn test_simulated_replace_text_in_range_mid_character_cjk_emoji() {
        let text = "안녕하세요 세계 🚀";
        // Slicing inside Korean '안' (0..3) with 1..2
        let clamped1 = clamp_range_to_char_boundaries(text, 1..2);
        assert_eq!(clamped1, 0..3);
        let res1 = format!(
            "{}{}{}",
            &text[..clamped1.start],
            "대",
            &text[clamped1.end..]
        );
        assert_eq!(res1, "대녕하세요 세계 🚀");

        // Slicing across '안' and '녕' with 1..4
        let clamped2 = clamp_range_to_char_boundaries(text, 1..4);
        assert_eq!(clamped2, 0..6);
        let res2 = format!(
            "{}{}{}",
            &text[..clamped2.start],
            "안녕",
            &text[clamped2.end..]
        );
        assert_eq!(res2, "안녕하세요 세계 🚀");

        // Slicing inside emoji '🚀' (22..26) with 23..25
        let emoji_pos = text.find('🚀').unwrap();
        let clamped3 = clamp_range_to_char_boundaries(text, emoji_pos + 1..emoji_pos + 3);
        assert_eq!(clamped3, emoji_pos..emoji_pos + 4);
        let res3 = format!(
            "{}{}{}",
            &text[..clamped3.start],
            "🔥",
            &text[clamped3.end..]
        );
        assert_eq!(res3, "안녕하세요 세계 🔥");

        // Inverted range replacement
        let clamped4 = clamp_range_to_char_boundaries(text, 6..3);
        assert_eq!(clamped4, 3..6); // '녕'
        let res4 = format!(
            "{}{}{}",
            &text[..clamped4.start],
            "심",
            &text[clamped4.end..]
        );
        assert_eq!(res4, "안심하세요 세계 🚀");
    }

    #[test]
    fn test_floor_char_boundary_cursor_operations() {
        let text = "한국어 🚀";
        // '한' = 0..3, '국' = 3..6, '어' = 6..9, ' ' = 9..10, '🚀' = 10..14
        assert_eq!(text.floor_char_boundary(0), 0);
        assert_eq!(text.floor_char_boundary(1), 0);
        assert_eq!(text.floor_char_boundary(2), 0);
        assert_eq!(text.floor_char_boundary(3), 3);
        assert_eq!(text.floor_char_boundary(4), 3);
        assert_eq!(text.floor_char_boundary(5), 3);
        assert_eq!(text.floor_char_boundary(6), 6);
        assert_eq!(text.floor_char_boundary(7), 6);
        assert_eq!(text.floor_char_boundary(8), 6);
        assert_eq!(text.floor_char_boundary(9), 9);
        assert_eq!(text.floor_char_boundary(10), 10);
        assert_eq!(text.floor_char_boundary(11), 10);
        assert_eq!(text.floor_char_boundary(12), 10);
        assert_eq!(text.floor_char_boundary(13), 10);
        assert_eq!(text.floor_char_boundary(14), 14);
        assert_eq!(text.floor_char_boundary(99), 14);

        for offset in 0..=text.len() + 20 {
            let clamped = text.floor_char_boundary(offset);
            assert!(text.is_char_boundary(clamped));
            assert!(clamped <= text.len());
        }
    }

    #[test]
    fn test_text_input_cancel_ime_preedit_strips_uncommitted_text() {
        let content = "검색어: 한abc";
        // '검'=0..3, '색'=3..6, '어'=6..9, ':'=9..10, ' '=10..11, '한'=11..14, 'abc'=14..17
        let (stripped, cursor) = super::strip_marked_range_from_content(content, 11..14);
        assert_eq!(stripped, "검색어: abc");
        assert_eq!(cursor, 11);

        // Interior & out-of-bounds preedit byte range must clamp cleanly to char boundaries
        let (stripped_interior, cursor_interior) =
            super::strip_marked_range_from_content(content, 1..999);
        assert_eq!(stripped_interior, "");
        assert_eq!(cursor_interior, 0);
    }

    #[test]
    fn test_prepaint_state_missing_line_returns_none_without_panic() {
        let state = PrepaintState {
            line: None,
            cursor: None,
            selection: None,
            scroll_offset: px(0.0),
        };
        assert!(
            state.into_paint_parts().is_none(),
            "PrepaintState::into_paint_parts must return None cleanly when shaped line is absent"
        );
    }

    #[test]
    fn test_placeholder_color_derives_from_theme_foreground() {
        let dark_fg: Hsla = crate::theme::Theme::dark().text_primary.into();
        let light_fg: Hsla = crate::theme::Theme::light().text_primary.into();

        let dark_ph = placeholder_color(dark_fg);
        let light_ph = placeholder_color(light_fg);
        assert_eq!(dark_ph.l, dark_fg.l);
        assert!((dark_ph.a - 0.45).abs() < 1e-5);
        assert!(dark_ph.l > 0.5, "Dark theme placeholder must remain light");
        assert_eq!(light_ph.l, light_fg.l);
        assert!((light_ph.a - 0.45).abs() < 1e-5);
    }

    #[test]
    fn test_cursor_moves_and_selections_clear_stale_marked_range() {
        // 1. move_cursor_state clears marked_range so subsequent insert goes at cursor
        let mut st = TextInputState::default();
        st.replace_text_state(None, "hello");
        st.replace_and_mark_state(None, "가", None);
        assert_eq!(st.content.as_ref(), "hello가");
        assert_eq!(st.marked_range, Some(5..8));

        st.move_cursor_state(0);
        assert_eq!(st.marked_range, None);
        st.replace_text_state(None, "X");
        assert_eq!(st.content.as_ref(), "Xhello가");

        // 2. select_to_state clears marked_range
        st.replace_and_mark_state(None, "나", None);
        assert!(st.marked_range.is_some());
        st.select_to_state(0);
        assert_eq!(st.marked_range, None);

        // 3. select_word_state clears marked_range
        st.replace_text_state(None, "hello world");
        st.replace_and_mark_state(None, "!", None);
        assert!(st.marked_range.is_some());
        assert!(st.select_word_state(2));
        assert_eq!(st.marked_range, None);
        assert_eq!(st.selected_range, 0..5);

        // 4. select_all_state clears marked_range
        st.replace_and_mark_state(None, "다", None);
        assert!(st.marked_range.is_some());
        st.select_all_state();
        assert_eq!(st.marked_range, None);
        assert_eq!(st.selected_range, 0..st.content.len());
    }

    #[test]
    fn test_mouse_down_shift_click_extends_selection_from_existing_pivot() {
        let mut st = TextInputState::default();
        st.replace_text_state(None, "alpha beta gamma");

        // Single click sets cursor and pivot at 6 ('b' in "beta")
        st.handle_mouse_down_state(6, 1, false);
        assert_eq!(st.selected_range, 6..6);
        assert_eq!(st.pivot, 6);
        assert!(!st.selection_reversed);

        // Shift-click forward to 10 extends selection from existing pivot 6..10
        st.handle_mouse_down_state(10, 1, true);
        assert_eq!(st.selected_range, 6..10);
        assert_eq!(st.pivot, 6);
        assert!(!st.selection_reversed);

        // Shift-click backward past pivot to 2 reverses selection to 2..6
        st.handle_mouse_down_state(2, 1, true);
        assert_eq!(st.selected_range, 2..6);
        assert_eq!(st.pivot, 6);
        assert!(st.selection_reversed);

        // Double-click selects word and clears marked_range
        st.handle_mouse_down_state(16, 1, false);
        st.replace_and_mark_state(None, "!", None);
        assert!(st.marked_range.is_some());
        st.handle_mouse_down_state(7, 2, false);
        assert_eq!(st.marked_range, None);
        assert_eq!(st.selected_range, 6..10);

        // Triple-click selects all and clears marked_range
        st.replace_and_mark_state(None, "?", None);
        assert!(st.marked_range.is_some());
        st.handle_mouse_down_state(0, 3, false);
        assert_eq!(st.marked_range, None);
        assert_eq!(st.selected_range, 0..st.content.len());
    }

    #[test]
    fn test_commit_ime_preedit_clears_marked_range_and_allows_subsequent_submit() {
        let mut st = TextInputState::default();
        // No preedit -> commit returns false
        assert!(!st.commit_ime_preedit());

        // Populate committed text + Hangul preedit syllable
        st.replace_text_state(None, "로그 ");
        st.replace_and_mark_state(None, "한", None);
        let expected_end = st.content.len();
        assert_eq!(st.marked_range, Some(7..expected_end));

        // First Enter commits preedit in place and blocks submit
        assert!(st.commit_ime_preedit());
        assert_eq!(st.marked_range, None);
        assert_eq!(st.content.as_ref(), "로그 한");
        assert_eq!(st.selected_range, expected_end..expected_end);
        assert_eq!(st.pivot, expected_end);
        assert!(!st.selection_reversed);

        // Subsequent Enter sees no marked_range -> returns false so submit proceeds
        assert!(!st.commit_ime_preedit());

        // Out-of-bounds / mid-UTF-8 marked_range clamps cleanly without panic
        st.marked_range = Some(1..999);
        assert!(st.commit_ime_preedit());
        assert_eq!(st.marked_range, None);
        assert_eq!(st.selected_range, expected_end..expected_end);
        assert_eq!(st.pivot, expected_end);
    }

    #[test]
    fn test_compute_scroll_margin_scales_for_narrow_inputs() {
        assert_eq!(compute_scroll_margin(px(0.0)), px(0.0));
        assert_eq!(compute_scroll_margin(px(40.0)), px(8.0));
        assert_eq!(compute_scroll_margin(px(55.0)), px(11.0));
        // Must always stay strictly less than half the viewport width on narrow inputs
        for w in [10.0, 20.0, 40.0, 55.0] {
            let m: f32 = compute_scroll_margin(px(w)).into();
            assert!(m * 2.0 < w, "margin {m} would oscillate for width {w}");
        }
        assert_eq!(compute_scroll_margin(px(140.0)), px(28.0));
        assert_eq!(compute_scroll_margin(px(300.0)), px(28.0));
    }

    #[test]
    fn test_cancel_ime_preedit_and_empty_boundary_guards() {
        let mut st = TextInputState::default();
        assert!(!st.cancel_ime_preedit());

        st.replace_text_state(None, "abc");
        // At offset 0, previous_boundary(0) == 0 -> selected_range stays empty
        st.selected_range = 0..0;
        assert_eq!(st.previous_boundary(0), 0);
        // At content.len(), next_boundary(len) == len -> selected_range stays empty
        let len = st.content.len();
        assert_eq!(st.next_boundary(len), len);

        // Cancel preedit removes the marked composition text and reports true so caller emits Change
        st.move_cursor_state(len);
        st.replace_and_mark_state(None, "ㅎ", None);
        assert!(st.marked_range.is_some());
        assert!(st.cancel_ime_preedit());
        assert_eq!(st.content.as_ref(), "abc");
        assert_eq!(st.marked_range, None);
        assert_eq!(st.selected_range, 3..3);
    }

    #[test]
    fn test_ime_mid_preedit_backspace_and_delete_preserve_marked_range() {
        // Mid-preedit backspace deletes single grapheme and preserves remaining marked_range
        let mut st = TextInputState::default();
        st.replace_and_mark_state(None, "가나", None);
        assert_eq!(st.marked_range, Some(0..6));
        st.selected_range = 3..3;
        st.pivot = 3;
        assert!(st.backspace_state());
        assert_eq!(st.content.as_ref(), "나");
        assert_eq!(st.marked_range, Some(0..3));
        assert_eq!(st.selected_range, 0..0);
        assert_eq!(st.pivot, 0);

        // Mid-preedit delete deletes single grapheme and preserves remaining marked_range
        let mut st_del = TextInputState::default();
        st_del.replace_and_mark_state(None, "가나", None);
        st_del.selected_range = 3..3;
        st_del.pivot = 3;
        assert!(st_del.delete_state());
        assert_eq!(st_del.content.as_ref(), "가");
        assert_eq!(st_del.marked_range, Some(0..3));
        assert_eq!(st_del.selected_range, 3..3);
        assert_eq!(st_del.pivot, 3);

        // Boundary no-ops at 0..0 (backspace) and len..len (delete)
        let mut st_start = TextInputState::default();
        st_start.replace_and_mark_state(None, "가나", None);
        st_start.selected_range = 0..0;
        st_start.pivot = 0;
        assert!(!st_start.backspace_state());
        assert_eq!(st_start.content.as_ref(), "가나");
        assert_eq!(st_start.marked_range, Some(0..6));

        let mut st_end = TextInputState::default();
        st_end.replace_and_mark_state(None, "가나", None);
        assert_eq!(st_end.selected_range, 6..6);
        assert!(!st_end.delete_state());
        assert_eq!(st_end.content.as_ref(), "가나");
        assert_eq!(st_end.marked_range, Some(0..6));

        // Deleting full preedit clears marked_range = None
        let mut st_full = TextInputState::default();
        st_full.replace_and_mark_state(None, "가", None);
        assert_eq!(st_full.marked_range, Some(0..3));
        assert!(st_full.backspace_state());
        assert_eq!(st_full.content.as_ref(), "");
        assert_eq!(st_full.marked_range, None);
        assert_eq!(st_full.selected_range, 0..0);

        // Non-empty selection spanning full preedit clears marked_range = None
        let mut st_sel_full = TextInputState::default();
        st_sel_full.replace_and_mark_state(None, "가나", Some(0..2));
        assert_eq!(st_sel_full.marked_range, Some(0..6));
        assert_eq!(st_sel_full.selected_range, 0..6);
        assert!(st_sel_full.backspace_state());
        assert_eq!(st_sel_full.content.as_ref(), "");
        assert_eq!(st_sel_full.marked_range, None);
        assert_eq!(st_sel_full.selected_range, 0..0);

        // Non-empty selection inside preedit deletes selected slice and shrinks marked_range
        let mut st_sel_partial = TextInputState::default();
        st_sel_partial.replace_and_mark_state(None, "가나다", None);
        st_sel_partial.selected_range = 3..6;
        assert!(st_sel_partial.delete_state());
        assert_eq!(st_sel_partial.content.as_ref(), "가다");
        assert_eq!(st_sel_partial.marked_range, Some(0..6));
        assert_eq!(st_sel_partial.selected_range, 3..3);

        // Backspace at boundary before preedit shifts marked_range cleanly
        let mut st_prefix = TextInputState::default();
        st_prefix.replace_text_state(None, "ab");
        st_prefix.replace_and_mark_state(None, "가나", None);
        st_prefix.selected_range = 2..2;
        st_prefix.pivot = 2;
        assert!(st_prefix.backspace_state());
        assert_eq!(st_prefix.content.as_ref(), "a가나");
        assert_eq!(st_prefix.marked_range, Some(1..7));
        assert_eq!(st_prefix.selected_range, 1..1);

        // Normal backspace/delete with marked_range == None
        let mut st_norm = TextInputState::default();
        st_norm.replace_text_state(None, "abc");
        st_norm.move_cursor_state(2);
        assert!(st_norm.backspace_state());
        assert_eq!(st_norm.content.as_ref(), "ac");
        assert_eq!(st_norm.selected_range, 1..1);
        assert!(st_norm.delete_state());
        assert_eq!(st_norm.content.as_ref(), "a");
        assert_eq!(st_norm.selected_range, 1..1);
    }

    #[test]
    fn test_replace_and_mark_state_sets_pivot_to_selection_start() {
        let mut st = TextInputState::default();
        st.replace_text_state(None, "prefix ");
        st.replace_and_mark_state(None, "가나", Some(0..2));
        assert_eq!(st.content.as_ref(), "prefix 가나");
        assert_eq!(st.marked_range, Some(7..13));
        assert_eq!(st.selected_range, 7..13);
        assert_eq!(st.pivot, 7);
        assert!(!st.selection_reversed);

        st.select_to_state(10);
        assert_eq!(st.selected_range, 7..10);
        assert!(!st.selection_reversed);

        st.select_to_state(3);
        assert_eq!(st.selected_range, 3..7);
        assert!(st.selection_reversed);
    }
}
