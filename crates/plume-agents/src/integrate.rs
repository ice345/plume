//! `plume integrate claude|codex`：裝上（或拿掉）hook 與技能文件。
//!
//! - Claude Code：`$CLAUDE_CONFIG_DIR/settings.json`（預設 `~/.claude/settings.json`）的 `hooks`，
//!   技能放在 `skills/plume/SKILL.md`。
//! - Codex：`$CODEX_HOME/hooks.json`（預設 `~/.codex/hooks.json`），技能放在 `skills/plume/SKILL.md`。
//!   Codex 只執行信任過的 hook：裝好以後第一次啟動 Codex 會問（「Hooks need review」），或用 `/hooks`。
//!   信任紀錄是 Codex 寫在 `config.toml` 的 `[hooks.state."…"]`，卸載不動它（那是 Codex 的設定）。
//!
//! 每個事件加一組不帶 matcher 的 hook，命令是
//! `[ -z "$PLUME_TERMINAL" ] || '<plume>' hook claude 2>/dev/null || true #plume-hook`：
//! 不在 Plume 的終端裡就什麼都不做（連 plume 都不啟動）；plume 不在了也不會讓代理報錯。
//! Codex 不加 `PLUME_TERMINAL` 的判斷：它在共用的背景服務（app-server）裡跑 hook，環境是服務
//! 啟動時的，和終端無關。`plume hook codex` 連不上 plumed 就直接結束，plumed 再用代理的會話 ID
//! 與工作目錄找終端（不在 Plume 裡的 Codex 找不到，不記）。
//! Codex 的 Interrupt、SessionEnd 最多等 3 秒（寫更長它會截短並警告），其他給 10 秒。
//! 結尾的 `#plume-hook` 是記號：卸載只拿掉帶記號的 hook，使用者自己的 hook 原封不動。
//! 一律加在最後面、不重排，Codex 用位置辨認信任過的 hook。
//!
//! 寫檔前把原檔備份成 `<檔名>.before-plume`，寫到暫存檔再改名（不會留下寫到一半的設定）。
//! 原檔不是合法的 JSON 就拒絕，不覆蓋。

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::hooks::Agent;

/// 命令結尾的記號。
pub const MARKER: &str = "#plume-hook";
/// 技能文件開頭的記號（卸載時只刪自己寫的）。
const SKILL_MARKER: &str = "<!-- plume integrate -->";

/// 要掛的事件。Codex 的 PreModelRequest / PostModelRequest 每次呼叫模型都觸發，不掛：
/// hook 是同步的，掛了每一步都要多等一個 shell。
pub fn events(agent: Agent) -> &'static [&'static str] {
    match agent {
        Agent::Claude => &[
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PermissionRequest",
            "PostToolUse",
            "PostToolUseFailure",
            "Notification",
            "Stop",
            "StopFailure",
            "Interrupt",
            "SubagentStart",
            "PreCompact",
            "SessionEnd",
        ],
        Agent::Codex => &[
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PermissionRequest",
            "PostToolUse",
            "Stop",
            "Interrupt",
            "SessionEnd",
        ],
    }
}

/// 掛到每個事件上的命令。
pub fn command(plume: &Path, agent: Agent) -> String {
    let path = plume.to_string_lossy().replace('\'', r"'\''");
    match agent {
        Agent::Claude => format!(
            "[ -z \"$PLUME_TERMINAL\" ] || '{path}' hook claude 2>/dev/null || true {MARKER}"
        ),
        Agent::Codex => format!("'{path}' hook codex 2>/dev/null || true {MARKER}"),
    }
}

/// hook 最多跑幾秒。
pub fn timeout(agent: Agent, event: &str) -> u64 {
    match (agent, event) {
        (Agent::Codex, "Interrupt" | "SessionEnd") => 3,
        _ => 10,
    }
}

fn is_ours(handler: &Value) -> bool {
    handler
        .get("command")
        .and_then(Value::as_str)
        .is_some_and(|c| c.trim_end().ends_with(MARKER))
}

/// 拿掉帶記號的 hook；變空的 matcher 組、事件、`hooks` 一併拿掉。回傳拿掉幾個。
pub fn uninstall(settings: &mut Value) -> usize {
    let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) else {
        return 0;
    };
    let mut removed = 0;
    for groups in hooks.values_mut() {
        let Some(groups) = groups.as_array_mut() else {
            continue;
        };
        for g in groups.iter_mut() {
            if let Some(list) = g.get_mut("hooks").and_then(Value::as_array_mut) {
                let before = list.len();
                list.retain(|h| !is_ours(h));
                removed += before - list.len();
            }
        }
        groups.retain(|g| {
            g.get("hooks")
                .and_then(Value::as_array)
                .is_none_or(|l| !l.is_empty())
        });
    }
    hooks.retain(|_, g| g.as_array().is_none_or(|a| !a.is_empty()));
    if hooks.is_empty()
        && let Some(obj) = settings.as_object_mut()
    {
        obj.remove("hooks");
    }
    removed
}

/// 裝上（先拿掉舊的，所以重複執行不會變多，plume 搬家後也會更新路徑）。回傳裝了幾個。
pub fn install(
    settings: &mut Value,
    agent: Agent,
    command: &str,
    events: &[&str],
) -> anyhow_lite::Result<usize> {
    uninstall(settings);
    let obj = settings
        .as_object_mut()
        .ok_or_else(|| anyhow_lite::Error("設定檔的最外層不是物件".into()))?;
    let hooks = obj
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()));
    let hooks = hooks
        .as_object_mut()
        .ok_or_else(|| anyhow_lite::Error("設定檔的 hooks 不是物件".into()))?;
    for ev in events {
        let groups = hooks
            .entry(ev.to_string())
            .or_insert_with(|| Value::Array(Vec::new()));
        let groups = groups
            .as_array_mut()
            .ok_or_else(|| anyhow_lite::Error(format!("設定檔的 hooks.{ev} 不是陣列")))?;
        groups.push(json!({
            "hooks": [{ "type": "command", "command": command, "timeout": timeout(agent, ev) }]
        }));
    }
    Ok(events.len())
}

/// 裝了幾個帶記號的 hook。
pub fn installed(settings: &Value) -> usize {
    settings
        .get("hooks")
        .and_then(Value::as_object)
        .map(|h| {
            h.values()
                .filter_map(Value::as_array)
                .flatten()
                .filter_map(|g| g.get("hooks").and_then(Value::as_array))
                .flatten()
                .filter(|h| is_ours(h))
                .count()
        })
        .unwrap_or(0)
}

/// 這個 crate 不依賴 anyhow：一個帶訊息的錯誤就夠了。
pub mod anyhow_lite {
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Error(pub String);

    impl std::fmt::Display for Error {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(&self.0)
        }
    }

    impl std::error::Error for Error {}

    impl From<std::io::Error> for Error {
        fn from(e: std::io::Error) -> Self {
            Error(e.to_string())
        }
    }

    pub type Result<T> = std::result::Result<T, Error>;
}

use anyhow_lite::{Error, Result};

/// 代理的設定位置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// 放 hook 的檔案。
    pub hooks: PathBuf,
    /// 技能文件。
    pub skill: PathBuf,
}

impl Paths {
    /// `home` 是使用者的家目錄；`env` 查環境變數（測試時換掉）。
    pub fn of(agent: Agent, home: &Path, env: impl Fn(&str) -> Option<String>) -> Self {
        let dir = |var: &str, default: &str| {
            env(var)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(default))
        };
        match agent {
            Agent::Claude => {
                let d = dir("CLAUDE_CONFIG_DIR", ".claude");
                Self {
                    hooks: d.join("settings.json"),
                    skill: d.join("skills/plume/SKILL.md"),
                }
            }
            Agent::Codex => {
                let d = dir("CODEX_HOME", ".codex");
                Self {
                    hooks: d.join("hooks.json"),
                    skill: d.join("skills/plume/SKILL.md"),
                }
            }
        }
    }
}

/// 做了什麼（給命令列印出來）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub hooks_file: PathBuf,
    /// 裝上（或拿掉）的 hook 數。
    pub hooks: usize,
    pub backup: Option<PathBuf>,
    pub skill: Option<PathBuf>,
}

fn read_json(path: &Path) -> Result<Option<Value>> {
    match std::fs::read(path) {
        Ok(b) if b.iter().all(u8::is_ascii_whitespace) => Ok(Some(json!({}))),
        Ok(b) => serde_json::from_slice(&b).map(Some).map_err(|e| {
            Error(format!(
                "{} 不是合法的 JSON（沒有改動它）：{e}",
                path.display()
            ))
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error(format!("無法讀取 {}：{e}", path.display()))),
    }
}

/// 寫到暫存檔再改名；保留原檔的權限。
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("plume-tmp");
    std::fs::write(&tmp, bytes)?;
    if let Ok(meta) = std::fs::metadata(path) {
        std::fs::set_permissions(&tmp, meta.permissions())?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".before-plume");
    path.with_file_name(name)
}

/// 備份是「Plume 碰它之前」的樣子：檔案裡已經有 plume 的 hook、備份也在時不覆蓋，
/// 不然重裝或拿掉一次，備份就變成有 hook 的那一份了。
fn back_up(path: &Path, current: &Value) -> Result<PathBuf> {
    let b = backup_path(path);
    if installed(current) == 0 || !b.exists() {
        std::fs::copy(path, &b)?;
    }
    Ok(b)
}

fn to_text(v: &Value) -> String {
    let mut s = serde_json::to_string_pretty(v).unwrap_or_default();
    s.push('\n');
    s
}

/// 裝上 hook 與技能。`dry_run` 時只回報會做什麼、印出新的設定。
pub fn install_files(
    agent: Agent,
    paths: &Paths,
    plume: &Path,
    dry_run: bool,
) -> Result<(Outcome, String)> {
    let original = read_json(&paths.hooks)?;
    let mut settings = original.clone().unwrap_or_else(|| json!({}));
    let n = install(&mut settings, agent, &command(plume, agent), events(agent))?;
    let text = to_text(&settings);
    let mut backup = None;
    if !dry_run {
        if let Some(before) = &original {
            backup = Some(back_up(&paths.hooks, before)?);
        }
        write_atomic(&paths.hooks, text.as_bytes())?;
        write_atomic(&paths.skill, skill(agent).as_bytes())?;
    }
    Ok((
        Outcome {
            hooks_file: paths.hooks.clone(),
            hooks: n,
            backup,
            skill: Some(paths.skill.clone()),
        },
        text,
    ))
}

/// 拿掉 hook 與技能（只拿掉 plume 裝的）。
pub fn uninstall_files(paths: &Paths, dry_run: bool) -> Result<Outcome> {
    let mut removed = 0;
    let mut backup = None;
    if let Some(mut settings) = read_json(&paths.hooks)? {
        let before = settings.clone();
        removed = uninstall(&mut settings);
        if removed > 0 && !dry_run {
            backup = Some(back_up(&paths.hooks, &before)?);
            write_atomic(&paths.hooks, to_text(&settings).as_bytes())?;
        }
    }
    let ours = std::fs::read_to_string(&paths.skill).is_ok_and(|s| s.contains(SKILL_MARKER));
    if ours && !dry_run {
        std::fs::remove_file(&paths.skill)?;
        if let Some(dir) = paths.skill.parent() {
            let _ = std::fs::remove_dir(dir);
        }
    }
    Ok(Outcome {
        hooks_file: paths.hooks.clone(),
        hooks: removed,
        backup,
        skill: ours.then(|| paths.skill.clone()),
    })
}

/// 目前裝了幾個 plume 的 hook、技能在不在。
pub fn status_files(paths: &Paths) -> Result<(usize, bool)> {
    let n = read_json(&paths.hooks)?.as_ref().map_or(0, installed);
    let skill = std::fs::read_to_string(&paths.skill).is_ok_and(|s| s.contains(SKILL_MARKER));
    Ok((n, skill))
}

/// 設定介面看的狀態。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// 裝了幾個 plume 的 hook。
    pub hooks: usize,
    pub skill: bool,
    /// 每個事件都有 hook，而且都指向這個 plume（plume 搬家、換成 App 之後要重新裝）。
    pub current: bool,
}

/// 現在的狀態；`plume` 是這個 plume 的路徑。
pub fn status(paths: &Paths, agent: Agent, plume: &Path) -> Result<Status> {
    let settings = read_json(&paths.hooks)?;
    let hooks = settings.as_ref().map_or(0, installed);
    let want = command(plume, agent);
    let current = hooks == events(agent).len()
        && settings.as_ref().is_some_and(|s| {
            s.get("hooks")
                .and_then(Value::as_object)
                .into_iter()
                .flat_map(|h| h.values())
                .filter_map(Value::as_array)
                .flatten()
                .filter_map(|g| g.get("hooks").and_then(Value::as_array))
                .flatten()
                .filter(|h| is_ours(h))
                .all(|h| h.get("command").and_then(Value::as_str) == Some(want.as_str()))
        });
    let skill = std::fs::read_to_string(&paths.skill).is_ok_and(|s| s.contains(SKILL_MARKER));
    Ok(Status {
        hooks,
        skill,
        current,
    })
}

/// 技能文件：告訴代理它在 Plume 裡、可以用哪些命令。
pub fn skill(agent: Agent) -> String {
    let who = match agent {
        Agent::Claude => "Claude Code",
        Agent::Codex => "Codex",
    };
    format!(
        "---
name: plume
description: Use when running inside a Plume terminal (the PLUME_TERMINAL environment variable is set) to look at, start, wait for or report on terminals and other agents through the `plume` command.
---
{SKILL_MARKER}

# Plume

You ({who}) are running in a terminal of Plume, a terminal workbench for coding agents. `PLUME_TERMINAL` is your terminal's ID. Your state (working, waiting for permission, done) already reaches Plume through hooks; you do not need to report it yourself.

Use the `plume` command when the user asks you to coordinate with other terminals:

```sh
plume ls --json                          # every terminal: program, size, agent state, activity
plume capture ID --json                  # the text on another terminal's screen (--all adds scrollback)
plume spawn --cwd DIR -- PROGRAM ARGS    # open a new terminal; prints its ID
plume send ID --enter \"TEXT\"             # type into a terminal
plume wait ID --until done,blocked --timeout 600   # wait for an agent to stop
plume wait ID --text \"PATTERN\" --timeout 60       # wait for text to appear
plume report --activity \"TEXT\" --plan 3/7          # tell the user what you are doing (optional)
```

Rules:
- Never type into a terminal that is waiting for the user's permission, and never answer another agent's permission prompt.
- Ask before sending input to a terminal the user did not mention.
- Exit codes: 0 ok, 2 usage error, 3 Plume is not running, 4 no such terminal, 124 timed out.
"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plume() -> PathBuf {
        PathBuf::from("/Applications/Plume's.app/Contents/MacOS/plume")
    }

    #[test]
    fn commands_are_quoted_and_claude_is_guarded() {
        let c = command(&plume(), Agent::Claude);
        assert_eq!(
            c,
            r#"[ -z "$PLUME_TERMINAL" ] || '/Applications/Plume'\''s.app/Contents/MacOS/plume' hook claude 2>/dev/null || true #plume-hook"#
        );
        // Codex 在背景服務裡跑 hook：環境和終端無關，不看 PLUME_TERMINAL。
        assert_eq!(
            command(&plume(), Agent::Codex),
            r#"'/Applications/Plume'\''s.app/Contents/MacOS/plume' hook codex 2>/dev/null || true #plume-hook"#
        );
        let mut s = json!({});
        install(&mut s, Agent::Codex, "x #plume-hook", events(Agent::Codex)).unwrap();
        assert_eq!(s["hooks"]["Stop"][0]["hooks"][0]["timeout"], 10);
        assert_eq!(s["hooks"]["Interrupt"][0]["hooks"][0]["timeout"], 3);
        assert_eq!(s["hooks"]["SessionEnd"][0]["hooks"][0]["timeout"], 3);
    }

    #[test]
    fn install_keeps_the_users_hooks_and_is_idempotent() {
        let mut s = json!({
            "model": "opus",
            "hooks": {
                "PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "~/guard.sh"}]}]
            }
        });
        let cmd = command(&plume(), Agent::Claude);
        assert_eq!(
            install(&mut s, Agent::Claude, &cmd, events(Agent::Claude)).unwrap(),
            13
        );
        assert_eq!(installed(&s), 13);
        // 使用者的 hook 在前面、原封不動；我們的加在後面。
        assert_eq!(
            s["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
            "~/guard.sh"
        );
        assert_eq!(s["hooks"]["PreToolUse"][1]["hooks"][0]["command"], cmd);
        assert!(s["hooks"]["PreToolUse"][1].get("matcher").is_none());
        // 再裝一次（例如 plume 搬家了）：不會變多，路徑更新。
        let moved = command(Path::new("/opt/plume"), Agent::Claude);
        install(&mut s, Agent::Claude, &moved, events(Agent::Claude)).unwrap();
        assert_eq!(installed(&s), 13);
        assert_eq!(s["hooks"]["Stop"].as_array().unwrap().len(), 1);
        assert_eq!(s["hooks"]["Stop"][0]["hooks"][0]["command"], moved);
        // 卸載：只剩使用者原本的東西。
        assert_eq!(uninstall(&mut s), 13);
        assert_eq!(
            s,
            json!({
                "model": "opus",
                "hooks": {
                    "PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "~/guard.sh"}]}]
                }
            })
        );
        let mut empty = json!({"model": "x"});
        install(&mut empty, Agent::Codex, &cmd, events(Agent::Codex)).unwrap();
        uninstall(&mut empty);
        assert_eq!(empty, json!({"model": "x"}));
    }

    #[test]
    fn refuses_settings_it_cannot_understand() {
        let cmd = command(&plume(), Agent::Claude);
        assert!(install(&mut json!([]), Agent::Claude, &cmd, &["Stop"]).is_err());
        assert!(install(&mut json!({"hooks": []}), Agent::Claude, &cmd, &["Stop"]).is_err());
        assert!(
            install(
                &mut json!({"hooks": {"Stop": {}}}),
                Agent::Claude,
                &cmd,
                &["Stop"]
            )
            .is_err()
        );
    }

    #[test]
    fn paths_follow_the_agents_env_vars() {
        let home = Path::new("/h");
        let none = |_: &str| None;
        assert_eq!(
            Paths::of(Agent::Claude, home, none).hooks,
            PathBuf::from("/h/.claude/settings.json")
        );
        assert_eq!(
            Paths::of(Agent::Codex, home, |k| (k == "CODEX_HOME")
                .then(|| "/c".to_string())),
            Paths {
                hooks: PathBuf::from("/c/hooks.json"),
                skill: PathBuf::from("/c/skills/plume/SKILL.md")
            }
        );
    }

    #[test]
    fn files_round_trip_with_backup() {
        let dir = std::env::temp_dir().join(format!("plume-integrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let paths = Paths::of(Agent::Codex, &dir, |_| None);
        // 沒有設定檔：建一個。Codex 的 hooks.json 最外層只能有 hooks（與 description）。
        let (o, _) = install_files(Agent::Codex, &paths, &plume(), false).unwrap();
        assert_eq!((o.hooks, o.backup.is_none()), (8, true));
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(&paths.hooks).unwrap()).unwrap();
        assert_eq!(v.as_object().unwrap().keys().collect::<Vec<_>>(), ["hooks"]);
        assert_eq!(status_files(&paths).unwrap(), (8, true));
        let st = status(&paths, Agent::Codex, &plume()).unwrap();
        assert_eq!((st.hooks, st.skill, st.current), (8, true, true));
        // 換成 App 裡的 plume：hook 還指向舊的，要更新。
        let app = PathBuf::from("/Applications/Plume.app/Contents/MacOS/plume");
        assert!(!status(&paths, Agent::Codex, &app).unwrap().current);
        assert!(status(&paths, Agent::Claude, &plume()).is_ok_and(|s| !s.current));
        assert!(
            std::fs::read_to_string(&paths.skill)
                .unwrap()
                .starts_with("---\nname: plume\n")
        );
        // 看不懂的設定檔：拒絕，不覆蓋。
        std::fs::write(&paths.hooks, "{ not json").unwrap();
        assert!(install_files(Agent::Codex, &paths, &plume(), false).is_err());
        assert_eq!(std::fs::read_to_string(&paths.hooks).unwrap(), "{ not json");
        std::fs::write(&paths.hooks, "{\"description\": \"mine\"}").unwrap();
        let (o, _) = install_files(Agent::Codex, &paths, &plume(), false).unwrap();
        assert_eq!(
            std::fs::read_to_string(o.backup.unwrap()).unwrap(),
            "{\"description\": \"mine\"}"
        );
        // 再裝一次（更新 hook）：備份還是 Plume 碰它之前的樣子。
        let (o, _) = install_files(Agent::Codex, &paths, &app, false).unwrap();
        assert_eq!(
            std::fs::read_to_string(o.backup.unwrap()).unwrap(),
            "{\"description\": \"mine\"}"
        );
        // 試跑不動檔案。
        let before = std::fs::read_to_string(&paths.hooks).unwrap();
        assert_eq!(uninstall_files(&paths, true).unwrap().hooks, 8);
        assert_eq!(std::fs::read_to_string(&paths.hooks).unwrap(), before);
        let o = uninstall_files(&paths, false).unwrap();
        assert_eq!((o.hooks, o.skill.is_some()), (8, true));
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(&paths.hooks).unwrap()).unwrap();
        assert_eq!(v, json!({"description": "mine"}));
        assert!(!paths.skill.exists());
        assert_eq!(status_files(&paths).unwrap(), (0, false));
        assert!(!status(&paths, Agent::Codex, &plume()).unwrap().current);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
