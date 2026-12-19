//! 設定式的版面（設定視窗、歡迎設定共用）：一組一組的卡片，每一列左邊是標籤與一行說明，
//! 右邊是控制項，列與列之間一條細線（設計畫布「Plume 1.0 最終成品」的設定視窗）。
//! 還有開關、分類的圖示方塊與一組單色圖示。

use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, FontWeight, Hsla, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, Window, div, prelude::*, px,
};

use crate::plume_theme::{UiTokens, fonts};
use crate::{color, hair, shadow, tokens};

/// 卡片的圓角。
pub const CARD_RADIUS: f32 = 10.0;
/// 一列最矮的高度。
pub const ROW_MIN_HEIGHT: f32 = 46.0;

/// 一組：上面一行小標題（可以沒有），下面一張卡片，列與列之間細線。
pub fn group(t: &UiTokens, name: Option<SharedString>, rows: Vec<AnyElement>) -> gpui::Div {
    let c = t.color;
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .children(name.map(|n| {
            div()
                .pl(px(2.0))
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(c.ink_soft))
                .child(n)
        }))
        .child(card(t).children(rows.into_iter().enumerate().map(|(i, r)| {
            div()
                .when(i > 0, |d| d.border_t_1().border_color(hair(t)))
                .child(r)
        })))
}

/// 一組的卡片（白底、細框、圓角）。
pub fn card(t: &UiTokens) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .rounded(px(CARD_RADIUS))
        .bg(color(t.color.surface_card))
        .border_1()
        .border_color(hair(t))
}

/// 一列：左邊標籤（下面一行說明），右邊控制項；`below` 是整列寬的補充（命令、清單）。
#[derive(IntoElement)]
pub struct Row {
    label: SharedString,
    sub: Option<AnyElement>,
    control: Option<AnyElement>,
    below: Option<AnyElement>,
    lead: Option<AnyElement>,
}

impl Row {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            sub: None,
            control: None,
            below: None,
            lead: None,
        }
    }

    /// 標籤下面一行說明（字）。
    pub fn note(mut self, t: &UiTokens, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        if !text.is_empty() {
            self.sub = Some(note(t, text).into_any_element());
        }
        self
    }

    /// 標籤下面的說明（任意內容）。
    pub fn subtitle(mut self, el: impl IntoElement) -> Self {
        self.sub = Some(el.into_any_element());
        self
    }

    pub fn control(mut self, el: impl IntoElement) -> Self {
        self.control = Some(el.into_any_element());
        self
    }

    pub fn below(mut self, el: impl IntoElement) -> Self {
        self.below = Some(el.into_any_element());
        self
    }

    /// 標籤左邊的記號（狀態點、勾選框）。
    pub fn lead(mut self, el: impl IntoElement) -> Self {
        self.lead = Some(el.into_any_element());
        self
    }
}

impl RenderOnce for Row {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let c = t.color;
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .min_h(px(ROW_MIN_HEIGHT))
            .px(px(16.0))
            .py(px(10.0))
            .justify_center()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.0))
                    .children(self.lead)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .when(!self.label.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(px(13.0))
                                        .line_height(px(18.0))
                                        .text_color(color(c.ink_body))
                                        .child(self.label),
                                )
                            })
                            .children(self.sub),
                    )
                    .children(self.control.map(|el| div().flex_none().child(el))),
            )
            .children(self.below)
    }
}

/// 說明文字：小一號、淡一點、行距寬。
pub fn note(t: &UiTokens, text: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_size(px(11.5))
        .line_height(px(17.0))
        .text_color(color(t.color.ink_soft))
        .child(text.into())
}

/// 一段等寬的字（命令、路徑），放在淡底的框裡，可以選取複製。
pub fn code_block(t: &UiTokens, text: impl Into<SharedString>) -> gpui::Div {
    let c = t.color;
    div()
        .px(px(12.0))
        .py(px(9.0))
        .rounded(px(7.0))
        .bg(color(c.surface_mist))
        .font_family(fonts::MONO)
        .text_size(px(12.0))
        .line_height(px(18.0))
        .text_color(color(c.ink_body))
        .child(text.into())
}

type ToggleHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// 開關（macOS 的 switch）：藍色是開。
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    on: bool,
    disabled: bool,
    on_toggle: Option<ToggleHandler>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, on: bool) -> Self {
        Self {
            id: id.into(),
            on,
            disabled: false,
            on_toggle: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 點了：參數是切換後的值。
    pub fn on_toggle(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let c = t.color;
        let on = self.on;
        let track = if on {
            color(c.voice_a)
        } else {
            color(c.line_control)
        };
        let mut d = div()
            .id(self.id)
            .flex_none()
            .w(px(32.0))
            .h(px(19.0))
            .rounded_full()
            .bg(track)
            .relative()
            .when(self.disabled, |d| d.opacity(0.5))
            .child(
                div()
                    .absolute()
                    .top(px(2.0))
                    .left(px(if on { 15.0 } else { 2.0 }))
                    .size(px(15.0))
                    .rounded_full()
                    .bg(color(c.surface_card))
                    .shadow(vec![shadow(t.shadow_float)]),
            );
        if !self.disabled {
            d = d.cursor_pointer();
            if let Some(f) = self.on_toggle {
                d = d.on_click(move |_, w, cx| f(!on, w, cx));
            }
        }
        d
    }
}

/// 分類的圖示方塊：彩色的圓角方塊，白色的圖示（macOS 系統設定的樣子）。
pub fn icon_tile(icon: &'static [u8], bg: Hsla, size: f32) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(px(size * 0.3))
        .bg(bg)
        .child(
            gpui::svg()
                .data(icon)
                .size(px(size * 0.68))
                .text_color(gpui::white()),
        )
}

/// 單色圖示（`svg().data(..)` 照字的顏色上色）。
pub fn icon(data: &'static [u8], size: f32, ink: Hsla) -> gpui::Svg {
    gpui::svg()
        .data(data)
        .size(px(size))
        .flex_none()
        .text_color(ink)
}

/// 一組 16×16 的單色圖示：線條 1.5，圓頭。
pub mod icons {
    macro_rules! svg {
        ($body:literal) => {
            concat!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">"##,
                $body,
                "</svg>"
            )
            .as_bytes()
        };
    }

    /// 一般：齒輪。
    pub const GEAR: &[u8] = svg!(
        r##"<circle cx="8" cy="8" r="2.1"/><path d="M8 1.6v1.7M8 12.7v1.7M1.6 8h1.7M12.7 8h1.7M3.5 3.5l1.2 1.2M11.3 11.3l1.2 1.2M3.5 12.5l1.2-1.2M11.3 4.7l1.2-1.2"/><circle cx="8" cy="8" r="4.6"/>"##
    );
    /// 外觀：半黑的圓。
    pub const APPEARANCE: &[u8] = svg!(
        r##"<circle cx="8" cy="8" r="5.6"/><path d="M8 2.4a5.6 5.6 0 0 1 0 11.2z" fill="#000" stroke="none"/>"##
    );
    /// 終端：提示符號與底線。
    pub const TERMINAL: &[u8] = svg!(r##"<path d="M3 4.5l3.5 3.5L3 11.5M8.5 11.8h4.5"/>"##);
    /// 代理：四角的星。
    pub const SPARKLE: &[u8] = svg!(
        r##"<path d="M8 1.8c.5 3.4 2.3 5.2 5.9 5.9-3.6.7-5.4 2.5-5.9 6.5-.5-4-2.3-5.8-5.9-6.5 3.6-.7 5.4-2.5 5.9-5.9z" fill="#000" stroke-width="1"/>"##
    );
    /// 通知：鈴。
    pub const BELL: &[u8] = svg!(
        r##"<path d="M4.2 11.2V7.4a3.8 3.8 0 0 1 7.6 0v3.8l1.3 1.3H2.9z"/><path d="M6.7 14.2h2.6"/>"##
    );
    /// 交接：一來一往的箭頭。
    pub const HANDOFF: &[u8] = svg!(
        r##"<path d="M2.8 5.4h9.8M10.2 3l2.4 2.4-2.4 2.4M13.2 10.6H3.4M5.8 8.2l-2.4 2.4 2.4 2.4"/>"##
    );
    /// 遠端：地球。
    pub const GLOBE: &[u8] = svg!(
        r##"<circle cx="8" cy="8" r="5.9"/><path d="M2.3 8h11.4M8 2.1c-2.3 2.6-2.3 9.2 0 11.8M8 2.1c2.3 2.6 2.3 9.2 0 11.8"/>"##
    );
    /// 鍵盤。
    pub const KEYBOARD: &[u8] = svg!(
        r##"<rect x="1.6" y="4" width="12.8" height="8.4" rx="1.6"/><path d="M4.4 6.8h.1M7 6.8h.1M9.6 6.8h.1M12 6.8h.1M5.4 9.6h5.2" stroke-width="1.6"/>"##
    );
    /// 進階：三條滑桿。
    pub const SLIDERS: &[u8] = svg!(
        r##"<path d="M2.5 4.4h11M2.5 8h11M2.5 11.6h11"/><circle cx="5.6" cy="4.4" r="1.6" fill="#000"/><circle cx="10.6" cy="8" r="1.6" fill="#000"/><circle cx="6.8" cy="11.6" r="1.6" fill="#000"/>"##
    );
    /// 搜尋：放大鏡。
    pub const SEARCH: &[u8] =
        svg!(r##"<circle cx="7" cy="7" r="4.4"/><path d="M10.3 10.3l3.4 3.4"/>"##);
    /// 打勾。
    pub const CHECK: &[u8] = svg!(r##"<path d="M3.4 8.4l3 3 6.2-6.6" stroke-width="1.9"/>"##);
    /// 資料夾。
    pub const FOLDER: &[u8] = svg!(
        r##"<path d="M1.9 4.4c0-.7.5-1.2 1.2-1.2h3l1.5 1.6h5.3c.7 0 1.2.5 1.2 1.2v6.1c0 .7-.5 1.2-1.2 1.2H3.1c-.7 0-1.2-.5-1.2-1.2z"/>"##
    );
    /// 複製：兩張紙。
    pub const COPY: &[u8] = svg!(
        r##"<rect x="5.4" y="5.4" width="8.2" height="8.2" rx="1.5"/><path d="M10.6 5.2V3.6c0-.7-.5-1.2-1.2-1.2H3.6c-.7 0-1.2.5-1.2 1.2v5.8c0 .7.5 1.2 1.2 1.2h1.6"/>"##
    );
}
