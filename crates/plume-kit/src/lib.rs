//! Plume 的介面基礎組件（GPUI）。
//!
//! 顏色、間距、圓角、陰影都來自 `plume-theme` 生成的 tokens；光線（晨、午後、夜）存在
//! [`Theme`] 這個 GPUI global 裡，組件在 render 時讀取，切換光線只要 [`set_light`]。
//!
//! 樣式對照原型 `design/prototype/index.html`：`.quiet`、`.seg`、`.tabs`、`.trow`、`.hint`、`kbd`、`.pane`。

pub mod field;
pub mod palette;

use std::rc::Rc;

pub use field::{Field, FieldEvent};
use gpui::{
    Animation, AnimationExt, App, BoxShadow, ClickEvent, Div, ElementId, FontWeight, Global, Hsla,
    IntoElement, Pixels, RenderOnce, SharedString, Size, Window, div, linear_color_stop,
    linear_gradient, point, prelude::*, px, relative, transparent_black,
};
pub use palette::{Command, Palette, PaletteEvent};
pub use plume_theme;
use plume_theme::{Light, Rgb, SHAPE, Shadow, Tint, UiTokens, fonts};

// ---------- 主題 ----------

/// 目前的介面光線。
#[derive(Debug, Clone, Copy, Default)]
pub struct Theme {
    pub light: Light,
}

impl Global for Theme {}

pub fn init(cx: &mut App, light: Light) {
    cx.set_global(Theme { light });
    apply_motion(cx);
}

/// 動效時長（原型 v0.3：.15 / .2 / .4s）。
pub mod motion {
    use std::time::Duration;
    pub const FAST: Duration = Duration::from_millis(150);
    pub const BASE: Duration = Duration::from_millis(200);
    pub const SLOW: Duration = Duration::from_millis(400);
}

/// 原型的 `cubic-bezier(.22,.61,.36,1)`：近似 ease-out cubic。
pub fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// 系統設定了「減少動態效果」。
struct SystemReduceMotion(bool);

impl Global for SystemReduceMotion {}

/// 記下系統的「減少動態效果」。
pub fn set_system_reduce_motion(cx: &mut App, on: bool) {
    cx.set_global(SystemReduceMotion(on));
    apply_motion(cx);
}

/// 夜裡不做動效（原型：夜的動效時長是 0），系統要求減少動態效果時也不做。
fn apply_motion(cx: &mut App) {
    let system = cx.try_global::<SystemReduceMotion>().is_some_and(|r| r.0);
    let night = light(cx) == Light::Night;
    cx.set_reduce_motion(system || night);
}

/// 雙線：計劃線（粉色虛線）在上，實際線（墨色）在下；間距 = (1 − 已完成 / 計劃步驟) × 24px，
/// 實際線的長度是完成的比例。只表達已知計劃：代理加步驟時兩線會再分開。做完時重合並加粗，然後靜止。
/// 進度變了從 `from` 滑到 `to`（0.4 秒）；`id` 要隨進度改變，動畫才會重新開始。
pub fn two_lines(t: &UiTokens, id: impl Into<ElementId>, from: f32, to: f32) -> Div {
    let (from, to) = (from.clamp(0.0, 1.0), to.clamp(0.0, 1.0));
    let line = |d: Div, r: f32| {
        let joint = r >= 1.0;
        d.top(px(if joint { 0.5 } else { 1.0 + (1.0 - r) * 24.0 }))
            .w(relative(r))
            .h(px(if joint { 2.0 } else { 1.0 }))
    };
    let actual = line(div().absolute().left_0().bg(color(t.color.ink_body)), from).with_animation(
        id,
        Animation::new(motion::SLOW).with_easing(ease),
        move |d, k| line(d, if k >= 1.0 { to } else { from + (to - from) * k }),
    );
    div()
        .relative()
        .h(px(27.0))
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(1.0))
                .border_t_1()
                .border_dashed()
                .border_color(color(t.color.voice_b)),
        )
        .child(actual)
}

/// 浮層出現：從下面 4px 淡入（不透明度與不超過 4px 的位移，0.2 秒）。`top` 是停下來的位置。
pub fn rise(id: impl Into<ElementId>, top: f32, el: Div) -> impl IntoElement {
    el.top(px(top + 4.0)).opacity(0.0).with_animation(
        id,
        Animation::new(motion::BASE).with_easing(ease),
        move |d, t| d.top(px(top + 4.0 * (1.0 - t))).opacity(t),
    )
}

pub fn light(cx: &App) -> Light {
    cx.try_global::<Theme>()
        .map(|t| t.light)
        .unwrap_or_default()
}

pub fn tokens(cx: &App) -> &'static UiTokens {
    light(cx).tokens()
}

/// 切換光線並重畫所有視窗。快取的視圖（例如終端面板）要由呼叫端自己通知。
pub fn set_light(cx: &mut App, light: Light) {
    cx.set_global(Theme { light });
    apply_motion(cx);
    cx.refresh_windows();
}

pub fn color(c: Rgb) -> Hsla {
    gpui::rgb(c.0).into()
}

pub fn tint(t: Tint) -> Hsla {
    let mut h = color(t.rgb);
    h.a = t.alpha;
    h
}

pub fn shadow(s: Shadow) -> BoxShadow {
    BoxShadow {
        color: tint(s.color),
        offset: point(px(0.0), px(s.y)),
        blur_radius: px(s.blur),
        spread_radius: px(0.0),
        inset: false,
    }
}

/// 面板陰影加上緣內側的 1px 高光（原型的 `--shadow-panel`）。
pub fn panel_shadows(t: &UiTokens) -> Vec<BoxShadow> {
    vec![
        shadow(t.shadow_panel),
        BoxShadow {
            color: tint(t.panel_highlight),
            offset: point(px(0.0), px(1.0)),
            blur_radius: px(0.0),
            spread_radius: px(0.0),
            inset: true,
        },
    ]
}

// ---------- 紙 ----------

/// 紙：底色、午後的窗光、幾處很淡的光暈。放在根元素裡當第一個子元素，鋪滿、不接收滑鼠。
/// 換到午後時，窗光從上緣落下（0.4 秒）。
///
/// GPUI 沒有放射漸層：光暈用「透明的橢圓 + 大範圍模糊的陰影」近似 CSS 的 radial-gradient。
pub fn paper(t: &UiTokens, size: Size<Pixels>) -> Div {
    let (w, h) = (f32::from(size.width), f32::from(size.height));
    let mut d = div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .bg(color(t.color.surface_paper));
    for g in t.glows {
        let (rx, ry) = (g.radius.0 * w * g.fade, g.radius.1 * h * g.fade);
        let (cx, cy) = (g.center.0 * w, g.center.1 * h);
        // 核心取半徑的一半，其餘交給模糊：中心最濃，到 fade 處接近透明。
        let (cw, ch) = (rx, ry);
        d = d.child(
            div()
                .absolute()
                .left(px(cx - cw / 2.0))
                .top(px(cy - ch / 2.0))
                .w(px(cw))
                .h(px(ch))
                .rounded_full()
                .shadow(vec![BoxShadow {
                    color: tint(g.tint),
                    offset: point(px(0.0), px(0.0)),
                    blur_radius: px(rx.min(ry) * 0.6),
                    spread_radius: px(0.0),
                    inset: false,
                }]),
        );
    }
    if let Some(l) = t.light_layer {
        let mut clear = tint(l.tint);
        clear.a = 0.0;
        let full = h * l.stop;
        d = d.child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                .h(px(full))
                .bg(linear_gradient(
                    180.0,
                    linear_color_stop(tint(l.tint), 0.0),
                    linear_color_stop(clear, 1.0),
                ))
                .with_animation(
                    "window-light",
                    Animation::new(motion::SLOW).with_easing(ease),
                    move |d, k| d.h(px(full * k)).opacity(k),
                ),
        );
    }
    d
}

/// 面板卡片：白紙、髮絲邊框、卡片圓角；聚焦時浮起來。
pub fn card(t: &UiTokens, focused: bool) -> Div {
    let d = div()
        .border_1()
        .rounded(px(SHAPE.radius_control + 4.0))
        .bg(color(t.color.surface_card));
    // 焦點：淡藍的框加浮起的陰影；其他的只有髮絲框。
    if focused {
        d.border_color(color(t.color.voice_a).opacity(0.45))
            .shadow(panel_shadows(t))
    } else {
        d.border_color(color(t.color.line_hair))
    }
}

/// 髮絲分隔線的顏色。
pub fn hair(t: &UiTokens) -> Hsla {
    color(t.color.line_hair)
}

// ---------- 文字 ----------

/// 序號與計數：襯線斜體（I、II、III）。
pub fn numeral(t: &UiTokens, text: impl Into<SharedString>, size: f32) -> Div {
    div()
        .font_family(fonts::NUMERAL)
        .italic()
        .text_size(px(size))
        .text_color(color(t.color.ink_soft))
        .child(text.into())
}

/// 區段標題：明朝體。
pub fn heading(t: &UiTokens, text: impl Into<SharedString>, size: f32) -> Div {
    // 系統字、半粗：和按鈕、分頁同一套字（明朝體和介面字混在一起顯得亂）。
    title(t, text, (size - 2.0).max(13.0))
}

/// 等寬的小字：路徑、分支、指令。
pub fn mono(t: &UiTokens, text: impl Into<SharedString>) -> Div {
    div()
        .font_family(fonts::MONO)
        .text_size(px(12.0))
        .text_color(color(t.color.ink_soft))
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .child(text.into())
}

/// 鍵帽：`⌘K`。
pub fn kbd(t: &UiTokens, keys: impl Into<SharedString>) -> Div {
    div()
        .px(px(5.0))
        .py(px(1.0))
        .border_1()
        .border_color(color(t.color.line_control))
        .rounded(px(SHAPE.radius_mark))
        .font_family(fonts::MONO)
        .text_size(px(12.0))
        .text_color(color(t.color.ink_muted))
        .child(keys.into())
}

/// 提示框（原型的 `.hint`）：淡底、小字，放一行或幾行提示。
pub fn hint_bar(t: &UiTokens) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .px(px(12.0))
        .py(px(9.0))
        .rounded(px(SHAPE.radius_control))
        .bg(color(t.color.surface_glass))
        .text_size(px(13.0))
        .text_color(color(t.color.ink_muted))
}

// ---------- 按鈕 ----------

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type SelectHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// 按鈕。預設是安靜的次要按鈕（髮絲框、紙底）；`primary` 是此刻要做的那一個（藍底，
/// 一個區塊最多一個）；`ghost` 沒有框，用於更次要的動作。
#[derive(IntoElement)]
pub struct QuietButton {
    id: ElementId,
    label: SharedString,
    keys: Option<SharedString>,
    ghost: bool,
    primary: bool,
    small: bool,
    disabled: bool,
    on_click: Option<ClickHandler>,
}

impl QuietButton {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            keys: None,
            ghost: false,
            primary: false,
            small: false,
            disabled: false,
            on_click: None,
        }
    }

    pub fn ghost(mut self) -> Self {
        self.ghost = true;
        self
    }

    /// 此刻要做的動作：藍底白字。
    pub fn primary(mut self) -> Self {
        self.primary = true;
        self
    }

    /// 矮一點（列表裡、標題列上）。
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 在標籤前面顯示快捷鍵。
    pub fn keys(mut self, keys: impl Into<SharedString>) -> Self {
        self.keys = Some(keys.into());
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for QuietButton {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let c = t.color;
        let (bg, border, text) = match (self.disabled, self.primary, self.ghost) {
            (true, _, _) => (
                transparent_black(),
                color(c.line_hair),
                color(c.ink_soft).opacity(0.7),
            ),
            (false, true, _) => (color(c.voice_a), color(c.voice_a), color(c.surface_card)),
            (false, false, true) => (transparent_black(), transparent_black(), color(c.ink_muted)),
            (false, false, false) => (
                color(c.surface_card),
                color(c.line_strong),
                color(c.ink_body),
            ),
        };
        let mut d = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.0))
            .h(px(if self.small { 24.0 } else { 28.0 }))
            .px(px(if self.small { 9.0 } else { 12.0 }))
            .rounded(px(SHAPE.radius_control - 1.0))
            .border_1()
            .border_color(border)
            .bg(bg)
            .text_size(px(if self.small { 12.0 } else { 13.0 }))
            .font_weight(FontWeight::MEDIUM)
            .text_color(text)
            .whitespace_nowrap()
            .when(!self.ghost && !self.disabled && !self.primary, |d| {
                d.shadow(vec![shadow(t.shadow_float)])
            })
            .children(self.keys.map(|k| {
                div()
                    .font_family(fonts::MONO)
                    .text_size(px(11.0))
                    .text_color(if self.primary {
                        color(c.surface_card).opacity(0.8)
                    } else {
                        color(c.ink_soft)
                    })
                    .child(k)
            }))
            .child(self.label);
        if !self.disabled {
            let (ghost, primary) = (self.ghost, self.primary);
            d = d.cursor_pointer().hover(move |s| {
                if primary {
                    s.bg(color(c.voice_a).opacity(0.88))
                } else if ghost {
                    s.bg(color(c.surface_glass)).text_color(color(c.ink_body))
                } else {
                    s.bg(color(c.surface_glass))
                }
            });
            if let Some(f) = self.on_click {
                d = d.on_click(move |e, w, cx| f(e, w, cx));
            }
        }
        d
    }
}

/// 分段選擇（原型的 `.seg`）：例如佈局的單欄、並排、網格。[`Segmented::chosen`] 可以選中好幾個
/// （多選時點一下是切換，由 `on_select` 決定）。
#[derive(IntoElement)]
pub struct Segmented {
    id: SharedString,
    items: Vec<SharedString>,
    selected: Vec<usize>,
    on_select: Option<SelectHandler>,
}

impl Segmented {
    pub fn new(
        id: impl Into<SharedString>,
        items: impl IntoIterator<Item = impl Into<SharedString>>,
        selected: usize,
    ) -> Self {
        Self {
            id: id.into(),
            items: items.into_iter().map(Into::into).collect(),
            selected: vec![selected],
            on_select: None,
        }
    }

    /// 選中的（多選）。
    pub fn chosen(mut self, selected: impl IntoIterator<Item = usize>) -> Self {
        self.selected = selected.into_iter().collect();
        self
    }

    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Segmented {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let c = t.color;
        // macOS 的分段控制：淺槽、選中的一格浮起來。
        let mut d = div()
            .flex()
            .flex_none()
            .gap(px(2.0))
            .p(px(2.0))
            .rounded(px(SHAPE.radius_control))
            .bg(color(c.surface_mist));
        for (i, label) in self.items.into_iter().enumerate() {
            let on = self.selected.contains(&i);
            let mut item = div()
                .id(ElementId::NamedInteger(self.id.clone(), i as u64))
                .flex()
                .items_center()
                .h(px(22.0))
                .px(px(11.0))
                .rounded(px(SHAPE.radius_control - 2.0))
                .text_size(px(12.0))
                .whitespace_nowrap()
                .cursor_pointer()
                .child(label);
            item = if on {
                item.bg(color(c.surface_card))
                    .shadow(vec![shadow(t.shadow_float)])
                    .text_color(color(c.ink_body))
                    .font_weight(FontWeight::SEMIBOLD)
            } else {
                item.text_color(color(c.ink_muted))
                    .font_weight(FontWeight::MEDIUM)
                    .hover(move |s| s.text_color(color(c.ink_body)))
            };
            if let Some(f) = self.on_select.clone() {
                item = item.on_click(move |_, w, cx| f(i, w, cx));
            }
            d = d.child(item);
        }
        // 外面再包一層 flex：放在一般的 div 裡也不會被拉滿整行。
        div().flex().child(d)
    }
}

/// 分頁標籤（原型的 `.tabs`）：選中的那一頁底下一條藍線；可帶計數。
#[derive(IntoElement)]
pub struct Tabs {
    id: SharedString,
    items: Vec<(SharedString, Option<usize>)>,
    selected: usize,
    on_select: Option<SelectHandler>,
}

impl Tabs {
    pub fn new(id: impl Into<SharedString>, selected: usize) -> Self {
        Self {
            id: id.into(),
            items: Vec::new(),
            selected,
            on_select: None,
        }
    }

    pub fn tab(mut self, label: impl Into<SharedString>, count: Option<usize>) -> Self {
        self.items.push((label.into(), count));
        self
    }

    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Tabs {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let c = t.color;
        let mut d = div()
            .flex()
            .flex_none()
            .items_end()
            .gap(px(14.0))
            .h(px(40.0))
            .px(px(16.0))
            .border_b_1()
            .border_color(hair(t));
        for (i, (label, count)) in self.items.into_iter().enumerate() {
            let on = i == self.selected;
            let mut tab = div()
                .id(ElementId::NamedInteger(self.id.clone(), i as u64))
                .flex()
                .items_center()
                .gap(px(5.0))
                .h(px(32.0))
                .border_b_2()
                .text_size(px(13.0))
                .whitespace_nowrap()
                .cursor_pointer()
                .child(label)
                .children(count.map(|n| badge(t, n, on)));
            tab = if on {
                tab.border_color(color(c.voice_a))
                    .text_color(color(c.ink_body))
                    .font_weight(FontWeight::SEMIBOLD)
            } else {
                tab.border_color(transparent_black())
                    .text_color(color(c.ink_muted))
                    .font_weight(FontWeight::MEDIUM)
                    .hover(move |s| s.text_color(color(c.ink_body)))
            };
            if let Some(f) = self.on_select.clone() {
                tab = tab.on_click(move |_, w, cx| f(i, w, cx));
            }
            d = d.child(tab);
        }
        d
    }
}

/// 計數的小圓角標（分頁、列表）。`strong` 時用藍。
pub fn badge(t: &UiTokens, n: usize, strong: bool) -> Div {
    let c = t.color;
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .min_w(px(18.0))
        .h(px(16.0))
        .px(px(5.0))
        .rounded(px(8.0))
        .bg(color(if strong {
            c.voice_a_wash
        } else {
            c.surface_mist
        }))
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(if strong { c.voice_a } else { c.ink_muted }))
        .child(n.to_string())
}

/// 功能性的標題：系統字、半粗（明朝體只留給少數展示的地方）。
pub fn title(t: &UiTokens, text: impl Into<SharedString>, size: f32) -> Div {
    div()
        .text_size(px(size))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(t.color.ink_body))
        .child(text.into())
}

/// 小標籤：側欄區段的名稱（「終端」「代理」）。
pub fn eyebrow(t: &UiTokens, text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(t.color.ink_soft))
        .child(text.into())
}

/// 狀態的小圓點：等你（藍、外圈）、執行中（天藍）、出錯、待續（粉）、其他（灰）。
pub fn status_dot(t: &UiTokens, tone: Tone, active: bool) -> Div {
    let c = t.color;
    let (fill, ring) = match (tone, active) {
        (Tone::Now, _) => (c.voice_a, Some(c.voice_a_wash)),
        (Tone::Error, _) => (c.state_error, None),
        (Tone::Pending, _) => (c.voice_b, None),
        (Tone::Quiet, true) => (c.voice_a_sky, None),
        (Tone::Quiet, false) => (c.line_strong, None),
    };
    let dot = div().size(px(7.0)).rounded_full().bg(color(fill));
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(13.0))
        .rounded_full()
        .when_some(ring, |d, r| d.bg(color(r)))
        .child(dot)
}

// ---------- 列表 ----------

/// 狀態文字的語氣。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// 一般：灰。
    Quiet,
    /// 需要你：藍、粗。
    Now,
    /// 出錯：錯誤色。
    Error,
    /// 待續：粉（粉只用在計劃線、引文、待續三處）。
    Pending,
}

/// 活動軌跡上的一個刻度（一次工具呼叫）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tick {
    /// 0 是軌跡最左（最舊），1 是現在。
    pub pos: f32,
    pub kind: TickKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickKind {
    Step,
    Failed,
    /// 剛剛發生（藍：此刻）。
    Now,
}

/// 側欄的一列（原型的 `.trow`）：序號、名稱、狀態、一行說明、活動軌跡。
#[derive(IntoElement)]
pub struct Row {
    id: ElementId,
    index: SharedString,
    name: SharedString,
    status: Option<(SharedString, Tone)>,
    meta: Option<SharedString>,
    trail: Vec<Tick>,
    current: bool,
    on_click: Option<ClickHandler>,
}

impl Row {
    pub fn new(
        id: impl Into<ElementId>,
        index: impl Into<SharedString>,
        name: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            index: index.into(),
            name: name.into(),
            status: None,
            meta: None,
            trail: Vec::new(),
            current: false,
            on_click: None,
        }
    }

    pub fn status(mut self, text: impl Into<SharedString>, tone: Tone) -> Self {
        self.status = Some((text.into(), tone));
        self
    }

    pub fn meta(mut self, text: impl Into<SharedString>) -> Self {
        self.meta = Some(text.into());
        self
    }

    /// 活動軌跡：每次工具呼叫一個刻度，按時間排，不換算成速度。
    pub fn trail(mut self, ticks: Vec<Tick>) -> Self {
        self.trail = ticks;
        self
    }

    pub fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

/// 狀態文字。
pub fn status_text(t: &UiTokens, text: impl Into<SharedString>, tone: Tone) -> Div {
    let c = t.color;
    let d = div()
        .flex_none()
        .text_size(px(13.0))
        .whitespace_nowrap()
        .child(text.into());
    match tone {
        Tone::Quiet => d.text_color(color(c.ink_muted)),
        Tone::Now => d
            .text_color(color(c.voice_a))
            .font_weight(FontWeight::SEMIBOLD),
        Tone::Error => d
            .text_color(color(c.state_error))
            .font_weight(FontWeight::MEDIUM),
        Tone::Pending => d
            .text_color(color(c.voice_b))
            .font_weight(FontWeight::MEDIUM),
    }
}

impl RenderOnce for Row {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let c = t.color;
        let mut d = div()
            .id(self.id)
            .flex()
            .gap(px(8.0))
            .w_full()
            .py(px(7.0))
            .pl(px(8.0))
            .pr(px(10.0))
            .rounded(px(SHAPE.radius_control))
            .cursor_pointer()
            .child(
                numeral(t, self.index, 13.0)
                    .w(px(18.0))
                    .flex_none()
                    .pt(px(1.0)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(color(c.ink_body))
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(self.name),
                            )
                            .children(
                                self.status
                                    .map(|(s, tone)| status_text(t, s, tone).text_size(px(12.0))),
                            ),
                    )
                    .children(self.meta.map(|m| {
                        div()
                            .text_size(px(12.0))
                            .text_color(color(c.ink_soft))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(m)
                    }))
                    .when(!self.trail.is_empty(), |d| {
                        d.child(
                            div()
                                .relative()
                                .mt(px(4.0))
                                .h(px(6.0))
                                .w_full()
                                .child(
                                    div()
                                        .absolute()
                                        .left_0()
                                        .right_0()
                                        .bottom_0()
                                        .h(px(1.0))
                                        .bg(hair(t)),
                                )
                                .children(self.trail.iter().map(|tk| {
                                    let (h, c) = match tk.kind {
                                        TickKind::Step => (4.0, c.ink_muted),
                                        TickKind::Failed => (6.0, c.state_error),
                                        TickKind::Now => (6.0, c.voice_a),
                                    };
                                    div()
                                        .absolute()
                                        .bottom_0()
                                        .left(relative(tk.pos.clamp(0.0, 1.0)))
                                        .ml(px(-1.5))
                                        .w(px(1.5))
                                        .h(px(h))
                                        .bg(color(c))
                                })),
                        )
                    }),
            );
        d = if self.current {
            d.bg(color(c.surface_mist))
        } else {
            d.hover(move |s| s.bg(color(c.surface_glass)))
        };
        if let Some(f) = self.on_click {
            d = d.on_click(move |e, w, cx| f(e, w, cx));
        }
        d
    }
}

/// 羅馬數字序號：1 → I。超過 16 用阿拉伯數字。
pub fn roman(n: usize) -> String {
    const R: [&str; 16] = [
        "I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X", "XI", "XII", "XIII", "XIV",
        "XV", "XVI",
    ];
    n.checked_sub(1)
        .and_then(|i| R.get(i))
        .map(|s| s.to_string())
        .unwrap_or_else(|| n.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tint_keeps_alpha() {
        let h = tint(Rgb(0x2a6fa8).alpha(0.3));
        assert!((h.a - 0.3).abs() < 1e-6);
        assert!((color(Rgb(0xffffff)).l - 1.0).abs() < 1e-6);
    }

    #[test]
    fn roman_numerals() {
        assert_eq!(roman(1), "I");
        assert_eq!(roman(9), "IX");
        assert_eq!(roman(17), "17");
        assert_eq!(roman(0), "0");
    }
}
