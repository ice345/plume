//! 設定介面與首次啟動引導背後的檢查（不碰畫面，可以測試）：
//! - 代理裝了沒有：用登入 shell 的 PATH 找（從 Finder 開的 App 自己的 PATH 裡沒有它們）；
//! - Plume 認不認得它：hook 與技能（`plume integrate`），hook 是不是指向這個 plume；
//! - 命令列工具：PATH 裡有沒有這個 plume，沒有的話可以連結到哪裡；
//! - 首次啟動引導看過了沒有。

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use plume_agents::hooks::Agent;
use plume_agents::integrate as ig;

/// 一個代理的狀態。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSetup {
    pub agent: Agent,
    /// 在 PATH 裡打的名字：claude、codex。
    pub command: &'static str,
    /// 給人看的名字。
    pub label: &'static str,
    /// 找到的執行檔。
    pub exe: Option<PathBuf>,
    /// 找到的執行檔在登入 shell 的 PATH 裡（打名字就跑得起來）。
    pub on_path: bool,
    /// hook 與技能；讀不到設定檔時是原因。
    pub status: Result<ig::Status, String>,
}

impl AgentSetup {
    /// 已經認得：每個事件都有 hook、指向這個 plume。
    pub fn ready(&self) -> bool {
        self.status.as_ref().is_ok_and(|s| s.current)
    }

    /// 在終端裡啟動它要打的字。
    pub fn launch(&self) -> String {
        match &self.exe {
            Some(exe) if !self.on_path => shell_quote(&exe.to_string_lossy()),
            _ => self.command.to_string(),
        }
    }

    /// 怎麼安裝（沒找到時）。
    pub fn install_hint(&self) -> &'static str {
        match self.agent {
            Agent::Claude => "curl -fsSL https://claude.ai/install.sh | bash",
            Agent::Codex => "npm install -g @openai/codex",
        }
    }
}

/// 命令列工具。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliLink {
    /// PATH 裡的 plume 就是這個。
    Linked(PathBuf),
    /// PATH 裡已經有別的 plume（例如開發版）。
    Other(PathBuf),
    /// 可以連結到這裡（在 PATH 裡、寫得進去）。
    Can(PathBuf),
    /// 沒有寫得進去的地方：要自己跑的命令。
    Manual(String),
}

/// 檢查的結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    pub plume: PathBuf,
    pub agents: Vec<AgentSetup>,
    pub cli: CliLink,
}

const MARK: &str = "__PLUME_PATH__=";

/// 登入 shell 的 PATH（互動式：很多人在 .zshrc 裡設 PATH）。最多等 `wait`；shell 卡住就放棄。
pub fn login_path(shell: &Path, wait: Duration) -> Option<OsString> {
    let fish = shell.file_name().is_some_and(|n| n == "fish");
    let script = if fish {
        format!("printf '\\n{MARK}%s\\n' (string join : $PATH)")
    } else {
        format!("printf '\\n{MARK}%s\\n' \"$PATH\"")
    };
    let mut child = std::process::Command::new(shell)
        .args(["-l", "-i", "-c", &script])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + wait;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    std::io::Read::read_to_string(&mut child.stdout.take()?, &mut out).ok()?;
    parse_marked_path(&out)
}

fn parse_marked_path(out: &str) -> Option<OsString> {
    out.lines()
        .rev()
        .find_map(|l| l.strip_prefix(MARK))
        .filter(|p| !p.is_empty())
        .map(OsString::from)
}

fn executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// 在這些資料夾裡找執行檔。
pub fn find(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    dirs.iter().map(|d| d.join(name)).find(|p| executable(p))
}

fn writable(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY：c 是以 NUL 結尾的路徑。
    dir.is_dir() && unsafe { libc::access(c.as_ptr(), libc::W_OK) } == 0
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// 命令列工具的狀態。`path` 是登入 shell 的 PATH。
pub fn cli_link(plume: &Path, path: &[PathBuf], home: &Path) -> CliLink {
    let me = std::fs::canonicalize(plume).unwrap_or_else(|_| plume.to_path_buf());
    if let Some(found) = find("plume", path) {
        return if std::fs::canonicalize(&found).is_ok_and(|p| p == me) {
            CliLink::Linked(found)
        } else {
            CliLink::Other(found)
        };
    }
    // 依序：家目錄裡的（不需要管理員）、系統預設 PATH 裡的、Homebrew 的。
    let candidates = [
        home.join(".local/bin"),
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/opt/homebrew/bin"),
        home.join("bin"),
    ];
    match candidates
        .into_iter()
        .find(|d| path.contains(d) && writable(d))
    {
        Some(d) => CliLink::Can(d.join("plume")),
        None => CliLink::Manual(format!(
            "sudo mkdir -p /usr/local/bin && sudo ln -sf {} /usr/local/bin/plume",
            shell_quote(&me.to_string_lossy())
        )),
    }
}

/// 把 plume 連結到 `target`（[`CliLink::Can`] 給的位置）。
pub fn link_cli(plume: &Path, target: &Path) -> Result<(), String> {
    let me = std::fs::canonicalize(plume).map_err(|e| {
        plume_i18n::t!(
            "err-not-found-e",
            path = plume.display().to_string(),
            e = e.to_string()
        )
    })?;
    std::os::unix::fs::symlink(&me, target).map_err(|e| {
        plume_i18n::t!(
            "cfg-cant-create",
            path = target.display().to_string(),
            e = e.to_string()
        )
    })
}

/// 讓 Plume 認得這個代理（裝上 hook 與技能，和 `plume integrate` 一樣）。回傳給人看的結果。
pub fn integrate(agent: Agent, plume: &Path, home: &Path) -> Result<String, String> {
    let plume = std::fs::canonicalize(plume).map_err(|e| e.to_string())?;
    let paths = ig::Paths::of(agent, home, |k| std::env::var(k).ok());
    let (o, _) = ig::install_files(agent, &paths, &plume, false).map_err(|e| e.to_string())?;
    Ok(plume_i18n::t!(
        "hooks-added",
        path = o.hooks_file.display().to_string(),
        n = o.hooks
    ))
}

/// 檢查一次（會啟動登入 shell，在背景執行緒上跑）。
pub fn check(plume: &Path, home: &Path, shell: &Path) -> Setup {
    let login: Vec<PathBuf> = login_path(shell, Duration::from_secs(5))
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    let mut path = login.clone();
    // 登入 shell 問不到時，至少看自己的 PATH。
    for d in std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .unwrap_or_default()
    {
        if !path.contains(&d) {
            path.push(d);
        }
    }
    // 常見的安裝位置（不在 PATH 裡也找得到；啟動時打完整路徑）。
    let extra = [
        home.join(".local/bin"),
        home.join(".claude/local"),
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ];
    let mut search = path.clone();
    search.extend(extra.into_iter().filter(|d| !path.contains(d)));
    let agents = [
        (Agent::Claude, "claude", "Claude Code"),
        (Agent::Codex, "codex", "Codex"),
    ]
    .into_iter()
    .map(|(agent, command, label)| {
        let exe = find(command, &search);
        let on_path = exe
            .as_ref()
            .is_some_and(|e| e.parent().is_some_and(|d| path.iter().any(|p| p == d)));
        let paths = ig::Paths::of(agent, home, |k| std::env::var(k).ok());
        AgentSetup {
            agent,
            command,
            label,
            exe,
            on_path,
            status: ig::status(&paths, agent, plume).map_err(|e| e.to_string()),
        }
    })
    .collect();
    Setup {
        plume: plume.to_path_buf(),
        agents,
        cli: cli_link(plume, &path, home),
    }
}

/// 首次啟動引導的記號：放在 plumed 的 socket 旁邊（`PLUME_SOCKET` 換了位置就是另一套）。
fn welcome_mark() -> PathBuf {
    plume_ipc::socket_path().with_file_name("welcomed")
}

/// 看過（完成或關掉）首次啟動引導了嗎。
pub fn welcomed() -> bool {
    welcome_mark().exists()
}

pub fn set_welcomed() {
    mark(&welcome_mark(), "");
}

/// 歡迎設定（B5）的記號：做完或略過了。Alpha 就在用的（看過首次啟動引導）也算做過。
fn onboard_mark() -> PathBuf {
    plume_ipc::socket_path().with_file_name("onboarded")
}

pub fn onboarded() -> bool {
    onboard_mark().exists() || welcomed()
}

pub fn set_onboarded() {
    mark(&onboard_mark(), "");
    let _ = std::fs::remove_file(step_mark());
}

/// 歡迎設定做到第幾步（中途關掉 Plume，下次從這裡接著）。
fn step_mark() -> PathBuf {
    plume_ipc::socket_path().with_file_name("onboarding-step")
}

pub fn onboarding_step() -> usize {
    std::fs::read_to_string(step_mark())
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

pub fn set_onboarding_step(step: usize) {
    mark(&step_mark(), &step.to_string());
}

/// 主視窗上次在哪裡：哪個螢幕（系統給的 UUID）、在那個螢幕上的位置與大小。
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub display: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

fn frame_mark() -> PathBuf {
    plume_ipc::socket_path().with_file_name("window")
}

impl Frame {
    pub fn load() -> Option<Self> {
        Self::parse(&std::fs::read_to_string(frame_mark()).ok()?)
    }

    pub fn save(&self) {
        let Self {
            display,
            x,
            y,
            w,
            h,
        } = self;
        mark(&frame_mark(), &format!("{display} {x} {y} {w} {h}\n"));
    }

    fn parse(s: &str) -> Option<Self> {
        let mut it = s.split_whitespace();
        let display = it.next()?.to_owned();
        let mut n = || it.next()?.parse::<f32>().ok().filter(|v| v.is_finite());
        Some(Self {
            display,
            x: n()?,
            y: n()?,
            w: n()?,
            h: n()?,
        })
    }

    /// 放進寬高是 `screen` 的螢幕：不比最小的小、不比螢幕大，整個看得見（標題列一定抓得到）。
    pub fn fit(&self, screen: (f32, f32), min: (f32, f32)) -> (f32, f32, f32, f32) {
        let side = |at: f32, len: f32, screen: f32, min: f32| {
            let len = len.clamp(min.min(screen), screen);
            (at.clamp(0.0, screen - len), len)
        };
        let (x, w) = side(self.x, self.w, screen.0, min.0);
        let (y, h) = side(self.y, self.h, screen.1, min.1);
        (x, y, w, h)
    }
}

/// 寫一個小記號檔；寫不進去只記 log。
fn mark(path: &Path, text: &str) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = std::fs::write(path, text) {
        log::warn!("寫不進 {}：{e}", path.display());
    }
}

/// 讓 Plume 認得代理時會改的檔案（按之前先給人看）。
pub fn integration_files(agent: Agent, home: &Path) -> Vec<PathBuf> {
    let paths = ig::Paths::of(agent, home, |k| std::env::var(k).ok());
    vec![paths.hooks, paths.skill]
}

/// 最近動過的 git 倉庫：`dirs` 本身、以及常見的專案資料夾（~/Code、~/Projects…）下一層，照修改時間新到舊。
pub fn recent_repos(home: &Path, dirs: &[PathBuf], limit: usize) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    // 用 inode 認同一個資料夾：APFS 不分大小寫，~/Code 與 ~/code 是同一個。
    let mut consider = |p: PathBuf| {
        use std::os::unix::fs::MetadataExt;
        let git = p.join(".git");
        if let Ok(meta) = std::fs::metadata(&git)
            && let Ok(dir) = std::fs::metadata(&p)
            && seen.insert((dir.dev(), dir.ino()))
        {
            let t = std::fs::metadata(git.join("index"))
                .and_then(|m| m.modified())
                .or_else(|_| meta.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            found.push((t, p));
        }
    };
    for d in dirs {
        consider(d.clone());
    }
    for base in [
        "Code",
        "code",
        "Projects",
        "projects",
        "src",
        "Developer",
        "dev",
        "work",
    ] {
        let Ok(entries) = std::fs::read_dir(home.join(base)) else {
            continue;
        };
        for e in entries.flatten().take(500) {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                consider(e.path());
            }
        }
    }
    found.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
    found.into_iter().take(limit).map(|(_, p)| p).collect()
}

/// 這個資料夾在不在 git 倉庫裡。
pub fn in_git_repo(dir: &Path) -> bool {
    dir.ancestors().any(|d| d.join(".git").exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 最近的 git 倉庫：給的資料夾與 ~/Code 之類下一層的倉庫，新的在前；不是倉庫的不算。
    #[test]
    fn recent_repos_are_newest_first() {
        let home = temp("recent");
        let mk = |p: &str| {
            let d = home.join(p);
            std::fs::create_dir_all(d.join(".git")).unwrap();
            std::fs::write(d.join(".git/index"), "").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
            d
        };
        let old = mk("Code/old");
        std::fs::create_dir_all(home.join("Code/plain")).unwrap();
        let new = mk("Projects/new");
        let here = mk("elsewhere/here");
        let got = recent_repos(&home, std::slice::from_ref(&here), 10);
        assert_eq!(got, vec![here.clone(), new.clone(), old.clone()]);
        // 沒給的資料夾、也不在常見專案資料夾下的不會找到。
        assert_eq!(recent_repos(&home, &[], 1), vec![new]);
        let _ = std::fs::remove_dir_all(&home);
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("plume-setup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn exe(path: &Path) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn reads_the_path_after_the_marker() {
        let out = "Last login: …\n\x1b]7;file://x\x07\n__PLUME_PATH__=/a/bin:/b/bin\n";
        assert_eq!(parse_marked_path(out), Some("/a/bin:/b/bin".into()));
        assert_eq!(parse_marked_path("no marker\n"), None);
    }

    #[test]
    fn asks_a_login_shell_for_its_path() {
        // 假的登入 shell（不載入使用者的設定檔）：檢查參數，印出雜訊與 PATH。
        let d = temp("shell");
        let sh = d.join("fake-sh");
        std::fs::write(
            &sh,
            "#!/bin/sh\n[ \"$1 $2 $3\" = '-l -i -c' ] || exit 1\necho welcome\nPATH=/x/bin:/bin\neval \"$4\"\n",
        )
        .unwrap();
        exe_mode(&sh);
        assert_eq!(
            login_path(&sh, Duration::from_secs(5)),
            Some("/x/bin:/bin".into())
        );
        // 卡住的 shell：時間到就放棄。
        let slow = d.join("slow-sh");
        std::fs::write(&slow, "#!/bin/sh\nsleep 30\n").unwrap();
        exe_mode(&slow);
        let started = Instant::now();
        assert_eq!(login_path(&slow, Duration::from_millis(300)), None);
        assert!(started.elapsed() < Duration::from_secs(3));
        let _ = std::fs::remove_dir_all(d);
    }

    fn exe_mode(p: &Path) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn finds_agents_and_how_to_start_them() {
        let d = temp("agents");
        let home = d.join("home");
        let bin = d.join("bin");
        exe(&bin.join("codex"));
        exe(&home.join(".local/bin/claude"));
        std::fs::write(bin.join("claude"), "not executable").unwrap();
        assert_eq!(
            find("codex", std::slice::from_ref(&bin)),
            Some(bin.join("codex"))
        );
        assert_eq!(find("claude", std::slice::from_ref(&bin)), None);
        let a = AgentSetup {
            agent: Agent::Claude,
            command: "claude",
            label: "Claude Code",
            exe: Some(home.join(".local/bin/claude")),
            on_path: false,
            status: Err(String::new()),
        };
        assert!(
            a.launch().ends_with("/home/.local/bin/claude'"),
            "{}",
            a.launch()
        );
        assert_eq!(AgentSetup { on_path: true, ..a }.launch(), "claude");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn links_the_cli_into_a_writable_path_dir() {
        let d = temp("cli");
        let home = d.join("home");
        let plume = d.join("app/plume");
        exe(&plume);
        let local = home.join(".local/bin");
        std::fs::create_dir_all(&local).unwrap();
        let other = d.join("other");
        std::fs::create_dir_all(&other).unwrap();
        // ~/.local/bin 不在 PATH 裡：不選它。
        match cli_link(&plume, std::slice::from_ref(&other), &home) {
            CliLink::Manual(cmd) => assert!(cmd.contains("/usr/local/bin/plume"), "{cmd}"),
            CliLink::Can(p) => {
                assert!(p.starts_with("/usr/local/bin") || p.starts_with("/opt/homebrew/bin"))
            }
            x => panic!("{x:?}"),
        }
        let path = vec![other.clone(), local.clone()];
        assert_eq!(
            cli_link(&plume, &path, &home),
            CliLink::Can(local.join("plume"))
        );
        link_cli(&plume, &local.join("plume")).unwrap();
        assert_eq!(
            cli_link(&plume, &path, &home),
            CliLink::Linked(local.join("plume"))
        );
        // PATH 前面有別的 plume。
        exe(&other.join("plume"));
        assert_eq!(
            cli_link(&plume, &path, &home),
            CliLink::Other(other.join("plume"))
        );
        let _ = std::fs::remove_dir_all(d);
    }

    /// 記得的位置放得回去：螢幕變小、拔掉另一個螢幕、檔案壞了都不會開在看不見的地方。
    #[test]
    fn the_window_comes_back_where_it_can_be_seen() {
        let f = Frame::parse("37D8832A 1500 -20 1280 820\n").unwrap();
        assert_eq!(
            f.fit((1440.0, 900.0), (820.0, 480.0)),
            (160.0, 0.0, 1280.0, 820.0)
        );
        // 比螢幕大：縮到螢幕那麼大；太小：放大到最小。
        let big = Frame {
            w: 3000.0,
            ..f.clone()
        };
        assert_eq!(big.fit((1440.0, 900.0), (820.0, 480.0)).2, 1440.0);
        let small = Frame {
            w: 10.0,
            x: 5.0,
            ..f
        };
        assert_eq!(
            small.fit((1440.0, 900.0), (820.0, 480.0)),
            (5.0, 0.0, 820.0, 820.0)
        );
        for bad in ["", "x", "id 1 2 3", "id 1 2 NaN 4", "id a b c d"] {
            assert_eq!(Frame::parse(bad), None, "{bad}");
        }
    }
}
