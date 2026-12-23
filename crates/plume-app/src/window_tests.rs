//! 視窗測試：真的 [`Workbench`] 加上同一個程序裡的 plumed，跑在 GPUI 測試用的平台上
//! （不開視窗、不碰真的滑鼠鍵盤）。鍵位、選單動作、點擊都走真的派送路徑。
//!
//! 每個測試在自己的程序裡跑（測試用同一個執行檔再開一次）：`HOME`、設定目錄、socket 都是臨時的，
//! 不會讀到使用者的設定，也不會碰到正在跑的 plumed。

use std::path::{Path, PathBuf};

use gpui::{Bounds, Modifiers, TestAppContext, VisualTestContext};
use plume_agents::{Ask, Report};
use plume_ipc::{Client, Request, Response, Source, SpawnRequest};

use super::*;

const CHILD: &str = "PLUME_WINDOW_TEST";

/// 在自己的程序裡跑 `name` 的本體。
fn alone(name: &str) {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("pwt{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for d in ["home", "config", "work"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    let dir = dir.canonicalize().unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("workbench::window_tests::{name}::body"),
            "--nocapture",
            "--test-threads=1",
        ])
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("HOME", dir.join("home"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("TMPDIR", &dir)
        .env("SHELL", "/bin/sh")
        .env("PLUME_LANG", "zh-TW")
        .env("PLUME_SOCKET", dir.join("s.sock"))
        .env("PLUME_NOTIFY", "off")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env(CHILD, &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

macro_rules! window_test {
    ($(#[$doc:meta])* fn $name:ident($cx:ident) $body:block) => {
        $(#[$doc])*
        mod $name {
            use super::*;

            #[test]
            fn alone() {
                super::alone(stringify!($name));
            }

            #[gpui::test]
            fn body($cx: &mut TestAppContext) {
                if std::env::var_os(CHILD).is_some() $body
            }
        }
    };
}

fn dir() -> PathBuf {
    std::env::var_os(CHILD).unwrap().into()
}

struct Rig {
    wb: Entity<Workbench>,
    ctl: Client,
}

/// 讓真的執行緒（socket、pty）與 GPUI 的執行器都往前走。
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..5 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(30));
    }
    cx.run_until_parked();
}

/// 每個終端跑一個 `/bin/sh -c 腳本`；先在 plumed 裡開好，再像啟動時那樣接回來。
/// `None`：Plume 自己開的登入 shell（還沒用過）。
fn open<'a>(
    cx: &'a mut TestAppContext,
    scripts: &[Option<&str>],
) -> (Rig, &'a mut VisualTestContext) {
    crate::setup::set_onboarded();
    crate::setup::set_welcomed();
    launch(cx, scripts)
}

/// 同一個程序裡的 plumed（代理換成 `cat`）、Plume 的連線、測試自己的連線。
pub(super) fn serve(
    sock: &Path,
) -> (
    crate::remote::Remote,
    async_channel::Receiver<plume_ipc::Event>,
    Client,
) {
    let daemon = plume_daemon::Daemon::bind(sock)
        .unwrap()
        .agent_command("codex", "/bin/cat")
        .agent_command("claude", "/bin/cat");
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(daemon.serve(std::future::pending()))
            .unwrap()
    });
    let (remote, events) =
        crate::remote::Remote::connect(sock, Path::new("/nonexistent/plumed")).unwrap();
    let ctl = plume_ipc::connect(sock, "window-test").unwrap();
    (remote, events, ctl)
}

fn launch<'a>(
    cx: &'a mut TestAppContext,
    scripts: &[Option<&str>],
) -> (Rig, &'a mut VisualTestContext) {
    let (remote, events, mut ctl) = serve(&dir().join("s.sock"));
    for s in scripts.iter().flatten() {
        spawn(&mut ctl, s, &dir().join("work"));
    }
    cx.executor().allow_parking();
    let mut config = plume_config::Config::default();
    config.ui.auto_light = false;
    cx.update(|cx| {
        let warnings = crate::bind_keys(cx, &config.keys);
        assert!(warnings.is_empty(), "{warnings:?}");
        plume_kit::init(cx, config.ui.light);
    });
    let fresh = scripts.iter().any(Option::is_none);
    let (wb, cx) = cx.add_window_view(move |window, cx| {
        let mut spawner = Spawner {
            style: crate::style_of(&config),
            backend: Backend::Daemon(remote.clone()),
            theme_follows_light: false,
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
        if fresh {
            let home = dirs::home_dir().unwrap();
            panes.push(spawner.spawn(Spawn::login_shell().cwd(home), cx).unwrap());
        }
        let first = panes[0].read(cx).focus_handle(cx);
        window.focus(&first, cx);
        let mut wb = Workbench::new(panes, spawner, None, cx);
        wb.config = config.clone();
        wb.watch_window(window, cx);
        wb.watch_daemon(events, window, cx);
        wb
    });
    cx.update(|w, _| w.activate_window());
    settle(cx);
    (Rig { wb, ctl }, cx)
}

pub(super) fn spawn(ctl: &mut Client, script: &str, cwd: &Path) -> u64 {
    let Response::Spawned { session } = ctl
        .call(Request::Spawn(SpawnRequest {
            program: Some("/bin/sh".into()),
            args: vec!["-c".into(), script.into()],
            cwd: Some(cwd.to_path_buf()),
            cols: 100,
            rows: 30,
            ..Default::default()
        }))
        .unwrap()
    else {
        panic!()
    };
    session
}

impl Rig {
    /// plumed 裡還有的終端。
    fn ids(&mut self) -> Vec<u64> {
        let Response::Sessions { sessions } = self.ctl.call(Request::List).unwrap() else {
            panic!()
        };
        sessions.into_iter().map(|s| s.id).collect()
    }

    /// 等到某個終端的前景程式是 `name`（剛開的 `sh -c` 還沒換成它）。
    fn wait_for_program(&mut self, name: &str) {
        for _ in 0..100 {
            let Response::Sessions { sessions } = self.ctl.call(Request::List).unwrap() else {
                panic!()
            };
            if sessions
                .iter()
                .any(|s| s.foreground.as_deref() == Some(name))
            {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("{name} never started");
    }

    fn report(&mut self, cx: &mut VisualTestContext, session: u64, report: Report) {
        self.ctl
            .call(Request::Report {
                session: Some(session),
                source: Source::Hook,
                report,
            })
            .unwrap();
        settle(cx);
    }

    fn agent(&mut self, cx: &mut VisualTestContext, session: u64, name: &str, state: AgentState) {
        let report = Report {
            agent: Some(name.into()),
            ..Report::state(state)
        };
        self.report(cx, session, report);
    }

    fn sheet_open(&self, cx: &mut VisualTestContext) -> bool {
        self.wb.read_with(cx, |b, _| b.sheet.is_some())
    }

    fn palette_open(&self, cx: &mut VisualTestContext) -> bool {
        self.wb.read_with(cx, |b, _| b.palette.is_some())
    }

    /// 拿著鍵盤焦點的終端（沒有是 None）。
    fn focused(&self, cx: &mut VisualTestContext) -> Option<u64> {
        let wb = self.wb.clone();
        cx.update(|w, cx| {
            wb.read(cx)
                .panes
                .iter()
                .map(|p| p.read(cx))
                .find(|v| v.focus_handle(cx).is_focused(w))
                .map(|v| v.session_id().0)
        })
    }
}

fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    settle(cx);
}

/// 終端裡的程式收到幾個位元組（腳本是 `cat > 檔名`）。
fn got(name: &str) -> String {
    std::fs::read_to_string(dir().join("work").join(name)).unwrap_or_default()
}

/// 畫面上的輸入框，由上往下。
fn fields(cx: &mut VisualTestContext, ids: &[u64]) -> Vec<Bounds<Pixels>> {
    ids.iter()
        .filter_map(|id| {
            let name: &'static str = Box::leak(format!("field-{id}").into_boxed_str());
            cx.debug_bounds(name)
        })
        .collect()
}

fn permission(cmd: &str) -> Report {
    Report {
        agent: Some("claude".into()),
        state: Some(AgentState::Blocked),
        reason: Some(BlockReason::Permission),
        detail: Some(format!("Bash · {cmd}")),
        ask: Ask::command(cmd),
        ..Report::default()
    }
}

window_test! {
    /// 點交接單的輸入框：焦點留在交接單，打的字不會跑進後面的終端、被那裡的 shell 執行。
    fn clicks_on_a_sheet_stay_on_the_sheet(cx) {
        let (mut rig, cx) = open(cx, &[Some("cat > a"), Some("cat > b")]);
        let ids = rig.ids();
        for (keys, open_it) in [("cmd-shift-h", true), ("cmd-k", false)] {
            press(cx, keys);
            let fields_ids: Vec<u64> = rig.wb.read_with(cx, |b, cx| match (&b.sheet, &b.palette) {
                (Some((s, _)), _) => s.read(cx).field_ids(),
                (_, Some((p, _))) => vec![p.read(cx).field_id()],
                _ => panic!("{keys} opened nothing"),
            });
            for at in fields(cx, &fields_ids) {
                cx.simulate_click(at.center(), Modifiers::default());
                settle(cx);
                assert_eq!(rig.focused(cx), None, "the click reached the terminal behind");
            }
            cx.simulate_input("ls");
            settle(cx);
            assert_eq!((got("a").as_str(), got("b").as_str()), ("", ""));
            assert_eq!(rig.sheet_open(cx), open_it);
            // 點在外面：關掉，那一下不算點終端。
            cx.simulate_click(gpui::point(px(40.0), px(500.0)), Modifiers::default());
            settle(cx);
            assert!(!rig.sheet_open(cx));
            if rig.palette_open(cx) {
                press(cx, "escape");
            }
            assert_eq!(rig.focused(cx), Some(ids[0]));
        }
    }
}

window_test! {
    /// 交接單裡的 ⌘↵ 是「送出」，不是「前往等你的終端」；送出後鍵盤回到終端。
    fn cmd_enter_in_a_sheet_sends_it(cx) {
        let (mut rig, cx) = open(cx, &[Some("cat > a"), Some("cat > b"), Some("cat > c")]);
        let ids = rig.ids();
        rig.agent(cx, ids[0], "claude", AgentState::Idle);
        rig.agent(cx, ids[1], "codex", AgentState::Working);
        rig.report(cx, ids[2], permission("rm -rf build"));
        press(cx, "cmd-shift-h");
        cx.simulate_input("review this");
        press(cx, "cmd-enter");
        settle(cx);
        assert!(!rig.sheet_open(cx));
        assert_eq!(rig.wb.read_with(cx, |b, _| b.handoffs.len()), 1);
        // 鍵盤回到交出的終端，等你允許的那個一個位元組都沒收到。
        assert_eq!(rig.focused(cx), Some(ids[0]));
        cx.simulate_input("x");
        press(cx, "enter");
        assert_eq!((got("a").as_str(), got("c").as_str()), ("x\n", ""));
        press(cx, "cmd-]");
        assert_eq!(rig.focused(cx), Some(ids[1]));
        // 沒有浮層時 ⌘↵ 才是前往。
        press(cx, "cmd-enter");
        assert_eq!(rig.focused(cx), Some(ids[2]));
    }
}

window_test! {
    /// ⌘W 關的是最上面的浮層，不是後面的終端；歡迎設定蓋著時什麼都不做。
    fn cmd_w_closes_the_overlay_not_the_terminal(cx) {
        let (mut rig, cx) = open(cx, &[Some("cat > a"), Some("cat > b")]);
        let ids = rig.ids();
        rig.agent(cx, ids[0], "claude", AgentState::Working);
        press(cx, "cmd-shift-h");
        assert!(rig.sheet_open(cx));
        press(cx, "cmd-w");
        assert!(!rig.sheet_open(cx));
        press(cx, "cmd-k");
        assert!(rig.palette_open(cx));
        press(cx, "cmd-w");
        assert!(!rig.palette_open(cx));
        cx.dispatch_action(OpenBroadcast);
        settle(cx);
        assert!(rig.wb.read_with(cx, |b, _| b.tutti.is_some()));
        press(cx, "cmd-w");
        assert!(rig.wb.read_with(cx, |b, _| b.tutti.is_none()));
        assert!(!cx.has_pending_prompt());
        cx.dispatch_action(ShowOnboarding);
        settle(cx);
        for keys in ["cmd-w", "cmd-t", "cmd-d", "cmd-shift-d", "cmd-k", "cmd-shift-h"] {
            press(cx, keys);
        }
        assert!(rig.wb.read_with(cx, |b, _| b.onboarding.is_some()));
        assert_eq!(rig.ids(), ids);
        assert_eq!(rig.wb.read_with(cx, |b, _| b.panes.len()), 2);
    }
}

window_test! {
    /// 關掉還在做事的代理、還在跑的程式之前先問；取消就留著。閒著的 shell 直接關。
    fn closing_something_that_runs_asks_first(cx) {
        let (mut rig, cx) = open(cx, &[Some("cat > a"), Some("exec sleep 600"), None]);
        let ids = rig.ids();
        rig.wait_for_program("sleep");
        rig.agent(cx, ids[0], "claude", AgentState::Working);
        press(cx, "cmd-w");
        let (title, _) = cx.pending_prompt().expect("no question");
        assert!(title.contains("claude"), "{title}");
        cx.simulate_prompt_answer("取消");
        settle(cx);
        assert_eq!(rig.ids(), ids);
        press(cx, "cmd-w");
        cx.simulate_prompt_answer("關閉");
        settle(cx);
        assert_eq!(rig.ids(), ids[1..]);

        let wb = rig.wb.clone();
        let to = |cx: &mut VisualTestContext, s: u64| {
            wb.update_in(cx, |b, w, cx| {
                let i = b.pane_of(s, cx).unwrap();
                b.focus_pane(i, w, cx)
            });
            settle(cx);
        };
        to(cx, ids[1]);
        press(cx, "cmd-w");
        let (title, _) = cx.pending_prompt().expect("no question");
        assert!(title.contains("sleep"), "{title}");
        cx.simulate_prompt_answer("取消");
        settle(cx);
        to(cx, ids[2]);
        press(cx, "cmd-w");
        assert!(!cx.has_pending_prompt());
        assert_eq!(rig.ids(), [ids[1]]);
    }
}

window_test! {
    /// 關掉最後一個終端：補上一個新的 shell，Plume 不結束。只剩沒用過的 shell 時收起視窗；
    /// 紅色按鈕也是收起，終端與通知都還在。
    fn the_last_terminal_and_the_red_button_do_not_quit(cx) {
        let (mut rig, cx) = open(cx, &[Some("exec sleep 600")]);
        let ids = rig.ids();
        rig.wait_for_program("sleep");
        press(cx, "cmd-w");
        cx.simulate_prompt_answer("關閉");
        settle(cx);
        let now = rig.ids();
        assert!(now.len() == 1 && now != ids, "{now:?}");
        assert_eq!(rig.focused(cx), Some(now[0]));
        assert_eq!(PUT_AWAY.load(std::sync::atomic::Ordering::Relaxed), 0);
        press(cx, "cmd-w");
        assert_eq!(rig.ids(), now);
        assert_eq!(PUT_AWAY.load(std::sync::atomic::Ordering::Relaxed), 1);
        assert!(!cx.simulate_close());
        assert_eq!(PUT_AWAY.load(std::sync::atomic::Ordering::Relaxed), 2);
        assert_eq!(cx.windows().len(), 1);
    }
}

window_test! {
    /// 只有知道全文的權限請求才有「允許」；計劃與說不清楚的只能前往。
    fn only_requests_with_their_full_text_can_be_answered(cx) {
        let (mut rig, cx) = open(cx, &[Some("cat > a")]);
        let id = rig.ids()[0];
        rig.report(cx, id, permission("cargo test"));
        assert!(rig.wb.read_with(cx, |b, _| b.agents[&id].answerable()));
        let allow: &'static str = Box::leak(format!("inbox-allow-{id}").into_boxed_str());
        assert!(cx.debug_bounds(allow).is_some());
        let mut plan = permission("x");
        plan.ask = None;
        plan.detail = Some("批准計劃".into());
        rig.report(cx, id, plan);
        assert!(cx.debug_bounds(allow).is_none());
    }
}

window_test! {
    /// 右欄平常關著：再叫一次就關掉，鍵盤一直留在終端。Esc 是終端裡的程式的，不拿來關右欄。
    fn the_right_column_opens_on_demand_and_leaves_the_keyboard_alone(cx) {
        let (mut rig, cx) = open(cx, &[Some("cat > a")]);
        let id = rig.ids()[0];
        let side = |cx: &mut VisualTestContext| rig.wb.read_with(cx, |b, _| b.side);
        assert_eq!(side(cx), None);
        cx.dispatch_action(ShowChanges);
        assert_eq!(side(cx), Some(Side::Changes));
        cx.dispatch_action(ShowHandoffs);
        assert_eq!(side(cx), Some(Side::Handoffs));
        press(cx, "escape");
        assert_eq!(side(cx), Some(Side::Handoffs));
        assert_eq!(rig.focused(cx), Some(id));
        cx.dispatch_action(ShowHandoffs);
        assert_eq!(side(cx), None);
    }
}

window_test! {
    /// 做過的對話列在還沒用過的終端下面：⌘↵ 接最近的一段，換掉那個終端；打過字就不出現。
    fn an_unused_terminal_offers_to_continue_past_work(cx) {
        let (mut rig, cx) = open(cx, &[Some("cat > a"), None]);
        let ids = rig.ids();
        let work = dir().join("work");
        rig.report(cx, ids[0], Report {
            agent: Some("claude".into()),
            agent_session: Some("sess-9".into()),
            cwd: Some(work.to_string_lossy().into_owned()),
            message: Some("改好了，測試都過。".into()),
            ..Report::state(AgentState::Done)
        });
        cx.update(|w, cx| rig.wb.update(cx, |b, cx| {
            let i = b.pane_of(ids[1], cx).unwrap();
            b.focus_pane(i, w, cx);
        }));
        settle(cx);
        // 開著的時候不算做過的。
        assert!(cx.debug_bounds("past-0").is_none());
        rig.ctl.call(Request::Kill { session: ids[0] }).unwrap();
        for _ in 0..50 {
            settle(cx);
            if cx.debug_bounds("past-0").is_some() {
                break;
            }
        }
        assert!(cx.debug_bounds("past-0").is_some());
        press(cx, "cmd-enter");
        settle(cx);
        let now = rig.ids();
        assert!(now.len() == 1 && !ids.contains(&now[0]), "{now:?}");
        assert_eq!(rig.focused(cx), Some(now[0]));
        assert_eq!(rig.wb.read_with(cx, |b, _| b.panes.len()), 1);
        let Response::Sessions { sessions } = rig.ctl.call(Request::List).unwrap() else {
            panic!()
        };
        assert_eq!(sessions[0].cwd.as_deref(), Some(work.as_path()));
        assert!(cx.debug_bounds("past-0").is_none());

        // 新開的 shell：這段開著，沒有別的可以接；關掉它就又有了，打一個字就讓開。
        press(cx, "cmd-t");
        rig.ctl.call(Request::Kill { session: now[0] }).unwrap();
        for _ in 0..50 {
            settle(cx);
            if cx.debug_bounds("past-0").is_some() {
                break;
            }
        }
        assert!(cx.debug_bounds("past-0").is_some());
        press(cx, "l");
        assert!(cx.debug_bounds("past-0").is_none());

        // 再開一個：忘掉那一段，就不再列。
        press(cx, "cmd-t");
        for _ in 0..50 {
            settle(cx);
            if cx.debug_bounds("past-forget-0").is_some() {
                break;
            }
        }
        let row = cx.debug_bounds("past-0").unwrap();
        cx.simulate_mouse_move(row.center(), None, Modifiers::default());
        let x = cx.debug_bounds("past-forget-0").unwrap();
        cx.simulate_click(x.center(), Modifiers::default());
        settle(cx);
        settle(cx);
        assert!(cx.debug_bounds("past-0").is_none());
        assert_eq!(rig.wb.read_with(cx, |b, _| b.past.len()), 0);
    }
}
