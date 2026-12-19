//! 詳情欄的「變更」分頁與 Diff 檢視（M4-02）。
//!
//! 變更：焦點終端所在的 git 工作目錄相對 HEAD 的變更（plumed 算，`Request::Changes`），
//! 依檔案列出記號、路徑與增刪行數。點一個檔案打開它的 diff：詳情欄變寬，
//! 每行有舊、新行號，新增與刪除用終端主題的綠與紅底色，另加左側色條與 + / − 記號（不只靠顏色）。
//! 很長的 diff 用 `uniform_list`，只畫看得見的行；長的行可以左右捲動。程式碼依副檔名輕量上色
//! （註解、字串、數字、關鍵字，見 `highlight`）。
//!
//! 變更來自 plumed：Windows 的 daemon 在 M2-07，在那之前這裡只畫空的狀態。
#![cfg_attr(not(unix), allow(dead_code))]

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, FontWeight, HighlightStyle, Hsla, ListHorizontalSizingBehavior,
    SharedString, StyledText, Window, div, prelude::*, px, uniform_list,
};

use crate::highlight::{self, Tok};
use plume_git::{Changes, FileDiff, LineKind, Status};
use plume_i18n::t;
use plume_kit::plume_theme::UiTokens;
use plume_kit::plume_theme::fonts;
use plume_kit::{QuietButton, color, hair, numeral};
use plume_term_view::TerminalTheme;

/// Diff 一行的高度。
const LINE_H: f32 = 18.0;
/// 打開 diff 時詳情欄的寬度。
pub const WIDE: f32 = 620.0;

#[derive(Default)]
pub struct Panel {
    /// 這份清單是哪個終端的。
    pub session: Option<u64>,
    pub root: Option<PathBuf>,
    pub changes: Option<Changes>,
    pub loading: bool,
    pub error: Option<SharedString>,
    pub open: Option<Open>,
}

pub struct Open {
    pub session: u64,
    pub path: String,
    pub old_path: Option<String>,
    pub rows: Option<Rc<Vec<Row>>>,
    pub binary: bool,
    pub truncated: bool,
    pub error: Option<SharedString>,
}

pub enum Row {
    Hunk(SharedString),
    Line {
        kind: LineKind,
        old: Option<u32>,
        new: Option<u32>,
        text: SharedString,
        /// 上色的範圍（位元組）。
        spans: Vec<(std::ops::Range<usize>, Tok)>,
    },
}

/// 把 diff 攤平成一行一列（區塊標頭也是一列）。
pub fn flatten(d: &FileDiff) -> Vec<Row> {
    let mut out = Vec::new();
    let lang = highlight::lang_for(&d.path);
    for h in &d.hunks {
        // 舊、新兩邊各自記住跨行的狀態（區塊註解、多行字串）；上下文兩邊都有。
        let (mut old_st, mut new_st) = (highlight::State::default(), highlight::State::default());
        let head = format!(
            "@@ −{},{} +{},{} @@ {}",
            h.old_start, h.old_lines, h.new_start, h.new_lines, h.section
        );
        out.push(Row::Hunk(head.trim_end().to_owned().into()));
        for l in &h.lines {
            // tab 在等寬字裡畫成四格。
            let text = l.text.replace('\t', "    ");
            let spans = match lang {
                None => Vec::new(),
                Some(lang) => match l.kind {
                    LineKind::Add => highlight::line(lang, &mut new_st, &text),
                    LineKind::Del => highlight::line(lang, &mut old_st, &text),
                    LineKind::Context => {
                        highlight::line(lang, &mut old_st, &text);
                        highlight::line(lang, &mut new_st, &text)
                    }
                },
            };
            out.push(Row::Line {
                kind: l.kind,
                old: l.old,
                new: l.new,
                text: text.into(),
                spans,
            });
        }
    }
    out
}

fn split_path(path: &str) -> (&str, &str) {
    match path.rfind('/') {
        Some(i) => (&path[..=i], &path[i + 1..]),
        None => ("", path),
    }
}

type OnOpen = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type OnBack = Rc<dyn Fn(&mut Window, &mut App)>;

/// 變更清單。`on_open(i)`：點了第 i 個檔案。
pub fn render_list(p: &Panel, t: &UiTokens, term: &TerminalTheme, on_open: OnOpen) -> AnyElement {
    let note = |text: SharedString| {
        div()
            .p(px(16.0))
            .text_size(px(13.0))
            .line_height(px(20.0))
            .text_color(color(t.color.ink_soft))
            .child(text)
            .into_any_element()
    };
    if let Some(e) = &p.error {
        return note(t!("changes-error", e = e.to_string()).into());
    }
    let (Some(root), Some(ch)) = (&p.root, &p.changes) else {
        return note(if p.loading || p.session.is_none() {
            "".into()
        } else {
            t!("changes-not-git").into()
        });
    };
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| root.display().to_string());
    let at = match (&ch.head.branch, &ch.head.sha) {
        (Some(b), _) => b.clone(),
        (None, Some(sha)) => t!("changes-detached", sha = &sha[..sha.len().min(7)]),
        (None, None) => t!("changes-no-commits"),
    };
    let stat = ch.stat();
    let head = div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .px(px(16.0))
        .pt(px(12.0))
        .pb(px(10.0))
        .border_b_1()
        .border_color(hair(t))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(8.0))
                .min_w_0()
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(t.color.ink_body))
                        .child(name),
                )
                .child(
                    div()
                        .min_w_0()
                        .font_family(fonts::MONO)
                        .text_size(px(12.0))
                        .text_color(color(t.color.ink_soft))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(at),
                ),
        )
        .child(
            div()
                .flex()
                .gap(px(10.0))
                .items_baseline()
                .child(numeral(t, t!("files-count", n = stat.files), 13.0))
                .child(counts(t, term, stat.insertions, stat.deletions, false)),
        );
    if ch.files.is_empty() {
        return div()
            .flex()
            .flex_col()
            .child(head)
            .child(note(t!("changes-none").into()))
            .into_any_element();
    }
    let rows = ch.files.iter().enumerate().map(|(i, f)| {
        let (dir, file) = split_path(&f.path);
        let on_open = on_open.clone();
        let opened = p.open.as_ref().is_some_and(|o| o.path == f.path);
        let mark_color = match f.status {
            Status::Added | Status::Untracked => term.ansi[2],
            Status::Deleted => term.ansi[1],
            Status::Conflicted => color(t.color.state_error),
            _ => color(t.color.ink_soft),
        };
        div()
            .id(("change", i))
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(16.0))
            .h(px(28.0))
            .cursor_pointer()
            .when(opened, |d| d.bg(color(t.color.voice_a_wash)))
            .hover(|s| s.bg(color(t.color.voice_a_wash).opacity(0.6)))
            .on_click(move |_: &ClickEvent, w, cx| on_open(i, w, cx))
            .child(
                div()
                    .w(px(12.0))
                    .flex_none()
                    .font_family(fonts::MONO)
                    .text_size(px(12.0))
                    .text_color(mark_color)
                    .child(f.status.mark()),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .font_family(fonts::MONO)
                    .text_size(px(12.0))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(
                        div()
                            .flex_shrink(1.0)
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_color(color(t.color.ink_soft))
                            .child(dir.to_owned()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(color(t.color.ink_body))
                            .when(f.status == Status::Deleted, |d| d.line_through())
                            .child(file.to_owned()),
                    ),
            )
            .child(counts(t, term, f.insertions, f.deletions, f.binary))
    });
    div()
        .flex()
        .flex_col()
        .min_h_0()
        .child(head)
        .child(
            div()
                .id("changes-list")
                .flex()
                .flex_col()
                .py(px(4.0))
                .overflow_y_scroll()
                .children(rows),
        )
        .into_any_element()
}

/// 「+12 −3」：數字用襯線斜體，增刪用終端主題的綠與紅。
fn counts(t: &UiTokens, term: &TerminalTheme, ins: u32, del: u32, binary: bool) -> AnyElement {
    if binary {
        return numeral(t, t!("binary"), 12.0).into_any_element();
    }
    div()
        .flex()
        .flex_none()
        .gap(px(6.0))
        .font_family(fonts::NUMERAL)
        .italic()
        .text_size(px(12.0))
        .when(ins > 0, |d| {
            d.child(div().text_color(term.ansi[2]).child(format!("+{ins}")))
        })
        .when(del > 0, |d| {
            d.child(div().text_color(term.ansi[1]).child(format!("−{del}")))
        })
        .into_any_element()
}

/// 一個檔案的 diff：標題列（← 變更、路徑）＋ 行。
pub fn render_diff(o: &Open, t: &UiTokens, term: &TerminalTheme, on_back: OnBack) -> AnyElement {
    let title = match &o.old_path {
        Some(old) => format!("{old} → {}", o.path),
        None => o.path.clone(),
    };
    let bar = div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .px(px(12.0))
        .h(px(40.0))
        .flex_none()
        .border_b_1()
        .border_color(hair(t))
        .child(
            QuietButton::new("diff-back", format!("← {}", t!("tab-changes")))
                .ghost()
                .on_click(move |_, w, cx| on_back(w, cx)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_family(fonts::MONO)
                .text_size(px(12.0))
                .text_color(color(t.color.ink_body))
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(title),
        );
    let note = |text: SharedString| {
        div()
            .p(px(16.0))
            .text_size(px(13.0))
            .text_color(color(t.color.ink_soft))
            .child(text)
    };
    let body: AnyElement = if let Some(e) = &o.error {
        note(t!("diff-error", e = e.to_string()).into()).into_any_element()
    } else if o.binary {
        note(t!("diff-binary").into()).into_any_element()
    } else if let Some(rows) = &o.rows {
        if rows.is_empty() {
            note(t!("diff-no-difference").into()).into_any_element()
        } else {
            diff_lines(rows.clone(), t, term).into_any_element()
        }
    } else {
        note("".into()).into_any_element()
    };
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .child(bar)
        .child(body)
        .when(o.truncated, |d| {
            d.child(
                div()
                    .px(px(16.0))
                    .py(px(6.0))
                    .border_t_1()
                    .border_color(hair(t))
                    .text_size(px(12.0))
                    .text_color(color(t.color.ink_soft))
                    .child(t!("diff-truncated", n = plume_git::MAX_DIFF_LINES)),
            )
        })
        .into_any_element()
}

fn diff_lines(rows: Rc<Vec<Row>>, t: &UiTokens, term: &TerminalTheme) -> impl IntoElement {
    let soft = color(t.color.ink_soft);
    let ink = term.foreground;
    let (green, red) = (term.ansi[2], term.ansi[1]);
    let (add_bg, del_bg) = (term.diff_add, term.diff_del);
    let hunk_bg: Hsla = color(t.color.voice_a_wash);
    let n = rows.len();
    // 行號欄寬：依最大的行號。
    let widest = rows
        .iter()
        .filter_map(|r| match r {
            Row::Line { old, new, .. } => (*old).max(*new),
            Row::Hunk(_) => None,
        })
        .max()
        .unwrap_or(1);
    let digits = widest.to_string().len().max(2) as f32;
    let num_w = px(digits * 7.5 + 10.0);
    // 最長的一行決定寬度（左右捲動）。
    let longest = rows
        .iter()
        .enumerate()
        .max_by_key(|(_, r)| match r {
            Row::Hunk(t) | Row::Line { text: t, .. } => t.chars().count(),
        })
        .map(|(i, _)| i);
    let palette = [term.secondary, term.ansi[6], term.ansi[3], term.ansi[5]];
    let style = move |tok: &Tok| HighlightStyle {
        color: Some(
            palette[match tok {
                Tok::Comment => 0,
                Tok::Str => 1,
                Tok::Num => 2,
                Tok::Keyword => 3,
            }],
        ),
        ..Default::default()
    };
    uniform_list("diff-lines", n, move |range, _, _| {
        range
            .map(|i| match &rows[i] {
                Row::Hunk(text) => div()
                    .w_full()
                    .h(px(LINE_H))
                    .px(px(12.0))
                    .bg(hunk_bg)
                    .text_color(soft)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(text.clone())
                    .into_any_element(),
                Row::Line {
                    kind,
                    old,
                    new,
                    text,
                    spans,
                } => {
                    let (bg, mark, bar) = match kind {
                        LineKind::Add => (Some(add_bg), "+", Some(green)),
                        LineKind::Del => (Some(del_bg), "−", Some(red)),
                        LineKind::Context => (None, " ", None),
                    };
                    let num = |v: &Option<u32>| {
                        div()
                            .w(num_w)
                            .flex_none()
                            .pr(px(6.0))
                            .flex()
                            .justify_end()
                            .text_color(soft)
                            .children(v.map(|v| v.to_string()))
                    };
                    div()
                        .w_full()
                        .h(px(LINE_H))
                        .flex()
                        .items_center()
                        .whitespace_nowrap()
                        .when_some(bg, |d, bg| d.bg(bg))
                        .child(
                            div()
                                .w(px(3.0))
                                .h_full()
                                .flex_none()
                                .when_some(bar, |d, c| d.bg(c)),
                        )
                        .child(num(old))
                        .child(num(new))
                        .child(
                            div()
                                .w(px(14.0))
                                .flex_none()
                                .text_color(bar.unwrap_or(soft))
                                .child(mark),
                        )
                        .child(
                            div().flex_grow(1.0).pr(px(12.0)).text_color(ink).child(
                                StyledText::new(text.clone()).with_highlights(
                                    spans.iter().map(|(r, t)| (r.clone(), style(t))),
                                ),
                            ),
                        )
                        .into_any_element()
                }
            })
            .collect()
    })
    .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
    .with_width_from_item(longest)
    .flex_1()
    .font_family(fonts::MONO)
    .text_size(px(12.0))
    .line_height(px(LINE_H))
    .bg(term.background)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flattening_keeps_hunks_and_line_numbers() {
        let d = plume_git::parse_diff(
            "x",
            None,
            b"@@ -1,2 +1,2 @@ fn x\n a\n-b\n+\tc\n@@ -9 +9 @@\n z\n",
        );
        let rows = flatten(&d);
        let got: Vec<String> = rows
            .iter()
            .map(|r| match r {
                Row::Hunk(h) => format!("H {h}"),
                Row::Line {
                    kind,
                    old,
                    new,
                    text,
                    ..
                } => format!("{kind:?} {old:?} {new:?} {text}"),
            })
            .collect();
        assert_eq!(
            got,
            [
                "H @@ −1,2 +1,2 @@ fn x",
                "Context Some(1) Some(1) a",
                "Del Some(2) None b",
                "Add None Some(2)     c",
                "H @@ −9,1 +9,1 @@",
                "Context Some(9) Some(9) z",
            ]
        );
        assert_eq!(split_path("src/a/b.rs"), ("src/a/", "b.rs"));
        assert_eq!(split_path("b.rs"), ("", "b.rs"));
    }
}
