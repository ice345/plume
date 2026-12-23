//! 剛開、還沒用過的終端下面：之前和代理做過的事，從那裡接著做。
//!
//! 清單在白紙上，點一列就在原來的資料夾接回那段對話（取代這個還沒用過的終端）；⌘↵ 接最近的一段。
//! 玻璃上是那段對話停在哪裡（代理最後說的話），只能看。一打字就整個讓開；
//! 終端自己寫到下面來了（很長的歡迎訊息）、或面板太小時不出現。

#![cfg_attr(not(unix), allow(dead_code))]

use gpui::{Context, Pixels, SharedString, Size, Window, div, px};
use plume_i18n::{Lang, t};
use plume_ipc::PastAgent;
use plume_kit::{color, hair, heading, numeral, vertical, wash};
use plume_proto::SessionId;

use super::frame::{agent_name, title_of};
use super::*;

/// 清單最多幾列。
const ROWS: usize = 4;
const ROW_H: f32 = 42.0;
/// 標題到底下的線。
const HEAD_H: f32 = 39.0;
/// 清單和玻璃之間、清單上面的留白。
const GAP: f32 = 22.0;
/// 玻璃：放得下直書的一句。
const GLASS_H: f32 = 220.0;
/// 再窄就看不出是什麼了。
const MIN_W: f32 = 460.0;
/// 玻璃上最多幾行。
const QUOTE_LINES: usize = 6;

/// 這個面板放得下什麼。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Fit {
    pub rows: usize,
    pub glass: bool,
}

/// `area`：終端的大小；`free`：游標底下還空著多高。
fn fit(n: usize, quote: bool, area: Size<Pixels>, free: Pixels) -> Option<Fit> {
    let list = |rows: usize| px(HEAD_H + GAP * 2.0 + ROW_H * rows as f32);
    let n = n.min(ROWS);
    if n == 0 || area.width < px(MIN_W) {
        return None;
    }
    if quote && free >= list(n) + px(GLASS_H) {
        return Some(Fit {
            rows: n,
            glass: true,
        });
    }
    // 放不下玻璃：只有清單，列數照剩下的地方。
    (1..=n)
        .rev()
        .find(|&rows| free >= list(rows))
        .map(|rows| Fit { rows, glass: false })
}

/// 離現在多遠。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Day {
    Today,
    Yesterday,
    Earlier,
}

/// 當地時間：年、一年中的第幾天、月、日、時、分。
type Local = (i32, i32, i32, i32, i32, i32);

#[cfg(unix)]
fn local(secs: u64) -> Local {
    let at = secs as libc::time_t;
    // SAFETY: localtime_r 只寫進我們給的 tm；失敗時 tm 保持全零。
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&at, &mut tm);
        tm
    };
    (
        tm.tm_year + 1900,
        tm.tm_yday,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
    )
}

#[cfg(not(unix))]
fn local(_: u64) -> Local {
    (1970, 0, 1, 1, 0, 0)
}

fn day(at: Local, now: Local, yesterday: Local) -> Day {
    let date = |l: Local| (l.0, l.1);
    if date(at) == date(now) {
        Day::Today
    } else if date(at) == date(yesterday) {
        Day::Yesterday
    } else {
        Day::Earlier
    }
}

fn day_of(at: u64, now: u64) -> Day {
    day(local(at), local(now), local(now.saturating_sub(24 * 3600)))
}

/// 「14:05」「昨天 18:20」「12/3」。
fn when(at: u64, now: u64) -> String {
    let (_, _, month, date, h, m) = local(at);
    match day_of(at, now) {
        Day::Today => format!("{h}:{m:02}"),
        Day::Yesterday => t!("past-yesterday", time = format!("{h}:{m:02}")),
        Day::Earlier => format!("{month}/{date}"),
    }
}

/// 代理說的話是 Markdown：拿掉強調與標題的記號，空行不要。
fn plain_lines(message: &str) -> impl Iterator<Item = String> + '_ {
    message
        .lines()
        .map(|l| {
            l.trim()
                .trim_start_matches('#')
                .trim_start()
                .replace("**", "")
                .replace('`', "")
        })
        .filter(|l| !l.is_empty() && !l.starts_with("---"))
}

/// 這段對話叫什麼：代理寫的摘要；沒有就用它最後說的第一句。
fn past_title(p: &PastAgent) -> SharedString {
    let folder = folder_of(p);
    let title = title_of(None, Some(&p.agent), &p.title, None, &folder);
    if title.as_ref() != agent_name(&p.agent) {
        return title;
    }
    p.message
        .as_deref()
        .and_then(|m| plain_lines(m).next())
        .map_or(title, Into::into)
}

fn folder_of(p: &PastAgent) -> String {
    p.cwd
        .as_ref()
        .and_then(|c| c.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl Workbench {
    /// 重讀做過的對話（連上、有終端關掉、有代理結束時）。
    #[cfg(unix)]
    pub(super) fn refresh_past(&mut self, cx: &mut Context<Self>) {
        let Backend::Daemon(r) = &self.spawner.backend else {
            return;
        };
        let r = r.clone();
        let task = cx.background_spawn(async move { r.past(ROWS) });
        cx.spawn(async move |this, cx| match task.await {
            Ok(list) => {
                let _ = this.update(cx, |wb: &mut Workbench, cx| {
                    if wb.past != list {
                        wb.past = list;
                        wb.past_at = 0;
                        cx.notify();
                    }
                });
            }
            Err(e) => log::warn!("讀不到做過的對話：{e:#}"),
        })
        .detach();
    }

    /// 第 `i` 個面板下面要不要放做過的事：是焦點、還沒用過、放得下。
    pub(super) fn past_fit(&self, i: usize, cx: &App) -> Option<Fit> {
        if i != self.focused || self.past.is_empty() || !self.unused(i, cx) {
            return None;
        }
        let (area, free) = self.panes[i].read(cx).room()?;
        let quote = self.past.iter().any(|p| p.message.is_some());
        fit(self.past.len(), quote, area, free)
    }

    /// 接回第 `k` 段對話。焦點的終端還沒用過就換成它，不然在旁邊開一個。
    pub(super) fn continue_past(&mut self, k: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.past.get(k).cloned() else {
            self.note(t!("past-none"));
            cx.notify();
            return;
        };
        let pane = match self.spawner.continue_past(&p, cx) {
            Ok(pane) => pane,
            Err(e) => {
                self.note_error(format!("{e:#}"));
                #[cfg(unix)]
                self.refresh_past(cx);
                cx.notify();
                return;
            }
        };
        Self::subscribe(&pane, cx);
        let new = pane.read(cx).session_id().0;
        let focused = self.focused_session(cx);
        let old = focused.filter(|_| self.unused(self.focused, cx));
        let replaced = old.is_some_and(|old| {
            self.tabs
                .iter_mut()
                .filter_map(|t| t.root.as_mut())
                .any(|r| r.replace(old, new))
        });
        match old {
            Some(old) if replaced => {
                self.panes[self.focused] = pane;
                self.spawner.close(SessionId(old));
            }
            _ => {
                if let Some(t) = self.tabs.get_mut(self.tab) {
                    split::auto_insert(&mut t.root, new, focused);
                }
                self.panes.push(pane);
                self.focused = self.panes.len() - 1;
            }
        }
        self.past.remove(k);
        self.past_at = 0;
        self.tidy_tabs(cx);
        self.focus_pane(self.focused, window, cx);
    }

    /// 不再列出第 `k` 段（代理自己的紀錄不動）。
    fn forget_past(&mut self, k: usize, cx: &mut Context<Self>) {
        if k >= self.past.len() {
            return;
        }
        let p = self.past.remove(k);
        self.past_at = 0;
        #[cfg(unix)]
        if let Backend::Daemon(r) = &self.spawner.backend {
            r.forget_past(&p);
            // 後面的補上來。
            self.refresh_past(cx);
        }
        #[cfg(not(unix))]
        let _ = p;
        cx.notify();
    }

    /// 底部那條：⌘↵ 會接哪一段。
    pub(super) fn past_message(&self, cx: &App) -> gpui::AnyElement {
        let t = plume_kit::tokens(cx);
        let title = self.past.first().map(past_title).unwrap_or_default();
        div()
            .flex_1()
            .min_w_0()
            .child(plume_kit::mincho(title, 16.0, 0.12, t.color.voice_a).max_w(gpui::relative(1.0)))
            .into_any_element()
    }

    /// 清單、與最近那段停在哪裡。
    pub(super) fn render_past(&self, fit: Fit, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let now = now_ms() / 1000;
        let zh = plume_i18n::language() == Lang::ZhTw;
        // 「昨天 18:20」「Yesterday 18:20」。
        let date_w = if zh { 88.0 } else { 124.0 };
        let rows = self.past.iter().take(fit.rows).enumerate().map(|(k, p)| {
            let group = SharedString::from(format!("past-{k}"));
            let place = match (folder_of(p), &p.branch) {
                (f, Some(b)) if !f.is_empty() => format!("{f} · {b}"),
                (f, _) => f,
            };
            let forget = div()
                .id(("past-forget", k))
                .debug_selector(move || format!("past-forget-{k}"))
                .absolute()
                .right(px(-12.0))
                .flex()
                .items_center()
                .justify_center()
                .size(px(26.0))
                .rounded_full()
                .bg(color(c.voice_a_wash))
                .hover(move |d| d.bg(color(c.surface_mist)))
                .invisible()
                .group_hover(group.clone(), |d| d.visible())
                .tooltip(|_, cx| plume_kit::tooltip(t!("past-forget"), cx))
                .child(plume_kit::glyph(Glyph::Close, color(c.voice_a)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.forget_past(k, cx);
                }));
            div()
                .id(("past", k))
                .debug_selector(move || format!("past-{k}"))
                .relative()
                .group(group.clone())
                .flex()
                .items_center()
                .gap(px(18.0))
                .h(px(ROW_H))
                .border_b_1()
                .border_color(hair(t))
                .cursor_pointer()
                .child(wash(t, group, false))
                .child(numeral(t, when(p.at, now), 14.0).relative().w(px(date_w)))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(14.0))
                        .text_color(color(c.ink_body))
                        .child(past_title(p)),
                )
                .child(
                    div()
                        .relative()
                        .flex_none()
                        .w(px(92.0))
                        .text_size(px(13.0))
                        .text_color(color(c.ink_muted))
                        .child(agent_name(&p.agent).to_string()),
                )
                .child(
                    plume_kit::mono(t, place)
                        .relative()
                        .flex_none()
                        .w(px(190.0)),
                )
                .child(forget)
                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                    if *over && this.past_at != k {
                        this.past_at = k;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, window, cx| this.continue_past(k, window, cx)))
        });
        let list = div()
            .flex()
            .flex_col()
            .px(px(14.0))
            .py(px(GAP))
            .child(
                div()
                    .h(px(HEAD_H))
                    .border_b_1()
                    .border_color(color(c.line_control))
                    .child(heading(t, t!("past-title"))),
            )
            .children(rows);
        let glass = fit.glass.then(|| {
            let quote = self
                .past
                .get(self.past_at)
                .and_then(|p| p.message.as_deref())
                .map(|m| plain_lines(m).take(QUOTE_LINES).collect::<Vec<_>>())
                .unwrap_or_default();
            // 直書只給自己寫的一句；拉丁字母直著疊不好讀。
            let line = zh.then(|| match self.past.first().map(|p| day_of(p.at, now)) {
                Some(Day::Today) => t!("past-line-today"),
                Some(Day::Yesterday) => t!("past-line-yesterday"),
                _ => t!("past-line-earlier"),
            });
            div()
                .flex()
                .flex_none()
                .h(px(GLASS_H))
                .px(px(14.0))
                .py(px(18.0))
                .gap(px(40.0))
                .bg(color(c.surface_glass))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(10.0))
                        .child(plume_kit::label(t, t!("past-stopped")))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .max_w(px(620.0))
                                .text_size(px(14.0))
                                .line_height(px(23.0))
                                .text_color(color(c.ink_body))
                                .children(quote.into_iter().map(|l| {
                                    div()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .child(l)
                                })),
                        ),
                )
                .children(line.map(|l| vertical(t, &l, 20.0).pr(px(18.0))))
        });
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .occlude()
            .flex()
            .flex_col()
            .bg(color(c.surface_paper))
            .child(list)
            .children(glass)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    fn past(title: &str, message: Option<&str>) -> PastAgent {
        PastAgent {
            agent: "claude".into(),
            agent_session: "s".into(),
            cwd: Some("/w/aurora".into()),
            branch: None,
            title: title.into(),
            message: message.map(String::from),
            at: 0,
        }
    }

    #[test]
    fn the_list_gives_way_before_it_covers_the_terminal() {
        let wide = size(px(900.0), px(700.0));
        let full = px(HEAD_H + GAP * 2.0 + ROW_H * 4.0 + GLASS_H);
        let is = |n, quote, free: Pixels| fit(n, quote, wide, free).map(|f| (f.rows, f.glass));
        assert_eq!(is(9, true, full), Some((4, true)));
        assert_eq!(is(9, false, full), Some((4, false)));
        // 沒有玻璃的地方：只留清單，再少就少幾列，連一列都放不下就不出現。
        assert_eq!(is(9, true, full - px(1.0)), Some((4, false)));
        assert_eq!(
            is(4, true, px(HEAD_H + GAP * 2.0 + ROW_H * 2.5)),
            Some((2, false))
        );
        assert_eq!(is(4, true, px(HEAD_H + GAP * 2.0)), None);
        assert_eq!(is(0, true, full), None);
        assert_eq!(fit(4, true, size(px(MIN_W - 1.0), px(700.0)), full), None);
    }

    #[test]
    fn conversations_are_named_by_summary_then_by_what_was_said() {
        assert_eq!(
            past_title(&past("✳ 修登入錯誤", Some("好了"))),
            "修登入錯誤"
        );
        // 標題只是代理的名字、資料夾：用它最後說的第一句，拿掉 Markdown 的記號。
        let said = Some("\n## **登入錯誤**改好了\n\n- `error.rs`");
        assert_eq!(past_title(&past("Claude Code", said)), "登入錯誤改好了");
        assert_eq!(past_title(&past("aurora", said)), "登入錯誤改好了");
        assert_eq!(past_title(&past("", None)), "Claude Code");
    }

    #[test]
    fn yesterday_is_the_calendar_day_before() {
        let d = |year, yday| (year, yday, 1, 1, 12, 0);
        assert_eq!(day(d(2026, 5), d(2026, 5), d(2026, 4)), Day::Today);
        assert_eq!(day(d(2025, 364), d(2026, 0), d(2025, 364)), Day::Yesterday);
        assert_eq!(day(d(2025, 5), d(2026, 5), d(2026, 4)), Day::Earlier);
    }
}
