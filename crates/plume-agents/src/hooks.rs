//! 代理的 hook 載荷 → 上報。
//!
//! `plume integrate` 把同一個命令（`plume hook claude` / `plume hook codex`）掛到每個事件上；
//! 事件名在載荷的 `hook_event_name` 裡。Claude Code 與 Codex 的事件名與欄位幾乎相同
//! （`PreToolUse`、`PermissionRequest`、`Stop`、`Interrupt` …），差異在這裡處理。
//!
//! | 事件 | 狀態 |
//! |---|---|
//! | `SessionStart`（startup、resume、clear） | 空閒 |
//! | `UserPromptSubmit`、`PreToolUse`、`PostToolUse`、`SubagentStart` … | 執行中 |
//! | `PermissionRequest`、`Notification`（permission_prompt） | 等你 · 權限 |
//! | `PreToolUse`、`PermissionRequest`（AskUserQuestion）、`Notification`（elicitation、agent_needs_input） | 等你 · 提問 |
//! | `Stop` | 已完成 |
//! | `StopFailure` | 出錯 |
//! | `Interrupt`（Esc、拒絕） | 空閒（拒絕即停：不繼續被拒絕的操作） |
//! | `SessionEnd` | 代理結束 |
//!
//! hook 只觀察，永遠不替使用者做決定：`plume hook` 不輸出任何東西。

use plume_i18n::t;
use serde_json::Value;

use crate::{AgentState, Ask, BlockReason, Progress, Report, Step, Waits};

/// 支援的代理。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Codex,
}

impl Agent {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "claude" | "claude-code" => Some(Self::Claude),
            "codex" => Some(Self::Codex),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }
}

fn s<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// 把一個 hook 載荷轉成上報。認不得的事件仍然回報代理的名字與會話（代理還在）。
pub fn report(agent: Agent, input: &Value) -> Report {
    let mut r = Report {
        agent: Some(agent.name().into()),
        agent_session: s(input, "session_id").map(str::to_owned),
        origin: s(input, "agent_id")
            .filter(|a| !a.is_empty())
            .map(str::to_owned),
        ..Report::default()
    };
    let event = s(input, "hook_event_name").unwrap_or_default();
    let tool = s(input, "tool_name").unwrap_or_default();
    let tool_input = input.get("tool_input").unwrap_or(&Value::Null);
    let cwd = s(input, "cwd");
    r.cwd = cwd.map(str::to_owned);
    if event == "SessionStart" || event == "UserPromptSubmit" {
        r.branch = cwd.and_then(|c| crate::git_branch(std::path::Path::new(c)));
    }
    match event {
        "SessionStart" => {
            if s(input, "source") != Some("compact") {
                r.state = Some(AgentState::Idle);
            }
        }
        "UserPromptSubmit" => {
            r.state = Some(AgentState::Working);
            r.activity = Some(t!("a-new-prompt"));
            r.prompt = s(input, "prompt")
                .map(prompt_ends)
                .filter(|p| !p.is_empty());
        }
        "PreToolUse" => {
            if is_question_tool(tool) {
                r.state = Some(AgentState::Blocked);
                r.reason = Some(BlockReason::Question);
                r.detail = Some(question(tool_input).unwrap_or_else(|| t!("reason-question")));
                r.waits = Some(Waits::Opens);
            } else {
                r.state = Some(AgentState::Working);
                r.activity = Some(activity(tool, tool_input, cwd));
                r.waits = Some(Waits::Keeps);
            }
            r.plan = plan(tool_input);
        }
        "PermissionRequest" => {
            r.state = Some(AgentState::Blocked);
            r.waits = Some(Waits::Opens);
            // Claude Code 2.1 在 AskUserQuestion 的 PreToolUse 之後也送 PermissionRequest：
            // 那還是一個問題（選項是答案，不是允許／拒絕），不要蓋成權限請求。
            if is_question_tool(tool) {
                r.reason = Some(BlockReason::Question);
                r.detail = Some(question(tool_input).unwrap_or_else(|| t!("reason-question")));
            } else {
                r.reason = Some(BlockReason::Permission);
                r.detail = Some(request(tool, tool_input, cwd));
                r.ask = ask(tool, tool_input);
            }
        }
        "PostToolUse" => {
            r.state = Some(AgentState::Working);
            r.step = Some(Step::Ok);
            r.tests = input.get("tool_response").and_then(tests_in);
            r.waits = Some(finishes(tool, tool_input, cwd));
        }
        "PostToolUseFailure" => {
            if input.get("is_interrupt").and_then(Value::as_bool) != Some(true) {
                r.state = Some(AgentState::Working);
                r.step = Some(Step::Failed);
                r.waits = Some(finishes(tool, tool_input, cwd));
            }
        }
        // 一批工具都做完了、又去問模型了：這個代理沒有在等的了。
        "PostToolBatch" | "PreModelRequest" | "PostModelRequest" => {
            r.state = Some(AgentState::Working);
            r.waits = Some(Waits::Clears);
        }
        "SubagentStart" => {
            r.state = Some(AgentState::Working);
            r.waits = Some(Waits::Keeps);
            r.activity = Some(match s(input, "agent_type") {
                Some(t) if !t.is_empty() => t!("a-subagent-type", kind = t),
                _ => t!("a-subagent"),
            });
        }
        "SubagentStop" => {
            r.state = Some(AgentState::Working);
            r.waits = Some(Waits::Clears);
        }
        "PreCompact" => {
            r.state = Some(AgentState::Working);
            r.waits = Some(Waits::Keeps);
            r.activity = Some(t!("a-compact"));
        }
        "Notification" => match s(input, "notification_type").unwrap_or_default() {
            "permission_prompt" => {
                r.state = Some(AgentState::Blocked);
                r.reason = Some(BlockReason::Permission);
                r.waits = Some(Waits::Keeps);
            }
            "elicitation_dialog" | "elicitation_url_dialog" | "agent_needs_input" => {
                r.state = Some(AgentState::Blocked);
                r.reason = Some(BlockReason::Question);
                r.detail = s(input, "message").map(clip);
                r.waits = Some(Waits::Keeps);
            }
            "idle_prompt" => r.state = Some(AgentState::Idle),
            _ => {}
        },
        "Stop" => {
            r.state = Some(AgentState::Done);
            r.waits = Some(Waits::Clears);
            r.message = s(input, "last_assistant_message")
                .map(clip_message)
                .filter(|m| !m.is_empty());
        }
        "StopFailure" => {
            r.state = Some(AgentState::Errored);
            r.waits = Some(Waits::Clears);
            r.detail = s(input, "error").map(clip);
        }
        "Interrupt" => {
            r.state = Some(AgentState::Idle);
            r.detail = Some(match s(input, "reason") {
                Some("permission_denied") => t!("a-denied"),
                _ => t!("a-interrupted"),
            });
        }
        "SessionEnd" => r.ended = true,
        _ => {}
    }
    r
}

/// 做完的這個工具呼叫，它的請求（有的話）長什麼樣：和 [`report`] 在請求時寫的一樣。
fn finishes(tool: &str, input: &Value, cwd: Option<&str>) -> Waits {
    if is_question_tool(tool) {
        return Waits::Finishes {
            detail: Some(question(input).unwrap_or_else(|| t!("reason-question"))),
            ask: None,
        };
    }
    Waits::Finishes {
        detail: Some(request(tool, input, cwd)),
        ask: ask(tool, input),
    }
}

/// 指示的頭三行與尾三行（非空白行，各截到 80 個字元）：夠用來在畫面上認出它。
fn prompt_ends(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let mut keep: Vec<&str> = lines.iter().take(3).copied().collect();
    for l in lines.iter().skip(3.max(lines.len().saturating_sub(3))) {
        keep.push(l);
    }
    keep.iter()
        .map(|l| l.chars().take(80).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_question_tool(tool: &str) -> bool {
    matches!(tool, "AskUserQuestion" | "request_user_input")
}

/// 截成一行、最多 80 個字。
/// 最後的回覆最多留這麼多字元（交接單上的結果）。
pub const MAX_MESSAGE: usize = 8000;

fn clip_message(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(MAX_MESSAGE) {
        Some((i, _)) => format!("{}…", &text[..i]),
        None => text.to_owned(),
    }
}

fn clip(text: &str) -> String {
    let line = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    let mut out: String = line.chars().take(80).collect();
    if line.chars().count() > 80 || text.trim().lines().count() > 1 {
        out.push('…');
    }
    out
}

/// 路徑相對於工作目錄（在它底下時）。
fn short_path(path: &str, cwd: Option<&str>) -> String {
    if let Some(c) = cwd
        && let Some(rest) = path.strip_prefix(c)
        && let Some(rest) = rest.strip_prefix('/')
    {
        return rest.to_owned();
    }
    path.rsplit('/').next().unwrap_or(path).to_owned()
}

fn file_of(input: &Value) -> Option<&str> {
    s(input, "file_path")
        .or_else(|| s(input, "path"))
        .or_else(|| s(input, "notebook_path"))
}

fn command_of(input: &Value) -> Option<String> {
    match input.get("command") {
        Some(Value::String(c)) => Some(c.clone()),
        // Codex 的 shell 工具：["bash", "-lc", "cargo test"]。
        Some(Value::Array(parts)) => {
            let parts: Vec<&str> = parts.iter().filter_map(Value::as_str).collect();
            Some(match parts.as_slice() {
                [_, "-lc" | "-c", cmd] => (*cmd).to_owned(),
                _ => parts.join(" "),
            })
        }
        _ => None,
    }
}

/// 活動文字：「正在執行 cargo test」「正在編輯 src/auth.rs」。
fn activity(tool: &str, input: &Value, cwd: Option<&str>) -> String {
    let file = || {
        file_of(input)
            .map(|p| short_path(p, cwd))
            .unwrap_or_default()
    };
    match tool {
        "Bash" | "shell" | "local_shell" | "exec_command" => match command_of(input) {
            Some(c) => t!("a-running", what = clip(&c)),
            None => t!("a-running-command"),
        },
        "Edit" | "MultiEdit" | "NotebookEdit" => t!("a-editing", what = file()),
        "Write" => t!("a-writing", what = file()),
        "apply_patch" => t!("a-patching"),
        "Read" => t!("a-reading", what = file()),
        "Grep" => t!(
            "a-searching",
            what = s(input, "pattern").map(clip).unwrap_or_default()
        ),
        "Glob" => t!(
            "a-finding",
            what = s(input, "pattern").map(clip).unwrap_or_default()
        ),
        "WebFetch" => t!("a-web-fetch"),
        "WebSearch" => t!(
            "a-web-search",
            what = s(input, "query").map(clip).unwrap_or_default()
        ),
        "Task" | "Agent" => match s(input, "description") {
            Some(d) => t!("a-subagent-what", what = clip(d)),
            None => t!("a-subagent"),
        },
        "TodoWrite" | "update_plan" => t!("a-plan"),
        t if t.starts_with("mcp__") => {
            let mut parts = t.splitn(3, "__").skip(1);
            match (parts.next(), parts.next()) {
                (Some(server), Some(name)) => t!("a-using", what = format!("{server} · {name}")),
                _ => t!("a-using", what = t),
            }
        }
        "" => t!("state-running"),
        t => t!("a-using", what = t),
    }
    .trim_end()
    .to_owned()
}

/// 權限請求的內容：「Bash · cargo test」「Edit · src/auth.rs」。
fn request(tool: &str, input: &Value, cwd: Option<&str>) -> String {
    let what = if let Some(c) = command_of(input) {
        clip(&c)
    } else if let Some(f) = file_of(input) {
        short_path(f, cwd)
    } else if tool == "ExitPlanMode" {
        return t!("a-approve-plan");
    } else if let Some(u) = s(input, "url") {
        clip(u)
    } else {
        String::new()
    };
    let tool = if tool.is_empty() {
        t!("a-tool")
    } else {
        tool.to_owned()
    };
    if what.is_empty() {
        tool
    } else {
        format!("{tool} · {what}")
    }
}

/// 請求的全文：命令、或檔案的完整路徑。其他工具（計劃、網頁、MCP）的對話框長什麼樣說不準，
/// 核對不了，就不給：那些只能到終端裡回答。
fn ask(tool: &str, input: &Value) -> Option<Ask> {
    match tool {
        "Bash" | "shell" | "local_shell" | "exec_command" => {
            command_of(input).as_deref().and_then(Ask::command)
        }
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => file_of(input).and_then(Ask::file),
        _ => None,
    }
}

fn question(input: &Value) -> Option<String> {
    let q = input
        .get("questions")
        .and_then(|q| q.get(0))
        .and_then(|q| s(q, "question"))
        .or_else(|| s(input, "question"))?;
    Some(clip(q))
}

/// TodoWrite（`todos`）或 Codex 的 update_plan（`plan`）：完成幾項 / 共幾項。
fn plan(input: &Value) -> Option<Progress> {
    let items = input
        .get("todos")
        .or_else(|| input.get("plan"))?
        .as_array()?;
    if items.is_empty() {
        return None;
    }
    let done = items
        .iter()
        .filter(|i| s(i, "status") == Some("completed"))
        .count();
    Some(Progress {
        done: done as u32,
        total: items.len() as u32,
    })
}

fn tests_in(response: &Value) -> Option<Progress> {
    let text = match response {
        Value::String(t) => t.clone(),
        Value::Object(_) => ["stdout", "stderr", "output"]
            .iter()
            .filter_map(|k| s(response, k))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => return None,
    };
    test_summary(&text)
}

/// 從常見測試工具的摘要行數出「通過 / 總數」：cargo test、pytest、jest、vitest、go test。
/// 同一次輸出有多個摘要（cargo 每個測試目標一行）時加總。
pub fn test_summary(text: &str) -> Option<Progress> {
    let mut passed = 0u32;
    let mut failed = 0u32;
    let mut found = false;
    let num_before = |line: &str, word: &str| -> Option<u32> {
        let i = line.find(word)?;
        let head = line[..i].trim_end();
        let digits: String = head
            .chars()
            .rev()
            .take_while(char::is_ascii_digit)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        digits.parse().ok()
    };
    let mut go_pass = 0u32;
    let mut go_fail = 0u32;
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("test result: ") {
            // cargo：test result: ok. 12 passed; 1 failed; 0 ignored; …
            passed += num_before(rest, " passed").unwrap_or(0);
            failed += num_before(rest, " failed").unwrap_or(0);
            found = true;
        } else if line.starts_with("Tests:") || line.starts_with("Tests ") {
            // jest：Tests:  1 failed, 12 passed, 13 total；vitest：Tests  1 failed | 12 passed (13)
            let p = num_before(line, " passed");
            let f = num_before(line, " failed");
            if p.is_some() || f.is_some() {
                passed += p.unwrap_or(0);
                failed += f.unwrap_or(0);
                found = true;
            }
        } else if line.starts_with('=')
            && (line.contains(" passed") || line.contains(" failed"))
            && line.contains(" in ")
        {
            // pytest：===== 1 failed, 12 passed in 0.50s =====
            passed += num_before(line, " passed").unwrap_or(0);
            failed +=
                num_before(line, " failed").unwrap_or(0) + num_before(line, " error").unwrap_or(0);
            found = true;
        } else if line.starts_with("--- PASS") {
            go_pass += 1;
        } else if line.starts_with("--- FAIL") {
            go_fail += 1;
        }
    }
    if !found && go_pass + go_fail > 0 {
        passed = go_pass;
        failed = go_fail;
        found = true;
    }
    found.then_some(Progress {
        done: passed,
        total: passed + failed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn claude(v: Value) -> Report {
        report(Agent::Claude, &v)
    }

    #[test]
    fn a_turn_in_claude_code() {
        let base = json!({"session_id": "s1", "cwd": "/w/app"});
        let ev = |name: &str, extra: Value| {
            let mut v = base.clone();
            v["hook_event_name"] = name.into();
            for (k, x) in extra.as_object().unwrap() {
                v[k] = x.clone();
            }
            claude(v)
        };
        let r = ev("SessionStart", json!({"source": "startup"}));
        assert_eq!(
            (r.state, r.agent.as_deref(), r.agent_session.as_deref()),
            (Some(AgentState::Idle), Some("claude"), Some("s1"))
        );
        assert_eq!(ev("SessionStart", json!({"source": "compact"})).state, None);
        assert_eq!(
            ev("UserPromptSubmit", json!({"prompt": "fix it"})).state,
            Some(AgentState::Working)
        );

        let r = ev(
            "PreToolUse",
            json!({"tool_name": "Bash", "tool_input": {"command": "cargo test -p auth\n# more"}}),
        );
        assert_eq!(r.activity.as_deref(), Some("正在執行 cargo test -p auth…"));
        let r = ev(
            "PreToolUse",
            json!({"tool_name": "Edit", "tool_input": {"file_path": "/w/app/src/auth/session.ts"}}),
        );
        assert_eq!(r.activity.as_deref(), Some("正在編輯 src/auth/session.ts"));
        let r = ev(
            "PreToolUse",
            json!({"tool_name": "mcp__github__create_issue", "tool_input": {}}),
        );
        assert_eq!(
            r.activity.as_deref(),
            Some("正在使用 github · create_issue")
        );
        let r = ev(
            "PreToolUse",
            json!({"tool_name": "TodoWrite", "tool_input": {"todos": [
            {"content": "a", "status": "completed", "activeForm": "A"},
            {"content": "b", "status": "in_progress", "activeForm": "B"},
            {"content": "c", "status": "pending", "activeForm": "C"}]}}),
        );
        assert_eq!(r.plan, Some(Progress { done: 1, total: 3 }));

        let r = ev(
            "PermissionRequest",
            json!({"tool_name": "Bash", "tool_input": {"command": "rm -rf build"}}),
        );
        assert_eq!(
            (r.state, r.reason, r.detail.as_deref()),
            (
                Some(AgentState::Blocked),
                Some(BlockReason::Permission),
                Some("Bash · rm -rf build")
            )
        );
        let r = ev(
            "PermissionRequest",
            json!({"tool_name": "Write", "tool_input": {"file_path": "/elsewhere/x.md"}}),
        );
        assert_eq!(r.detail.as_deref(), Some("Write · x.md"));
        let r = ev(
            "PermissionRequest",
            json!({"tool_name": "ExitPlanMode", "tool_input": {"plan": "…"}}),
        );
        assert_eq!(r.detail.as_deref(), Some("批准計劃"));
        let r = ev(
            "PermissionRequest",
            json!({"tool_name": "AskUserQuestion", "tool_input": {"questions": [{"question": "Red or blue?", "options": []}]}}),
        );
        assert_eq!(
            (r.state, r.reason, r.detail.as_deref()),
            (
                Some(AgentState::Blocked),
                Some(BlockReason::Question),
                Some("Red or blue?")
            )
        );

        let r = ev(
            "PreToolUse",
            json!({"tool_name": "AskUserQuestion", "tool_input": {"questions": [{"question": "要用哪個資料庫？", "options": []}]}}),
        );
        assert_eq!(
            (r.state, r.reason, r.detail.as_deref()),
            (
                Some(AgentState::Blocked),
                Some(BlockReason::Question),
                Some("要用哪個資料庫？")
            )
        );

        let r = ev(
            "PostToolUse",
            json!({"tool_name": "Bash", "tool_response": {"stdout": "test result: ok. 12 passed; 0 failed; 0 ignored\ntest result: FAILED. 3 passed; 2 failed; 0 ignored", "stderr": ""}}),
        );
        assert_eq!(
            (r.step, r.tests),
            (
                Some(Step::Ok),
                Some(Progress {
                    done: 15,
                    total: 17
                })
            )
        );
        assert_eq!(
            ev("PostToolUseFailure", json!({"error": "x"})).step,
            Some(Step::Failed)
        );
        assert_eq!(
            ev(
                "PostToolUseFailure",
                json!({"error": "x", "is_interrupt": true})
            )
            .step,
            None
        );

        assert_eq!(ev("Notification", json!({"notification_type": "permission_prompt", "message": "Claude needs your permission to use Bash"})).state, Some(AgentState::Blocked));
        assert_eq!(
            ev("Notification", json!({"notification_type": "idle_prompt"})).state,
            Some(AgentState::Idle)
        );
        assert_eq!(
            ev("Notification", json!({"notification_type": "auth_success"})).state,
            None
        );
        assert_eq!(
            ev("Stop", json!({"stop_hook_active": false})).state,
            Some(AgentState::Done)
        );
        let r = ev(
            "StopFailure",
            json!({"error": "overloaded_error\nretry later"}),
        );
        assert_eq!(
            (r.state, r.detail.as_deref()),
            (Some(AgentState::Errored), Some("overloaded_error…"))
        );
        let r = ev(
            "Interrupt",
            json!({"source": "user", "reason": "permission_denied", "via": "terminal"}),
        );
        assert_eq!(
            (r.state, r.detail.as_deref()),
            (Some(AgentState::Idle), Some("拒絕了，等你的新指示"))
        );
        assert!(ev("SessionEnd", json!({"reason": "prompt_input_exit"})).ended);
        let r = ev("SomethingNew", json!({}));
        assert_eq!((r.state, r.agent.as_deref()), (None, Some("claude")));
    }

    #[test]
    fn codex_shell_commands_and_plans() {
        let r = report(
            Agent::Codex,
            &json!({
                "hook_event_name": "PreToolUse", "session_id": "019a-…", "cwd": "/w",
                "tool_name": "shell", "tool_input": {"command": ["bash", "-lc", "pnpm test auth"]}
            }),
        );
        assert_eq!(r.activity.as_deref(), Some("正在執行 pnpm test auth"));
        let r = report(
            Agent::Codex,
            &json!({
                "hook_event_name": "PreToolUse", "tool_name": "update_plan",
                "tool_input": {"plan": [{"step": "a", "status": "completed"}, {"step": "b", "status": "pending"}]}
            }),
        );
        assert_eq!(r.plan, Some(Progress { done: 1, total: 2 }));
        assert_eq!(
            report(Agent::Codex, &json!({"hook_event_name": "Stop"})).state,
            Some(AgentState::Done)
        );
        // 最後的回覆（交接的結果）：整段留著，只修掉頭尾空白、太長的截斷。
        let r = report(
            Agent::Codex,
            &json!({"hook_event_name": "Stop", "last_assistant_message": "  看過了。\n\n兩個問題：…\n"}),
        );
        assert_eq!(r.message.as_deref(), Some("看過了。\n\n兩個問題：…"));
        let long = "字".repeat(MAX_MESSAGE + 5);
        let r = report(
            Agent::Claude,
            &json!({"hook_event_name": "Stop", "last_assistant_message": long}),
        );
        assert_eq!(r.message.unwrap().chars().count(), MAX_MESSAGE + 1);
        let r = report(
            Agent::Claude,
            &json!({"hook_event_name": "Stop", "last_assistant_message": "  "}),
        );
        assert_eq!(r.message, None);
    }

    #[test]
    fn test_summaries() {
        let p = |t: &str| test_summary(t).map(|p| p.to_string());
        assert_eq!(
            p("Tests:       1 failed, 12 passed, 13 total").as_deref(),
            Some("12/13")
        );
        assert_eq!(
            p(" Tests  1 failed | 12 passed (13)").as_deref(),
            Some("12/13")
        );
        assert_eq!(
            p("========= 2 failed, 40 passed, 1 error in 3.21s =========").as_deref(),
            Some("40/43")
        );
        assert_eq!(p("==== 7 passed in 0.12s ====").as_deref(), Some("7/7"));
        assert_eq!(
            p("--- PASS: TestA (0.00s)\n--- FAIL: TestB (0.01s)\nFAIL").as_deref(),
            Some("1/2")
        );
        assert_eq!(p("Compiling foo\nFinished"), None);
    }

    #[test]
    fn prompts_keep_their_first_and_last_lines() {
        let long: String = (1..=10).map(|i| format!("第 {i} 行\n\n")).collect();
        let r = report(
            Agent::Codex,
            &json!({"hook_event_name": "UserPromptSubmit", "prompt": long}),
        );
        assert_eq!(
            r.prompt.as_deref(),
            Some("第 1 行\n第 2 行\n第 3 行\n第 8 行\n第 9 行\n第 10 行")
        );
        let short = report(
            Agent::Codex,
            &json!({"hook_event_name": "UserPromptSubmit", "prompt": "  只回答 OK  "}),
        );
        assert_eq!(short.prompt.as_deref(), Some("只回答 OK"));
        let blank = report(
            Agent::Codex,
            &json!({"hook_event_name": "UserPromptSubmit", "prompt": " \n "}),
        );
        assert_eq!(blank.prompt, None);
    }
}
