//! 單行文字輸入（原型的 `.field`）。
//!
//! 支援輸入法組字（中文、日文）、選取、剪貼簿；Enter、Esc、↑↓ 以事件交給使用的人
//! （命令面板用 ↑↓ 選擇、Enter 執行）。實作改自 GPUI 的 `examples/input.rs`。
//!
//! 鍵位在 [`KEYS`]（context 為 [`KEY_CONTEXT`]），由 app 綁定，設定檔可以覆蓋。

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point,
    ShapedLine, SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div,
    fill, point, prelude::*, px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::{color, tint, tokens};

actions!(
    field,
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
        Confirm,
        Cancel,
        Up,
        Down,
        Next,
        Previous
    ]
);

pub const KEY_CONTEXT: &str = "Field";

/// 預設鍵位：(按鍵, 動作名稱)。
pub const KEYS: &[(&str, &str)] = &[
    ("backspace", "field::Backspace"),
    ("delete", "field::Delete"),
    ("left", "field::Left"),
    ("right", "field::Right"),
    ("shift-left", "field::SelectLeft"),
    ("shift-right", "field::SelectRight"),
    ("cmd-a", "field::SelectAll"),
    ("home", "field::Home"),
    ("cmd-left", "field::Home"),
    ("end", "field::End"),
    ("cmd-right", "field::End"),
    ("cmd-v", "field::Paste"),
    ("cmd-x", "field::Cut"),
    ("cmd-c", "field::Copy"),
    ("enter", "field::Confirm"),
    ("escape", "field::Cancel"),
    ("up", "field::Up"),
    ("down", "field::Down"),
    ("tab", "field::Next"),
    ("shift-tab", "field::Previous"),
];

/// 給使用的人的事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldEvent {
    Changed(String),
    Confirm,
    Cancel,
    Up,
    Down,
    /// Tab、⇧Tab：一張單子裡有好幾欄時換到下一欄、上一欄。
    Next,
    Previous,
}

pub struct Field {
    focus: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    selecting: bool,
    /// 矮一號（側欄的搜尋）。
    compact: bool,
    /// 前面的小圖示（放大鏡）。
    icon: Option<&'static [u8]>,
}

impl EventEmitter<FieldEvent> for Field {}

impl Focusable for Field {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Field {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            content: SharedString::default(),
            placeholder: placeholder.into(),
            selected: 0..0,
            reversed: false,
            marked: None,
            last_layout: None,
            last_bounds: None,
            selecting: false,
            compact: false,
            icon: None,
        }
    }

    /// 矮一號、字小一號，前面可以放一個圖示（側欄的搜尋）。
    pub fn compact(mut self, icon: Option<&'static [u8]>) -> Self {
        self.compact = true;
        self.icon = icon;
        self
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    /// 換掉全部內容，游標移到最後。
    pub fn set_text(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.content = text.into();
        self.selected = self.content.len()..self.content.len();
        self.reversed = false;
        self.marked = None;
        cx.emit(FieldEvent::Changed(self.content.to_string()));
        cx.notify();
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus);
        cx.emit(FieldEvent::Changed(self.content.to_string()));
        cx.notify();
    }

    fn cursor(&self) -> usize {
        if self.reversed {
            self.selected.start
        } else {
            self.selected.end
        }
    }

    fn move_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = offset..offset;
        self.reversed = false;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.reversed {
            self.selected.start = offset;
        } else {
            self.selected.end = offset;
        }
        if self.selected.end < self.selected.start {
            self.reversed = !self.reversed;
            self.selected = self.selected.end..self.selected.start;
        }
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(i, _)| (i < offset).then_some(i))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(i, _)| (i > offset).then_some(i))
            .unwrap_or(self.content.len())
    }

    fn replace(&mut self, range: Range<usize>, text: &str) {
        self.content =
            (self.content[..range.start].to_owned() + text + &self.content[range.end..]).into();
        let at = range.start + text.len();
        self.selected = at..at;
        self.reversed = false;
        self.marked = None;
    }

    // ---------- 動作 ----------

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            let prev = self.previous_boundary(self.cursor());
            if prev == self.cursor() {
                return;
            }
            self.select_to(prev, window, cx);
        }
        self.replace(self.selected.clone(), "");
        self.changed(window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            let next = self.next_boundary(self.cursor());
            if next == self.cursor() {
                return;
            }
            self.select_to(next, window, cx);
        }
        self.replace(self.selected.clone(), "");
        self.changed(window, cx);
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selected.is_empty() {
            self.previous_boundary(self.cursor())
        } else {
            self.selected.start
        };
        self.move_to(to, window, cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selected.is_empty() {
            self.next_boundary(self.cursor())
        } else {
            self.selected.end
        };
        self.move_to(to, window, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor()), window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor()), window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx);
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), window, cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
            // 單行：換行變空白。
            let text = text.replace(['\r', '\n'], " ");
            self.replace(self.selected.clone(), &text);
            self.changed(window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected.clone()].to_string(),
            ));
            self.replace(self.selected.clone(), "");
            self.changed(window, cx);
        }
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.selecting = true;
        let at = self.index_for(ev.position);
        if ev.modifiers.shift {
            self.select_to(at, window, cx);
        } else {
            self.move_to(at, window, cx);
        }
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            self.select_to(self.index_for(ev.position), window, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn index_for(&self, p: Point<Pixels>) -> usize {
        let (Some(b), Some(line)) = (self.last_bounds, self.last_layout.as_ref()) else {
            return 0;
        };
        if self.content.is_empty() || p.y < b.top() {
            return 0;
        }
        if p.y > b.bottom() {
            return self.content.len();
        }
        line.closest_index_for_x(p.x - b.left())
    }

    // ---------- UTF-16（輸入法介面用 UTF-16 位置） ----------

    fn utf8_of(&self, offset: usize) -> usize {
        let (mut utf8, mut utf16) = (0, 0);
        for ch in self.content.chars() {
            if utf16 >= offset {
                break;
            }
            utf16 += ch.len_utf16();
            utf8 += ch.len_utf8();
        }
        utf8
    }

    fn utf16_of(&self, offset: usize) -> usize {
        let (mut utf8, mut utf16) = (0, 0);
        for ch in self.content.chars() {
            if utf8 >= offset {
                break;
            }
            utf8 += ch.len_utf8();
            utf16 += ch.len_utf16();
        }
        utf16
    }

    fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.utf16_of(r.start)..self.utf16_of(r.end)
    }

    fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.utf8_of(r.start)..self.utf8_of(r.end)
    }
}

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected),
            reversed: self.reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = self.range_from_utf16(&range_utf16);
        self.reversed = false;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        self.replace(range, text);
        self.changed(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        new_selected_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        self.content =
            (self.content[..range.start].to_owned() + text + &self.content[range.end..]).into();
        self.marked = (!text.is_empty()).then(|| range.start..range.start + text.len());
        let start16 = self.utf16_of(range.start);
        let len16 = text.encode_utf16().count();
        self.selected = new_selected_utf16
            .map(|s| {
                self.range_from_utf16(&(start16 + s.start.min(len16)..start16 + s.end.min(len16)))
            })
            .unwrap_or_else(|| range.start + text.len()..range.start + text.len());
        self.reversed = false;
        // 組字中不送 Changed：等確定的字進來（replace_text_in_range）再搜尋。
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        // 還沒有字（畫的是提示文字）：輸入法候選窗放在欄位最左邊。
        if self.content.is_empty() {
            return Some(Bounds::new(
                bounds.origin,
                size(px(0.0), bounds.size.height),
            ));
        }
        let line = self.last_layout.as_ref()?;
        if line.text != self.content {
            return None;
        }
        let range = self.range_from_utf16(&range_utf16);
        Some(Bounds::from_corners(
            point(bounds.left() + line.x_for_index(range.start), bounds.top()),
            point(bounds.left() + line.x_for_index(range.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let local = self.last_bounds?.localize(&p)?;
        let line = self.last_layout.as_ref()?;
        if line.text != self.content {
            return None;
        }
        Some(self.utf16_of(line.closest_index_for_x(local.x)))
    }
}

impl Render for Field {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let c = t.color;
        let focused = self.focus.is_focused(window);
        let id = cx.entity_id().as_u64();
        div()
            .debug_selector(|| format!("field-{id}"))
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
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
            .on_action(cx.listener(|_, _: &Confirm, _, cx| cx.emit(FieldEvent::Confirm)))
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(FieldEvent::Cancel)))
            .on_action(cx.listener(|_, _: &Up, _, cx| cx.emit(FieldEvent::Up)))
            .on_action(cx.listener(|_, _: &Down, _, cx| cx.emit(FieldEvent::Down)))
            .on_action(cx.listener(|_, _: &Next, _, cx| cx.emit(FieldEvent::Next)))
            .on_action(cx.listener(|_, _: &Previous, _, cx| cx.emit(FieldEvent::Previous)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(2.0))
            .pt(px(if self.compact { 4.0 } else { 7.0 }))
            // 寫字的地方是一條線；游標在裡面時是兩倍粗的藍線（留一樣高，字不會跳）。
            .pb(px(
                if self.compact { 4.0 } else { 7.0 } + if focused { 0.0 } else { 1.0 }
            ))
            .map(|d| {
                if focused {
                    d.border_b_2()
                } else {
                    d.border_b_1()
                }
            })
            .border_color(color(if focused { c.voice_a } else { c.line_control }))
            .text_size(px(if self.compact { 13.0 } else { 14.0 }))
            .line_height(px(if self.compact { 18.0 } else { 22.0 }))
            .text_color(color(c.ink_body))
            .children(
                self.icon
                    .map(|i| crate::form::icon(i, 12.0, color(c.ink_soft))),
            )
            .child(div().flex_1().min_w_0().child(TextLine {
                field: cx.entity(),
                placeholder: color(c.ink_soft),
                caret: color(c.voice_a),
                selection: tint(c.voice_a.alpha(0.22)),
            }))
    }
}

/// 畫一行文字、選取與游標，並把輸入法接到這個範圍。
struct TextLine {
    field: Entity<Field>,
    placeholder: gpui::Hsla,
    caret: gpui::Hsla,
    selection: gpui::Hsla,
}

struct Prepaint {
    line: Option<ShapedLine>,
    caret: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl Element for TextLine {
    type RequestLayoutState = ();
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Prepaint {
        let f = self.field.read(cx);
        let style = window.text_style();
        let (text, text_color) = if f.content.is_empty() {
            (f.placeholder.clone(), self.placeholder)
        } else {
            (f.content.clone(), style.color)
        };
        let run = TextRun {
            len: text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        // 組字中的文字加底線。
        let runs = match f.marked.as_ref() {
            Some(m) if !f.content.is_empty() => [
                TextRun {
                    len: m.start,
                    ..run.clone()
                },
                TextRun {
                    len: m.end - m.start,
                    underline: Some(UnderlineStyle {
                        color: Some(run.color),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: text.len() - m.end,
                    ..run.clone()
                },
            ]
            .into_iter()
            .filter(|r| r.len > 0)
            .collect(),
            _ => vec![run],
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(text, font_size, &runs, None);
        let (caret, selection) = if f.selected.is_empty() {
            let x = if f.content.is_empty() {
                px(0.0)
            } else {
                line.x_for_index(f.cursor())
            };
            (
                Some(fill(
                    Bounds::new(
                        point(bounds.left() + x, bounds.top()),
                        size(px(1.5), bounds.size.height),
                    ),
                    self.caret,
                )),
                None,
            )
        } else {
            (
                None,
                Some(fill(
                    Bounds::from_corners(
                        point(
                            bounds.left() + line.x_for_index(f.selected.start),
                            bounds.top(),
                        ),
                        point(
                            bounds.left() + line.x_for_index(f.selected.end),
                            bounds.bottom(),
                        ),
                    ),
                    self.selection,
                )),
            )
        };
        Prepaint {
            line: Some(line),
            caret,
            selection,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint: &mut Prepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.field.read(cx).focus.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.field.clone()),
            cx,
        );
        if let Some(s) = prepaint.selection.take() {
            window.paint_quad(s);
        }
        let Some(line) = prepaint.line.take() else {
            return;
        };
        let _ = line.paint(
            bounds.origin,
            window.line_height(),
            gpui::TextAlign::Left,
            None,
            window,
            cx,
        );
        if focus.is_focused(window)
            && let Some(c) = prepaint.caret.take()
        {
            window.paint_quad(c);
        }
        self.field.update(cx, |f, _| {
            f.last_layout = Some(line);
            f.last_bounds = Some(bounds);
        });
    }
}
