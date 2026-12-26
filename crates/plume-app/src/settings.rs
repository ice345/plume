//! 設定視窗（B4）：⌘, 打開的獨立視窗。左邊九個分類，上面搜尋（每一項都有中英文的關鍵字），
//! 改了立即套用。
//!
//! 改設定就寫回設定檔（保留註解，見 `plume_config::write`），再由 Workbench 照設定檔重新載入，
//! 和手改設定檔走同一條路。代理（讓 Plume 認得它）與命令列工具在背景檢查（要問登入 shell 的 PATH），
//! 做完再檢查一次。只放真的有作用的設定：還沒做的分類寫一句現況，不放假的開關。

use std::borrow::Cow;

use gpui::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, SharedString, Subscription,
    Window, div, prelude::*, px,
};
use plume_config::{Change, Value};
use plume_i18n::{Lang, t, tr};
use plume_kit::field::{Field, FieldEvent};
use plume_kit::plume_theme::{Light, fonts};
use plume_kit::{Button, Choices, color, hair};

use crate::handoffs::{Dismiss, KEY_CONTEXT};
use crate::setup_ui::{SetupHost, SetupState};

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

/// 一列設定：屬於哪個分類、哪一組、標籤、搜尋用的關鍵字（中英文都放）、畫好的那一列。
struct Item {
    category: Category,
    group: String,
    label: String,
    keywords: Cow<'static, str>,
    row: AnyElement,
}

impl Item {
    fn new(
        category: Category,
        group: impl Into<String>,
        label: impl Into<String>,
        keywords: impl Into<Cow<'static, str>>,
        row: impl IntoElement,
    ) -> Self {
        Self {
            category,
            group: group.into(),
            label: label.into(),
            keywords: keywords.into(),
            row: row.into_any_element(),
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

impl Category {
    /// 側欄的圖示：細線，跟著字的顏色。
    fn icon(self) -> &'static [u8] {
        use plume_kit::form::icons;
        match self {
            Category::General => icons::GEAR,
            Category::Appearance => icons::APPEARANCE,
            Category::Terminal => icons::TERMINAL,
            Category::Agents => icons::AGENT,
            Category::Notifications => icons::BELL,
            Category::Handoffs => icons::HANDOFF,
            Category::Remote => icons::GLOBE,
            Category::Keyboard => icons::KEYBOARD,
            Category::Advanced => icons::SLIDERS,
        }
    }
}

pub struct Settings {
    focus: FocusHandle,
    config: plume_config::Config,
    setup: SetupState,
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

impl SetupHost for Settings {
    fn state(&mut self) -> &mut SetupState {
        &mut self.setup
    }
    fn state_ref(&self) -> &SetupState {
        &self.setup
    }
    fn acted(&mut self, cx: &mut Context<Self>) {
        cx.emit(SettingsEvent::Acted);
    }
}

impl Focusable for Settings {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Settings {
    pub fn new(
        config: plume_config::Config,
        daemon: Option<u32>,
        category: Category,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            Field::new(t!("settings-search"), cx).compact(Some(plume_kit::form::icons::SEARCH))
        });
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
            setup: SetupState::default(),
            category,
            search,
            query: String::new(),
            daemon,
            family,
            _search: sub,
            _family: family_sub,
        };
        crate::setup_ui::recheck(&mut s, cx);
        s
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
            self.setup.note = Some((t!("err-no-config-path").into(), true));
            cx.notify();
            return;
        };
        match plume_config::write(&path, &changes) {
            Ok(()) => {
                self.setup.note = None;
                cx.emit(SettingsEvent::Changed);
            }
            Err(e) => self.setup.note = Some((e.into(), true)),
        }
        cx.notify();
    }

    /// 在 Finder 裡選起 plumed 的 log（沒有就選視窗的，都沒有就打開那個資料夾）。
    fn show_logs(&mut self, cx: &mut Context<Self>) {
        let socket = plume_ipc::socket_path();
        crate::setup_ui::act(
            self,
            move || {
                let found = [plume_ipc::sibling(&socket, "plumed.log"), crate::log_path()]
                    .into_iter()
                    .find(|p| p.exists());
                let mut open = std::process::Command::new("/usr/bin/open");
                let shown = match &found {
                    Some(p) => open.arg("-R").arg(p),
                    None => open.arg(plume_ipc::sibling(&socket, "")),
                };
                if shown.status().is_ok_and(|s| s.success()) {
                    Ok(String::new())
                } else {
                    let path = found.unwrap_or(socket);
                    Err(t!("err-cant-open", path = path.display().to_string()))
                }
            },
            cx,
        );
    }

    fn open_config_file(&mut self, cx: &mut Context<Self>) {
        let Some(path) = plume_config::path() else {
            return;
        };
        crate::setup_ui::act(
            self,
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

    /// 所有分類的每一列（搜尋時全部都要比對）。同一組的列要連在一起。
    fn items(&mut self, cx: &mut Context<Self>) -> Vec<Item> {
        use Category::*;
        use plume_kit::form::{Row, Switch};
        let t = plume_kit::tokens(cx);
        let light = plume_kit::light(cx);
        let mut items = Vec::new();

        // ---- 一般 ----
        // 語言的名稱用那個語言自己的寫法，不跟著介面語言變。
        let languages = Choices::new(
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
            t!("grp-language"),
            t!("row-language"),
            "language lang english chinese 語言 中文 英文 介面",
            Row::new("").note(t, t!("language-note")).control(languages),
        ));
        let cli = match self.setup.setup.clone() {
            Some(s) => crate::setup_ui::cli_parts(self, &s, cx).row(t!("row-cli")),
            None => Row::new(t!("row-cli")).note(t, t!("checking")),
        };
        items.push(Item::new(
            General,
            t!("grp-cli"),
            t!("row-cli"),
            "cli command line path terminal plume 命令列 終端機 連結",
            cli,
        ));
        items.push(Item::new(
            General,
            t!("grp-privacy"),
            t!("row-privacy"),
            "privacy telemetry data analytics 隱私 資料 上傳",
            Row::new("").note(t, t!("privacy-note")),
        ));

        // ---- 外觀 ----
        let lights = Choices::new(
            "settings-light",
            [t!("light-day"), t!("light-night"), t!("light-auto")],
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
            t!("grp-light"),
            t!("row-light"),
            "light theme appearance day night auto dark 光線 外觀 白天 夜 自動 深色 淺色",
            Row::new(t!("row-light"))
                .note(t, t!("light-note"))
                .control(lights),
        ));
        items.push(Item::new(
            Appearance,
            t!("grp-light"),
            t!("row-motion"),
            "motion animation reduce 動態 動畫 減少",
            Row::new(t!("row-motion")).note(t, t!("motion-note")),
        ));

        // ---- 終端 ----
        items.push(Item::new(
            Terminal,
            t!("grp-font"),
            t!("row-font-family"),
            "font family typeface 字體 字型",
            Row::new(t!("row-font-family"))
                .note(t, t!("font-family-note"))
                .control(
                    // 欄位自己有框與底色；外面只給寬度。
                    div()
                        .w(px(200.0))
                        .font_family(fonts::MONO)
                        .child(self.family.clone()),
                ),
        ));
        let size = self.config.font.size;
        let sizes = Choices::new("settings-size", SIZES.map(|s| format!("{s:.0}")), 0)
            .at(SIZES.iter().position(|s| (s - size).abs() < 0.01))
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
            t!("grp-font"),
            t!("row-font-size"),
            "font size 字級 字體 大小",
            Row::new(t!("row-font-size")).control(sizes),
        ));
        let lh = self.config.font.line_height;
        let heights = Choices::new(
            "settings-line-height",
            LINE_HEIGHTS.map(|h| format!("{h:.1}")),
            0,
        )
        .at(LINE_HEIGHTS.iter().position(|h| (h - lh).abs() < 0.01))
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
            t!("grp-font"),
            t!("row-line-height"),
            "line height spacing 行高 行距 字體",
            Row::new(t!("row-line-height")).control(heights),
        ));
        items.push(Item::new(
            Terminal,
            t!("grp-font"),
            t!("row-ligatures"),
            "ligatures font calt liga 連字 字體",
            Row::new(t!("row-ligatures"))
                .note(t, t!("ligatures-note"))
                .control(
                    Switch::new("settings-ligatures", self.config.font.ligatures).on_toggle(
                        toggle(cx, |on| {
                            // 開是預設：拿掉這一項。
                            let v = if on {
                                Value::Remove
                            } else {
                                Value::Bool(false)
                            };
                            vec![Change::new("font", "ligatures", v)]
                        }),
                    ),
                ),
        ));
        // 匯入過配色（設定檔有 [colors]）才多一個「匯入的」。
        let has_imported = self.config.colors.is_some();
        let theme = Choices::new(
            "settings-theme",
            [
                t!("theme-follow"),
                t!("theme-light"),
                t!("theme-afternoon"),
                t!("theme-dark"),
            ]
            .into_iter()
            .chain(has_imported.then(|| t!("theme-imported"))),
            match self.config.terminal.theme {
                None => 0,
                Some(plume_config::ThemeName::PlumeLight) => 1,
                Some(plume_config::ThemeName::PlumeAfternoon) => 2,
                Some(plume_config::ThemeName::PlumeDark) => 3,
                Some(plume_config::ThemeName::Imported) => 4,
            },
        )
        .on_select(pick(cx, |i| {
            let v = match i {
                1 => Value::Str("plume-light".into()),
                2 => Value::Str("plume-afternoon".into()),
                3 => Value::Str("plume-dark".into()),
                4 => Value::Str("imported".into()),
                _ => Value::Remove,
            };
            vec![Change::new("terminal", "theme", v)]
        }));
        items.push(Item::new(
            Terminal,
            t!("grp-colors"),
            t!("row-terminal-theme"),
            "theme color colour palette scheme 配色 主題 顏色 淺色 深色 午後",
            Row::new(t!("row-terminal-theme"))
                .note(t, t!("theme-note"))
                .below(theme),
        ));
        let lines = self.config.terminal.scrollback;
        let scrollbacks = Choices::new(
            "settings-scrollback",
            SCROLLBACKS.map(|n| t!("scrollback-lines", n = grouped(n))),
            0,
        )
        .at(SCROLLBACKS.iter().position(|n| *n == lines))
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
            t!("grp-colors"),
            t!("row-scrollback"),
            "scrollback history lines buffer 回滾 歷史 行數",
            Row::new(t!("row-scrollback"))
                .note(t, t!("scrollback-note"))
                .control(scrollbacks),
        ));
        // 開是預設：拿掉這一項。
        let default_on = |key: &'static str| {
            move |on: bool| {
                let v = if on {
                    Value::Remove
                } else {
                    Value::Bool(false)
                };
                vec![Change::new("terminal", key, v)]
            }
        };
        items.push(Item::new(
            Terminal,
            t!("grp-input"),
            t!("row-option-as-alt"),
            "option alt meta key accent 鍵盤 特殊字元",
            Row::new(t!("row-option-as-alt"))
                .note(t, t!("option-as-alt-note"))
                .control(
                    Switch::new("settings-option", self.config.terminal.option_as_alt)
                        .on_toggle(toggle(cx, default_on("option_as_alt"))),
                ),
        ));
        items.push(Item::new(
            Terminal,
            t!("grp-input"),
            t!("row-clipboard-write"),
            "clipboard osc 52 copy tmux nvim ssh 剪貼簿 複製",
            Row::new(t!("row-clipboard-write"))
                .note(t, t!("clipboard-write-note"))
                .control(
                    Switch::new("settings-clipboard", self.config.terminal.clipboard_write)
                        .on_toggle(toggle(cx, default_on("clipboard_write"))),
                ),
        ));

        // ---- 代理 ----
        match self.setup.setup.clone() {
            None => items.push(Item::new(
                Agents,
                t!("grp-agents"),
                "",
                "agent claude codex hook 代理",
                Row::new(t!("checking")),
            )),
            Some(s) => {
                for a in &s.agents {
                    let row = crate::setup_ui::agent_parts(self, a, cx).row(a.label);
                    items.push(Item::new(
                        Agents,
                        t!("grp-agents"),
                        a.label,
                        "agent hook integrate claude codex 代理 認得 整合",
                        row,
                    ));
                }
            }
        }

        // ---- 通知 ----
        items.push(Item::new(
            Notifications,
            t!("grp-alerts"),
            t!("row-sound"),
            "sound audio chime 聲音 音效 提醒",
            Row::new(t!("row-sound")).note(t, t!("sound-note")).control(
                Switch::new("settings-sound", self.config.ui.sound).on_toggle(toggle(cx, |on| {
                    if on {
                        crate::sound::preview();
                    }
                    // 關是預設：拿掉這一項。
                    let v = if on { Value::Bool(true) } else { Value::Remove };
                    vec![Change::new("ui", "sound", v)]
                })),
            ),
        ));
        #[cfg(target_os = "macos")]
        items.push(Item::new(
            Notifications,
            t!("grp-alerts"),
            t!("row-menu-bar"),
            "menu bar status item feather tray 選單列 羽毛 狀態",
            Row::new(t!("row-menu-bar"))
                .note(t, t!("menu-bar-note"))
                .control(
                    Switch::new("settings-menu-bar", self.config.ui.menu_bar).on_toggle(toggle(
                        cx,
                        |on| {
                            // 開是預設：拿掉這一項。
                            let v = if on {
                                Value::Remove
                            } else {
                                Value::Bool(false)
                            };
                            vec![Change::new("ui", "menu_bar", v)]
                        },
                    )),
                ),
        ));
        items.push(Item::new(
            Notifications,
            t!("grp-system-notifications"),
            t!("row-system-notifications"),
            "notification banner alert focus 通知 系統 專注",
            Row::new("").note(t, t!("notifications-note")).control(
                Button::new("open-notifications", t!("open-system-settings"))
                    .small()
                    .on_click(cx.listener(|s, _, _, cx| s.open_notification_settings(cx))),
            ),
        ));

        // ---- 交接 ----
        for (label, note, words) in [
            (
                t!("row-handoff-defaults"),
                t!("handoff-defaults-note"),
                "handoff cue permission read-only write diff 交接 權限 唯讀 變更",
            ),
            (
                t!("row-handoff-language"),
                t!("handoff-language-note"),
                "handoff language 交接 語言",
            ),
            (
                t!("row-worktrees"),
                t!("worktrees-note"),
                "worktree parallel divisi 並行 工作樹",
            ),
        ] {
            items.push(Item::new(
                Handoffs,
                t!("grp-handoffs"),
                label.clone(),
                words,
                Row::new(label).note(t, note),
            ));
        }

        // ---- 遠端 ----
        items.push(Item::new(
            Remote,
            t!("grp-machines"),
            t!("row-this-mac"),
            "remote ssh machine server 遠端 機器 本機",
            Row::new(t!("row-this-mac"))
                .note(t, t!("this-mac-note"))
                .control(plume_kit::mono(t, t!("local"))),
        ));
        items.push(Item::new(
            Remote,
            t!("grp-machines"),
            t!("row-remote"),
            "remote ssh machine server 遠端 機器",
            Row::new(t!("row-remote")).note(t, t!("remote-note")),
        ));

        // ---- 鍵盤 ----
        items.push(Item::new(
            Keyboard,
            t!("grp-keys-edit"),
            t!("row-keys-edit"),
            "keys keyboard shortcut binding 快捷鍵 鍵位 鍵盤",
            Row::new(t!("row-keys-edit"))
                .note(t, t!("keys-note"))
                .control(
                    Button::new("open-config-keys", t!("open-config"))
                        .small()
                        .disabled(self.setup.busy)
                        .on_click(cx.listener(|s, _, _, cx| s.open_config_file(cx))),
                ),
        ));
        // 照用途分組，組內照預設鍵位的順序（自己加的動作排在後面）。
        let mut keys: Vec<_> = crate::key_bindings(&self.config.keys)
            .into_iter()
            .filter(|(scope, _, _)| *scope != plume_kit::field::KEY_CONTEXT)
            .collect();
        keys.sort_by_key(|(_, _, action)| key_group(action));
        for (scope, keys, action) in keys {
            let label = action_label(&action);
            let pretty = crate::workbench::pretty_keys(&keys);
            // 搜尋得到動作名稱、按鍵（cmd-k 與 ⌘K 都行）。
            let words = format!("{action} {keys} {pretty} shortcut 快捷鍵");
            let mut row = Row::new(label.clone())
                .control(plume_kit::mono(t, pretty).text_color(color(t.color.ink_body)));
            if let Some(n) = scope_note(scope) {
                row = row.note(t, n);
            }
            let group = key_group_name(key_group(&action).0);
            items.push(Item::new(Keyboard, group, label, words, row));
        }

        // ---- 進階 ----
        let config_path = plume_config::path()
            .map(|p| crate::workbench::tilde(&p))
            .unwrap_or_default();
        items.push(Item::new(
            Advanced,
            t!("grp-files"),
            t!("row-config-file"),
            "config file toml edit 設定檔 編輯",
            Row::new(t!("row-config-file"))
                .subtitle(plume_kit::mono(t, config_path))
                .control(
                    Button::new("open-config", t!("open"))
                        .small()
                        .disabled(self.setup.busy)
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
            t!("grp-daemon"),
            t!("row-daemon"),
            "plumed daemon background service socket 背景服務",
            Row::new(t!("row-daemon")).note(t, daemon),
        ));
        items.push(Item::new(
            Advanced,
            t!("grp-daemon"),
            t!("row-log"),
            "log crash report 記錄 當掉",
            Row::new(t!("row-log")).note(t, t!("row-log-note")).control(
                Button::new("show-logs", t!("show-in-finder"))
                    .small()
                    .disabled(self.setup.busy)
                    .on_click(cx.listener(|s, _, _, cx| s.show_logs(cx))),
            ),
        ));
        items.push(Item::new(
            Advanced,
            t!("grp-daemon"),
            t!("row-version"),
            "version about 版本 關於",
            Row::new(t!("row-version")).control(plume_kit::mono(t, env!("CARGO_PKG_VERSION"))),
        ));
        items
    }

    fn open_notification_settings(&mut self, cx: &mut Context<Self>) {
        crate::setup_ui::act(
            self,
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let c = t.color;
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

        // 左邊：搜尋與九個分類。沒有底色也沒有線；現在的那一個和主視窗的側欄一樣，淡藍的底、左邊一條藍線。
        let sidebar = div()
            .w(px(228.0))
            .flex_none()
            .h_full()
            .pt(px(50.0))
            .pl(px(22.0))
            .pr(px(22.0))
            .flex()
            .flex_col()
            .child(div().pb(px(18.0)).child(self.search.clone()))
            .children(Category::ALL.into_iter().map(|cat| {
                let on = !searching && cat == self.category;
                let ink = if on { c.voice_a } else { c.ink_muted };
                div()
                    .id(SharedString::from(format!("settings-cat-{}", cat.key())))
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .h(px(38.0))
                    .border_b_1()
                    .border_color(hair(t))
                    .cursor_pointer()
                    .group(cat.key())
                    .child(plume_kit::wash(t, cat.key().into(), on))
                    .child(plume_kit::form::icon(cat.icon(), 16.0, color(ink)))
                    .child(plume_kit::mincho(cat.name(), 14.0, 0.1, ink))
                    .on_click(cx.listener(move |s, _, window, cx| {
                        s.category = cat;
                        s.query.clear();
                        s.search.update(cx, |f, cx| f.set_text("", cx));
                        window.focus(&s.search.focus_handle(cx), cx);
                        cx.notify();
                    }))
            }));

        // 右邊：一組一組，標題壓在線上。搜尋時照分類排，分類名稱當組名。
        let mut groups: Vec<(String, Vec<AnyElement>)> = Vec::new();
        let mut list = div().flex().flex_col().gap(px(36.0));
        let empty = items.is_empty();
        for item in items {
            let name = if searching {
                format!("{} · {}", item.category.name(), item.group)
            } else {
                item.group.clone()
            };
            match groups.last_mut() {
                Some((n, rows)) if *n == name => rows.push(item.row),
                _ => groups.push((name, vec![item.row])),
            }
        }
        if self.category == Category::Agents && !searching {
            list = list.child(plume_kit::form::note(t, t!("section-agents-note")));
        }
        for (name, rows) in groups {
            let name = (!name.is_empty()).then(|| SharedString::from(name));
            list = list.child(plume_kit::form::group(t, name, rows));
        }
        if searching && empty {
            list = list.child(plume_kit::form::note(
                t,
                t!("settings-no-match", query = &query),
            ));
        }

        let title = if searching {
            t!("settings-results", query = &query)
        } else {
            self.category.name()
        };
        // 右上：剛才那個動作的結果（錯的是紅字），平常是「改了立即套用」。
        let status = div()
            .min_w_0()
            .text_size(px(13.0))
            .text_color(color(c.ink_soft))
            .whitespace_nowrap()
            .text_ellipsis()
            .when_some(self.setup.note.clone(), |d, (n, err)| {
                d.text_color(color(if err { c.state_error } else { c.voice_a }))
                    .child(n)
            })
            .when(self.setup.note.is_none(), |d| {
                d.child(t!("settings-subtitle"))
            });
        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .pt(px(46.0))
                    .pb(px(24.0))
                    .px(px(36.0))
                    .flex()
                    .items_baseline()
                    .gap(px(16.0))
                    .child(plume_kit::page_title(t, title).flex_none())
                    .child(div().flex_1())
                    .child(status),
            )
            .child(
                div()
                    .id("settings-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(36.0))
                    .pb(px(40.0))
                    .child(div().max_w(px(720.0)).child(list)),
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
            .font_family(fonts::SANS)
            .text_color(color(c.ink_body))
            .bg(color(c.surface_paper))
            .flex()
            .child(sidebar)
            .child(main)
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

/// 開關切換了：寫進設定檔。
fn toggle(
    cx: &mut Context<Settings>,
    changes: impl Fn(bool) -> Vec<Change> + 'static,
) -> impl Fn(bool, &mut Window, &mut App) + 'static {
    let this = cx.entity().downgrade();
    move |on, _, cx| {
        this.update(cx, |s, cx| s.write(changes(on), cx)).ok();
    }
}

/// 10000 → 「10,000」。
fn grouped(n: usize) -> String {
    let s = n.to_string();
    let head = s.len() % 3;
    let mut out = s[..head].to_string();
    for (i, part) in s.as_bytes()[head..].chunks(3).enumerate() {
        if i > 0 || head > 0 {
            out.push(',');
        }
        out.push_str(std::str::from_utf8(part).unwrap_or_default());
    }
    out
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
    if let Some(n) = action.strip_prefix("plume::SelectTab") {
        return t!("cmd-select-tab", n = n);
    }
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
        "plume::ContinueLast" => "cmd-continue-last",
        "plume::OpenProject" => "cmd-open-project",
        "plume::NewClaude" => "cmd-new-claude",
        "plume::NewCodex" => "cmd-new-codex",
        "plume::OpenHandoff" => "cmd-handoff",
        "plume::ReviewHandoff" => "cmd-review",
        "plume::StartParallel" => "cmd-parallel",
        "plume::OpenBroadcast" => "cmd-broadcast",
        "plume::NewPane" => "cmd-new-pane",
        "plume::NewTab" => "cmd-new-tab",
        "plume::Hide" => "cmd-hide",
        "plume::HideOthers" => "cmd-hide-others",
        "plume::ShowAll" => "cmd-show-all",
        "plume::NextTab" => "cmd-next-tab",
        "plume::PrevTab" => "cmd-prev-tab",
        "plume::MoveToNewTab" => "cmd-move-to-new-tab",
        "plume::RenameTab" => "cmd-rename-tab",
        "plume::CloseTab" => "cmd-close-tab",
        "plume::ToggleSidebar" => "cmd-sidebar",
        "plume::ToggleFullScreen" => "cmd-full-screen",
        "plume::ZoomWindow" => "cmd-zoom-window",
        "plume::Minimize" => "cmd-minimize",
        "plume::About" => "cmd-about",
        "plume::ShowOnboarding" => "cmd-onboarding",
        "plume::ClosePane" => "cmd-close-pane",
        "plume::ShowWelcome" => "cmd-welcome",
        "plume::ShowLicenses" => "cmd-licenses",
        "plume::LayoutSolo" => "layout-solo",
        "plume::LayoutDuet" => "cmd-arrange-row",
        "plume::LayoutGrid" => "cmd-arrange-grid",
        "plume::SplitRight" => "cmd-split-right",
        "plume::SplitDown" => "cmd-split-down",
        "plume::ToggleZoom" => "cmd-zoom",
        "plume::CycleLight" => "keys-cycle-light",
        "plume::ShowChanges" => "cmd-show-changes",
        "plume::ShowHandoffs" => "cmd-show-handoffs",
        "plume::LightDay" => "light-day",
        "plume::LightNight" => "light-night",
        "handoff::Send" => "keys-sheet-send",
        "handoff::Dismiss" => "keys-sheet-dismiss",
        "terminal::Copy" => "cmd-copy",
        "terminal::Paste" => "cmd-paste",
        "terminal::SelectAll" => "cmd-select-all",
        "terminal::Find" => "cmd-find",
        "terminal::FindNext" => "cmd-find-next",
        "terminal::FindPrevious" | "find::Newer" => "cmd-find-previous",
        "terminal::ClearScrollback" => "cmd-clear-scrollback",
        "terminal::ScrollPageUp" => "cmd-scroll-page-up",
        "terminal::ScrollPageDown" => "cmd-scroll-page-down",
        "terminal::ScrollToTop" => "cmd-scroll-top",
        "terminal::ScrollToBottom" => "cmd-scroll-bottom",
        "terminal::PreviousPrompt" => "cmd-previous-prompt",
        "terminal::NextPrompt" => "cmd-next-prompt",
        "plume::FontBigger" => "cmd-font-bigger",
        "plume::FontSmaller" => "cmd-font-smaller",
        "plume::FontReset" => "cmd-font-reset",
        other => return other.to_string(),
    };
    tr(key, &[])
}

/// 鍵盤分類第幾組的名稱。
fn key_group_name(g: usize) -> String {
    match g {
        0 => t!("grp-keys-app"),
        1 => t!("grp-keys-terminals"),
        2 => t!("grp-keys-focus"),
        3 => t!("grp-keys-handoff"),
        4 => t!("grp-keys-in-terminal"),
        _ => t!("grp-keys-other"),
    }
}

/// 一個動作在鍵盤分類的 (分組, 組內順序)。
fn key_group(action: &str) -> (usize, usize) {
    const ORDER: [&[&str]; 5] = [
        &[
            "plume::OpenPalette",
            "plume::OpenSettings",
            "plume::ToggleFullScreen",
            "plume::FontBigger",
            "plume::FontSmaller",
            "plume::FontReset",
            "plume::Minimize",
            "plume::Hide",
            "plume::HideOthers",
            "plume::Quit",
        ],
        &[
            "plume::NewPane",
            "plume::SplitRight",
            "plume::SplitDown",
            "plume::ToggleZoom",
            "plume::OpenProject",
            "plume::ClosePane",
            "plume::CloseTab",
            "plume::ToggleSidebar",
            "plume::ShowChanges",
            "plume::ShowHandoffs",
        ],
        &[
            "plume::GoToRequest",
            "plume::NextPane",
            "plume::PrevPane",
            "plume::NextTab",
            "plume::PrevTab",
            "plume::FocusLeft",
            "plume::FocusRight",
            "plume::FocusUp",
            "plume::FocusDown",
        ],
        &["plume::OpenHandoff", "handoff::Send", "handoff::Dismiss"],
        &[
            "terminal::Copy",
            "terminal::Paste",
            "terminal::SelectAll",
            "terminal::Find",
            "terminal::FindNext",
            "terminal::FindPrevious",
            "find::Newer",
            "terminal::ClearScrollback",
            "terminal::ScrollPageUp",
            "terminal::ScrollPageDown",
            "terminal::ScrollToTop",
            "terminal::ScrollToBottom",
            "terminal::PreviousPrompt",
            "terminal::NextPrompt",
        ],
    ];
    for (g, list) in ORDER.iter().enumerate() {
        if let Some(i) = list.iter().position(|a| *a == action) {
            return (g, i);
        }
    }
    if action.starts_with("terminal::") {
        (4, usize::MAX)
    } else {
        (5, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(category: Category, label: &str, keywords: &'static str) -> Item {
        Item::new(category, "", label, keywords, div())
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
            "",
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
