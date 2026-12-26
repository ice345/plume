//! 右鍵選單：和浮層一樣的紙面，一列一個動作，右邊是快捷鍵。
//!
//! 只管選單自己的資料與畫法；做什麼由 Workbench 決定（動作走命令面板同一條路）。

use std::rc::Rc;

use gpui::{
    App, Div, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Point,
    SharedString, StatefulInteractiveElement, Styled, Window, anchored, deferred, div,
    prelude::FluentBuilder, px,
};
use plume_kit::plume_theme::{UiTokens, fonts};
use plume_kit::{color, hair, sheet};

/// 選了一項要做的事。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    Action(&'static str),
    /// 打開網址。
    Open(String),
    /// 複製這段文字。
    Copy(String),
}

/// 選了第幾項。
pub type Pick = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(Clone, Debug)]
pub enum Item {
    Entry {
        label: SharedString,
        keys: Option<String>,
        run: Run,
        enabled: bool,
    },
    Separator,
}

impl Item {
    pub fn action(name: &'static str, label: String, keys: Option<String>) -> Self {
        Self::entry(label, keys, Run::Action(name))
    }

    pub fn open_link(label: String, url: String) -> Self {
        Self::entry(label, None, Run::Open(url))
    }

    pub fn copy_link(label: String, url: String) -> Self {
        Self::entry(label, None, Run::Copy(url))
    }

    fn entry(label: String, keys: Option<String>, run: Run) -> Self {
        Self::Entry {
            label: label.into(),
            keys,
            run,
            enabled: true,
        }
    }

    pub fn enabled(mut self, on: bool) -> Self {
        if let Self::Entry { enabled, .. } = &mut self {
            *enabled = on;
        }
        self
    }

    fn live(&self) -> bool {
        matches!(self, Self::Entry { enabled: true, .. })
    }
}

pub struct Menu {
    /// 右鍵按在哪裡（視窗座標）。
    pub at: Point<Pixels>,
    items: Vec<Item>,
    selected: Option<usize>,
}

impl Menu {
    pub fn new(at: Point<Pixels>, items: Vec<Item>) -> Self {
        Self {
            at,
            items,
            selected: None,
        }
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// 往下（1）、往上（-1）一項；跳過分隔線與不能選的，到底了從頭來。
    pub fn step(&mut self, by: isize) {
        let live: Vec<usize> = (0..self.items.len())
            .filter(|&i| self.items[i].live())
            .collect();
        if live.is_empty() {
            return;
        }
        let n = live.len() as isize;
        let at = match self
            .selected
            .and_then(|s| live.iter().position(|&i| i == s))
        {
            Some(p) => (p as isize + by).rem_euclid(n),
            None if by > 0 => 0,
            None => n - 1,
        };
        self.selected = Some(live[at as usize]);
    }

    pub fn run(self, i: usize) -> Option<Run> {
        match self.items.into_iter().nth(i)? {
            Item::Entry {
                run, enabled: true, ..
            } => Some(run),
            _ => None,
        }
    }

    pub fn render(&self, t: &UiTokens, pick: Pick) -> Div {
        let c = t.color;
        let rows = self.items.iter().enumerate().map(|(i, item)| match item {
            Item::Separator => div()
                .my(px(5.0))
                .mx(px(14.0))
                .h(px(1.0))
                .bg(hair(t))
                .into_any_element(),
            Item::Entry {
                label,
                keys,
                enabled,
                ..
            } => {
                let pick = pick.clone();
                let wash = color(c.voice_a_wash);
                div()
                    .id(("menu", i))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(32.0))
                    .h(px(28.0))
                    .px(px(14.0))
                    .text_color(color(if *enabled { c.ink_body } else { c.ink_soft }))
                    .when(!*enabled, |d| d.opacity(0.6))
                    .when(self.selected == Some(i), |d| d.bg(wash))
                    .when(*enabled, |d| {
                        d.cursor_pointer()
                            .hover(move |s| s.bg(wash))
                            .on_click(move |_, window, cx| pick(i, window, cx))
                    })
                    .child(label.clone())
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(color(c.ink_soft))
                            .child(SharedString::from(keys.clone().unwrap_or_default())),
                    )
                    .into_any_element()
            }
        });
        sheet(t)
            .occlude()
            .min_w(px(208.0))
            .py(px(6.0))
            .font_family(fonts::SANS)
            .text_size(px(13.0))
            // 點在選單上不要碰到後面的終端。
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(rows)
    }
}

/// 放在滑鼠旁邊；靠近視窗邊緣時往裡面讓。
pub fn place(at: Point<Pixels>, menu: Div) -> impl IntoElement {
    deferred(
        anchored()
            .position(at)
            .snap_to_window_with_margin(px(8.0))
            .child(menu),
    )
    .with_priority(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::point;

    #[test]
    fn the_keyboard_skips_what_cannot_be_chosen() {
        let act = |n| Item::action(n, n.to_owned(), None);
        let mut m = Menu::new(
            point(px(0.0), px(0.0)),
            vec![act("a").enabled(false), Item::Separator, act("b"), act("c")],
        );
        m.step(1);
        assert_eq!(m.selected(), Some(2));
        m.step(1);
        m.step(1);
        assert_eq!(m.selected(), Some(2));
        m.step(-1);
        assert_eq!(m.selected(), Some(3));
        assert_eq!(m.run(0), None);
    }
}
