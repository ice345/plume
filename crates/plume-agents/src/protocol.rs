//! OSC 7501：程式自己上報狀態。
//!
//! ```text
//! ESC ] 7501 ; key=value ; key=value … BEL    （或以 ESC \ 結尾）
//! ```
//!
//! 值用百分比編碼（`%20`、`%3B`），其他位元組照 UTF-8。不認得的鍵忽略、認不得的值當作沒給，
//! 所以新版的程式對舊版的 Plume 不會出錯。
//!
//! | 鍵 | 值 |
//! |---|---|
//! | `state` | `idle` · `working` · `blocked` · `done` · `errored` |
//! | `reason` | `permission` · `question` · `login`（`state=blocked` 時） |
//! | `detail` | 在等什麼、出了什麼錯 |
//! | `agent` | 代理的名字 |
//! | `session` | 代理自己的會話 ID（接回用） |
//! | `activity` | 正在做的事 |
//! | `plan`、`tests` | `3/7` |
//! | `step` | `ok` · `failed`（完成一次工具呼叫） |
//! | `end` | 代理結束了（不需要值） |
//!
//! 什麼都沒給（`ESC ] 7501 BEL`）是心跳：只表示代理還活著。
//!
//! ```sh
//! printf '\033]7501;state=blocked;reason=question;detail=%s\007' "要用哪個資料庫？"
//! ```

use crate::{AgentState, BlockReason, Progress, Report, Step};

/// 解析 `ESC ] 7501 ;` 之後的資料。
pub fn parse(data: &[u8]) -> Report {
    let mut r = Report::default();
    for field in data.split(|&b| b == b';') {
        let (key, value) = match field.iter().position(|&b| b == b'=') {
            Some(i) => (&field[..i], decode(&field[i + 1..])),
            None => (field, String::new()),
        };
        let text = || (!value.is_empty()).then(|| value.clone());
        match key {
            b"state" => r.state = AgentState::parse(&value),
            b"reason" => r.reason = BlockReason::parse(&value),
            b"detail" => r.detail = text(),
            b"agent" => r.agent = text(),
            b"session" => r.agent_session = text(),
            b"activity" => r.activity = text(),
            b"branch" => r.branch = text(),
            b"cwd" => r.cwd = text(),
            b"plan" => r.plan = Progress::parse(&value),
            b"tests" => r.tests = Progress::parse(&value),
            b"step" => {
                r.step = Some(if value == "failed" || value == "fail" {
                    Step::Failed
                } else {
                    Step::Ok
                })
            }
            b"end" => r.ended = true,
            _ => {}
        }
    }
    r
}

/// 編成 OSC 7501 序列（含引導與結尾），給測試與想直接輸出的程式參考。
pub fn encode(r: &Report) -> String {
    let mut fields: Vec<String> = Vec::new();
    let mut put = |k: &str, v: &str| fields.push(format!("{k}={}", encode_value(v)));
    if let Some(s) = r.state {
        put("state", s.as_str());
    }
    if let Some(x) = r.reason {
        put("reason", x.as_str());
    }
    for (k, v) in [
        ("detail", &r.detail),
        ("agent", &r.agent),
        ("session", &r.agent_session),
        ("activity", &r.activity),
        ("branch", &r.branch),
        ("cwd", &r.cwd),
    ] {
        if let Some(v) = v {
            put(k, v);
        }
    }
    for (k, v) in [("plan", r.plan), ("tests", r.tests)] {
        if let Some(p) = v {
            put(k, &p.to_string());
        }
    }
    match r.step {
        Some(Step::Ok) => put("step", "ok"),
        Some(Step::Failed) => put("step", "failed"),
        None => {}
    }
    if r.ended {
        fields.push("end".into());
    }
    if fields.is_empty() {
        "\x1b]7501\x07".into()
    } else {
        format!("\x1b]7501;{}\x07", fields.join(";"))
    }
}

/// 百分比解碼；不完整的 `%` 照原樣保留，結果不是 UTF-8 時以替代字元顯示。
fn decode(v: &[u8]) -> String {
    let mut out = Vec::with_capacity(v.len());
    let mut i = 0;
    while i < v.len() {
        if v[i] == b'%'
            && i + 2 < v.len()
            && let (Some(h), Some(l)) = (hex(v[i + 1]), hex(v[i + 2]))
        {
            out.push(h << 4 | l);
            i += 3;
            continue;
        }
        out.push(v[i]);
        i += 1;
    }
    // 控制字元不該出現在顯示用的文字裡。
    String::from_utf8_lossy(&out)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// 只編碼會打斷序列或欄位的字元（`;`、`%`、`=`、控制字元）。
fn encode_value(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for c in v.chars() {
        if c == ';' || c == '%' || c == '=' || c.is_control() {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fields_and_ignores_the_unknown() {
        let r = parse("state=blocked;reason=permission;detail=Edit%20a.rs%3B%20b.rs;future=1;plan=3/7;tests=x;step=failed".as_bytes());
        assert_eq!(r.state, Some(AgentState::Blocked));
        assert_eq!(r.reason, Some(BlockReason::Permission));
        assert_eq!(r.detail.as_deref(), Some("Edit a.rs; b.rs"));
        assert_eq!(r.plan, Some(Progress { done: 3, total: 7 }));
        assert_eq!(r.tests, None);
        assert_eq!(r.step, Some(Step::Failed));
        assert!(parse(b"state=sleeping").state.is_none());
        assert!(parse(b"").is_empty());
        assert!(parse(b"end").ended);
    }

    #[test]
    fn utf8_and_broken_escapes() {
        let r = parse("detail=要用哪個資料庫？%E2%9C%93;activity=50%".as_bytes());
        assert_eq!(r.detail.as_deref(), Some("要用哪個資料庫？✓"));
        assert_eq!(r.activity.as_deref(), Some("50%"));
        assert_eq!(parse(b"detail=a%0Ab").detail.as_deref(), Some("a b"));
    }

    #[test]
    fn round_trips_through_the_sniffer() {
        let report = Report {
            state: Some(AgentState::Blocked),
            reason: Some(BlockReason::Question),
            detail: Some("x=1; 100% 確定？".into()),
            agent: Some("my-agent".into()),
            branch: Some("feat/auth".into()),
            plan: Some(Progress { done: 2, total: 5 }),
            step: Some(Step::Ok),
            ended: true,
            ..Report::default()
        };
        let seq = encode(&report);
        let mut out = Vec::new();
        crate::osc::Sniffer::default().feed(seq.as_bytes(), &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(parse(&out[0].data), report);
        assert_eq!(encode(&Report::default()), "\x1b]7501\x07");
    }
}
