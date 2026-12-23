//! Plume 的介面基礎組件（GPUI）。
//!
//! 顏色、間距、圓角、陰影都來自 `plume-theme` 生成的 tokens；光線（晨、午後、夜）存在
//! [`Theme`] 這個 GPUI global 裡，組件在 render 時讀取，切換光線只要 [`set_light`]。
//!
//! 樣式對照原型 `design/prototype/index.html`：`.quiet`、`.seg`、`.tabs`、`.trow`、`.hint`、`kbd`、`.pane`。

pub mod field;
pub mod form;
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

/// 雙線：計劃線（灰色虛線）在上，實際線（墨色）在下；間距 = (1 − 已完成 / 計劃步驟) × 24px，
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
                .border_color(color(t.color.line_control)),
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
        d = d.child(window_beams(l.tint, w, h));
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

/// 午後的窗格光影：從右上斜照進來的三道光帶（和垂直方向差 30°），上端最亮、往下淡掉。
/// 畫在紙上、所有內容之下，所以只出現在背景與空白處；換到午後時 0.4 秒淡入，之後不動。
fn window_beams(warm: Tint, w: f32, h: f32) -> impl IntoElement {
    // (起點佔寬度的比例, 光帶寬度佔寬度的比例, 濃度)
    const BEAMS: [(f32, f32, f32); 3] =
        [(0.56, 0.075, 0.42), (0.67, 0.05, 0.34), (0.75, 0.03, 0.28)];
    let slant = h * (30f32).to_radians().tan();
    let color = tint(warm);
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(
            gpui::canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let o = bounds.origin;
                    for (x, bw, a) in BEAMS {
                        let (x0, x1) = (x * w, (x + bw) * w);
                        let mut b = gpui::PathBuilder::fill();
                        b.move_to(o + point(px(x0), px(0.0)));
                        b.line_to(o + point(px(x1), px(0.0)));
                        b.line_to(o + point(px(x1 - slant), px(h)));
                        b.line_to(o + point(px(x0 - slant), px(h)));
                        b.close();
                        if let Ok(path) = b.build() {
                            let mut top = color;
                            top.a = a;
                            let mut end = color;
                            end.a = 0.0;
                            window.paint_path(
                                path,
                                linear_gradient(
                                    180.0,
                                    linear_color_stop(top, 0.0),
                                    linear_color_stop(end, 0.85),
                                ),
                            );
                        }
                    }
                },
            )
            .size_full(),
        )
        .with_animation(
            "window-beams",
            Animation::new(motion::SLOW).with_easing(ease),
            |d, k| d.opacity(k),
        )
}

/// 面板卡片：白紙、髮絲邊框、卡片圓角；聚焦時浮起來。
pub fn card(t: &UiTokens, focused: bool) -> Div {
    card_with(t, focused, false)
}

/// 面板卡片；`needs_you` 時不論焦點都是粉框加一圈粉色的柔光（等你一定要看得到）。
pub fn card_with(t: &UiTokens, focused: bool, needs_you: bool) -> Div {
    let d = div()
        .border_1()
        .rounded(px(SHAPE.radius_control + 4.0))
        .bg(color(t.color.surface_card));
    if needs_you {
        let mut shadows = panel_shadows(t);
        shadows.push(BoxShadow {
            color: color(t.color.voice_b).opacity(0.18),
            offset: point(px(0.0), px(0.0)),
            blur_radius: px(0.0),
            spread_radius: px(3.0),
            inset: false,
        });
        return d.border_color(color(t.color.voice_b)).shadow(shadows);
    }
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

/// 滑過按鈕時的小提示（一行字，卡片底色、細框）。
pub struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(SHAPE.radius_control))
            .bg(color(t.color.surface_card))
            .border_1()
            .border_color(color(t.color.line_hair))
            .text_size(px(12.0))
            .text_color(color(t.color.ink_body))
            .child(self.0.clone())
    }
}

pub fn tooltip(text: impl Into<SharedString>, cx: &mut App) -> gpui::AnyView {
    cx.new(|_| Tip(text.into())).into()
}

/// 面板標題上的小圖示（12×12 的細線，自己畫，不靠字型）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    /// 左右分割：方框中間一條直線。
    SplitRight,
    /// 上下分割：方框中間一條橫線。
    SplitDown,
    /// 放大：往兩個角落的折角。
    Zoom,
    /// 還原：往中間的折角。
    Unzoom,
    /// 關閉：×。
    Close,
}

pub fn glyph(g: Glyph, ink: gpui::Hsla) -> impl IntoElement {
    div().size(px(12.0)).flex_none().child(
        gpui::canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let o = bounds.origin;
                let p = |x: f32, y: f32| o + point(px(x), px(y));
                let mut lines: Vec<Vec<(f32, f32)>> = Vec::new();
                let frame = vec![
                    (1.5, 1.5),
                    (10.5, 1.5),
                    (10.5, 10.5),
                    (1.5, 10.5),
                    (1.5, 1.5),
                ];
                match g {
                    Glyph::SplitRight => {
                        lines.push(frame);
                        lines.push(vec![(6.0, 1.5), (6.0, 10.5)]);
                    }
                    Glyph::SplitDown => {
                        lines.push(frame);
                        lines.push(vec![(1.5, 6.0), (10.5, 6.0)]);
                    }
                    Glyph::Zoom => {
                        lines.push(vec![(1.5, 5.0), (1.5, 1.5), (5.0, 1.5)]);
                        lines.push(vec![(7.0, 10.5), (10.5, 10.5), (10.5, 7.0)]);
                    }
                    Glyph::Unzoom => {
                        lines.push(vec![(5.0, 1.5), (5.0, 5.0), (1.5, 5.0)]);
                        lines.push(vec![(7.0, 10.5), (7.0, 7.0), (10.5, 7.0)]);
                    }
                    Glyph::Close => {
                        lines.push(vec![(2.5, 2.5), (9.5, 9.5)]);
                        lines.push(vec![(9.5, 2.5), (2.5, 9.5)]);
                    }
                }
                for l in lines {
                    let mut b = gpui::PathBuilder::stroke(px(1.2));
                    for (k, &(x, y)) in l.iter().enumerate() {
                        if k == 0 {
                            b.move_to(p(x, y));
                        } else {
                            b.line_to(p(x, y));
                        }
                    }
                    if let Ok(path) = b.build() {
                        window.paint_path(path, ink);
                    }
                }
            },
        )
        .size_full(),
    )
}

/// 收起／展開的箭頭：10×10 的細折線，展開時朝下、收起時朝右。字型裡的 ▾ ▸ 在小字級下只剩一點，所以自己畫。
pub fn chevron(open: bool, ink: gpui::Hsla) -> impl IntoElement {
    div().size(px(10.0)).flex_none().child(
        gpui::canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let o = bounds.origin;
                let p = |x: f32, y: f32| o + point(px(x), px(y));
                let mut b = gpui::PathBuilder::stroke(px(1.4));
                if open {
                    b.move_to(p(2.0, 3.5));
                    b.line_to(p(5.0, 6.5));
                    b.line_to(p(8.0, 3.5));
                } else {
                    b.move_to(p(3.5, 2.0));
                    b.line_to(p(6.5, 5.0));
                    b.line_to(p(3.5, 8.0));
                }
                if let Ok(path) = b.build() {
                    window.paint_path(path, ink);
                }
            },
        )
        .size_full(),
    )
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
    /// 主要動作，但用等你的粉色（提示列上的「前往」）。
    pink: bool,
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
            pink: false,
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

    /// 和「等你」有關的主要動作：粉底白字。
    pub fn needs_you(mut self) -> Self {
        self.primary = true;
        self.pink = true;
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
        let accent = if self.pink { c.voice_b } else { c.voice_a };
        let (bg, border, text) = match (self.disabled, self.primary, self.ghost) {
            (true, _, _) => (
                transparent_black(),
                color(c.line_hair),
                color(c.ink_soft).opacity(0.7),
            ),
            (false, true, _) => (color(accent), color(accent), color(c.surface_card)),
            (false, false, true) => (transparent_black(), transparent_black(), color(c.ink_muted)),
            (false, false, false) => (
                color(c.surface_card),
                color(c.line_strong),
                color(c.ink_body),
            ),
        };
        let name = self.id.to_string();
        let mut d = div()
            .id(self.id)
            .debug_selector(move || name)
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
                    s.bg(color(accent).opacity(0.88))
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

/// 狀態的記號。字、顏色、形狀、動態四重表達（PRODUCT §4）：色盲、黑白、減少動態時都分得出來。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// 等你：粉色實心點加淡粉外環，外環呼吸三次後停。
    NeedsYou,
    /// 出錯：三角形裡一個驚嘆號。
    Error,
    /// 做完（還沒看）：藍色實心點，名稱變粗。
    Done,
    /// 執行中：轉動的細弧。
    Working,
    /// 空閒、已結束、沒有代理：空心圓。
    Idle,
    /// 待續（重啟後還沒接回）：虛線圈。
    Pending,
}

impl Mark {
    /// 急迫程度：工作區、機器、收件匣彙總時取最急的。
    pub fn urgency(self) -> u8 {
        match self {
            Mark::NeedsYou => 5,
            Mark::Error => 4,
            Mark::Done => 3,
            Mark::Working => 2,
            Mark::Pending => 1,
            Mark::Idle => 0,
        }
    }
}

const MARK_ARC: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M8 2.6a5.4 5.4 0 1 1-5.4 5.4" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round"/></svg>"##;
const MARK_TRIANGLE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill-rule="evenodd" d="M8 1.4L15.2 14.6H0.8Z M7.05 5.6H8.95L8.6 10.4H7.4Z M8 11.3A1.05 1.05 0 1 1 8 13.4A1.05 1.05 0 1 1 8 11.3Z"/></svg>"##;
const MARK_RING: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="8" r="4.9" fill="none" stroke="#000" stroke-width="1.7"/></svg>"##;
const MARK_DASHED: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="8" r="5.2" fill="none" stroke="#000" stroke-width="1.6" stroke-dasharray="2.7 1.9"/></svg>"##;

/// 狀態記號（14px 見方）。`id` 給等你的呼吸用：換一次請求就換一個 id，外環才會再呼吸三次。
/// 執行中的細弧由 GPU 轉動（不重畫視窗，每秒最多 30 幀）；減少動態效果、夜裡都靜止。
pub fn status_mark(t: &UiTokens, mark: Mark, id: impl Into<ElementId>) -> gpui::AnyElement {
    let c = t.color;
    let size = px(14.0);
    let icon = |data: &'static [u8], fill: Hsla| {
        gpui::svg()
            .data(data)
            .size(size)
            .flex_none()
            .text_color(fill)
    };
    match mark {
        Mark::NeedsYou => {
            let pink = color(c.voice_b);
            let breath = move |d: Div, k: f32| {
                if k >= 1.0 {
                    return d;
                }
                // 三次：每次外環從點的邊緣擴散 5px、淡到全透明。
                let phase = (k * 3.0).fract();
                d.shadow(vec![BoxShadow {
                    color: pink.opacity(0.45 * (1.0 - phase)),
                    offset: point(px(0.0), px(0.0)),
                    blur_radius: px(0.0),
                    spread_radius: px(5.0 * phase),
                    inset: false,
                }])
            };
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(size)
                .rounded_full()
                .bg(pink.opacity(0.2))
                .child(div().size(px(8.0)).rounded_full().bg(pink).with_animation(
                    id,
                    Animation::new(std::time::Duration::from_millis(4800)).with_max_fps(40.0),
                    breath,
                ))
                .into_any_element()
        }
        Mark::Done => div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(size)
            .child(div().size(px(8.0)).rounded_full().bg(color(c.voice_a)))
            .into_any_element(),
        Mark::Error => icon(MARK_TRIANGLE, color(c.state_error)).into_any_element(),
        Mark::Working => icon(MARK_ARC, color(c.voice_a).opacity(0.8))
            .with_timed_transformation(
                gpui::TimedTransformation::rotation(
                    std::time::Duration::from_millis(1200),
                    gpui::Transformation::default(),
                )
                .with_max_fps(30.0),
            )
            .into_any_element(),
        Mark::Idle => icon(MARK_RING, color(c.line_control)).into_any_element(),
        Mark::Pending => icon(MARK_DASHED, color(c.line_control)).into_any_element(),
    }
}

// ---------- 列表 ----------

/// 狀態文字的語氣。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// 一般：灰。
    Quiet,
    /// 此刻、做完：藍、粗。
    Now,
    /// 等你：粉、粗。粉色只代表「需要你」。
    NeedsYou,
    /// 出錯：錯誤色。
    Error,
    /// 待續：灰。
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
    mark: Option<(Mark, ElementId)>,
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
            mark: None,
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

    /// 名稱前的狀態記號。等你的列是粉底加左邊的粉條；做完的名稱變粗。
    /// `id` 見 [`status_mark`]。
    pub fn mark(mut self, mark: Mark, id: impl Into<ElementId>) -> Self {
        self.mark = Some((mark, id.into()));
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
        Tone::NeedsYou => d
            .text_color(color(c.voice_b))
            .font_weight(FontWeight::SEMIBOLD),
        Tone::Error => d
            .text_color(color(c.state_error))
            .font_weight(FontWeight::MEDIUM),
        Tone::Pending => d
            .text_color(color(c.ink_muted))
            .font_weight(FontWeight::MEDIUM),
    }
}

impl RenderOnce for Row {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let c = t.color;
        let kind = self.mark.as_ref().map(|(m, _)| *m);
        let needs_you = kind == Some(Mark::NeedsYou);
        let mut d = div()
            .id(self.id)
            .flex()
            .gap(px(8.0))
            .w_full()
            .py(px(7.0))
            .pl(px(6.0))
            .pr(px(10.0))
            .border_l_2()
            .border_color(if needs_you {
                color(c.voice_b)
            } else {
                transparent_black()
            })
            .rounded(px(SHAPE.radius_control))
            .cursor_pointer()
            .child(
                // VIII 是最寬的序號：放得下，不換行。
                numeral(t, self.index, 13.0)
                    .w(px(26.0))
                    .flex_none()
                    .whitespace_nowrap()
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
                            .items_center()
                            .gap(px(7.0))
                            .children(self.mark.map(|(m, id)| status_mark(t, m, id)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(13.0))
                                    .font_weight(if kind == Some(Mark::Done) || needs_you {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::MEDIUM
                                    })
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
        d = if needs_you {
            d.bg(color(c.voice_b_wash))
        } else if self.current {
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
    fn needs_you_is_the_most_urgent_mark() {
        let order = [
            Mark::NeedsYou,
            Mark::Error,
            Mark::Done,
            Mark::Working,
            Mark::Pending,
            Mark::Idle,
        ];
        for w in order.windows(2) {
            assert!(w[0].urgency() > w[1].urgency(), "{:?} > {:?}", w[0], w[1]);
        }
    }

    #[test]
    fn roman_numerals() {
        assert_eq!(roman(1), "I");
        assert_eq!(roman(9), "IX");
        assert_eq!(roman(17), "17");
        assert_eq!(roman(0), "0");
    }
}
