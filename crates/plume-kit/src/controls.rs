//! 能按的與狀態的記號：圓形按鈕、圓環選項、導覽、狀態。

use std::rc::Rc;

use gpui::{
    Animation, AnimationExt, App, BoxShadow, ClickEvent, Div, ElementId, Hsla, IntoElement,
    RenderOnce, SharedString, Window, div, point, prelude::*, px, transparent_black,
};
use plume_theme::{SHAPE, UiTokens, fonts};

use crate::{Glyph, color, glyph, tokens, tracked};

pub(crate) type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
pub(crate) type SelectHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;
/// 第幾項、連按幾下。
type ItemHandler = Rc<dyn Fn(usize, usize, &mut Window, &mut App)>;

// ---------- 按鈕 ----------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Primary,
    Second,
    Quiet,
}

/// 按鈕：一個圓加旁邊的字。預設是次要的（空心圓）；`primary` 是此刻要做的那一個（實心藍圓，一個畫面
/// 最多一個）；`quiet` 只有字和 ≫。圓裡預設是往右的箭頭，`glyph` 可以換。
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    keys: Option<SharedString>,
    kind: Kind,
    glyph: Glyph,
    small: bool,
    disabled: bool,
    on_click: Option<ClickHandler>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            keys: None,
            kind: Kind::Second,
            glyph: Glyph::Next,
            small: false,
            disabled: false,
            on_click: None,
        }
    }

    /// 此刻要做的動作：實心的圓。
    pub fn primary(mut self) -> Self {
        self.kind = Kind::Primary;
        self
    }

    /// 不要緊的動作：只有字，後面一個 ≫。
    pub fn quiet(mut self) -> Self {
        self.kind = Kind::Quiet;
        self
    }

    pub fn glyph(mut self, glyph: Glyph) -> Self {
        self.glyph = glyph;
        self
    }

    /// 小一號（列表裡、視窗底部）。
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 字後面的快捷鍵。
    pub fn keys(mut self, keys: impl Into<SharedString>) -> Self {
        self.keys = Some(keys.into());
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let c = t.color;
        let group = SharedString::from(format!("btn-{}", self.id));
        let selector = self.id.to_string();
        let (circle, text) = match (self.kind, self.small) {
            (Kind::Primary, false) => (44.0, 15.0),
            (Kind::Second, false) => (36.0, 14.0),
            (Kind::Primary, true) => (30.0, 14.0),
            (_, _) => (26.0, 13.0),
        };
        let ink = color(if self.disabled {
            c.ink_muted
        } else {
            c.voice_a
        });
        let quiet = self.kind == Kind::Quiet;
        let mut d = div()
            .id(self.id)
            .debug_selector(move || selector.clone())
            .group(group.clone())
            .flex()
            .flex_none()
            .items_center()
            .gap(px(if self.small { 8.0 } else { 12.0 }))
            .min_h(px(if self.small { 28.0 } else { 36.0 }))
            .whitespace_nowrap()
            .font_family(fonts::DISPLAY)
            .text_size(px(text))
            .line_height(px(text + 8.0))
            .text_color(ink);
        if !quiet {
            let primary = self.kind == Kind::Primary;
            let mark = color(match (self.disabled, primary) {
                (true, _) => c.ink_muted,
                (_, true) => c.surface_paper,
                (_, false) => c.voice_a,
            });
            let enabled = !self.disabled;
            d = d.child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(circle))
                    .rounded_full()
                    .map(|d| match (self.disabled, primary) {
                        // 停用：隔著玻璃看的圓。
                        (true, _) => d.bg(color(c.surface_glass)),
                        (_, true) => d.bg(color(c.voice_a)),
                        (_, false) => d.border_1().border_color(color(c.voice_a)),
                    })
                    .when(enabled, |d| {
                        d.group_hover(group.clone(), move |s| {
                            s.bg(if primary {
                                pressed(t)
                            } else {
                                color(if t.dark {
                                    c.voice_a_wash
                                } else {
                                    c.surface_mist
                                })
                            })
                        })
                    })
                    .child(glyph(self.glyph, mark)),
            );
        }
        d = d
            .child(
                div()
                    .when(quiet && !self.disabled, |d| {
                        d.border_b_1()
                            .border_color(transparent_black())
                            .group_hover(group, move |s| s.border_color(ink))
                    })
                    .child(tracked(self.label, 0.12)),
            )
            .children(self.keys.map(|k| {
                div()
                    .font_family(fonts::MONO)
                    .text_size(px(12.0))
                    .text_color(color(c.ink_soft))
                    .child(k)
            }));
        if quiet {
            d = d.gap(px(5.0)).child("≫");
        }
        if !self.disabled {
            d = d.cursor_pointer();
            if let Some(f) = self.on_click {
                d = d.on_click(move |e, w, cx| f(e, w, cx));
            }
        }
        d
    }
}

/// 藍圓按下去、滑過時深一點（夜裡亮一點）。
fn pressed(t: &UiTokens) -> Hsla {
    let mut h = color(t.color.voice_a);
    h.l = (h.l + if t.dark { 0.06 } else { -0.05 }).clamp(0.0, 1.0);
    h
}

// ---------- 選項 ----------

/// 幾個裡面選：圓環在字前面，選中的環裡一個點。[`Choices::chosen`] 是可以選好幾個的（圓裡打勾）。
#[derive(IntoElement)]
pub struct Choices {
    id: SharedString,
    items: Vec<SharedString>,
    selected: Vec<usize>,
    many: bool,
    on_select: Option<SelectHandler>,
}

impl Choices {
    pub fn new(
        id: impl Into<SharedString>,
        items: impl IntoIterator<Item = impl Into<SharedString>>,
        selected: usize,
    ) -> Self {
        Self {
            id: id.into(),
            items: items.into_iter().map(Into::into).collect(),
            selected: vec![selected],
            many: false,
            on_select: None,
        }
    }

    /// 可以選好幾個：點一下是切換，由 `on_select` 決定。
    pub fn chosen(mut self, selected: impl IntoIterator<Item = usize>) -> Self {
        self.selected = selected.into_iter().collect();
        self.many = true;
        self
    }

    /// 現在的值不一定在選項裡（設定檔手寫的字級）：`None` 是一個都沒選中。
    pub fn at(mut self, selected: Option<usize>) -> Self {
        self.selected = selected.into_iter().collect();
        self
    }

    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Choices {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let c = t.color;
        let many = self.many;
        let mut d = div().flex().flex_wrap().items_center().gap_x(px(24.0));
        for (i, text) in self.items.into_iter().enumerate() {
            let on = self.selected.contains(&i);
            let group = SharedString::from(format!("{}-{i}", self.id));
            let mut item = div()
                .id(ElementId::NamedInteger(self.id.clone(), i as u64))
                .group(group.clone())
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.0))
                .min_h(px(30.0))
                .whitespace_nowrap()
                .cursor_pointer()
                .child(
                    ring(t, on, many).group_hover(group, move |s| s.border_color(color(c.voice_a))),
                )
                .child(
                    div()
                        .text_size(px(14.0))
                        .line_height(px(22.0))
                        .text_color(color(if on { c.voice_a } else { c.ink_muted }))
                        .map(|d| {
                            // 路徑是照抄的字：等寬。
                            if text.starts_with(['/', '~']) {
                                d.font_family(fonts::MONO).text_size(px(12.5)).child(text)
                            } else {
                                d.font_family(fonts::DISPLAY).child(tracked(text, 0.08))
                            }
                        }),
                );
            if let Some(f) = self.on_select.clone() {
                item = item.on_click(move |_, w, cx| f(i, w, cx));
            }
            d = d.child(item);
        }
        d
    }
}

/// 選項前面的環：選中是環裡一個點；可以選好幾個時是實心圓打勾。
pub fn ring(t: &UiTokens, on: bool, many: bool) -> Div {
    let c = t.color;
    let size = if many { 18.0 } else { 14.0 };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded_full()
        .border_1()
        .border_color(color(if on { c.voice_a } else { c.line_control }))
        .when(on && !many, |d| {
            d.child(div().size(px(8.0)).rounded_full().bg(color(c.voice_a)))
        })
        .when(on && many, |d| {
            d.bg(color(c.voice_a))
                .child(glyph(Glyph::Check, color(c.surface_paper)))
        })
}

// ---------- 導覽 ----------

/// 一排字的導覽（分頁、右欄）：現在的那一個底下一條線；可帶數字。沒有框，也沒有底色。
#[derive(IntoElement)]
pub struct Nav {
    id: SharedString,
    items: Vec<(SharedString, Option<usize>, bool)>,
    selected: Option<usize>,
    size: f32,
    on_click: Option<ItemHandler>,
}

impl Nav {
    pub fn new(id: impl Into<SharedString>, selected: Option<usize>) -> Self {
        Self {
            id: id.into(),
            items: Vec::new(),
            selected,
            size: 14.0,
            on_click: None,
        }
    }

    pub fn item(mut self, text: impl Into<SharedString>, count: Option<usize>) -> Self {
        self.items.push((text.into(), count, false));
        self
    }

    /// 這一項底下有人在等你：前面一個粉點。
    pub fn waiting(mut self, waiting: bool) -> Self {
        if let Some(i) = self.items.last_mut() {
            i.2 = waiting;
        }
        self
    }

    pub fn on_select(self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_click(move |i, _, w, cx| f(i, w, cx))
    }

    /// 點了哪一項、連按幾下。
    pub fn on_click(mut self, f: impl Fn(usize, usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Nav {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let c = t.color;
        let size = self.size;
        let mut d = div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(24.0))
            .font_family(fonts::DISPLAY)
            .text_size(px(size))
            .line_height(px(size + 6.0));
        for (i, (text, n, waiting)) in self.items.into_iter().enumerate() {
            let on = self.selected == Some(i);
            let mut item = div()
                .id(ElementId::NamedInteger(self.id.clone(), i as u64))
                .flex()
                .min_w_0()
                .flex_shrink(1.0)
                .items_center()
                .gap(px(6.0))
                .cursor_pointer()
                .children(waiting.then(|| {
                    div()
                        .flex_none()
                        .size(px(7.0))
                        .rounded_full()
                        .bg(color(c.voice_b))
                }))
                .child(
                    div()
                        .min_w_0()
                        .pt(px(4.0))
                        .pb(px(3.0))
                        .border_b_1()
                        .border_color(if on {
                            color(c.voice_a)
                        } else {
                            transparent_black()
                        })
                        .text_color(color(c.voice_a))
                        .hover(move |s| s.border_color(color(c.voice_a)))
                        .child(tracked(text, 0.08)),
                )
                .children(n.map(|n| count(t, n)));
            if let Some(f) = self.on_click.clone() {
                item = item.on_click(move |e, w, cx| f(i, e.click_count(), w, cx));
            }
            d = d.child(item);
        }
        d
    }
}

/// 計數：小小的宋體數字，沒有底色。
pub fn count(t: &UiTokens, n: usize) -> Div {
    crate::numeral(t, n.to_string(), 13.0)
        .flex_none()
        .text_color(color(t.color.ink_soft))
}

// ---------- 狀態 ----------

/// 狀態的記號。字、顏色、形狀、動態四重表達（PRODUCT §4）：色盲、黑白、減少動態時都分得出來。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// 等你：粉色實心點，外環呼吸三次後停。
    NeedsYou,
    /// 出錯：三角形裡一個驚嘆號。
    Error,
    /// 做完（還沒看）：藍色實心點。
    Done,
    /// 執行中：轉動的細弧。
    Working,
    /// 空閒、已結束、沒有代理：細的空心圓。
    Idle,
    /// 待續（重啟後還沒接回）：虛線圈。
    Pending,
}

impl Mark {
    /// 急迫程度：工作區收起時取最急的。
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

const MARK_ARC: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M8 2.6a5.4 5.4 0 1 1-5.4 5.4" fill="none" stroke="#000" stroke-width="1.6" stroke-linecap="round"/></svg>"##;
const MARK_TRIANGLE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill-rule="evenodd" d="M8 1.4L15.2 14.6H0.8Z M7.05 5.6H8.95L8.6 10.4H7.4Z M8 11.3A1.05 1.05 0 1 1 8 13.4A1.05 1.05 0 1 1 8 11.3Z"/></svg>"##;
const MARK_RING: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="8" r="5" fill="none" stroke="#000" stroke-width="1.1"/></svg>"##;
const MARK_DASHED: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="8" r="5.2" fill="none" stroke="#000" stroke-width="1.4" stroke-dasharray="2.7 1.9"/></svg>"##;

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
    let dot = |ink: Hsla| {
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(size)
            .child(div().size(px(9.0)).rounded_full().bg(ink))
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
                .child(div().size(px(9.0)).rounded_full().bg(pink).with_animation(
                    id,
                    Animation::new(std::time::Duration::from_millis(4800)).with_max_fps(40.0),
                    breath,
                ))
                .into_any_element()
        }
        Mark::Done => dot(color(c.voice_a)).into_any_element(),
        Mark::Error => icon(MARK_TRIANGLE, color(c.state_error)).into_any_element(),
        Mark::Working => icon(MARK_ARC, color(c.voice_a))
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

/// 狀態文字的語氣。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// 一般：灰。
    Quiet,
    /// 此刻、做完：藍。
    Now,
    /// 等你：粉框的膠囊。粉色只代表「需要你」。
    NeedsYou,
    /// 出錯：錯誤色。
    Error,
    /// 待續：灰。
    Pending,
}

/// 狀態文字。
pub fn status_text(t: &UiTokens, text: impl Into<SharedString>, tone: Tone) -> Div {
    let c = t.color;
    if tone == Tone::NeedsYou {
        return needs_you(t, text);
    }
    div()
        .flex_none()
        .text_size(px(13.0))
        .whitespace_nowrap()
        .text_color(color(match tone {
            Tone::Now => c.voice_a,
            Tone::Error => c.state_error,
            _ => c.ink_muted,
        }))
        .child(text.into())
}

/// 「等你」：粉框的膠囊（skill 的「昨日から」）。
pub fn needs_you(t: &UiTokens, text: impl Into<SharedString>) -> Div {
    let pink = color(t.color.voice_b);
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(20.0))
        .px(px(9.0))
        .rounded(px(SHAPE.radius_pill))
        .border_1()
        .border_color(pink)
        .text_size(px(13.0))
        .line_height(px(18.0))
        .text_color(pink)
        .whitespace_nowrap()
        .child(text.into())
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
