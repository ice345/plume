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
        let outside = |cx: &mut VisualTestContext| {
            cx.simulate_click(gpui::point(px(40.0), px(500.0)), Modifiers::default());
            settle(cx);
        };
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
            // 點在外面：打過字的交接單留著（字不會不見），清空了才關；那一下不算點終端。
            outside(cx);
            assert_eq!(rig.sheet_open(cx), open_it);
            if open_it {
                press(cx, "backspace backspace");
                outside(cx);
                assert!(!rig.sheet_open(cx));
            }
            if rig.palette_open(cx) {
                press(cx, "escape");
            }
            assert_eq!(rig.focused(cx), Some(ids[0]));
        }
    }
}

window_test! {
    /// 交接單裡 Tab 在「任務」與「完成的樣子」之間來回，不會跑到後面的終端。
    fn tab_moves_between_the_fields_of_a_sheet(cx) {
        let (mut rig, cx) = open(cx, &[Some("cat > a"), Some("cat > b")]);
        let ids = rig.ids();
        rig.agent(cx, ids[0], "claude", AgentState::Idle);
        press(cx, "cmd-shift-h");
        cx.simulate_input("review");
        press(cx, "tab");
        cx.simulate_input("tests pass");
        press(cx, "shift-tab");
        cx.simulate_input(" this");
        press(cx, "cmd-enter");
        settle(cx);
        rig.wb.read_with(cx, |b, _| {
            let h = b.handoffs.values().next().expect("sent");
            assert_eq!((h.task.as_str(), h.acceptance.as_str()), ("review this", "tests pass"));
        });
        assert_eq!(got("a"), "");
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
    /// 視窗不夠寬時打開 diff：先讓出側欄，關掉就回來；⌘\\ 照樣叫得出來。拖側欄的邊調寬窄，記在佈局裡。
    fn a_diff_makes_room_and_edges_can_be_dragged(cx) {
        let (mut rig, cx) = open(cx, &[Some("cat > a")]);
        let id = rig.ids()[0];
        cx.simulate_resize(gpui::size(px(1360.0), px(860.0)));
        settle(cx);
        let shown = |cx: &mut VisualTestContext| rig.wb.read_with(cx, |b, _| b.side_shown());
        let diff = |cx: &mut VisualTestContext, open: bool| {
            rig.wb.update(cx, |b, cx| {
                b.side = Some(Side::Changes);
                b.changes.session = Some(id);
                b.changes.open = open.then(|| crate::changes::Open {
                    session: id,
                    path: "src/a.rs".into(),
                    old_path: None,
                    rows: None,
                    binary: true,
                    truncated: false,
                    error: None,
                });
                cx.notify();
            });
            cx.run_until_parked();
        };
        diff(cx, true);
        assert!(!shown(cx));
        cx.dispatch_action(ToggleSidebar);
        assert!(shown(cx), "asked for");
        diff(cx, false);
        assert!(shown(cx));
        diff(cx, true);
        assert!(!shown(cx), "the next diff makes room again");
        diff(cx, false);
        cx.simulate_resize(gpui::size(px(1800.0), px(860.0)));
        diff(cx, true);
        assert!(shown(cx), "wide enough for both");

        let from = cx.debug_bounds("edge-side").unwrap().center();
        let to = from + gpui::point(px(60.0), px(0.0));
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(from + gpui::point(px(10.0), px(0.0)), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        let (w, json) = rig.wb.read_with(cx, |b, _| (b.side_w, b.layout_json()));
        assert!((w - 344.0).abs() < 1.0, "{w}");
        rig.wb.update(cx, |b, _| {
            b.side_w = 284.0;
            b.apply_layout(&json);
            assert_eq!(b.side_w, w);
        });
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

window_test! {
    /// ⌘↵ 從等最久的開始，再按去下一個，繞一圈回來；一個都沒回答也看得到每一個。
    fn cmd_enter_goes_round_everyone_waiting(cx) {
        let (mut rig, cx) = open(cx, &[Some("cat > a"), Some("cat > b"), Some("cat > c")]);
        let ids = rig.ids();
        rig.agent(cx, ids[0], "claude", AgentState::Working);
        rig.report(cx, ids[2], permission("first"));
        rig.report(cx, ids[1], permission("second"));
        for expected in [ids[2], ids[1], ids[2]] {
            press(cx, "cmd-enter");
            assert_eq!(rig.focused(cx), Some(expected));
        }
        assert_eq!((got("b").as_str(), got("c").as_str()), ("", ""));
    }
}

window_test! {
    /// ⌘Q：還有代理在做事時先說，可以改成收起來；沒有人在做事就直接結束。
    fn quitting_while_agents_work_asks_first(cx) {
        let (mut rig, cx) = open(cx, &[Some("cat > a"), Some("exec sleep 600")]);
        let ids = rig.ids();
        rig.wait_for_program("sleep");
        let away = || PUT_AWAY.load(std::sync::atomic::Ordering::Relaxed);
        // 一般的程式在 plumed 裡繼續跑，也沒有要通知的事：不問。
        cx.update(|_, cx| quit(cx));
        settle(cx);
        assert!(!cx.has_pending_prompt());
        rig.agent(cx, ids[0], "claude", AgentState::Working);
        cx.update(|_, cx| quit(cx));
        settle(cx);
        let (title, _) = cx.pending_prompt().expect("no question");
        assert!(title.contains("1 個代理"), "{title}");
        cx.simulate_prompt_answer("取消");
        settle(cx);
        assert_eq!(away(), 0);
        cx.update(|_, cx| quit(cx));
        settle(cx);
        cx.simulate_prompt_answer("收起 Plume");
        settle(cx);
        assert_eq!(away(), 1);
        assert_eq!(rig.ids(), ids);
    }
}

window_test! {
    /// 交給新的代理：它的終端開在交出者的分頁裡；你在別的分頁做事，畫面與鍵盤都不動。
    fn a_new_receiver_opens_beside_the_sender(cx) {
        let (mut rig, cx) = open(cx, &[Some("cat > a"), None]);
        let ids = rig.ids();
        rig.agent(cx, ids[0], "claude", AgentState::Working);
        rig.wb.update_in(cx, |b, w, cx| {
            let i = b.pane_of(ids[1], cx).unwrap();
            b.focus_pane(i, w, cx);
            b.move_to_new_tab(&MoveToNewTab, w, cx);
        });
        settle(cx);
        rig.ctl
            .call(Request::Handoff(
                serde_json::from_value(serde_json::json!({
                    "from": ids[0],
                    "to": {"kind": "new", "agent": "codex"},
                    "task": "審閱",
                }))
                .unwrap(),
            ))
            .unwrap();
        for _ in 0..50 {
            settle(cx);
            if rig.wb.read_with(cx, |b, _| b.panes.len()) == 3 {
                break;
            }
        }
        let new = *rig.ids().iter().find(|i| !ids.contains(i)).unwrap();
        rig.wb.read_with(cx, |b, _| {
            assert_eq!(b.tabs.len(), 2);
            assert_eq!(b.tabs[0].sessions(), [ids[0], new]);
            assert_eq!(b.tabs[1].sessions(), [ids[1]]);
            assert_eq!(b.tab, 1);
        });
        assert_eq!(rig.focused(cx), Some(ids[1]));
    }
}

window_test! {
    /// 這台電腦上沒裝的代理：標出來，選了送不出去，也不會開出一個什麼都沒有的終端。
    fn an_agent_that_is_not_installed_cannot_be_picked(cx) {
        let (mut rig, cx) = open(cx, &[Some("cat > a")]);
        let ids = rig.ids();
        rig.agent(cx, ids[0], "claude", AgentState::Idle);
        let sheet = |rig: &Rig, cx: &mut VisualTestContext| {
            rig.wb.read_with(cx, |b, _| b.sheet.as_ref().unwrap().0.clone())
        };
        press(cx, "cmd-shift-h");
        sheet(&rig, cx).update(cx, |s, cx| s.set_missing(vec!["claude", "codex"], cx));
        cx.simulate_input("review");
        press(cx, "cmd-enter");
        assert!(rig.sheet_open(cx));
        press(cx, "escape");
        assert!(!rig.sheet_open(cx));
        // 並行執行：沒裝的先不選，剩下的照樣能開始。
        cx.dispatch_action(StartParallel);
        settle(cx);
        let s = sheet(&rig, cx);
        s.update(cx, |s, cx| s.set_missing(vec!["codex"], cx));
        let agents = s.read_with(cx, |s, cx| s.run_spec(cx).map(|r| r.agents));
        assert_eq!(agents, Some(vec!["claude".to_owned()]));
        assert_eq!(rig.ids(), ids);
    }
}

window_test! {
    /// 採用先問：第一下只說會改哪裡，「算了」什麼都沒做。等著送的與還沒開始的可以取消。
    fn adopting_a_lane_asks_first(cx) {
        use crate::handoffs::{Confirm, RunCardAction};
        let (mut rig, cx) = open(cx, &[Some("cat > a")]);
        let ids = rig.ids();
        let run: plume_handoff::Run = serde_json::from_value(serde_json::json!({
            "id": 7,
            "from": {"session": ids[0]},
            "task": "實作分頁 API",
            "root": "/r",
            "base": "1a2b3c4d5e",
            "lanes": [
                {"name": "claude", "agent": "claude", "handoff": 5, "worktree": "/w/a",
                 "branch": "plume/p-7-claude", "state": "done",
                 "stat": {"files": 2, "insertions": 13, "deletions": 3}},
                {"name": "codex", "agent": "codex", "handoff": 6, "worktree": "/w/b",
                 "branch": "plume/p-7-codex", "state": "done"}
            ],
            "created": 0,
            "updated": 0
        }))
        .unwrap();
        rig.wb.update(cx, |b, cx| {
            b.runs.insert(7, run);
            b.toggle_side(Side::Handoffs, cx);
        });
        settle(cx);
        let act = |cx: &mut VisualTestContext, a: RunCardAction| {
            rig.wb.update_in(cx, |b, w, cx| b.run_action(7, a, w, cx));
            settle(cx);
            rig.wb.read_with(cx, |b, _| (b.confirm, b.runs[&7].adopted))
        };
        assert_eq!(act(cx, RunCardAction::Adopt(0)), (Some(Confirm::Adopt(7, 0)), None));
        // 改問另一件事：一次只問一件。
        assert_eq!(act(cx, RunCardAction::Clean), (Some(Confirm::Clean(7)), None));
        assert_eq!(act(cx, RunCardAction::Never), (None, None));
    }
}

window_test! {
    /// ⌘O 打開的資料夾：眼前是還沒用過的終端就換掉它，用過的留著、開在新分頁。
    /// 命令面板打終端在的資料夾，就去那個終端。
    fn a_project_opens_in_its_own_tab(cx) {
        let (mut rig, cx) = open(cx, &[Some("cat > a"), None]);
        let ids = rig.ids();
        for d in ["alpha", "beta"] {
            std::fs::create_dir(dir().join(d)).unwrap();
        }
        let to = |rig: &Rig, cx: &mut VisualTestContext, d: &str| {
            let d = dir().join(d);
            rig.wb.update_in(cx, |b, w, cx| b.open_folder(d, w, cx));
            settle(cx);
        };
        // 眼前是用過的（腳本開的）：留著。
        to(&rig, cx, "alpha");
        assert_eq!(rig.ids().len(), 3);
        let alpha = rig.focused(cx).unwrap();
        assert!(!ids.contains(&alpha));
        // alpha 的終端還沒用過：打開 beta 就換掉它。
        to(&rig, cx, "beta");
        let now = rig.ids();
        assert!(now.len() == 3 && !now.contains(&alpha), "{now:?}");
        let beta = rig.focused(cx).unwrap();
        let Response::Sessions { sessions } = rig.ctl.call(Request::List).unwrap() else {
            panic!()
        };
        let at = sessions.iter().find(|s| s.id == beta).unwrap();
        assert_eq!(at.cwd.as_deref(), Some(dir().join("beta").as_path()));

        press(cx, "cmd-k");
        cx.simulate_input("work");
        press(cx, "enter");
        assert_eq!(rig.focused(cx), Some(ids[0]));
    }
}

window_test! {
    /// 分頁：⌘ 數字切過去；取名、清空就回到自動的名稱；名稱與側欄收起來都記在佈局裡；
    /// ⌘⇧W 關整個分頁，裡面有東西在跑就先問一次。
    fn tabs_can_be_named_picked_and_closed(cx) {
        let (mut rig, cx) = open(
            cx,
            &[Some("cat > a"), Some("exec sleep 600"), Some("exec sleep 601"), None],
        );
        let ids = rig.ids();
        rig.wait_for_program("sleep");
        rig.wb.update_in(cx, |b, w, cx| {
            // 第一個分頁：1、2；第二個：3、4。
            b.tabs = [&ids[..2], &ids[2..]]
                .map(|s| Tab::with(split::row(s)))
                .to_vec();
            b.select_tab(0, w, cx);
        });
        settle(cx);
        let tab = |rig: &Rig, cx: &mut VisualTestContext| {
            rig.wb.read_with(cx, |b, cx| (b.tab, b.tab_name(b.tab, cx)))
        };
        assert_eq!(tab(&rig, cx).0, 0);
        press(cx, "cmd-2");
        assert_eq!(tab(&rig, cx).0, 1);
        // 沒有第三個：不動。
        press(cx, "cmd-3");
        assert_eq!(tab(&rig, cx).0, 1);
        let automatic = tab(&rig, cx).1;

        cx.dispatch_action(RenameTab);
        settle(cx);
        assert_eq!(rig.focused(cx), None);
        cx.simulate_input("servers");
        press(cx, "enter");
        assert_eq!(tab(&rig, cx), (1, "servers".into()));
        assert!(rig.focused(cx).is_some(), "the keyboard did not come back");
        press(cx, "cmd-\\");
        rig.wb.read_with(cx, |b, _| {
            let v: serde_json::Value = serde_json::from_str(&b.layout_json()).unwrap();
            assert_eq!(v["tabs"][1]["name"], "servers");
            assert_eq!(v["side"], false);
        });
        cx.dispatch_action(RenameTab);
        settle(cx);
        press(cx, "cmd-a");
        press(cx, "backspace");
        press(cx, "enter");
        assert_eq!(tab(&rig, cx), (1, automatic));

        press(cx, "cmd-shift-w");
        let (title, _) = cx.pending_prompt().expect("no question");
        assert!(title.contains("1 個終端"), "{title}");
        cx.simulate_prompt_answer("取消");
        settle(cx);
        assert_eq!(rig.ids(), ids);
        press(cx, "cmd-shift-w");
        cx.simulate_prompt_answer("關閉");
        settle(cx);
        assert_eq!(rig.ids(), ids[..2]);
        assert_eq!(tab(&rig, cx).0, 0);
    }
}

window_test! {
    /// 歡迎設定：Enter 往下走；匯入那一步勾著的真的會套用（原來按「下一步」什麼都沒做）；
    /// 做了的才打勾，走過去的不打；中途關掉，下次從那一步接著，做完就不再問。
    fn the_welcome_setup_applies_what_is_ticked(cx) {
        let ghostty = dir().join("config/ghostty");
        std::fs::create_dir_all(&ghostty).unwrap();
        std::fs::write(ghostty.join("config"), "font-size = 17\n").unwrap();
        let (rig, cx) = launch(cx, &[None]);
        let onb = |rig: &Rig, cx: &mut VisualTestContext| {
            rig.wb.read_with(cx, |b, _| b.onboarding.as_ref().map(|(o, _)| o.clone()))
        };
        let o = onb(&rig, cx).expect("no welcome setup");
        let state = |cx: &mut VisualTestContext| {
            o.read_with(cx, |o, _| (o.step(), [1, 3, 4].map(|i| o.step_done(i))))
        };
        assert_eq!(state(cx), (0, [false; 3]));
        press(cx, "enter");
        assert_eq!(state(cx).0, 1);
        for _ in 0..50 {
            if o.read_with(cx, |o, _| o.import_pending()) {
                break;
            }
            settle(cx);
        }
        press(cx, "enter");
        assert_eq!(state(cx), (2, [true, false, false]));
        let written = std::fs::read_to_string(dir().join("config/plume/config.toml")).unwrap();
        assert!(written.contains("size = 17"), "{written}");
        press(cx, "enter");
        press(cx, "enter");
        // 命令列那一步只是走過去：不打勾。
        assert_eq!(state(cx), (4, [true, false, false]));
        assert_eq!(crate::setup::onboarding_step(), 4);
        press(cx, "enter");
        press(cx, "enter");
        assert!(onb(&rig, cx).is_none());
        assert!(crate::setup::onboarded());
        assert_eq!(crate::setup::onboarding_step(), 0);
        assert!(rig.focused(cx).is_some());
    }
}

/// 終端 `i` 在視窗裡第（欄, 列）格的中間。
fn cell(rig: &Rig, cx: &mut VisualTestContext, i: usize, at: (f32, f32)) -> gpui::Point<Pixels> {
    rig.wb
        .read_with(cx, |b, cx| b.panes[i].read(cx).cell_center(at))
}

window_test! {
    /// 右鍵選單：開著時鍵盤歸它，選了就做；沒選取時不能複製；其他鍵收起來，不會跑進終端。
    fn the_context_menu_takes_the_keyboard(cx) {
        let (mut rig, cx) = open(cx, &[Some("printf 'see https://a.dev/x now'; cat > a")]);
        let id = rig.ids()[0];
        let menu_open = |rig: &Rig, cx: &mut VisualTestContext| {
            rig.wb.read_with(cx, |b, _| b.menu.is_some())
        };
        let right_click = |rig: &Rig, cx: &mut VisualTestContext, at| {
            let at = cell(rig, cx, 0, at);
            cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
            cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
            settle(cx);
        };
        right_click(&rig, cx, (30.0, 4.0));
        assert!(menu_open(&rig, cx));
        press(cx, "x");
        assert!(!menu_open(&rig, cx));
        press(cx, "enter");
        assert_eq!(got("a"), "\n", "the key that closed the menu reached the program");

        // 沒有選取：第一項「複製」跳過，↓ 停在「貼上」。
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("pasted".into()));
        right_click(&rig, cx, (30.0, 4.0));
        press(cx, "down enter");
        press(cx, "enter");
        assert_eq!(got("a"), "\npasted\n");

        // 指著連結：多了「打開連結」「複製連結」。
        right_click(&rig, cx, (10.0, 0.0));
        press(cx, "down down enter");
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some("https://a.dev/x")
        );

        // 從選單分割：多一個終端。
        right_click(&rig, cx, (30.0, 4.0));
        press(cx, "down down down down down enter");
        assert_eq!(rig.ids().len(), 2);
        assert!(rig.ids().contains(&id));
    }
}

window_test! {
    /// 滾輪：一般畫面捲回滾；less 之類的替代畫面送方向鍵；清除回滾之後沒得捲。
    fn the_wheel_scrolls_history_or_the_pager(cx) {
        let (rig, cx) = open(
            cx,
            &[Some("seq 200; read x; printf '\\033[?1049h\\033[?1h'; stty -icanon; cat > a")],
        );
        let back = |rig: &Rig, cx: &mut VisualTestContext| {
            rig.wb.read_with(cx, |b, cx| b.panes[0].read(cx).scrolled_back())
        };
        let wheel = |rig: &Rig, cx: &mut VisualTestContext, y: f32| {
            let at = cell(rig, cx, 0, (5.0, 5.0));
            cx.simulate_event(gpui::ScrollEvent {
                position: at,
                delta: gpui::ScrollDelta::Lines(gpui::point(0.0, y)),
                ..Default::default()
            });
            settle(cx);
        };
        assert!(!back(&rig, cx));
        wheel(&rig, cx, 3.0);
        assert!(back(&rig, cx));
        press(cx, "cmd-end");
        assert!(!back(&rig, cx));
        press(cx, "shift-pageup");
        assert!(back(&rig, cx));
        press(cx, "cmd-alt-k");
        settle(cx);
        wheel(&rig, cx, 3.0);
        assert!(!back(&rig, cx), "the scrollback is still there after clearing it");
        press(cx, "enter");
        settle(cx);
        // 應用游標鍵模式（less 會開）：方向鍵是 ESC O A。
        wheel(&rig, cx, 2.0);
        wheel(&rig, cx, -1.0);
        assert_eq!(got("a"), "\x1bOA\x1bOA\x1bOB");
    }
}

window_test! {
    /// 拖曳選取：拖到面板下面會自己捲；⌘＋ 放大字級，⌘0 回來。
    fn dragging_past_the_edge_scrolls(cx) {
        let (rig, cx) = open(cx, &[Some("seq 300; cat")]);
        let pane = rig.wb.read_with(cx, |b, _| b.panes[0].clone());
        press(cx, "cmd-home");
        let from = cell(&rig, cx, 0, (0.0, 2.0));
        let below = gpui::point(from.x + px(200.0), px(5000.0));
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(from + gpui::point(px(30.0), px(40.0)), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(below, MouseButton::Left, Modifiers::default());
        for _ in 0..20 {
            cx.executor().advance_clock(Duration::from_millis(50));
            cx.run_until_parked();
        }
        cx.simulate_mouse_up(below, MouseButton::Left, Modifiers::default());
        settle(cx);
        press(cx, "cmd-c");
        let text = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "3");
        assert!(lines.len() > 120, "only {} lines", lines.len());

        let size = |cx: &mut VisualTestContext| pane.read_with(cx, |v, _| v.cell_center((0.0, 10.0)).y - v.cell_center((0.0, 0.0)).y);
        let before = size(cx);
        press(cx, "cmd-= cmd-=");
        assert!(size(cx) > before);
        press(cx, "cmd-0");
        assert_eq!(size(cx), before);
    }
}

window_test! {
    /// 程式藏起游標（代理的介面自己畫一個）時，輸入法還知道游標在哪，組字看得到。
    fn composing_follows_a_hidden_cursor(cx) {
        let (rig, cx) = open(cx, &[Some("printf '\\033[?25l\\033[4;11H'; cat")]);
        let pane = rig.wb.read_with(cx, |b, _| b.panes[0].clone());
        let at = cx.update(|w, cx| {
            pane.update(cx, |v, cx| {
                use gpui::EntityInputHandler;
                v.replace_and_mark_text_in_range(None, "ㄩˇ", None, w, cx);
                v.bounds_for_range(0..1, Bounds::default(), w, cx)
            })
        });
        let want = cell(&rig, cx, 0, (10.0, 3.0));
        assert!(at.is_some_and(|b| b.contains(&want)), "{at:?} is not at {want:?}");
        settle(cx);
        assert!(pane.read_with(cx, |v, _| v.composing_at()).is_some_and(|b| b.contains(&want)));
    }
}
