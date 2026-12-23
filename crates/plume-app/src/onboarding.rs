//! 歡迎設定（B5，PRODUCT §8）：第一次打開時蓋住整個主視窗的六步流程。
//!
//! 1. 歡迎：語言、光線（寫進設定檔，主視窗跟著換，就是預覽）；
//! 2. 帶上你的終端設定：Ghostty、kitty、Alacritty、iTerm2、WezTerm 讀到的字體、行高、配色，逐項打勾、先看預覽再套用，
//!    原來的檔案只讀不改（`plume_config::import`）；
//! 3. 認得你的代理：先列出會改哪些檔案；
//! 4. 命令列：把 `plume` 連結到 PATH；
//! 5. 通知：按了才問系統權限，並送一則測試通知；
//! 6. 第一個工作區：選資料夾（可多選），最近動過的 git 倉庫列在上面；每個資料夾開一個終端。
//!
//! 每一步只有一個主要的按鈕；做了的那一步才打勾，只是走過去的不打。右上角一直有「略過」；
//! 中途關掉 Plume，下次從那一步接著。做完或略過記下來（`setup::set_onboarded`），不再出現；
//! 右欄的「開始」再帶你完成第一次交接。

use std::path::PathBuf;

use gpui::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, SharedString, Window, div,
    prelude::*, px,
};
use plume_config::import::{Cursor, Found, Item, Source, Tool};
use plume_config::{Change, Value};
use plume_i18n::{Lang, t};
use plume_kit::form;
use plume_kit::plume_theme::{Light, UiTokens, fonts};
use plume_kit::{Button, Choices, color, mincho, page_title, ring};

use crate::setup_ui::{SetupHost, SetupState};

pub const STEPS: usize = 6;

pub enum OnboardingEvent {
    /// 寫了設定檔：照它重新載入。
    Changed,
    /// 問通知權限並送一則測試通知。
    TestNotification,
    /// 結束（做完或略過）：每個資料夾開一個終端。
    Finish(Vec<PathBuf>),
}

pub struct Onboarding {
    focus: FocusHandle,
    step: usize,
    config: plume_config::Config,
    /// None：還在找。
    found: Option<Vec<Found>>,
    tools: Vec<Tool>,
    /// 選了哪一個終端的設定。
    source: usize,
    /// 打了勾的項目。
    picks: Vec<Item>,
    /// 已經套用了哪一個終端的哪些項目。
    applied: Option<(Source, Vec<Item>)>,
    /// 走到過第幾步。
    seen: usize,
    /// 裝了的字體家族（檢查匯入的字體在不在）。
    fonts: Vec<String>,
    setup: SetupState,
    notified: bool,
    recent: Vec<PathBuf>,
    projects: Vec<PathBuf>,
    error: Option<SharedString>,
}

impl EventEmitter<OnboardingEvent> for Onboarding {}

impl Focusable for Onboarding {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SetupHost for Onboarding {
    fn state(&mut self) -> &mut SetupState {
        &mut self.setup
    }
    fn state_ref(&self) -> &SetupState {
        &self.setup
    }
}

impl Onboarding {
    pub fn new(
        config: plume_config::Config,
        step: usize,
        cwd: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        let fonts = cx.text_system().all_font_names();
        let mut s = Self {
            focus: cx.focus_handle(),
            step: step.min(STEPS - 1),
            config,
            found: None,
            tools: Vec::new(),
            source: 0,
            picks: Vec::new(),
            applied: None,
            seen: step.min(STEPS - 1),
            fonts,
            setup: SetupState::default(),
            notified: false,
            recent: Vec::new(),
            projects: Vec::new(),
            error: None,
        };
        s.scan(cwd, cx);
        crate::setup_ui::recheck(&mut s, cx);
        s
    }

    /// 在背景找其他終端的設定、用了的工具與最近的 git 倉庫。
    fn scan(&mut self, cwd: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(home) = dirs::home_dir() else {
            self.found = Some(Vec::new());
            return;
        };
        let config_home = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".config"));
        cx.spawn(async move |this, cx| {
            let (found, tools, recent) = cx
                .background_spawn(async move {
                    let found = plume_config::import::scan(&home, &config_home);
                    let tools = plume_config::import::tools(&home, &config_home);
                    let dirs: Vec<PathBuf> = cwd.into_iter().collect();
                    let recent = crate::setup::recent_repos(&home, &dirs, 6);
                    (found, tools, recent)
                })
                .await;
            this.update(cx, |s: &mut Onboarding, cx| {
                let mut found = found;
                for f in &mut found {
                    if f.font_family.is_none()
                        && let Some(ps) = &f.font_postscript
                    {
                        f.font_family = font_family_of(ps);
                    }
                }
                s.found = Some(found);
                s.tools = tools;
                s.recent = recent;
                s.pick_source(0);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 選了另一個終端：它讀得到的項目預設全勾（沒裝的字體不勾）。
    fn pick_source(&mut self, i: usize) {
        self.source = i;
        self.picks = self
            .current()
            .map(|f| {
                f.items()
                    .into_iter()
                    .filter(|it| *it != Item::FontFamily || self.font_installed(f))
                    .collect()
            })
            .unwrap_or_default();
    }

    fn current(&self) -> Option<&Found> {
        self.found.as_ref()?.get(self.source)
    }

    fn font_installed(&self, f: &Found) -> bool {
        f.font_family
            .as_ref()
            .is_some_and(|name| self.fonts.iter().any(|n| n.eq_ignore_ascii_case(name)))
    }

    pub fn set_config(&mut self, config: plume_config::Config, cx: &mut Context<Self>) {
        self.config = config;
        cx.notify();
    }

    #[cfg(test)]
    pub fn step(&self) -> usize {
        self.step
    }

    pub fn notified(&mut self, cx: &mut Context<Self>) {
        self.notified = true;
        cx.notify();
    }

    fn write(&mut self, changes: Vec<Change>, cx: &mut Context<Self>) {
        let Some(path) = plume_config::path() else {
            self.error = Some(t!("err-no-config-path").into());
            cx.notify();
            return;
        };
        match plume_config::write(&path, &changes) {
            Ok(()) => {
                self.error = None;
                cx.emit(OnboardingEvent::Changed);
            }
            Err(e) => self.error = Some(e.into()),
        }
        cx.notify();
    }

    fn apply_import(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.current() else {
            return;
        };
        let source = f.source;
        let changes = f.changes(&self.picks);
        if changes.is_empty() {
            return;
        }
        self.write(changes, cx);
        if self.error.is_none() {
            self.applied = Some((source, self.picks.clone()));
        }
    }

    /// 匯入那一步：有打了勾、還沒套用的。
    pub fn import_pending(&self) -> bool {
        self.current().is_some_and(|f| {
            !f.changes(&self.picks).is_empty()
                && self.applied != Some((f.source, self.picks.clone()))
        })
    }

    /// 主要的按鈕（也是 Enter）：有勾了還沒套用的先套用；套不上就留在這一步。
    fn primary(&mut self, cx: &mut Context<Self>) {
        if self.step == 1 && self.import_pending() {
            self.apply_import(cx);
            if self.error.is_some() {
                return;
            }
        }
        self.go(self.step + 1, cx);
    }

    /// 這一步真的做了（不是只走過去）。
    pub fn step_done(&self, step: usize) -> bool {
        match step {
            0 => self.seen > 0,
            1 => self.applied.is_some(),
            2 => self
                .setup
                .setup
                .as_ref()
                .is_some_and(|s| s.agents.iter().any(|a| a.exe.is_some() && a.ready())),
            3 => self
                .setup
                .setup
                .as_ref()
                .is_some_and(|s| matches!(s.cli, crate::setup::CliLink::Linked(_))),
            4 => self.notified,
            _ => !self.projects.is_empty(),
        }
    }

    fn go(&mut self, step: usize, cx: &mut Context<Self>) {
        if step >= STEPS {
            let projects = std::mem::take(&mut self.projects);
            cx.emit(OnboardingEvent::Finish(projects));
        } else {
            self.step = step;
            self.seen = self.seen.max(step);
            self.error = None;
            crate::setup::set_onboarding_step(step);
        }
        cx.notify();
    }

    fn choose_folders(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some(t!("use-this-folder").into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                this.update(cx, |s: &mut Onboarding, cx| {
                    for p in paths {
                        if !s.projects.contains(&p) {
                            s.projects.push(p);
                        }
                    }
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    fn toggle_project(&mut self, p: PathBuf, cx: &mut Context<Self>) {
        match self.projects.iter().position(|x| *x == p) {
            Some(i) => {
                self.projects.remove(i);
            }
            None => self.projects.push(p),
        }
        cx.notify();
    }

    fn toggle_pick(&mut self, item: Item, cx: &mut Context<Self>) {
        match self.picks.iter().position(|x| *x == item) {
            Some(i) => {
                self.picks.remove(i);
            }
            None => self.picks.push(item),
        }
        cx.notify();
    }

    // ---------- 各步 ----------

    fn step_title(step: usize) -> String {
        match step {
            0 => t!("onb-step-welcome"),
            1 => t!("onb-step-import"),
            2 => t!("onb-step-agents"),
            3 => t!("onb-step-cli"),
            4 => t!("onb-step-notify"),
            _ => t!("onb-step-workspace"),
        }
    }

    /// 步驟清單裡標題下面那一行。
    fn step_sub(step: usize) -> String {
        match step {
            0 => t!("onb-sub-welcome"),
            1 => t!("onb-sub-import"),
            2 => t!("onb-sub-agents"),
            3 => t!("onb-sub-cli"),
            4 => t!("onb-sub-notify"),
            _ => t!("onb-sub-workspace"),
        }
    }

    /// 大標題（第一步是「歡迎使用 Plume」）。
    fn step_heading(step: usize) -> String {
        match step {
            0 => t!("onb-welcome-title"),
            4 => t!("onb-notify-title"),
            s => Self::step_title(s),
        }
    }

    fn step_lead(step: usize) -> String {
        match step {
            0 => t!("onb-welcome-lead"),
            1 => t!("onb-import-lead"),
            2 => t!("onb-agents-lead"),
            3 => t!("onb-cli-lead"),
            4 => t!("onb-notify-lead"),
            _ => t!("onb-workspace-lead"),
        }
    }

    fn render_welcome(&mut self, t: &'static UiTokens, cx: &mut Context<Self>) -> AnyElement {
        let c = t.color;
        let light = plume_kit::light(cx);
        // 語言的名稱用那個語言自己的寫法。
        let current = match self.config.ui.language {
            None => 0,
            Some(l) => 1 + Lang::ALL.iter().position(|x| *x == l).unwrap_or(0),
        };
        let languages = Choices::new(
            "onb-lang",
            std::iter::once(t!("language-system"))
                .chain(Lang::ALL.iter().map(|l| l.native_name().to_string())),
            current,
        )
        .on_select(self.picker(cx, |i| {
            let v = match i.checked_sub(1).and_then(|i| Lang::ALL.get(i)) {
                Some(l) => Value::Str(l.code().into()),
                None => Value::Remove,
            };
            vec![Change::new("ui", "language", v)]
        }));
        // 光線：三張小預覽（白天、夜、自動），點了整個介面跟著換。
        let chosen = if self.config.ui.auto_light {
            Light::ALL.len()
        } else {
            Light::ALL.iter().position(|l| *l == light).unwrap_or(0)
        };
        let cards =
            (0..=Light::ALL.len()).map(|i| {
                let (name, sub) = match Light::ALL.get(i) {
                    Some(Light::Day) => (t!("light-day"), t!("onb-light-day")),
                    Some(Light::Night) => (t!("light-night"), t!("onb-light-night")),
                    None => (t!("light-auto"), t!("onb-light-auto")),
                };
                let pick = self.picker(cx, |i| {
                    let name = Light::ALL.get(i).map_or("auto", |l| l.name());
                    vec![Change::new("ui", "light", Value::Str(name.to_string()))]
                });
                let on = i == chosen;
                div()
                    .id(("onb-light", i))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .cursor_pointer()
                    .on_click(move |_, w, cx| pick(i, w, cx))
                    .child(
                        div()
                            .h(px(124.0))
                            .overflow_hidden()
                            .border_1()
                            .border_color(color(if on { c.voice_a } else { c.line_strong }))
                            .child(match Light::ALL.get(i) {
                                Some(l) => mini_window(*l),
                                // 自動：一半白天、一半夜。
                                None => div().size_full().flex().children(
                                    [Light::Day, Light::Night].map(|l| {
                                        div()
                                            .flex_1()
                                            .h_full()
                                            .overflow_hidden()
                                            .child(mini_window(l))
                                    }),
                                ),
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(ring(t, on, false))
                            .child(mincho(
                                name,
                                14.0,
                                0.08,
                                if on { c.voice_a } else { c.ink_muted },
                            )),
                    )
                    .child(form::note(t, sub))
            });
        div()
            .flex()
            .flex_col()
            .gap(px(32.0))
            .child(section(t, t!("row-language"), languages))
            .child(section(
                t,
                t!("row-light"),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .child(div().flex().gap(px(24.0)).children(cards))
                    .child(soft(t, t!("onb-light-note"))),
            ))
            .into_any_element()
    }

    fn render_import(&mut self, t: &'static UiTokens, cx: &mut Context<Self>) -> AnyElement {
        let c = t.color;
        let Some(found) = self.found.clone() else {
            return soft(t, t!("checking")).into_any_element();
        };
        let mut body = div().flex().flex_col().gap(px(16.0));
        if found.is_empty() {
            // 沒找到：說清楚找了哪些、之後在哪裡改。
            body = body.child(form::group(
                t,
                None,
                vec![
                    form::Row::new(t!("onb-import-none-title"))
                        .note(t, t!("onb-import-none"))
                        .lead(form::icon(form::icons::FOLDER, 18.0, color(c.ink_soft)))
                        .into_any_element(),
                ],
            ));
        } else {
            if found.len() > 1 {
                let this = cx.entity().downgrade();
                let sources = Choices::new(
                    "onb-sources",
                    found.iter().map(|f| f.source.name().to_string()),
                    self.source,
                )
                .on_select(move |i, _, cx| {
                    this.update(cx, |s, cx| {
                        s.pick_source(i);
                        cx.notify();
                    })
                    .ok();
                });
                body = body.child(sources);
            }
            if let Some(f) = found.get(self.source) {
                body = body.child(self.render_found(t, f, cx));
            }
        }
        // 用了的工具：Plume 有對應的處理。
        if !self.tools.is_empty() {
            let rows = self
                .tools
                .iter()
                .map(|tool| {
                    let text = match tool {
                        Tool::Starship => t!("onb-tool-starship"),
                        Tool::Neovim => t!("onb-tool-nvim"),
                        Tool::Autosuggestions => t!("onb-tool-autosuggest"),
                    };
                    form::Row::new(text)
                        .lead(form::icon(form::icons::CHECK, 14.0, color(c.voice_a)))
                        .into_any_element()
                })
                .collect();
            body = body.child(form::group(t, Some(t!("onb-tools").into()), rows));
        }
        body.into_any_element()
    }

    fn render_found(&self, t: &'static UiTokens, f: &Found, cx: &mut Context<Self>) -> AnyElement {
        let c = t.color;
        let mut rows: Vec<AnyElement> = Vec::new();
        // 第一列：哪個終端、哪個檔案。
        rows.push(
            div()
                .flex()
                .items_center()
                .gap(px(12.0))
                .min_h(px(form::ROW_MIN_HEIGHT))
                .child(plume_kit::label(t, f.source.name().to_string()).flex_none())
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(plume_kit::mono(t, crate::workbench::tilde(&f.path))),
                )
                .into_any_element(),
        );
        for item in f.items() {
            let (label, value): (String, AnyElement) = match item {
                Item::FontFamily => {
                    let name = f.font_family.clone().unwrap_or_default();
                    let value = if self.font_installed(f) {
                        mono_value(t, name).into_any_element()
                    } else {
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(mono_value(t, name))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(color(c.state_error))
                                    .child(t!("onb-font-missing")),
                            )
                            .into_any_element()
                    };
                    (t!("row-font-family"), value)
                }
                Item::FontSize => (
                    t!("row-font-size"),
                    mono_value(t, format!("{}", f.font_size.unwrap_or_default()))
                        .into_any_element(),
                ),
                Item::LineHeight => (
                    t!("row-line-height"),
                    mono_value(t, format!("{:.1}", f.line_height.unwrap_or_default()))
                        .into_any_element(),
                ),
                Item::Scrollback => (
                    t!("row-scrollback"),
                    mono_value(t, f.scrollback.unwrap_or_default().to_string()).into_any_element(),
                ),
                Item::Colors => (t!("onb-colors"), swatches(t, f)),
            };
            let on = self.picks.contains(&item);
            rows.push(
                div()
                    .id(SharedString::from(format!("onb-pick-{item:?}")))
                    .cursor_pointer()
                    .on_click(cx.listener(move |s, _, _, cx| s.toggle_pick(item, cx)))
                    .child(form::Row::new(label).lead(ring(t, on, true)).control(value))
                    .into_any_element(),
            );
        }
        // 讀到但 Plume 還沒有的設定：給人看，不勾。
        let mut later: Vec<String> = Vec::new();
        if let Some(cur) = f.cursor {
            let shape = match cur {
                Cursor::Block => t!("onb-cursor-block"),
                Cursor::Bar => t!("onb-cursor-bar"),
                Cursor::Underline => t!("onb-cursor-underline"),
            };
            later.push(format!("{}：{}", t!("onb-cursor"), shape));
        }
        if let Some(alt) = f.option_as_alt {
            let v = if alt {
                t!("onb-option-meta")
            } else {
                t!("onb-option-text")
            };
            later.push(format!("{}：{}", t!("onb-option"), v));
        }
        if f.colors.is_empty()
            && let Some(name) = &f.theme
        {
            later.push(t!("onb-scheme-unreadable", name = name));
        }
        if !later.is_empty() {
            rows.push(
                form::note(t, t!("onb-not-yet-list", items = later.join("、")))
                    .py(px(12.0))
                    .into_any_element(),
            );
        }
        let list = form::list(t, rows);

        let applied = self.applied.is_some() && !self.import_pending();
        div()
            .flex()
            .gap(px(32.0))
            .child(div().flex_1().min_w_0().child(list))
            .child(
                div()
                    .w(px(300.0))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(plume_kit::label(t, t!("onb-preview")))
                    .child(self.preview(t, f))
                    .when(applied, |d| {
                        d.child(
                            soft(t, format!("✓ {}", t!("onb-applied")))
                                .text_color(color(c.voice_a)),
                        )
                    })
                    .child(soft(t, t!("onb-read-only"))),
            )
            .into_any_element()
    }

    /// 預覽：打勾的字體、字級、行高、配色畫一小段終端。
    fn preview(&self, t: &'static UiTokens, f: &Found) -> AnyElement {
        let picked = |i: Item| self.picks.contains(&i);
        let family = if picked(Item::FontFamily) {
            f.font_family.clone()
        } else {
            None
        }
        .unwrap_or_else(|| self.config.font.family.clone());
        let size = if picked(Item::FontSize) {
            f.font_size
        } else {
            None
        }
        .unwrap_or(self.config.font.size)
        .clamp(9.0, 18.0);
        let lh = if picked(Item::LineHeight) {
            f.line_height
        } else {
            None
        }
        .unwrap_or(self.config.font.line_height);
        let theme = if picked(Item::Colors) {
            crate::imported_theme(Some(&f.colors))
        } else {
            crate::terminal_theme_of(&self.config)
        };
        let line = |parts: Vec<(String, gpui::Hsla)>| {
            div().flex().h(px(size * lh)).items_center().children(
                parts
                    .into_iter()
                    .map(|(s, col)| div().text_color(col).child(s)),
            )
        };
        let a = theme.ansi;
        div()
            .p(px(14.0))
            .overflow_hidden()
            .whitespace_nowrap()
            .border_1()
            .border_color(color(t.color.line_hair))
            .bg(theme.background)
            .font_family(SharedString::from(family))
            .text_size(px(size))
            .text_color(theme.foreground)
            .child(line(vec![
                ("~/code/plume".into(), a[4]),
                (" main".into(), a[5]),
                (" ❯ ".into(), a[2]),
                ("cargo test".into(), theme.foreground),
            ]))
            .child(line(vec![
                ("test result: ".into(), theme.foreground),
                ("ok".into(), a[2]),
                (". 212 passed".into(), theme.foreground),
            ]))
            .child(line(vec![
                ("warning: ".into(), a[3]),
                ("unused import".into(), theme.foreground),
            ]))
            .child(line(vec![
                ("error: ".into(), a[1]),
                ("could not compile".into(), theme.foreground),
            ]))
            .child(line(vec![
                ("❯ ".into(), a[2]),
                ("git sta".into(), theme.foreground),
                ("tus".into(), a[8]),
            ]))
            .into_any_element()
    }

    fn render_agents(&mut self, t: &'static UiTokens, cx: &mut Context<Self>) -> AnyElement {
        let mut body = div().flex().flex_col().gap(px(12.0));
        match self.setup.setup.clone() {
            None => body = body.child(soft(t, t!("checking"))),
            Some(s) => {
                let home = dirs::home_dir().unwrap_or_default();
                let mut rows = Vec::new();
                for a in &s.agents {
                    let files = crate::setup::integration_files(a.agent, &home)
                        .iter()
                        .map(|p| crate::workbench::tilde(p))
                        .collect::<Vec<_>>()
                        .join("、");
                    let parts = crate::setup_ui::agent_parts(self, a, cx);
                    let mut row = parts.row(a.label);
                    // 還沒認得的：先說會改哪些檔案。
                    let current = matches!(&a.status, Ok(st) if st.current);
                    if a.exe.is_some() && !current {
                        row = row.below(form::note(t, t!("onb-agent-files", files = files)));
                    }
                    rows.push(row.into_any_element());
                }
                body = body.child(form::group(t, None, rows));
            }
        }
        body.child(self.note(t)).into_any_element()
    }

    fn render_cli(&mut self, t: &'static UiTokens, cx: &mut Context<Self>) -> AnyElement {
        let c = t.color;
        let row = match self.setup.setup.clone() {
            Some(s) => crate::setup_ui::cli_parts(self, &s, cx).row(t!("row-cli")),
            None => form::Row::new(t!("row-cli")).note(t, t!("checking")),
        };
        // 用起來的樣子。
        let prompt = |cmd: &str| {
            div()
                .flex()
                .gap(px(8.0))
                .child(div().text_color(color(c.voice_a)).child("❯"))
                .child(cmd.to_string())
        };
        let out = |line: String| div().text_color(color(c.ink_muted)).child(line);
        let sample = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .px(px(18.0))
            .py(px(14.0))
            .bg(color(c.surface_glass))
            .font_family(fonts::MONO)
            .text_size(px(12.0))
            .line_height(px(20.0))
            .text_color(color(c.ink_body))
            .child(prompt("plume ls"))
            .child(out(t!("onb-cli-sample-1")))
            .child(out(t!("onb-cli-sample-2")))
            .child(prompt("plume wait 2 && plume send 1 \"codex done\""));
        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(sample)
            .child(form::group(t, None, vec![row.into_any_element()]))
            .child(self.note(t))
            .into_any_element()
    }

    fn render_notify(&mut self, t: &'static UiTokens, cx: &mut Context<Self>) -> AnyElement {
        let mark = |m: plume_kit::Mark, id: &'static str| plume_kit::status_mark(t, m, id);
        let rows = vec![
            form::Row::new(t!("onb-notify-waiting-title"))
                .note(t, t!("onb-notify-waiting-note"))
                .lead(mark(plume_kit::Mark::NeedsYou, "onb-mark-waiting"))
                .into_any_element(),
            form::Row::new(t!("onb-notify-error-title"))
                .note(t, t!("onb-notify-error-note"))
                .lead(mark(plume_kit::Mark::Error, "onb-mark-error"))
                .into_any_element(),
            form::Row::new(t!("onb-notify-done-title"))
                .note(t, t!("onb-notify-done-note"))
                .lead(mark(plume_kit::Mark::Done, "onb-mark-done"))
                .into_any_element(),
        ];
        div()
            .flex()
            .flex_col()
            .gap(px(18.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(form::group(t, None, rows))
                    .child(form::note(t, t!("onb-notify-front"))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        Button::new("onb-notify-test", t!("onb-notify-allow")).on_click(
                            cx.listener(|_, _, _, cx| cx.emit(OnboardingEvent::TestNotification)),
                        ),
                    )
                    .when(self.notified, |d| d.child(soft(t, t!("onb-notify-sent")))),
            )
            .into_any_element()
    }

    fn render_workspace(&mut self, t: &'static UiTokens, cx: &mut Context<Self>) -> AnyElement {
        let c = t.color;
        let mut all = self.recent.clone();
        for p in &self.projects {
            if !all.contains(p) {
                all.push(p.clone());
            }
        }
        let mut rows: Vec<AnyElement> = Vec::new();
        for (i, p) in all.into_iter().enumerate() {
            let on = self.projects.contains(&p);
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let path = crate::workbench::tilde(&p);
            rows.push(
                div()
                    .id(SharedString::from(format!("onb-project-{i}")))
                    .cursor_pointer()
                    .hover(|d| d.bg(color(c.voice_a_wash)))
                    .on_click(cx.listener(move |s, _, _, cx| s.toggle_project(p.clone(), cx)))
                    .child(
                        form::Row::new(name)
                            .lead(ring(t, on, true))
                            .subtitle(plume_kit::mono(t, path)),
                    )
                    .into_any_element(),
            );
        }
        rows.push(
            div()
                .id("onb-choose")
                .cursor_pointer()
                .hover(|d| d.bg(color(c.voice_a_wash)))
                .on_click(cx.listener(|s, _, _, cx| s.choose_folders(cx)))
                .child(form::Row::new(t!("onb-choose-folders")).lead(form::icon(
                    form::icons::FOLDER,
                    16.0,
                    color(c.voice_a),
                )))
                .into_any_element(),
        );
        let name = (!self.recent.is_empty()).then(|| SharedString::from(t!("onb-recent")));
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(form::group(t, name, rows))
            .into_any_element()
    }

    fn note(&self, t: &'static UiTokens) -> AnyElement {
        let c = t.color;
        div()
            .min_h(px(20.0))
            .text_size(px(13.0))
            .when_some(self.setup.note.clone(), |d, (n, err)| {
                d.text_color(color(if err { c.state_error } else { c.voice_a }))
                    .child(n)
            })
            .into_any_element()
    }

    /// 選了第 i 個：寫進設定檔。
    fn picker(
        &self,
        cx: &mut Context<Self>,
        changes: impl Fn(usize) -> Vec<Change> + 'static,
    ) -> impl Fn(usize, &mut Window, &mut App) + 'static {
        let this = cx.entity().downgrade();
        move |i, _, cx| {
            this.update(cx, |s, cx| s.write(changes(i), cx)).ok();
        }
    }
}

impl Render for Onboarding {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let step = self.step;
        let body = match step {
            0 => self.render_welcome(t, cx),
            1 => self.render_import(t, cx),
            2 => self.render_agents(t, cx),
            3 => self.render_cli(t, cx),
            4 => self.render_notify(t, cx),
            _ => self.render_workspace(t, cx),
        };

        // 左邊：Plume 與六步。做了的打勾，現在的環裡一個點；沒有底色，也沒有線。
        let steps = div().flex().flex_col().children((0..STEPS).map(|i| {
            let (now, done) = (i == step, self.step_done(i));
            div()
                .id(SharedString::from(format!("onb-dot-{i}")))
                .flex()
                .items_start()
                .gap(px(14.0))
                .pb(px(18.0))
                .cursor_pointer()
                .on_click(cx.listener(move |s, _, _, cx| s.go(i, cx)))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .w(px(18.0))
                        .h(px(22.0))
                        .child(if done && !now {
                            ring(t, true, true)
                        } else {
                            ring(t, now, false)
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(
                            mincho(
                                Self::step_title(i),
                                15.0,
                                0.1,
                                if now || done { c.voice_a } else { c.ink_muted },
                            )
                            .line_height(px(22.0)),
                        )
                        .child(form::note(t, Self::step_sub(i))),
                )
        }));
        let rail = div()
            .w(px(272.0))
            .flex_none()
            .h_full()
            .pt(px(58.0))
            .px(px(32.0))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .pb(px(36.0))
                    .child(crate::brand_icon(34.0))
                    .child(mincho("Plume", 20.0, 0.12, c.voice_a)),
            )
            .child(steps);

        // 上面：兩條線走到第幾步、略過。
        let ratio = |s: usize| (s + 1) as f32 / STEPS as f32;
        let top = div()
            .flex_none()
            .h(px(58.0))
            .px(px(44.0))
            .flex()
            .items_center()
            .gap(px(16.0))
            .child(
                plume_kit::two_lines(
                    t,
                    SharedString::from(format!("onb-two-{step}")),
                    ratio(step.saturating_sub(1)),
                    ratio(step),
                )
                .w(px(260.0)),
            )
            .child(plume_kit::numeral(
                t,
                format!("{} / {}", step + 1, STEPS),
                13.0,
            ))
            .child(div().flex_1())
            .child(
                Button::new("onb-skip", t!("onb-skip"))
                    .quiet()
                    .small()
                    .on_click(cx.listener(|s, _, _, cx| s.go(STEPS, cx))),
            );

        let last = step + 1 == STEPS;
        let applying = step == 1 && self.import_pending();
        let footer = div()
            .flex_none()
            .px(px(44.0))
            .py(px(18.0))
            .flex()
            .items_center()
            .gap(px(32.0))
            .child(
                div()
                    .flex_1()
                    .text_size(px(13.0))
                    .when_some(self.error.clone(), |d, e| {
                        d.text_color(color(c.state_error)).child(e)
                    }),
            )
            .when(step > 0, |d| {
                d.child(
                    Button::new("onb-back", t!("onb-back"))
                        .small()
                        .glyph(plume_kit::Glyph::Back)
                        .on_click(cx.listener(move |s, _, _, cx| s.go(step - 1, cx))),
                )
            })
            // 不套用、直接往下走。
            .when(applying, |d| {
                d.child(
                    Button::new("onb-later", t!("onb-later"))
                        .quiet()
                        .on_click(cx.listener(move |s, _, _, cx| s.go(step + 1, cx))),
                )
            })
            .child(
                Button::new(
                    "onb-next",
                    if last {
                        if self.projects.is_empty() {
                            t!("onb-finish")
                        } else {
                            t!("onb-finish-open", n = self.projects.len())
                        }
                    } else if applying {
                        t!("onb-apply-next")
                    } else {
                        t!("onb-next")
                    },
                )
                .keys("↵")
                .primary()
                .on_click(cx.listener(|s, _, _, cx| s.primary(cx))),
            );

        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(top)
            .child(
                div()
                    .id("onb-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(44.0))
                    .pt(px(18.0))
                    .pb(px(24.0))
                    .child(
                        div()
                            .max_w(px(820.0))
                            .flex()
                            .flex_col()
                            .gap(px(28.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.0))
                                    .child(page_title(t, Self::step_heading(step)))
                                    .child(lead(t, Self::step_lead(step)).max_w(px(620.0))),
                            )
                            .child(body),
                    ),
            )
            .child(footer);

        div()
            .id("onboarding")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|s, e: &gpui::KeyDownEvent, _, cx| {
                if e.keystroke.key == "enter" && !e.keystroke.modifiers.modified() && !e.is_held {
                    s.primary(cx);
                }
            }))
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .font_family(fonts::SANS)
            .text_color(color(c.ink_body))
            .bg(color(c.surface_paper))
            .flex()
            .child(rail)
            .child(main)
    }
}

/// 一段：小標題、內容。
fn section(t: &UiTokens, name: impl Into<SharedString>, body: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(plume_kit::label(t, name))
        .child(body)
}

/// 讀到的值（等寬）。
fn mono_value(t: &UiTokens, text: impl Into<SharedString>) -> gpui::Div {
    plume_kit::mono(t, text)
}

/// 光線的小預覽：用那種光線的顏色畫一個縮小的主視窗（側欄的字、一張白紙、一片玻璃）。
fn mini_window(light: Light) -> gpui::Div {
    let c = light.tokens().color;
    let bar = |w: f32, ink| div().h(px(2.0)).w(px(w)).bg(color(ink));
    let pane = |ground, rule, thick: f32| {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .bg(color(ground))
            .p(px(6.0))
            .gap(px(6.0))
            .child(bar(24.0, c.ink_muted))
            .child(div().h(px(thick)).w_full().bg(color(rule)))
            .child(bar(44.0, c.ink_soft))
            .child(bar(30.0, c.ink_soft))
            .child(bar(38.0, c.ink_soft))
    };
    div()
        .size_full()
        .p(px(10.0))
        .flex()
        .gap(px(10.0))
        .bg(color(c.surface_paper))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .w(px(34.0))
                .pt(px(8.0))
                .gap(px(8.0))
                .child(bar(22.0, c.voice_a))
                .child(bar(34.0, c.line_strong))
                .child(bar(26.0, c.ink_soft))
                .child(bar(18.0, c.voice_b))
                .child(bar(28.0, c.ink_soft)),
        )
        .child(pane(c.surface_paper, c.voice_a, 2.0))
        .child(pane(c.surface_glass, c.surface_paper, 1.0))
}

/// 配色的色票：前景在背景上，加 16 色。
fn swatches(t: &UiTokens, f: &Found) -> AnyElement {
    let theme = crate::imported_theme(Some(&f.colors));
    let chip = |col: gpui::Hsla| {
        div()
            .size(px(12.0))
            .rounded(px(2.0))
            .bg(col)
            .border_1()
            .border_color(color(t.color.line_hair))
    };
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .px(px(6.0))
                .rounded(px(3.0))
                .bg(theme.background)
                .text_color(theme.foreground)
                .font_family(fonts::MONO)
                .text_size(px(11.0))
                .child("Aa"),
        )
        // 一般 8 色一行、亮色 8 色一行（終端調色盤本來的分法；也比較窄）。
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .children(theme.ansi.chunks(8).map(|row| {
                    div()
                        .flex()
                        .gap(px(2.0))
                        .children(row.iter().map(|c| chip(*c)))
                })),
        )
        .when_some(f.theme.clone(), |d, name| {
            d.child(
                div()
                    .text_size(px(12.0))
                    .text_color(color(t.color.ink_soft))
                    .child(name),
            )
        })
        .into_any_element()
}

fn lead(t: &UiTokens, text: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_size(px(14.0))
        .line_height(px(22.0))
        .text_color(color(t.color.ink_muted))
        .child(text.into())
}

fn soft(t: &UiTokens, text: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_size(px(12.0))
        .line_height(px(18.0))
        .text_color(color(t.color.ink_soft))
        .child(text.into())
}

/// iTerm2 記的是 PostScript 名稱：問系統它是哪個字體家族。
#[cfg(target_os = "macos")]
fn font_family_of(postscript: &str) -> Option<String> {
    use objc2_app_kit::NSFont;
    use objc2_foundation::NSString;
    let name = NSString::from_str(postscript);
    let font = NSFont::fontWithName_size(&name, 12.0)?;
    font.familyName().map(|n| n.to_string())
}

#[cfg(not(target_os = "macos"))]
fn font_family_of(_: &str) -> Option<String> {
    None
}
