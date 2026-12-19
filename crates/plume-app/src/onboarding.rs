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
//! 每一步都能「稍後」，右上角一直有「略過」。做完或略過記下來（`setup::set_onboarded`），不再出現；
//! 右欄的「開始」再帶你完成第一次交接。

use std::path::PathBuf;

use gpui::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, FontWeight, SharedString,
    Window, div, prelude::*, px,
};
use plume_config::import::{Cursor, Found, Item, Source, Tool};
use plume_config::{Change, Value};
use plume_i18n::{Lang, t};
use plume_kit::plume_theme::{Light, SHAPE, UiTokens, fonts};
use plume_kit::{QuietButton, Segmented, color, hair, heading};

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
    /// 已經套用了哪一個的設定。
    applied: Option<Source>,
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
            self.applied = Some(source);
        }
    }

    fn go(&mut self, step: usize, cx: &mut Context<Self>) {
        if step >= STEPS {
            let projects = std::mem::take(&mut self.projects);
            cx.emit(OnboardingEvent::Finish(projects));
        } else {
            self.step = step;
            self.error = None;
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

    fn render_welcome(&mut self, t: &'static UiTokens, cx: &mut Context<Self>) -> AnyElement {
        let light = plume_kit::light(cx);
        let languages = Segmented::new(
            "onb-language",
            std::iter::once(t!("language-system"))
                .chain(Lang::ALL.iter().map(|l| l.native_name().to_string())),
            match self.config.ui.language {
                None => 0,
                Some(l) => 1 + Lang::ALL.iter().position(|x| *x == l).unwrap_or(0),
            },
        )
        .on_select(self.picker(cx, |i| {
            let v = match i.checked_sub(1).and_then(|i| Lang::ALL.get(i)) {
                Some(l) => Value::Str(l.code().into()),
                None => Value::Remove,
            };
            vec![Change::new("ui", "language", v)]
        }));
        let lights = Segmented::new(
            "onb-light",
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
        .on_select(self.picker(cx, |i| {
            let name = Light::ALL.get(i).map_or("auto", |l| l.name());
            vec![Change::new("ui", "light", Value::Str(name.to_string()))]
        }));
        div()
            .flex()
            .flex_col()
            .gap(px(18.0))
            .child(lead(t, t!("onb-welcome-lead")))
            .child(field(t, t!("row-language"), div().flex().child(languages)))
            .child(field(
                t,
                t!("row-light"),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(div().flex().child(lights))
                    .child(soft(t, t!("onb-light-note"))),
            ))
            .into_any_element()
    }

    fn render_import(&mut self, t: &'static UiTokens, cx: &mut Context<Self>) -> AnyElement {
        let c = t.color;
        let Some(found) = self.found.clone() else {
            return soft(t, t!("checking")).into_any_element();
        };
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(lead(t, t!("onb-import-lead")));
        if found.is_empty() {
            body = body.child(soft(t, t!("onb-import-none")));
        } else {
            let this = cx.entity().downgrade();
            let sources = Segmented::new(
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
            body = body.child(div().flex().child(sources));
            if let Some(f) = found.get(self.source) {
                body = body
                    .child(plume_kit::mono(t, crate::workbench::tilde(&f.path)))
                    .child(self.render_found(t, f, cx));
            }
        }
        // 用了的工具：Plume 有對應的處理。
        for tool in &self.tools {
            let text = match tool {
                Tool::Starship => t!("onb-tool-starship"),
                Tool::Neovim => t!("onb-tool-nvim"),
                Tool::Autosuggestions => t!("onb-tool-autosuggest"),
            };
            body = body.child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .text_size(px(12.0))
                    .text_color(color(c.ink_soft))
                    .child(div().text_color(color(c.voice_a)).child("·"))
                    .child(text),
            );
        }
        body.into_any_element()
    }

    fn render_found(&self, t: &'static UiTokens, f: &Found, cx: &mut Context<Self>) -> AnyElement {
        let c = t.color;
        let mut rows = div().flex().flex_col().gap(px(2.0));
        for item in f.items() {
            let (label, value): (String, AnyElement) = match item {
                Item::FontFamily => {
                    let name = f.font_family.clone().unwrap_or_default();
                    let value = if self.font_installed(f) {
                        div().child(name).into_any_element()
                    } else {
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(name)
                            .child(
                                div()
                                    .text_color(color(c.state_error))
                                    .child(t!("onb-font-missing")),
                            )
                            .into_any_element()
                    };
                    (t!("row-font-family"), value)
                }
                Item::FontSize => (
                    t!("row-font-size"),
                    div()
                        .child(format!("{}", f.font_size.unwrap_or_default()))
                        .into_any_element(),
                ),
                Item::LineHeight => (
                    t!("row-line-height"),
                    div()
                        .child(format!("{:.1}", f.line_height.unwrap_or_default()))
                        .into_any_element(),
                ),
                Item::Scrollback => (
                    t!("row-scrollback"),
                    div()
                        .child(f.scrollback.unwrap_or_default().to_string())
                        .into_any_element(),
                ),
                Item::Colors => (t!("onb-colors"), swatches(t, f)),
            };
            let on = self.picks.contains(&item);
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("onb-pick-{item:?}")))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .py(px(5.0))
                    .cursor_pointer()
                    .on_click(cx.listener(move |s, _, _, cx| s.toggle_pick(item, cx)))
                    .child(check(t, on))
                    .child(
                        div()
                            .w(px(96.0))
                            .flex_none()
                            .text_size(px(13.0))
                            .text_color(color(c.ink_muted))
                            .child(label),
                    )
                    .child(div().flex_1().min_w_0().text_size(px(13.0)).child(value)),
            );
        }
        // 讀到但 Plume 還沒有的設定：給人看，不勾。
        let later = |label: String, value: String| {
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .py(px(5.0))
                .text_size(px(13.0))
                .text_color(color(c.ink_soft))
                .child(div().w(px(14.0)).flex_none())
                .child(div().w(px(96.0)).flex_none().child(label))
                .child(div().flex_1().min_w_0().child(value))
        };
        if let Some(cur) = f.cursor {
            let shape = match cur {
                Cursor::Block => t!("onb-cursor-block"),
                Cursor::Bar => t!("onb-cursor-bar"),
                Cursor::Underline => t!("onb-cursor-underline"),
            };
            rows = rows.child(later(t!("onb-cursor"), t!("onb-not-yet", value = shape)));
        }
        if let Some(alt) = f.option_as_alt {
            let v = if alt {
                t!("onb-option-meta")
            } else {
                t!("onb-option-text")
            };
            rows = rows.child(later(t!("onb-option"), t!("onb-not-yet", value = v)));
        }
        if f.colors.is_empty()
            && let Some(name) = &f.theme
        {
            rows = rows.child(later(
                t!("onb-colors"),
                t!("onb-scheme-unreadable", name = name),
            ));
        }

        let applied = self.applied == Some(f.source);
        div()
            .flex()
            .gap(px(18.0))
            .child(div().flex_1().min_w_0().child(rows))
            .child(
                div()
                    .w(px(340.0))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(self.preview(t, f))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                QuietButton::new("onb-apply", t!("onb-apply"))
                                    .primary()
                                    .disabled(self.picks.is_empty())
                                    .on_click(cx.listener(|s, _, _, cx| s.apply_import(cx))),
                            )
                            .when(applied, |d| {
                                d.child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(color(c.voice_a))
                                        .child(t!("onb-applied")),
                                )
                            }),
                    )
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
            .p(px(12.0))
            .overflow_hidden()
            .whitespace_nowrap()
            .rounded(px(SHAPE.radius_panel))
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
        let c = t.color;
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(lead(t, t!("onb-agents-lead")));
        match self.setup.setup.clone() {
            None => body = body.child(soft(t, t!("checking"))),
            Some(s) => {
                let home = dirs::home_dir().unwrap_or_default();
                for a in &s.agents {
                    let files = crate::setup::integration_files(a.agent, &home)
                        .iter()
                        .map(|p| crate::workbench::tilde(p))
                        .collect::<Vec<_>>()
                        .join("、");
                    body = body.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(field(
                                t,
                                a.label.to_string(),
                                crate::setup_ui::render_agent(self, a, cx),
                            ))
                            .when(a.exe.is_some(), |d| {
                                d.child(
                                    div()
                                        .pl(px(136.0 + 14.0))
                                        .text_size(px(12.0))
                                        .text_color(color(c.ink_soft))
                                        .child(t!("onb-agent-files", files = files)),
                                )
                            }),
                    );
                }
            }
        }
        body.child(self.note(t)).into_any_element()
    }

    fn render_cli(&mut self, t: &'static UiTokens, cx: &mut Context<Self>) -> AnyElement {
        let row = match self.setup.setup.clone() {
            Some(s) => crate::setup_ui::render_cli(self, &s, cx),
            None => soft(t, t!("checking")).into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(lead(t, t!("onb-cli-lead")))
            .child(field(t, t!("row-cli"), row))
            .child(self.note(t))
            .into_any_element()
    }

    fn render_notify(&mut self, t: &'static UiTokens, cx: &mut Context<Self>) -> AnyElement {
        let c = t.color;
        let bullet = |text: String| {
            div()
                .flex()
                .gap(px(8.0))
                .text_size(px(13.0))
                .child(div().text_color(color(c.voice_b)).child("●"))
                .child(text)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(lead(t, t!("onb-notify-lead")))
            .child(bullet(t!("onb-notify-waiting")))
            .child(bullet(t!("onb-notify-done")))
            .child(bullet(t!("onb-notify-front")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .mt(px(8.0))
                    .child(
                        QuietButton::new("onb-notify-test", t!("onb-notify-allow"))
                            .primary()
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(OnboardingEvent::TestNotification)
                            })),
                    )
                    .when(self.notified, |d| d.child(soft(t, t!("onb-notify-sent")))),
            )
            .into_any_element()
    }

    fn render_workspace(&mut self, t: &'static UiTokens, cx: &mut Context<Self>) -> AnyElement {
        let c = t.color;
        let mut list = div().flex().flex_col().gap(px(2.0));
        let mut all = self.recent.clone();
        for p in &self.projects {
            if !all.contains(p) {
                all.push(p.clone());
            }
        }
        for (i, p) in all.into_iter().enumerate() {
            let on = self.projects.contains(&p);
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let path = crate::workbench::tilde(&p);
            list = list.child(
                div()
                    .id(SharedString::from(format!("onb-project-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .py(px(5.0))
                    .cursor_pointer()
                    .on_click(cx.listener(move |s, _, _, cx| s.toggle_project(p.clone(), cx)))
                    .child(check(t, on))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(name),
                    )
                    .child(div().flex_1().min_w_0().child(plume_kit::mono(t, path))),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(lead(t, t!("onb-workspace-lead")))
            .when(!self.recent.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(color(c.ink_soft))
                        .child(t!("onb-recent")),
                )
            })
            .child(list)
            .child(
                div().flex().child(
                    QuietButton::new("onb-choose", t!("onb-choose-folders"))
                        .on_click(cx.listener(|s, _, _, cx| s.choose_folders(cx))),
                ),
            )
            .into_any_element()
    }

    fn note(&self, t: &'static UiTokens) -> AnyElement {
        let c = t.color;
        div()
            .min_h(px(18.0))
            .text_size(px(12.0))
            .when_some(self.setup.note.clone(), |d, (n, err)| {
                d.text_color(color(if err { c.state_error } else { c.voice_a }))
                    .child(n)
            })
            .into_any_element()
    }

    /// 分段選擇選了第 i 個：寫進設定檔。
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let size = window.viewport_size();
        let step = self.step;
        let body = match step {
            0 => self.render_welcome(t, cx),
            1 => self.render_import(t, cx),
            2 => self.render_agents(t, cx),
            3 => self.render_cli(t, cx),
            4 => self.render_notify(t, cx),
            _ => self.render_workspace(t, cx),
        };
        // 上面：六步的進度與「略過」。
        let dots = div()
            .flex()
            .items_center()
            .gap(px(14.0))
            .children((0..STEPS).map(|i| {
                let (now, done) = (i == step, i < step);
                div()
                    .id(SharedString::from(format!("onb-dot-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .on_click(cx.listener(move |s, _, _, cx| s.go(i, cx)))
                    .child(
                        div()
                            .size(px(18.0))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(10.0))
                            .border_1()
                            .when(now, |d| {
                                d.bg(color(c.voice_a))
                                    .border_color(color(c.voice_a))
                                    .text_color(color(c.surface_card))
                            })
                            .when(done, |d| {
                                d.border_color(color(c.voice_a))
                                    .text_color(color(c.voice_a))
                            })
                            .when(!now && !done, |d| {
                                d.border_color(color(c.line_control))
                                    .text_color(color(c.ink_soft))
                            })
                            .child(if done {
                                "✓".to_string()
                            } else {
                                (i + 1).to_string()
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(color(if now { c.ink_body } else { c.ink_soft }))
                            .child(Self::step_title(i)),
                    )
            }));
        let last = step + 1 == STEPS;
        let footer = div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .flex_1()
                    .text_size(px(12.0))
                    .when_some(self.error.clone(), |d, e| {
                        d.text_color(color(c.state_error)).child(e)
                    }),
            )
            .when(step > 0, |d| {
                d.child(
                    QuietButton::new("onb-back", t!("onb-back"))
                        .ghost()
                        .on_click(cx.listener(move |s, _, _, cx| s.go(step - 1, cx))),
                )
            })
            .when(!last, |d| {
                d.child(
                    QuietButton::new("onb-later", t!("onb-later"))
                        .on_click(cx.listener(move |s, _, _, cx| s.go(step + 1, cx))),
                )
            })
            .child(
                QuietButton::new(
                    "onb-next",
                    if last {
                        if self.projects.is_empty() {
                            t!("onb-finish")
                        } else {
                            t!("onb-finish-open", n = self.projects.len())
                        }
                    } else {
                        t!("onb-next")
                    },
                )
                .primary()
                .on_click(cx.listener(move |s, _, _, cx| s.go(step + 1, cx))),
            );

        div()
            .id("onboarding")
            .track_focus(&self.focus)
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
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
                    .flex_col()
                    .child(
                        div()
                            .flex_none()
                            .h(px(48.0))
                            .pl(px(88.0))
                            .pr(px(16.0))
                            .flex()
                            .items_center()
                            .border_b_1()
                            .border_color(hair(t))
                            .child(div().flex_1().min_w_0().child(dots))
                            .child(
                                QuietButton::new("onb-skip", t!("onb-skip"))
                                    .ghost()
                                    .small()
                                    .on_click(cx.listener(|s, _, _, cx| s.go(STEPS, cx))),
                            ),
                    )
                    .child(
                        div()
                            .id("onb-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .w(px(760.0))
                                    .max_w_full()
                                    .px(px(32.0))
                                    .pt(px(40.0))
                                    .pb(px(24.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(18.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_baseline()
                                            .gap(px(10.0))
                                            .child(plume_kit::numeral(
                                                t,
                                                plume_kit::roman(step + 1),
                                                16.0,
                                            ))
                                            .child(heading(t, Self::step_title(step), 24.0)),
                                    )
                                    .child(body),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px(px(24.0))
                            .py(px(12.0))
                            .border_t_1()
                            .border_color(hair(t))
                            .child(footer),
                    ),
            )
    }
}

/// 打勾的方框。
fn check(t: &UiTokens, on: bool) -> gpui::Div {
    let c = t.color;
    div()
        .size(px(14.0))
        .flex_none()
        .rounded(px(SHAPE.radius_mark))
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(10.0))
        .when(on, |d| {
            d.bg(color(c.voice_a))
                .border_color(color(c.voice_a))
                .text_color(color(c.surface_card))
                .child("✓")
        })
        .when(!on, |d| d.border_color(color(c.line_control)))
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

/// 一列：左邊標籤，右邊內容。
fn field(t: &UiTokens, label: impl Into<SharedString>, body: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(14.0))
        .min_h(px(34.0))
        .child(
            div()
                .w(px(136.0))
                .flex_none()
                .text_size(px(13.0))
                .text_color(color(t.color.ink_muted))
                .child(label.into()),
        )
        .child(div().flex_1().min_w_0().child(body))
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
