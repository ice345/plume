//! Plume 的介面基礎組件（GPUI）。
//!
//! 樣子照 bluebird 設計 skill 定案的工具畫面（`references/patterns.md` §6、
//! `examples/approved/tool-*.jpg`、`controls-a.jpg`）：白紙，標題是放寬字距的藍色宋體，
//! 能按的是圓、寫字的地方是一條線、一列一列用細線隔開；沒有方框、陰影、漸層。
//! 灰綠的玻璃（`surface_glass`）只給「只看的東西」。粉色只代表「等你」，不當按鈕的顏色。
//!
//! 顏色、間距、線寬都來自 `plume-theme` 生成的 tokens；光線（白天、夜）存在
//! [`Theme`] 這個 GPUI global 裡，組件在 render 時讀取，切換光線只要 [`set_light`]。

mod controls;
pub mod field;
pub mod form;
pub mod palette;
mod text;

pub use controls::{
    Button, Choices, Mark, Nav, Tone, count, needs_you, ring, status_mark, status_text,
};
pub use field::{Field, FieldEvent};
use gpui::{
    Animation, AnimationExt, App, Div, ElementId, Global, Hsla, IntoElement, SharedString, Window,
    div, point, prelude::*, px, relative,
};
pub use palette::{Command, Palette, PaletteEvent};
pub use plume_theme;
use plume_theme::{Light, Rgb, SHAPE, Tint, UiTokens, fonts};
pub use text::{heading, label, mincho, numeral, page_title, tracked, vertical};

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

/// 動效時長（.15 / .2 / .4s）。
pub mod motion {
    use std::time::Duration;
    pub const FAST: Duration = Duration::from_millis(150);
    pub const BASE: Duration = Duration::from_millis(200);
    pub const SLOW: Duration = Duration::from_millis(400);
}

/// `cubic-bezier(.22,.61,.36,1)`：近似 ease-out cubic。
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

/// 夜裡不做動效，系統要求減少動態效果時也不做。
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

/// 浮在上面的面板（命令面板、交接單、找字）：紙的底、一條細框，圓角 6，沒有陰影。
/// 後面的東西由整個視窗的一層薄紙（[`veil`]）壓淡。
pub fn sheet(t: &UiTokens) -> Div {
    div()
        .rounded(px(SHAPE.radius_panel))
        .bg(color(t.color.surface_card))
        .border_1()
        .border_color(color(t.color.line_control))
}

/// 浮層後面的薄紙。
pub fn veil(t: &UiTokens) -> Hsla {
    color(t.color.surface_paper).opacity(if t.dark { 0.6 } else { 0.72 })
}

/// 一列的底：現在的那一列淡藍、左邊一條藍線；滑過時淡藍。比字往外多 12，不貼著字。
/// 放在列的第一個子元素；列要 `relative()`，而且 `group(group)`。
pub fn wash(t: &UiTokens, group: SharedString, on: bool) -> Div {
    let wash = color(t.color.voice_a_wash);
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(-12.0))
        .right(px(-12.0))
        .map(|d| {
            if on {
                d.bg(wash).child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(10.0))
                        .bottom(px(10.0))
                        .w(px(2.0))
                        .bg(color(t.color.voice_a)),
                )
            } else {
                d.group_hover(group, move |s| s.bg(wash))
            }
        })
}

/// 髮絲分隔線的顏色。
pub fn hair(t: &UiTokens) -> Hsla {
    color(t.color.line_hair)
}

// ---------- 文字 ----------

/// 滑過按鈕時的小提示（一行字、一條細框）。
pub struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .px(px(10.0))
            .py(px(4.0))
            .bg(color(t.color.surface_card))
            .border_1()
            .border_color(color(t.color.line_control))
            .font_family(fonts::SANS)
            .text_size(px(13.0))
            .text_color(color(t.color.ink_body))
            .child(self.0.clone())
    }
}

pub fn tooltip(text: impl Into<SharedString>, cx: &mut App) -> gpui::AnyView {
    cx.new(|_| Tip(text.into())).into()
}

/// 小圖示（12×12 的細線，自己畫，不靠字型）。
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
    /// 往右：主要、次要按鈕的圓裡面。
    Next,
    /// 往左：回去。
    Back,
    /// 往上、往下：搜尋的上一個與下一個、回到底部。
    Up,
    Down,
    /// 加：＋。
    Plus,
    /// 打勾。
    Check,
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
                    Glyph::Next => lines.push(vec![(4.4, 2.4), (8.0, 6.0), (4.4, 9.6)]),
                    Glyph::Back => lines.push(vec![(7.6, 2.4), (4.0, 6.0), (7.6, 9.6)]),
                    Glyph::Up => lines.push(vec![(2.4, 7.8), (6.0, 4.2), (9.6, 7.8)]),
                    Glyph::Down => lines.push(vec![(2.4, 4.2), (6.0, 7.8), (9.6, 4.2)]),
                    Glyph::Plus => {
                        lines.push(vec![(6.0, 1.5), (6.0, 10.5)]);
                        lines.push(vec![(1.5, 6.0), (10.5, 6.0)]);
                    }
                    Glyph::Check => lines.push(vec![(2.4, 6.3), (5.0, 8.9), (9.8, 3.3)]),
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

/// 等寬的小字：路徑、分支、指令、快捷鍵。
pub fn mono(t: &UiTokens, text: impl Into<SharedString>) -> Div {
    div()
        .font_family(fonts::MONO)
        .text_size(px(12.0))
        .text_color(color(t.color.ink_soft))
        .whitespace_nowrap()
        .overflow_hidden()
        // 路徑、分支：最後一段最要緊，放不下時省略中間。
        .text_ellipsis_middle()
        .child(text.into())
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
