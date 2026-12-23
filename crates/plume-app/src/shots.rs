//! 把真的主視窗、設定、歡迎設定離屏畫成 PNG（不開視窗、不碰滑鼠鍵盤）：改樣子的時候看。
//!
//! ```sh
//! PLUME_SHOTS=/tmp/shots cargo test -p plume-app shots -- --ignored
//! PLUME_SHOTS=/tmp/shots PLUME_SHOT=main,night cargo test -p plume-app shots -- --ignored
//! ```
//!
//! 每個畫面在自己的程序裡：`HOME`、設定、socket 都是臨時的；代理是假的（只回報狀態）。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{AnyWindowHandle, HeadlessAppContext, WindowHandle, size};
use plume_agents::{Ask, Progress, Report};
use plume_ipc::{Client, Request, Source};

use super::window_tests::{serve, spawn};
use super::*;

const SCENES: &[&str] = &[
    "main",
    "night",
    "one",
    "empty",
    "past",
    "past-night",
    "past-en",
    "past-small",
    "tabs",
    "rename",
    "bare",
    "changes",
    "diff",
    "handoffs",
    "adopt",
    "narrow",
    "en",
    "sheet",
    "parallel",
    "tutti",
    "palette",
    "start",
    "find",
    "lost",
    "settings-general",
    "settings-appearance",
    "settings-terminal",
    "settings-agents",
    "settings-notifications",
    "settings-keyboard",
    "settings-advanced",
    "settings-night",
    "onboarding-1",
    "onboarding-2",
    "onboarding-3",
    "onboarding-4",
    "onboarding-5",
    "onboarding-6",
    "onboarding-night",
];

#[test]
#[ignore = "畫圖用：設 PLUME_SHOTS=資料夾"]
fn shots() {
    let out = PathBuf::from(std::env::var_os("PLUME_SHOTS").expect("PLUME_SHOTS=<dir>"));
    std::fs::create_dir_all(&out).unwrap();
    let out = out.canonicalize().unwrap();
    let only = std::env::var("PLUME_SHOT").unwrap_or_default();
    let scenes: Vec<&str> = SCENES
        .iter()
        .copied()
        .filter(|s| only.is_empty() || only.split(',').any(|o| o == *s))
        .collect();
    let mut failed = Vec::new();
    for batch in scenes.chunks(6) {
        let children: Vec<_> = batch.iter().map(|s| (*s, child(s, &out))).collect();
        for (scene, (dir, c)) in children {
            let o = c.wait_with_output().unwrap();
            let _ = std::fs::remove_dir_all(dir);
            if !o.status.success() {
                failed.push(format!(
                    "{scene}: {}{}",
                    String::from_utf8_lossy(&o.stdout),
                    String::from_utf8_lossy(&o.stderr)
                ));
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

fn child(scene: &str, out: &Path) -> (PathBuf, std::process::Child) {
    let dir = std::env::temp_dir().join(format!("psh{}-{scene}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for d in ["home", "config", "home/Code/aurora", "home/Code/hanamori"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    let dir = dir.canonicalize().unwrap();
    if scene == "onboarding-2" {
        std::fs::create_dir_all(dir.join("config/ghostty")).unwrap();
        std::fs::write(
            dir.join("config/ghostty/config"),
            "font-family = Menlo\nfont-size = 14\nbackground = #1e1e2e\nforeground = #cdd6f4\n",
        )
        .unwrap();
    }
    // 提示字元不要有主機與使用者的名稱。
    std::fs::write(dir.join("home/.profile"), "PS1='~/Code/aurora $ '\n").unwrap();
    let c = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "workbench::shots::one_scene",
            "--ignored",
            "--nocapture",
        ])
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("HOME", dir.join("home"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("TMPDIR", &dir)
        .env("SHELL", "/bin/sh")
        .env(
            "PLUME_LANG",
            if scene.ends_with("en") { "en" } else { "zh-TW" },
        )
        .env("PLUME_SOCKET", dir.join("s.sock"))
        .env("PLUME_NOTIFY", "off")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("PLUME_SHOT", scene)
        .env("PLUME_SHOTS", out)
        .current_dir(&dir)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    (dir, c)
}

struct Stage {
    cx: HeadlessAppContext,
    wb: Entity<Workbench>,
    win: WindowHandle<Workbench>,
    ctl: Client,
    ids: Vec<u64>,
    out: PathBuf,
}

const AGENT: &str = r#"printf '\033[1m> 登入失敗時要說出原因\033[0m\n\n先看現在怎麼處理錯誤。\n\n\033[2m  讀了 src/auth/login.rs（212 行）\033[0m\n\033[2m  搜尋 AuthError，找到 7 處\033[0m\n\n目前所有錯誤都變成同一句「登入失敗」。我會：\n\n  1. 把 AuthError 分成密碼錯誤、帳號停用、連線逾時\n  2. 登入頁照錯誤顯示不同的說明\n  3. 補三個測試\n\n\033[32m  ✓\033[0m src/auth/error.rs   \033[32m+34\033[0m \033[31m−6\033[0m\n\033[32m  ✓\033[0m src/auth/login.rs   \033[32m+18\033[0m \033[31m−9\033[0m\n\n接著更新畫面上的文字。\n'; exec cat"#;
const TESTS: &str = r#"printf '\033[34m~/Code/aurora\033[0m \033[35mmain\033[0m $ cargo test\n\033[32m   Compiling\033[0m aurora v0.4.0\n\033[32m    Finished\033[0m test profile in 4.12s\n\nrunning 24 tests\ntest auth::wrong_password ... \033[32mok\033[0m\ntest auth::disabled_account ... \033[32mok\033[0m\ntest auth::timeout ... \033[31mFAILED\033[0m\n\n\033[33mwarning\033[0m: unused variable: `retry`\n\ntest result: 23 passed; 1 failed\n'; exec cat"#;
const PUSH: &str = r#"printf '\033[1m> 把圖片快取修好，然後推上去\033[0m\n\n測試都過了，準備推送。\n\n  git push origin feature/image-cache\n\n  要執行這個命令嗎？\n  \033[36m❯ 1. 是\033[0m\n    2. 不要\n'; exec cat"#;
const SHELL: &str =
    r#"printf '\033[34m~/Code/aurora\033[0m \033[35mmain\033[0m $ '; exec sh -c 'read x'"#;

/// 一個畫面。環境由 [`shots`] 準備。
#[test]
#[ignore = "由 shots 呼叫"]
fn one_scene() {
    let Ok(scene) = std::env::var("PLUME_SHOT") else {
        return;
    };
    let out = PathBuf::from(std::env::var_os("PLUME_SHOTS").unwrap()).join(format!("{scene}.png"));
    let night = matches!(
        scene.as_str(),
        "night" | "settings-night" | "onboarding-night" | "past-night"
    );
    crate::lang::prefer_glyphs(crate::lang::apply(None));
    let mut config = plume_config::Config::default();
    config.ui.auto_light = false;
    config.ui.light = if night { Light::Night } else { Light::Day };
    config.font.family = "Menlo".into();
    if let Some(cat) = scene.strip_prefix("settings-") {
        return settings(&out, config, if cat == "night" { "terminal" } else { cat });
    }
    crate::setup::set_onboarded();
    crate::setup::set_welcomed();
    let past = scene.starts_with("past");
    let fresh = scene == "empty" || past;
    let mut s = stage(&scene, config, out, fresh);
    if !fresh {
        agents(&mut s, &scene);
    }
    match scene.as_str() {
        "one" => s.act(|wb, _, cx| {
            wb.zoomed = true;
            cx.notify();
        }),
        _ if past => {
            s.act(|wb, _, cx| {
                wb.past = conversations();
                cx.notify();
            });
        }
        "tabs" => s.act(|wb, window, cx| {
            wb.move_to_new_tab(&MoveToNewTab, window, cx);
            wb.focus_pane(1, window, cx);
        }),
        "rename" => s.act(|wb, w, cx| wb.rename_tab(0, w, cx)),
        "bare" => s.act(|wb, _, cx| {
            wb.side_hidden = true;
            cx.notify();
        }),
        "changes" => s.act(|wb, _, cx| wb.toggle_side(Side::Changes, cx)),
        "diff" => {
            s.act(|wb, _, cx| wb.toggle_side(Side::Changes, cx));
            s.wait();
            s.act(|wb, _, cx| wb.open_change(0, cx));
        }
        "handoffs" => handoffs(&mut s),
        "adopt" => {
            let from = s.ids[0];
            s.act(move |wb, _, cx| {
                wb.runs.insert(2, run(from));
                wb.confirm = Some(crate::handoffs::Confirm::Adopt(2, 0));
                wb.toggle_side(Side::Handoffs, cx);
            })
        }
        "sheet" => s.act(|wb, w, cx| wb.open_sheet(crate::handoffs::Prefill::review(), w, cx)),
        "parallel" => s.act(|wb, w, cx| wb.open_sheet(crate::handoffs::Prefill::parallel(), w, cx)),
        "tutti" => s.act(|wb, w, cx| wb.open_tutti(w, cx)),
        "palette" => s.act(|wb, w, cx| wb.open_palette(&OpenPalette, w, cx)),
        "start" => s.act(|wb, _, cx| wb.start_welcome(cx)),
        "find" => s.act(|wb, w, cx| {
            w.dispatch_action(Box::new(plume_term_view::Find), cx);
            let _ = wb;
        }),
        "lost" => s.act(|wb, _, cx| {
            wb.daemon_lost = true;
            wb.daemon_error = Some("connection refused".into());
            cx.notify();
        }),
        s_ if s_.starts_with("onboarding-") => {
            let step = s_["onboarding-".len()..].parse::<usize>().unwrap_or(1);
            s.act(move |wb, w, cx| wb.open_onboarding(step - 1, w, cx));
        }
        _ => {}
    }
    s.wait();
    s.save();
}

impl Stage {
    fn act(&mut self, f: impl FnOnce(&mut Workbench, &mut Window, &mut Context<Workbench>)) {
        let wb = self.wb.clone();
        self.cx
            .update_window(self.win.into(), |_, window, cx| {
                wb.update(cx, |wb, cx| f(wb, window, cx))
            })
            .unwrap();
    }

    fn wait(&mut self) {
        wait(&self.cx);
    }

    fn report(&mut self, i: usize, report: Report) {
        self.ctl
            .call(Request::Report {
                session: Some(self.ids[i]),
                source: Source::Hook,
                report,
            })
            .unwrap();
    }

    fn save(&mut self) {
        save(&mut self.cx, self.win.into(), &self.out);
    }
}

fn wait(cx: &HeadlessAppContext) {
    for _ in 0..12 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(30));
    }
    // 動畫（浮層升起、雙線）走完。
    cx.advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
}

fn save(cx: &mut HeadlessAppContext, win: AnyWindowHandle, out: &Path) {
    cx.simulate_window_scale_factor_change(win, 2.0);
    cx.run_until_parked();
    cx.capture_screenshot(win).unwrap().save(out).unwrap();
}

fn context() -> HeadlessAppContext {
    HeadlessAppContext::with_platform(
        Arc::new(gpui_platform_apple::AppleTextSystem::new()),
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    )
}

fn home() -> PathBuf {
    dirs::home_dir().unwrap()
}

fn git(dir: &Path, args: &[&str]) {
    let ok = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "init.defaultBranch=main"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
}

/// 做過的對話：昨天晚上、昨天下午、更早。
fn conversations() -> Vec<plume_ipc::PastAgent> {
    let now = now_ms() / 1000;
    let talk =
        |agent: &str, title: &str, branch: &str, hours: u64, message: &str| plume_ipc::PastAgent {
            agent: agent.into(),
            agent_session: title.into(),
            cwd: Some(home().join(if branch == "main" {
                "Code/aurora"
            } else {
                "Code/hanamori"
            })),
            branch: Some(branch.into()),
            title: title.into(),
            message: Some(message.into()),
            at: now - hours * 3600,
        };
    vec![
        talk(
            "claude",
            "✳ 登入失敗時說出原因",
            "main",
            24,
            "錯誤分成三種了：**密碼不對**、**帳號停用**、**連線逾時**，登入頁各有一句說明。\n\n測試 24 個裡過了 23 個。`auth::timeout` 還沒過：等的時間寫死在測試裡，要改成可以設定的。\n\n接下來要做的：\n- 把逾時的秒數移到設定檔\n- 補上英文的說明",
        ),
        talk(
            "codex",
            "",
            "feature/image-cache",
            27,
            "圖片快取改成照最近用過的順序清，上限 200 MB。",
        ),
        talk(
            "claude",
            "查測試為什麼變慢",
            "main",
            60,
            "慢在每個測試都重開資料庫。",
        ),
        talk("claude", "整理 README 的安裝步驟", "main", 90, "好了。"),
    ]
}

/// 兩個小倉庫，第一個有沒提交的變更。
fn repos() -> (PathBuf, PathBuf) {
    let (a, b) = (home().join("Code/aurora"), home().join("Code/hanamori"));
    for d in [&a, &b] {
        std::fs::create_dir_all(d.join("src/auth")).unwrap();
        std::fs::write(
            d.join("src/auth/error.rs"),
            "/// 登入錯誤。\npub enum AuthError {\n    Failed,\n}\n\nimpl AuthError {\n    pub fn message(&self) -> &str {\n        \"登入失敗\"\n    }\n}\n",
        )
        .unwrap();
        std::fs::write(d.join("README.md"), "# demo\n").unwrap();
        git(d, &["init", "-q"]);
        git(d, &["add", "."]);
        git(d, &["commit", "-qm", "init"]);
    }
    git(&b, &["checkout", "-qb", "feature/image-cache"]);
    std::fs::write(
        a.join("src/auth/error.rs"),
        "/// 登入錯誤：每一種都說得出原因。\npub enum AuthError {\n    WrongPassword,\n    Disabled,\n    Timeout(u32),\n}\n\nimpl AuthError {\n    pub fn message(&self) -> &str {\n        match self {\n            Self::WrongPassword => \"密碼不對\",\n            Self::Disabled => \"帳號停用了\",\n            Self::Timeout(_) => \"連線逾時\",\n        }\n    }\n}\n",
    )
    .unwrap();
    std::fs::write(a.join("src/auth/login.rs"), "pub fn login() {}\n").unwrap();
    (a, b)
}

fn stage(scene: &str, config: plume_config::Config, out: PathBuf, fresh: bool) -> Stage {
    let (a, b) = repos();
    let sock = PathBuf::from(std::env::var_os("PLUME_SOCKET").unwrap());
    let (remote, events, mut ctl) = serve(&sock);
    let mut ids = Vec::new();
    if !fresh {
        for (script, dir) in [(AGENT, &a), (TESTS, &a), (PUSH, &b), (SHELL, &a)] {
            ids.push(spawn(&mut ctl, script, dir));
        }
    }
    let mut cx = context();
    cx.allow_parking();
    cx.update(|cx| {
        crate::bind_keys(cx, &config.keys);
        plume_kit::init(cx, config.ui.light);
    });
    let (w, h) = match scene {
        "narrow" | "past-small" => (960.0, 640.0),
        _ => (1360.0, 860.0),
    };
    let win = cx
        .open_window(size(px(w), px(h)), |window, cx| {
            cx.new(|cx| {
                let mut spawner = Spawner {
                    style: crate::style_of(&config),
                    backend: Backend::Daemon(remote.clone()),
                    theme_follows_light: true,
                    theme: crate::terminal_theme_of(&config),
                    next_id: 1,
                    cwds: Default::default(),
                };
                let mut panes: Vec<_> = remote
                    .list()
                    .unwrap()
                    .iter()
                    .map(|i| spawner.reattach(i, cx).unwrap())
                    .collect();
                if panes.is_empty() {
                    panes.push(
                        spawner
                            .spawn(Spawn::login_shell().cwd(a.clone()), cx)
                            .unwrap(),
                    );
                }
                let first = panes[0].read(cx).focus_handle(cx);
                window.focus(&first, cx);
                let mut wb = Workbench::new(panes, spawner, None, cx);
                wb.config = config.clone();
                wb.watch_window(window, cx);
                wb.watch_daemon(events, window, cx);
                wb
            })
        })
        .unwrap();
    let any: AnyWindowHandle = win.into();
    let wb = cx
        .update_window(any, |_, window, cx| {
            window.activate_window();
            let _ = cx;
            window.root::<Workbench>().flatten().unwrap()
        })
        .unwrap();
    let mut s = Stage {
        cx,
        wb,
        win,
        ctl,
        ids,
        out,
    };
    // 前三個排成左邊一個、右邊上下兩個；第四個也在畫面上時是網格。
    if !fresh {
        s.act(|wb, window, cx| {
            wb.focus_pane(3, window, cx);
            wb.move_to_new_tab(&MoveToNewTab, window, cx);
            wb.focus_pane(0, window, cx);
        });
    }
    s.wait();
    s
}

/// 四個終端：修錯誤的 Claude（執行中，有計劃）、跑完測試的 shell、等你的 Codex、空閒的 shell。
fn agents(s: &mut Stage, scene: &str) {
    for i in 0..5 {
        s.report(
            0,
            Report {
                agent: Some("claude".into()),
                activity: Some(
                    [
                        "讀 login.rs",
                        "搜尋 AuthError",
                        "改 error.rs",
                        "改 login.rs",
                        "跑測試",
                    ][i]
                        .into(),
                ),
                plan: Some(Progress { done: 2, total: 5 }),
                tests: Some(Progress {
                    done: 23,
                    total: 24,
                }),
                ..Report::state(AgentState::Working)
            },
        );
    }
    if !matches!(scene, "one" | "changes" | "diff") {
        s.report(
            2,
            Report {
                agent: Some("codex".into()),
                reason: Some(BlockReason::Permission),
                detail: Some("Bash · git push origin feature/image-cache".into()),
                ask: Ask::command("git push origin feature/image-cache"),
                ..Report::state(AgentState::Blocked)
            },
        );
    }
    s.wait();
}

fn handoffs(s: &mut Stage) {
    use plume_handoff::{DiffMode, Permission, Spec, Target};
    let from = s.ids[0];
    for (to, task) in [
        (s.ids[2], "審閱登入錯誤的改動，找出漏掉的情況"),
        (s.ids[1], "把測試補齊：逾時、停用的帳號"),
    ] {
        let r = s.ctl.call(Request::Handoff(Spec {
            from,
            to: Target::Terminal { session: to },
            task: task.into(),
            acceptance: String::new(),
            summary: false,
            output: None,
            notes: None,
            diff: DiffMode::Files,
            permission: Permission::ReadOnly,
            draft: false,
        }));
        println!("{r:?}");
    }
    s.act(|wb, _, cx| wb.toggle_side(Side::Handoffs, cx));
}

/// 做完的並行執行，正要採用第一個。
fn run(from: u64) -> plume_handoff::Run {
    serde_json::from_value(serde_json::json!({
        "id": 2,
        "from": {"session": from},
        "task": "登入頁照錯誤顯示不同的說明",
        "root": std::env::current_dir().unwrap().join("home/Code/aurora"),
        "base": "1a2b3c4d5e",
        "lanes": [
            {"name": "claude", "agent": "claude", "handoff": 5, "worktree": "/w/a",
             "branch": "plume/p-2-claude", "state": "done",
             "stat": {"files": 4, "insertions": 61, "deletions": 18},
             "tests": {"passed": 24, "total": 24}, "took": 372000},
            {"name": "codex", "agent": "codex", "handoff": 6, "worktree": "/w/b",
             "branch": "plume/p-2-codex", "state": "done",
             "stat": {"files": 2, "insertions": 35, "deletions": 9},
             "tests": {"passed": 23, "total": 24}, "took": 251000}
        ],
        "created": 0,
        "updated": 0
    }))
    .unwrap()
}

fn settings(out: &Path, config: plume_config::Config, cat: &str) {
    let cat = crate::settings::Category::from_slug(cat).unwrap();
    let mut cx = context();
    cx.allow_parking();
    cx.update(|cx| {
        crate::bind_keys(cx, &config.keys);
        plume_kit::init(cx, config.ui.light);
    });
    let win = cx
        .open_window(size(px(920.0), px(660.0)), |window, cx| {
            cx.new(|cx| crate::settings::Settings::new(config, Some(4242), cat, window, cx))
        })
        .unwrap();
    wait(&cx);
    // 檢查代理要問登入 shell 的 PATH：多等一下。
    std::thread::sleep(Duration::from_millis(1200));
    wait(&cx);
    save(&mut cx, win.into(), out);
}
