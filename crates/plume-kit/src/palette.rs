//! 命令面板（原型的 `.palette`）：輸入文字篩選命令，↑↓ 選擇、Enter 執行、Esc 關閉。
//!
//! 命令以動作名稱表示（例如 `plume::LayoutGrid`），面板只回報選了哪一個，
//! 由 app 建立動作並送到焦點面板。

use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, SharedString, Subscription, Window,
    div, prelude::*, px,
};

use crate::field::{Field, FieldEvent};
use crate::{color, fonts, hair, mincho, sheet, tokens};

/// 一條命令。
#[derive(Debug, Clone)]
pub struct Command {
    /// 動作名稱，例如 `plume::LayoutGrid`。
    pub action: SharedString,
    pub title: SharedString,
    /// 分類，顯示在標題前面：佈局、光線、終端。
    pub group: SharedString,
    /// 快捷鍵，顯示在右邊。
    pub keys: Option<SharedString>,
    /// 其他搜得到的詞（英文名、舊名）。
    pub keywords: SharedString,
}

impl Command {
    pub fn new(
        action: impl Into<SharedString>,
        group: impl Into<SharedString>,
        title: impl Into<SharedString>,
    ) -> Self {
        Self {
            action: action.into(),
            title: title.into(),
            group: group.into(),
            keys: None,
            keywords: SharedString::default(),
        }
    }

    pub fn keys(mut self, keys: impl Into<SharedString>) -> Self {
        self.keys = Some(keys.into());
        self
    }

    pub fn keywords(mut self, words: impl Into<SharedString>) -> Self {
        self.keywords = words.into();
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteEvent {
    /// 執行這個動作（名稱）。
    Run(SharedString),
    Dismiss,
}

pub struct Palette {
    field: Entity<Field>,
    commands: Vec<Command>,
    matches: Vec<usize>,
    selected: usize,
    _subscription: Subscription,
}

impl EventEmitter<PaletteEvent> for Palette {}

impl Focusable for Palette {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl Palette {
    /// 搜尋框（視窗測試找它在畫面上的位置）。
    pub fn field_id(&self) -> u64 {
        self.field.entity_id().as_u64()
    }

    pub fn new(commands: Vec<Command>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| Field::new(plume_i18n::t!("palette-hint"), cx));
        let sub = cx.subscribe_in(&field, window, Self::on_field);
        let matches = (0..commands.len()).collect();
        Self {
            field,
            commands,
            matches,
            selected: 0,
            _subscription: sub,
        }
    }

    fn on_field(
        &mut self,
        _: &Entity<Field>,
        ev: &FieldEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev {
            FieldEvent::Changed(q) => {
                self.matches = rank(&self.commands, q);
                self.selected = 0;
            }
            FieldEvent::Up | FieldEvent::Previous => {
                let n = self.matches.len().max(1);
                self.selected = (self.selected + n - 1) % n;
            }
            FieldEvent::Down | FieldEvent::Next => {
                self.selected = (self.selected + 1) % self.matches.len().max(1);
            }
            FieldEvent::Confirm => self.run(self.selected, cx),
            FieldEvent::Cancel => cx.emit(PaletteEvent::Dismiss),
        }
        cx.notify();
    }

    fn run(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(&i) = self.matches.get(at) {
            cx.emit(PaletteEvent::Run(self.commands[i].action.clone()));
        }
    }
}

/// 依查詢排序：標題開頭 > 標題包含 > 分類或關鍵字包含 > 依序出現的字。查詢空白就全部、照原順序。
pub fn rank(commands: &[Command], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return (0..commands.len()).collect();
    }
    let mut scored: Vec<(u32, usize)> = commands
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let title = c.title.to_lowercase();
            let rest = format!("{} {} {}", c.group, c.keywords, c.action).to_lowercase();
            let score = if title.starts_with(&q) {
                4
            } else if title.contains(&q) {
                3
            } else if rest.contains(&q) {
                2
            } else if subsequence(&format!("{title} {rest}"), &q) {
                1
            } else {
                return None;
            };
            Some((score, i))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, i)| i).collect()
}

fn subsequence(hay: &str, needle: &str) -> bool {
    let mut it = hay.chars();
    needle
        .chars()
        .filter(|c| !c.is_whitespace())
        .all(|n| it.any(|h| h == n))
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let c = t.color;
        let mut list = div()
            .id("palette-list")
            .flex()
            .flex_col()
            .mt(px(10.0))
            .max_h(px(372.0))
            .overflow_y_scroll();
        if self.matches.is_empty() {
            list = list.child(
                div()
                    .px(px(12.0))
                    .py(px(9.0))
                    .text_size(px(14.0))
                    .text_color(color(c.ink_soft))
                    .child(plume_i18n::t!("palette-none")),
            );
        }
        for (row, &i) in self.matches.iter().enumerate() {
            let cmd = &self.commands[i];
            let on = row == self.selected;
            list = list.child(
                div()
                    .id(("palette-item", row))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(14.0))
                    .h(px(38.0))
                    .pl(px(10.0))
                    .pr(px(12.0))
                    // 現在這一列：淡藍的底、左邊一條藍線、字變藍。
                    .border_l_2()
                    .border_color(if on {
                        color(c.voice_a)
                    } else {
                        gpui::transparent_black()
                    })
                    .cursor_pointer()
                    .when(on, |d| d.bg(color(c.voice_a_wash)))
                    .when(!on, |d| d.hover(move |s| s.bg(color(c.voice_a_wash))))
                    .child(
                        mincho(cmd.group.clone(), 13.0, 0.08, c.ink_soft)
                            .flex_none()
                            .w(px(76.0)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(px(14.0))
                            .text_color(color(if on { c.voice_a } else { c.ink_body }))
                            .child(cmd.title.clone()),
                    )
                    .children(cmd.keys.clone().map(|k| {
                        div()
                            .flex_none()
                            .font_family(fonts::MONO)
                            .text_size(px(12.0))
                            .text_color(color(c.ink_soft))
                            .child(k)
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.run(row, cx))),
            );
        }
        sheet(t)
            .w(px(620.0))
            .px(px(20.0))
            .pt(px(16.0))
            .pb(px(12.0))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Dismiss)))
            .child(self.field.clone())
            .child(list)
            .child(
                div()
                    .mt(px(10.0))
                    .pt(px(10.0))
                    .border_t_1()
                    .border_color(hair(t))
                    .text_size(px(13.0))
                    .text_color(color(c.ink_soft))
                    .child(plume_i18n::t!("palette-keys")),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmds() -> Vec<Command> {
        vec![
            Command::new("plume::LayoutSolo", "佈局", "單欄").keywords("solo single"),
            Command::new("plume::LayoutGrid", "佈局", "網格").keywords("grid tutti"),
            Command::new("plume::NewPane", "終端", "新增終端").keys("⌘T"),
            Command::new("plume::LightNight", "光線", "夜").keywords("night dark dusk"),
        ]
    }

    #[test]
    fn empty_query_keeps_order() {
        assert_eq!(rank(&cmds(), "  "), vec![0, 1, 2, 3]);
    }

    #[test]
    fn title_beats_keywords_beats_subsequence() {
        let c = cmds();
        assert_eq!(rank(&c, "網格"), vec![1]);
        assert_eq!(rank(&c, "佈局"), vec![0, 1], "group matches");
        assert_eq!(rank(&c, "tutti"), vec![1], "old names still work");
        assert_eq!(rank(&c, "DARK"), vec![3], "case-insensitive");
        assert_eq!(rank(&c, "新終"), vec![2], "characters in order");
        assert!(rank(&c, "zzz").is_empty());
    }
}
