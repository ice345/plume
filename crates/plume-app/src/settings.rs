//! 設定視窗（B4）：⌘, 打開的獨立視窗。左邊九個分類，上面搜尋（每一項都有中英文的關鍵字），
//! 改了立即套用。
//!
//! 改設定就寫回設定檔（保留註解，見 `plume_config::write`），再由 Workbench 照設定檔重新載入，
//! 和手改設定檔走同一條路。代理（讓 Plume 認得它）與命令列工具在背景檢查（要問登入 shell 的 PATH），
//! 做完再檢查一次。只放真的有作用的設定：還沒做的分類寫一句現況，不放假的開關。

use std::borrow::Cow;
use std::path::PathBuf;

use gpui::{
    AnyElement, App, ClipboardItem, Context, EventEmitter, FocusHandle, Focusable, SharedString,
    Subscription, Window, div, prelude::*, px,
};
use plume_agents::hooks::Agent;
use plume_config::{Change, Value};
use plume_i18n::{Lang, t, tr};
use plume_kit::field::{Field, FieldEvent};
use plume_kit::plume_theme::{Light, SHAPE, UiTokens, fonts};
use plume_kit::{QuietButton, Segmented, color, hair, heading};

use crate::handoffs::{Dismiss, KEY_CONTEXT};
use crate::setup::{CliLink, Setup};

pub enum SettingsEvent {
    /// 設定檔改了：照它重新載入。
    Changed,
    /// 做完一個動作（認得代理、連結命令列工具）：引導要重新檢查。
    Acted,
}

/// 字級的選項。
const SIZES: [f32; 5] = [12.0, 13.0, 14.0, 15.0, 16.0];
/// 行高的選項。
const LINE_HEIGHTS: [f32; 5] = [1.0, 1.1, 1.2, 1.3, 1.4];
/// 回滾行數的選項。
const SCROLLBACKS: [usize; 4] = [1_000, 10_000, 50_000, 100_000];

/// 九個分類（PRODUCT §7）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    General,
    Appearance,
    Terminal,
    Agents,
    Notifications,
    Handoffs,
    Remote,
    Keyboard,
    Advanced,
}

impl Category {
    pub const ALL: [Category; 9] = [
        Category::General,
        Category::Appearance,
        Category::Terminal,
        Category::Agents,
        Category::Notifications,
        Category::Handoffs,
        Category::Remote,
        Category::Keyboard,
        Category::Advanced,
    ];

    fn key(self) -> &'static str {
        match self {
            Category::General => "set-general",
            Category::Appearance => "set-appearance",
            Category::Terminal => "set-terminal",
            Category::Agents => "set-agents",
            Category::Notifications => "set-notifications",
            Category::Handoffs => "set-handoffs",
            Category::Remote => "set-remote",
            Category::Keyboard => "set-keyboard",
            Category::Advanced => "set-advanced",
        }
    }

    pub fn name(self) -> String {
        tr(self.key(), &[])
    }

    /// `PLUME_SHOW=settings-terminal` 之類（截圖用）。
    pub fn from_slug(s: &str) -> Option<Category> {
        Category::ALL
            .into_iter()
            .find(|c| c.key().strip_prefix("set-") == Some(s))
    }
}

/// 一列設定：屬於哪個分類、標籤、搜尋用的關鍵字（中英文都放）、內容。
struct Item {
    category: Category,
    label: String,
    keywords: Cow<'static, str>,
    body: AnyElement,
}

impl Item {
    fn new(
        category: Category,
        label: impl Into<String>,
        keywords: impl Into<Cow<'static, str>>,
        body: impl IntoElement,
    ) -> Self {
        Self {
            category,
            label: label.into(),
            keywords: keywords.into(),
            body: body.into_any_element(),
        }
    }

    /// 搜尋：標籤、關鍵字、分類名稱裡有沒有這段字（不分大小寫）。
    fn matches(&self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        q.is_empty()
            || self.label.to_lowercase().contains(&q)
            || self.keywords.to_lowercase().contains(&q)
            || self.category.name().to_lowercase().contains(&q)
    }
}

pub struct Settings {
    focus: FocusHandle,
    config: plume_config::Config,
    /// None：還在檢查。
    setup: Option<Setup>,
    busy: bool,
    /// 最後一個動作的結果：內容、是不是錯誤。
    note: Option<(SharedString, bool)>,
    category: Category,
    search: gpui::Entity<Field>,
    query: String,
    /// 連著的 plumed 的 pid；None：終端跑在 Plume 裡。
    daemon: Option<u32>,
    /// 字體：按 Enter 寫進設定檔。
    family: gpui::Entity<Field>,
    _search: Subscription,
    _family: Subscription,
}

impl EventEmitter<SettingsEvent> for Settings {}

impl Focusable for Settings {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// 這個 plume、家目錄、使用者的 shell。
pub fn context() -> Option<(PathBuf, PathBuf, PathBuf)> {
    let plume = std::env::current_exe().ok()?;
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let shell = std::env::var_os("SHELL")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from("/bin/zsh"));
    Some((plume, home, shell))
}

impl Settings {
    pub fn new(
        config: plume_config::Config,
        daemon: Option<u32>,
        category: Category,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| Field::new(t!("settings-search"), cx));
        let sub = cx.subscribe_in(&search, window, |s, f, ev: &FieldEvent, window, cx| {
            match ev {
                FieldEvent::Changed(text) => s.query = text.clone(),
                // Esc：先清掉搜尋，再按一次關掉視窗。
                FieldEvent::Cancel if !s.query.is_empty() => {
                    s.query.clear();
                    f.update(cx, |f, cx| f.set_text("", cx));
                }
                FieldEvent::Cancel => window.remove_window(),
                _ => {}
            }
            cx.notify();
        });
        let family = cx.new(|cx| {
            let mut f = Field::new("Menlo", cx);
            f.set_text(config.font.family.clone(), cx);
            f
        });
        let family_sub = cx.subscribe(&family, |s, f, ev: &FieldEvent, cx| match ev {
            FieldEvent::Confirm => {
                let name = f.read(cx).text().trim().to_string();
                let v = if name.is_empty() || name == "Menlo" {
                    Value::Remove
                } else {
                    Value::Str(name)
                };
                s.write(vec![Change::new("font", "family", v)], cx);
            }
            FieldEvent::Cancel => {
                let name = s.config.font.family.clone();
                f.update(cx, |f, cx| f.set_text(name, cx));
            }
            _ => {}
        });
        window.focus(&search.focus_handle(cx), cx);
        let mut s = Self {
            focus: cx.focus_handle(),
            config,
            setup: None,
            busy: false,
            note: None,
            category,
            search,
            query: String::new(),
            daemon,
            family,
            _search: sub,
            _family: family_sub,
        };
        s.recheck(cx);
        s
    }

    /// 重新檢查代理與命令列工具。
    fn recheck(&mut self, cx: &mut Context<Self>) {
        let Some((plume, home, shell)) = context() else {
            self.note = Some((t!("err-own-path-or-home").into(), true));
            return;
        };
        cx.spawn(async move |this, cx| {
            let setup = cx
                .background_spawn(async move { crate::setup::check(&plume, &home, &shell) })
                .await;
            this.update(cx, |s: &mut Settings, cx| {
                s.setup = Some(setup);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 設定檔重新載入之後（不管是這裡改的還是手改的）。
    pub fn set_config(&mut self, config: plume_config::Config, cx: &mut Context<Self>) {
        if config.font.family != self.config.font.family {
            let name = config.font.family.clone();
            self.family.update(cx, |f, cx| f.set_text(name, cx));
        }
        self.config = config;
        cx.notify();
    }

    fn write(&mut self, changes: Vec<Change>, cx: &mut Context<Self>) {
        let Some(path) = plume_config::path() else {
            self.note = Some((t!("err-no-config-path").into(), true));
            cx.notify();
            return;
        };
        match plume_config::write(&path, &changes) {
            Ok(()) => {
                self.note = None;
                cx.emit(SettingsEvent::Changed);
            }
            Err(e) => self.note = Some((e.into(), true)),
        }
        cx.notify();
    }

    /// 在背景做一件事，做完寫出結果、重新檢查。
    fn act(
        &mut self,
        job: impl FnOnce() -> Result<String, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.note = None;
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { job() }).await;
            this.update(cx, |s: &mut Settings, cx| {
                s.busy = false;
                s.note = Some(match r {
                    Ok(m) => (m.into(), false),
                    Err(e) => (e.into(), true),
                });
                s.recheck(cx);
                cx.emit(SettingsEvent::Acted);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn integrate(&mut self, agent: Agent, cx: &mut Context<Self>) {
        let Some((plume, home, _)) = context() else {
            return;
        };
        self.act(
            move || {
                let mut m = crate::setup::integrate(agent, &plume, &home)?;
                if agent == Agent::Codex {
                    m = t!("hooks-codex-trust", m = m);
                }
                Ok(m)
            },
            cx,
        );
    }

    fn link(&mut self, target: PathBuf, cx: &mut Context<Self>) {
        let Some((plume, ..)) = context() else {
            return;
        };
        self.act(
            move || {
                crate::setup::link_cli(&plume, &target)?;
                Ok(t!("cli-linked", path = target.display().to_string()))
            },
            cx,
        );
    }

    fn open_config_file(&mut self, cx: &mut Context<Self>) {
        let Some(path) = plume_config::path() else {
            return;
        };
        self.act(
            move || {
                plume_config::ensure(&path)?;
                let ok = std::process::Command::new("/usr/bin/open")
                    .arg("-t")
                    .arg(&path)
                    .status()
                    .is_ok_and(|s| s.success());
                if ok {
                    Ok(t!("config-opened"))
                } else {
                    Err(t!("err-cant-open", path = path.display().to_string()))
                }
            },
            cx,
        );
    }

    fn render_agent(&self, a: &crate::setup::AgentSetup, cx: &mut Context<Self>) -> AnyElement {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let soft = |s: String| {
            div()
                .min_w_0()
                .text_size(px(13.0))
                .text_color(color(c.ink_soft))
                .child(s)
        };
        let agent = a.agent;
        let button = |label: String, cx: &mut Context<Self>| {
            QuietButton::new(
                SharedString::from(format!("integrate-{}", a.command)),
                label,
            )
            .disabled(self.busy)
            .on_click(cx.listener(move |s, _, _, cx| s.integrate(agent, cx)))
        };
        let (state, action): (AnyElement, Option<AnyElement>) = match (&a.exe, &a.status) {
            (None, _) => (
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(soft(t!("agent-missing", cmd = a.command)))
                    .child(
                        div()
                            .font_family(fonts::MONO)
                            .text_size(px(12.0))
                            .text_color(color(c.ink_body))
                            .child(a.install_hint()),
                    )
                    .into_any_element(),
                Some({
                    let hint = a.install_hint();
                    QuietButton::new(
                        SharedString::from(format!("copy-{}", a.command)),
                        t!("copy"),
                    )
                    .ghost()
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(hint.into()))
                    })
                    .into_any_element()
                }),
            ),
            (Some(_), Err(e)) => (
                div()
                    .text_size(px(13.0))
                    .text_color(color(c.state_error))
                    .child(e.clone())
                    .into_any_element(),
                None,
            ),
            (Some(exe), Ok(st)) if st.current => (
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(color(c.voice_a))
                            .child(t!("agent-known")),
                    )
                    .child(soft(crate::workbench::tilde(exe)))
                    .into_any_element(),
                None,
            ),
            (Some(_), Ok(st)) if st.hooks > 0 => (
                soft(t!("agent-hooks-elsewhere")).into_any_element(),
                Some(button(t!("update"), cx).into_any_element()),
            ),
            (Some(_), Ok(_)) => (
                soft(t!("agent-unknown")).into_any_element(),
                Some(button(t!("agent-integrate"), cx).into_any_element()),
            ),
        };
        div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(div().flex_1().min_w_0().child(state))
            .children(action)
            .into_any_element()
    }

    fn render_cli(&self, setup: &Setup, cx: &mut Context<Self>) -> AnyElement {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let soft = |s: String| {
            div()
                .min_w_0()
                .text_size(px(13.0))
                .text_color(color(c.ink_soft))
                .child(s)
        };
        let (state, action): (AnyElement, Option<AnyElement>) = match &setup.cli {
            CliLink::Linked(p) => (
                soft(t!("cli-everywhere", path = crate::workbench::tilde(p))).into_any_element(),
                None,
            ),
            CliLink::Other(p) => (
                soft(t!("cli-other", path = crate::workbench::tilde(p))).into_any_element(),
                None,
            ),
            CliLink::Can(p) => {
                let target = p.clone();
                (
                    soft(t!("cli-only-inside")).into_any_element(),
                    Some(
                        QuietButton::new(
                            "link-cli",
                            t!(
                                "cli-link-to",
                                path = crate::workbench::tilde(p.parent().unwrap_or(p))
                            ),
                        )
                        .disabled(self.busy)
                        .on_click(cx.listener(move |s, _, _, cx| s.link(target.clone(), cx)))
                        .into_any_element(),
                    ),
                )
            }
            CliLink::Manual(cmd) => {
                let copy = cmd.clone();
                (
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(soft(t!("cli-manual")))
                        .child(
                            div()
                                .font_family(fonts::MONO)
                                .text_size(px(12.0))
                                .text_color(color(c.ink_body))
                                .child(cmd.clone()),
                        )
                        .into_any_element(),
                    Some(
                        QuietButton::new("copy-cli", t!("copy"))
                            .ghost()
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                            })
                            .into_any_element(),
                    ),
                )
            }
        };
        div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(div().flex_1().min_w_0().child(state))
            .children(action)
            .into_any_element()
    }
}

impl Settings {
    /// 換了一個 plumed（重新連上）：進階裡顯示的 pid 跟著換。
    pub fn set_daemon(&mut self, daemon: Option<u32>, cx: &mut Context<Self>) {
        self.daemon = daemon;
        cx.notify();
    }

    pub fn show(&mut self, category: Category, cx: &mut Context<Self>) {
        self.category = category;
        cx.notify();
    }

    /// 所有分類的每一列（搜尋時全部都要比對）。
    fn items(&mut self, cx: &mut Context<Self>) -> Vec<Item> {
        use Category::*;
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let light = plume_kit::light(cx);
        let mut items = Vec::new();

        // ---- 一般 ----
        // 語言的名稱用那個語言自己的寫法，不跟著介面語言變。
        let languages = Segmented::new(
            "settings-language",
            std::iter::once(t!("language-system"))
                .chain(Lang::ALL.iter().map(|l| l.native_name().to_string())),
            match self.config.ui.language {
                None => 0,
                Some(l) => 1 + Lang::ALL.iter().position(|x| *x == l).unwrap_or(0),
            },
        )
        .on_select(pick(cx, |i| {
            let v = match i.checked_sub(1).and_then(|i| Lang::ALL.get(i)) {
                Some(l) => Value::Str(l.code().into()),
                None => Value::Remove,
            };
            vec![Change::new("ui", "language", v)]
        }));
        items.push(Item::new(
            General,
            t!("row-language"),
            "language lang english chinese 語言 中文 英文 介面",
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(seg(languages))
                .child(note(t, t!("language-note"))),
        ));
        let cli = match self.setup.clone() {
            Some(s) => self.render_cli(&s, cx),
            None => note(t, t!("checking")).into_any_element(),
        };
        items.push(Item::new(
            General,
            t!("row-cli"),
            "cli command line path terminal plume 命令列 終端機 連結",
            cli,
        ));
        items.push(Item::new(
            General,
            t!("row-privacy"),
            "privacy telemetry data analytics 隱私 資料 上傳",
            note(t, t!("privacy-note")),
        ));

        // ---- 外觀 ----
        let lights = Segmented::new(
            "settings-light",
            [
                t!("light-morning"),
                t!("light-afternoon"),
                t!("light-night"),
                t!("light-auto"),
            ],
            if self.config.ui.auto_light {
                Light::ALL.len()
            } else {
                Light::ALL.iter().position(|l| *l == light).unwrap_or(0)
            },
        )
        .on_select(pick(cx, |i| {
            let name = Light::ALL.get(i).map_or("auto", |l| l.name());
            vec![Change::new("ui", "light", Value::Str(name.to_string()))]
        }));
        items.push(Item::new(
            Appearance,
            t!("row-light"),
            "light theme appearance morning afternoon night auto dark 光線 外觀 晨 午後 夜 自動 深色",
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(seg(lights))
                .child(note(t, t!("light-note"))),
        ));
        items.push(Item::new(
            Appearance,
            t!("row-motion"),
            "motion animation reduce 動態 動畫 減少",
            note(t, t!("motion-note")),
        ));

        // ---- 終端 ----
        items.push(Item::new(
            Terminal,
            t!("row-font-family"),
            "font family typeface 字體 字型",
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(220.0))
                        .px(px(8.0))
                        .py(px(4.0))
                        .border_1()
                        .border_color(color(c.line_control))
                        .rounded(px(SHAPE.radius_control))
                        .bg(color(c.surface_paper))
                        .font_family(fonts::MONO)
                        .text_size(px(12.0))
                        .child(self.family.clone()),
                )
                .child(note(t, t!("font-family-note"))),
        ));
        let size = self.config.font.size;
        let sizes = Segmented::new(
            "settings-size",
            SIZES.map(|s| format!("{s:.0}")),
            usize::MAX,
        )
        .chosen(SIZES.iter().position(|s| (s - size).abs() < 0.01))
        .on_select(pick(cx, |i| {
            let v = if SIZES[i] == 13.0 {
                Value::Remove
            } else {
                Value::Float(f64::from(SIZES[i]))
            };
            vec![Change::new("font", "size", v)]
        }));
        items.push(Item::new(
            Terminal,
            t!("row-font-size"),
            "font size 字級 字體 大小",
            seg(sizes),
        ));
        let lh = self.config.font.line_height;
        let heights = Segmented::new(
            "settings-line-height",
            LINE_HEIGHTS.map(|h| format!("{h:.1}")),
            usize::MAX,
        )
        .chosen(LINE_HEIGHTS.iter().position(|h| (h - lh).abs() < 0.01))
        .on_select(pick(cx, |i| {
            let v = if LINE_HEIGHTS[i] == 1.2 {
                Value::Remove
            } else {
                Value::Float((f64::from(LINE_HEIGHTS[i]) * 10.0).round() / 10.0)
            };
            vec![Change::new("font", "line_height", v)]
        }));
        items.push(Item::new(
            Terminal,
            t!("row-line-height"),
            "line height spacing 行高 行距 字體",
            seg(heights),
        ));
        let ligatures = Segmented::new(
            "settings-ligatures",
            [t!("off"), t!("on")],
            usize::from(self.config.font.ligatures),
        )
        .on_select(pick(cx, |i| {
            // 開是預設：拿掉這一項。
            let v = if i == 1 {
                Value::Remove
            } else {
                Value::Bool(false)
            };
            vec![Change::new("font", "ligatures", v)]
        }));
        items.push(Item::new(
            Terminal,
            t!("row-ligatures"),
            "ligatures font calt liga 連字 字體",
            seg(ligatures),
        ));
        let theme = Segmented::new(
            "settings-theme",
            [
                t!("theme-follow"),
                t!("theme-light"),
                t!("theme-afternoon"),
                t!("theme-dark"),
            ],
            match self.config.terminal.theme {
                None => 0,
                Some(plume_config::ThemeName::PlumeLight) => 1,
                Some(plume_config::ThemeName::PlumeAfternoon) => 2,
                Some(plume_config::ThemeName::PlumeDark) => 3,
            },
        )
        .on_select(pick(cx, |i| {
            let v = match i {
                1 => Value::Str("plume-light".into()),
                2 => Value::Str("plume-afternoon".into()),
                3 => Value::Str("plume-dark".into()),
                _ => Value::Remove,
            };
            vec![Change::new("terminal", "theme", v)]
        }));
        items.push(Item::new(
            Terminal,
            t!("row-terminal-theme"),
            "theme color colour palette scheme 配色 主題 顏色 淺色 深色 午後",
            seg(theme),
        ));
        let lines = self.config.terminal.scrollback;
        let scrollbacks = Segmented::new(
            "settings-scrollback",
            SCROLLBACKS.map(|n| n.to_string()),
            usize::MAX,
        )
        .chosen(SCROLLBACKS.iter().position(|n| *n == lines))
        .on_select(pick(cx, |i| {
            let v = if SCROLLBACKS[i] == 10_000 {
                Value::Remove
            } else {
                Value::Float(SCROLLBACKS[i] as f64)
            };
            vec![Change::new("terminal", "scrollback", v)]
        }));
        items.push(Item::new(
            Terminal,
            t!("row-scrollback"),
            "scrollback history lines buffer 回滾 歷史 行數",
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(seg(scrollbacks))
                .child(note(t, t!("scrollback-note"))),
        ));

        // ---- 代理 ----
        match self.setup.clone() {
            None => items.push(Item::new(
                Agents,
                "",
                "agent claude codex hook 代理",
                note(t, t!("checking")),
            )),
            Some(s) => {
                for a in &s.agents {
                    let body = self.render_agent(a, cx);
                    items.push(Item::new(
                        Agents,
                        a.label,
                        "agent hook integrate claude codex 代理 認得 整合",
                        body,
                    ));
                }
            }
        }

        // ---- 通知 ----
        let sound = self.config.ui.sound;
        let sounds = Segmented::new("settings-sound", [t!("off"), t!("on")], usize::from(sound))
            .on_select(pick(cx, |i| {
                if i == 1 {
                    crate::sound::preview();
                }
                // 關是預設：拿掉這一項。
                let v = if i == 1 {
                    Value::Bool(true)
                } else {
                    Value::Remove
                };
                vec![Change::new("ui", "sound", v)]
            }));
        items.push(Item::new(
            Notifications,
            t!("row-sound"),
            "sound audio chime 聲音 音效 提醒",
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(seg(sounds))
                .child(note(t, t!("sound-note"))),
        ));
        items.push(Item::new(
            Notifications,
            t!("row-system-notifications"),
            "notification banner alert focus 通知 系統 專注",
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(note(t, t!("notifications-note"))),
                )
                .child(
                    QuietButton::new("open-notifications", t!("open-system-settings"))
                        .on_click(cx.listener(|s, _, _, cx| s.open_notification_settings(cx))),
                ),
        ));

        // ---- 交接 ----
        items.push(Item::new(
            Handoffs,
            t!("row-handoff-defaults"),
            "handoff cue permission read-only write diff 交接 權限 唯讀 變更",
            note(t, t!("handoff-defaults-note")),
        ));
        items.push(Item::new(
            Handoffs,
            t!("row-handoff-language"),
            "handoff language 交接 語言",
            note(t, t!("handoff-language-note")),
        ));
        items.push(Item::new(
            Handoffs,
            t!("row-worktrees"),
            "worktree parallel divisi 並行 工作樹",
            note(t, t!("worktrees-note")),
        ));

        // ---- 遠端 ----
        items.push(Item::new(
            Remote,
            t!("row-remote"),
            "remote ssh machine server 遠端 機器",
            note(t, t!("remote-note")),
        ));

        // ---- 鍵盤 ----
        items.push(Item::new(
            Keyboard,
            t!("row-keys-edit"),
            "keys keyboard shortcut binding 快捷鍵 鍵位 鍵盤",
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(div().flex_1().min_w_0().child(note(t, t!("keys-note"))))
                .child(
                    QuietButton::new("open-config-keys", t!("open"))
                        .disabled(self.busy)
                        .on_click(cx.listener(|s, _, _, cx| s.open_config_file(cx))),
                ),
        ));
        for (scope, keys, action) in crate::key_bindings(&self.config.keys) {
            if scope == plume_kit::field::KEY_CONTEXT {
                continue;
            }
            let label = action_label(&action);
            let pretty = crate::workbench::pretty_keys(&keys);
            // 搜尋得到動作名稱、按鍵（cmd-k 與 ⌘K 都行）。
            let words = format!("{action} {keys} {pretty} shortcut 快捷鍵");
            items.push(Item::new(
                Keyboard,
                label,
                words,
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(plume_kit::kbd(t, pretty))
                    .children(scope_note(scope).map(|s| note(t, s))),
            ));
        }

        // ---- 進階 ----
        let config_path = plume_config::path()
            .map(|p| crate::workbench::tilde(&p))
            .unwrap_or_default();
        items.push(Item::new(
            Advanced,
            t!("row-config-file"),
            "config file toml edit 設定檔 編輯",
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(plume_kit::mono(t, config_path)),
                )
                .child(
                    QuietButton::new("open-config", t!("open"))
                        .disabled(self.busy)
                        .on_click(cx.listener(|s, _, _, cx| s.open_config_file(cx))),
                ),
        ));
        let daemon = match self.daemon {
            Some(pid) => t!(
                "daemon-running",
                pid = pid,
                socket = crate::workbench::tilde(&plume_ipc::socket_path())
            ),
            None => t!("daemon-none"),
        };
        items.push(Item::new(
            Advanced,
            t!("row-daemon"),
            "plumed daemon background service socket 背景服務",
            note(t, daemon),
        ));
        items.push(Item::new(
            Advanced,
            t!("row-version"),
            "version about 版本 關於",
            plume_kit::mono(t, env!("CARGO_PKG_VERSION")),
        ));
        items
    }

    fn open_notification_settings(&mut self, cx: &mut Context<Self>) {
        self.act(
            || {
                let ok = std::process::Command::new("/usr/bin/open")
                    .arg("x-apple.systempreferences:com.apple.Notifications-Settings.extension")
                    .status()
                    .is_ok_and(|s| s.success());
                if ok {
                    Ok(String::new())
                } else {
                    Err(t!("err-cant-open-system-settings"))
                }
            },
            cx,
        );
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let size = window.viewport_size();
        let query = self.query.trim().to_string();
        let searching = !query.is_empty();
        let items: Vec<Item> = self
            .items(cx)
            .into_iter()
            .filter(|i| {
                if searching {
                    i.matches(&query)
                } else {
                    i.category == self.category
                }
            })
            .collect();

        // 左邊的分類。
        let sidebar = div()
            .w(px(188.0))
            .flex_none()
            .h_full()
            .pt(px(48.0))
            .px(px(10.0))
            .border_r_1()
            .border_color(hair(t))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .children(Category::ALL.into_iter().map(|cat| {
                let on = !searching && cat == self.category;
                div()
                    .id(SharedString::from(format!("settings-cat-{}", cat.key())))
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(SHAPE.radius_control))
                    .text_size(px(13.0))
                    .cursor_pointer()
                    .when(on, |d| {
                        d.bg(color(c.surface_card))
                            .text_color(color(c.ink_body))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                    })
                    .when(!on, |d| {
                        d.text_color(color(c.ink_muted))
                            .hover(|d| d.text_color(color(c.ink_body)))
                    })
                    .child(cat.name())
                    .on_click(cx.listener(move |s, _, window, cx| {
                        s.category = cat;
                        s.query.clear();
                        s.search.update(cx, |f, cx| f.set_text("", cx));
                        window.focus(&s.search.focus_handle(cx), cx);
                        cx.notify();
                    }))
            }));

        // 右邊：搜尋、標題、各列。
        let mut list = div().flex().flex_col();
        if searching {
            if items.is_empty() {
                list = list.child(
                    div()
                        .pt(px(24.0))
                        .text_size(px(13.0))
                        .text_color(color(c.ink_soft))
                        .child(t!("settings-no-match", query = &query)),
                );
            }
            let mut last = None;
            for item in items {
                if last != Some(item.category) {
                    last = Some(item.category);
                    list = list.child(
                        div()
                            .pt(px(18.0))
                            .pb(px(4.0))
                            .text_size(px(11.0))
                            .text_color(color(c.ink_soft))
                            .child(item.category.name()),
                    );
                }
                list = list.child(row(t, item.label, item.body));
            }
        } else {
            list = list.child(div().pt(px(6.0)).pb(px(6.0)).child(heading(
                t,
                self.category.name(),
                18.0,
            )));
            if self.category == Category::Agents {
                list = list.child(div().pb(px(6.0)).child(note(t, t!("section-agents-note"))));
            }
            for item in items {
                list = list.child(row(t, item.label, item.body));
            }
        }

        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .pt(px(12.0))
                    .px(px(24.0))
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(div().flex_1())
                    .child(
                        div()
                            .w(px(260.0))
                            .px(px(8.0))
                            .py(px(4.0))
                            .border_1()
                            .border_color(color(c.line_control))
                            .rounded(px(SHAPE.radius_control))
                            .bg(color(c.surface_card))
                            .text_size(px(13.0))
                            .child(self.search.clone()),
                    ),
            )
            .child(
                div()
                    .id("settings-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(24.0))
                    .pb(px(24.0))
                    .child(list),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(24.0))
                    .py(px(10.0))
                    .border_t_1()
                    .border_color(hair(t))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.0))
                            .text_color(color(c.ink_soft))
                            .when_some(self.note.clone(), |d, (n, err)| {
                                d.text_color(color(if err { c.state_error } else { c.voice_a }))
                                    .child(n)
                            })
                            .when(self.note.is_none(), |d| d.child(t!("settings-subtitle"))),
                    ),
            );

        div()
            .id("settings-window")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &Dismiss, window, _| window.remove_window()))
            .on_action(
                cx.listener(|_, _: &crate::workbench::ClosePane, window, _| window.remove_window()),
            )
            .size_full()
            .relative()
            .font_family(fonts::SANS)
            .text_color(color(c.ink_body))
            .child(plume_kit::paper(t, size))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .child(sidebar)
                    .child(main),
            )
    }
}

/// 分段選擇選了第 i 個：寫進設定檔。
fn pick(
    cx: &mut Context<Settings>,
    changes: impl Fn(usize) -> Vec<Change> + 'static,
) -> impl Fn(usize, &mut Window, &mut App) + 'static {
    let this = cx.entity().downgrade();
    move |i, _, cx| {
        this.update(cx, |s, cx| s.write(changes(i), cx)).ok();
    }
}

/// 一列：左邊標籤，右邊內容。
fn row(t: &UiTokens, label: impl Into<SharedString>, body: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(14.0))
        .min_h(px(38.0))
        .child(
            div()
                .w(px(136.0))
                .flex_none()
                .text_size(px(13.0))
                .text_color(color(t.color.ink_muted))
                .child(label.into()),
        )
        .child(div().flex_1().min_w_0().child(body))
        .into_any_element()
}

/// 分段選擇放在一列裡（不撐滿）。
fn seg(s: Segmented) -> gpui::Div {
    div().flex().child(s)
}

/// 說明文字（一列的內容只有字）。
fn note(t: &UiTokens, text: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_size(px(12.0))
        .line_height(px(18.0))
        .text_color(color(t.color.ink_soft))
        .child(text.into())
}

/// 鍵位的作用範圍說明：終端裡、輸入框裡、交接單裡；全域的不寫。
fn scope_note(scope: &str) -> Option<String> {
    match scope {
        plume_term_view::KEY_CONTEXT => Some(t!("keys-in-terminal")),
        KEY_CONTEXT => Some(t!("keys-in-sheet")),
        _ => None,
    }
}

/// 動作的名稱：命令面板裡的那個；不認得的直接顯示動作名稱。
fn action_label(action: &str) -> String {
    let key = match action {
        "plume::Quit" => "cmd-quit",
        "plume::NextPane" => "cmd-next-pane",
        "plume::PrevPane" => "cmd-prev-pane",
        "plume::FocusLeft" => "keys-focus-left",
        "plume::FocusRight" => "keys-focus-right",
        "plume::FocusUp" => "keys-focus-up",
        "plume::FocusDown" => "keys-focus-down",
        "plume::OpenPalette" => "keys-palette",
        "plume::OpenSettings" => "cmd-settings",
        "plume::GoToRequest" => "cmd-go-to-request",
        "plume::OpenHandoff" => "cmd-handoff",
        "plume::ReviewHandoff" => "cmd-review",
        "plume::StartParallel" => "cmd-parallel",
        "plume::OpenBroadcast" => "cmd-broadcast",
        "plume::NewPane" => "cmd-new-pane",
        "plume::ClosePane" => "cmd-close-pane",
        "plume::ShowWelcome" => "cmd-welcome",
        "plume::ShowLicenses" => "cmd-licenses",
        "plume::LayoutSolo" => "layout-solo",
        "plume::LayoutDuet" => "layout-duet",
        "plume::LayoutGrid" => "layout-grid",
        "plume::CycleLight" => "keys-cycle-light",
        "plume::LightMorning" => "light-morning",
        "plume::LightAfternoon" => "light-afternoon",
        "plume::LightNight" => "light-night",
        "handoff::Send" => "keys-sheet-send",
        "handoff::Dismiss" => "keys-sheet-dismiss",
        "terminal::Copy" => "cmd-copy",
        "terminal::Paste" => "cmd-paste",
        "terminal::SelectAll" => "cmd-select-all",
        "terminal::Find" => "cmd-find",
        other => return other.to_string(),
    };
    tr(key, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(category: Category, label: &str, keywords: &'static str) -> Item {
        Item::new(category, label, keywords, div())
    }

    /// 搜尋：標籤、中英文關鍵字、分類名稱都找得到，不分大小寫。
    #[test]
    fn search_matches_labels_keywords_and_categories() {
        let size = item(Category::Terminal, "字級", "font size 字級 字體 大小");
        assert!(size.matches(""));
        assert!(size.matches("字"));
        assert!(size.matches("Font"));
        assert!(size.matches("  size "));
        assert!(size.matches(&Category::Terminal.name()));
        assert!(!size.matches("sound"));
        let keys = Item::new(
            Category::Keyboard,
            "命令面板",
            format!(
                "plume::OpenPalette cmd-k {} shortcut",
                crate::workbench::pretty_keys("cmd-k")
            ),
            div(),
        );
        assert!(keys.matches("⌘K"));
        assert!(keys.matches("cmd-k"));
        assert!(keys.matches("palette"));
    }

    #[test]
    fn every_category_has_a_slug_and_a_name() {
        for c in Category::ALL {
            let slug = c.key().strip_prefix("set-").unwrap();
            assert_eq!(Category::from_slug(slug), Some(c));
            assert!(!c.name().is_empty());
        }
        assert_eq!(Category::from_slug("nope"), None);
    }

    /// 鍵盤分類裡每個預設動作都有名字（不是直接顯示 plume::Xxx）。
    #[test]
    fn every_default_binding_has_a_label() {
        let none = std::collections::BTreeMap::new();
        for (scope, _, action) in crate::key_bindings(&none) {
            if scope == plume_kit::field::KEY_CONTEXT {
                continue;
            }
            assert_ne!(action_label(&action), action, "{action} 沒有名字");
        }
    }
}
