//! Program Status Protocol（OSC 7501 的公開標準，0.4 版）：程式自己說它在做什麼。
//!
//! ```text
//! ESC ] 7501 ; key=value : key=value … ST
//! ESC ] 7501 ; ? ST                          問終端認得哪些狀態
//! ```
//!
//! 和 [`crate::protocol`]（Plume 早期自己的寫法，`;` 隔開、百分比編碼）的差別：
//!
//! - 一則上報**取代**那筆紀錄，不是補上去；`state` 一定要有，認不得就整則不理。
//! - `id` 是路徑（`build/lint`）：一個程式可以替底下的好幾件事各報一筆。側欄一個終端只有一行，
//!   所以寫最要緊的那一筆：等你 > 出錯 > 執行中 > 做完 > 空閒。
//! - `msg`、`title` 是 base64 的 UTF-8；解不開或含控制字元就整則不理。
//! - 程式結束或殼層回到提示列時，「執行中」「等你」的紀錄作廢，「做完」「出錯」留著。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{AgentState, BlockReason, Progress, Report, protocol};

/// 整個序列最長多長（標準規定）。
const MAX_BYTES: usize = 4096;
/// 一個終端最多記幾筆（不可信的輸出不能讓它一直長）。
const MAX_RECORDS: usize = 256;

/// 對 `?` 的回答：認得的狀態與「等你」的種類。
pub const CAPABILITIES: &str =
    "\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    state: AgentState,
    reason: Option<BlockReason>,
    progress: Option<u32>,
    app: Option<String>,
    title: Option<String>,
    msg: Option<String>,
    /// 第幾則上報：同樣要緊時寫最新的那筆。
    seq: u64,
}

/// 一個終端裡的程式報過的紀錄。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Board {
    /// `id` → 紀錄；程式自己那一筆的 `id` 是空字串。
    records: BTreeMap<String, Record>,
    seq: u64,
}

/// 聽到一則 OSC 7501 之後要做的事。
#[derive(Debug, PartialEq, Eq)]
pub enum Heard {
    Report(Box<Report>),
    /// 程式在問終端認得什麼：回答 [`CAPABILITIES`]。
    Query,
    /// 格式不對，不理。
    Nothing,
}

impl Board {
    /// `data` 是 `ESC ] 7501 ;` 之後的內容。
    pub fn hear(&mut self, data: &[u8]) -> Heard {
        if data.starts_with(b"?") {
            return Heard::Query;
        }
        if legacy(data) {
            return Heard::Report(Box::new(protocol::parse(data)));
        }
        if data.len() > MAX_BYTES || !self.apply(data) {
            return Heard::Nothing;
        }
        Heard::Report(Box::new(self.report()))
    }

    /// 回到提示列、或程式結束：沒有人在執行、也沒有人在等了。有變才回傳新的狀態。
    pub fn settle(&mut self) -> Option<Report> {
        let before = self.records.len();
        self.records
            .retain(|_, r| !matches!(r.state, AgentState::Working | AgentState::Blocked));
        (self.records.len() != before).then(|| self.report())
    }

    /// 終端重設（RIS）：全部忘掉。
    pub fn wipe(&mut self) -> Option<Report> {
        let had = !self.records.is_empty();
        self.records.clear();
        had.then(|| self.report())
    }

    fn apply(&mut self, data: &[u8]) -> bool {
        let Some(p) = Pairs::parse(data) else {
            return false;
        };
        let id = p.id.unwrap_or_default();
        if p.clear {
            if id.is_empty() {
                self.records.clear();
            } else {
                let below = format!("{id}/");
                self.records
                    .retain(|k, _| *k != id && !k.starts_with(&below));
            }
            return true;
        }
        let Some(state) = p.state else {
            return false;
        };
        if self.records.len() >= MAX_RECORDS && !self.records.contains_key(&id) {
            return false;
        }
        self.seq += 1;
        let busy = matches!(state, AgentState::Working | AgentState::Blocked);
        self.records.insert(
            id,
            Record {
                state,
                reason: p.kind.filter(|_| state == AgentState::Blocked),
                progress: p.progress.filter(|_| busy),
                app: p.app,
                title: p.title,
                msg: p.msg,
                seq: self.seq,
            },
        );
        true
    }

    /// 最要緊的那一筆，寫成 Plume 的上報。什麼都沒有了就是「結束」。
    fn report(&self) -> Report {
        let urgency = |s: AgentState| match s {
            AgentState::Blocked => 4,
            AgentState::Errored => 3,
            AgentState::Working => 2,
            AgentState::Done => 1,
            _ => 0,
        };
        let Some((id, r)) = self
            .records
            .iter()
            .max_by_key(|(_, r)| (urgency(r.state), r.seq))
        else {
            return Report {
                ended: true,
                ..Report::default()
            };
        };
        let text = r.msg.clone().or_else(|| r.title.clone());
        Report {
            state: Some(r.state),
            reason: r.reason,
            agent: self.app_of(id),
            activity: text.clone().filter(|_| r.state == AgentState::Working),
            message: r.msg.clone().filter(|_| r.state == AgentState::Done),
            detail: text.filter(|_| r.state != AgentState::Working),
            plan: r.progress.map(|p| Progress {
                done: p,
                total: 100,
            }),
            replace: true,
            ..Report::default()
        }
    }

    /// 這筆紀錄的程式名；沒寫就用最近的上一層的。
    fn app_of(&self, id: &str) -> Option<String> {
        let mut at = id;
        loop {
            if let Some(app) = self.records.get(at).and_then(|r| r.app.clone()) {
                return Some(app);
            }
            if at.is_empty() {
                return None;
            }
            at = at.rsplit_once('/').map_or("", |(up, _)| up);
        }
    }
}

/// 是不是 Plume 早期自己的寫法：`;` 隔開、用了標準沒有的鍵或狀態，或什麼都沒給（心跳）。
fn legacy(data: &[u8]) -> bool {
    if data.is_empty() || data.contains(&b';') {
        return true;
    }
    let key = data.split(|b| *b == b'=').next().unwrap_or_default();
    match key {
        b"reason" | b"detail" | b"agent" | b"session" | b"activity" | b"branch" | b"cwd"
        | b"plan" | b"tests" | b"step" | b"end" => true,
        b"state" => matches!(
            data.strip_prefix(b"state="),
            Some(b"errored" | b"busy" | b"running" | b"waiting" | b"completed" | b"unknown")
        ),
        _ => false,
    }
}

#[derive(Default)]
struct Pairs {
    state: Option<AgentState>,
    clear: bool,
    id: Option<String>,
    kind: Option<BlockReason>,
    progress: Option<u32>,
    app: Option<String>,
    title: Option<String>,
    msg: Option<String>,
}

impl Pairs {
    /// 壞掉的一對跳過、不認得的鍵不理、重複的鍵以最後一個為準；
    /// `id`、`title`、`msg` 給了卻不合格時整則不要（None）。
    fn parse(data: &[u8]) -> Option<Self> {
        let mut raw: BTreeMap<&str, &str> = BTreeMap::new();
        for field in data.split(|b| *b == b':') {
            let Ok(field) = std::str::from_utf8(field) else {
                continue;
            };
            let Some((k, v)) = field.split_once('=') else {
                continue;
            };
            let (k, v) = (k.trim(), v.trim());
            let key_ok = (1..=16).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_lowercase());
            let value_ok = v
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._,+/=-".contains(&b));
            if key_ok && value_ok {
                raw.insert(k, v);
            }
        }
        let mut p = Self::default();
        match *raw.get("state")? {
            "idle" => p.state = Some(AgentState::Idle),
            "working" => p.state = Some(AgentState::Working),
            "done" => p.state = Some(AgentState::Done),
            "blocked" => p.state = Some(AgentState::Blocked),
            "error" => p.state = Some(AgentState::Errored),
            "clear" => p.clear = true,
            _ => return None,
        }
        if let Some(id) = raw.get("id") {
            p.id = Some(valid_id(id)?.to_owned());
        }
        p.kind = raw.get("kind").and_then(|k| match *k {
            "permission" => Some(BlockReason::Permission),
            "question" => Some(BlockReason::Question),
            "auth" => Some(BlockReason::Login),
            _ => None,
        });
        p.progress = raw
            .get("progress")
            .filter(|v| v.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|v| v.parse().ok())
            .filter(|n| *n <= 100);
        p.app = raw
            .get("app")
            .filter(|a| (1..=32).contains(&a.len()))
            .map(|a| a.to_string());
        if let Some(v) = raw.get("title") {
            p.title = Some(text(v, 256, 192)?).filter(|t| !t.is_empty());
        }
        if let Some(v) = raw.get("msg") {
            p.msg = Some(text(v, 2732, 2048)?).filter(|t| !t.is_empty());
        }
        Some(p)
    }
}

/// `a/b/c`：每段 1–32 個 `[A-Za-z0-9_.+-]`，最多 8 層、128 位元組。
fn valid_id(id: &str) -> Option<&str> {
    let ok = id.len() <= 128
        && id.split('/').count() <= 8
        && id.split('/').all(|s| {
            (1..=32).contains(&s.len())
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b))
        });
    ok.then_some(id)
}

/// base64 的 UTF-8 文字；太長、解不開、含控制字元時是 None。
fn text(v: &str, max_encoded: usize, max: usize) -> Option<String> {
    if v.len() > max_encoded {
        return None;
    }
    let bytes = base64(v)?;
    let s = String::from_utf8(bytes).ok()?;
    (s.len() <= max && !s.chars().any(char::is_control)).then_some(s)
}

/// 標準的 base64（`+`、`/`），結尾的 `=` 可以省略。
fn base64(v: &str) -> Option<Vec<u8>> {
    let v = v.trim_end_matches('=');
    if v.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(v.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for b in v.bytes() {
        let n = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        acc = acc << 6 | u32::from(n);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use AgentState::*;

    fn hear(b: &mut Board, data: &str) -> Option<Report> {
        match b.hear(data.as_bytes()) {
            Heard::Report(r) => Some(*r),
            _ => None,
        }
    }

    #[test]
    fn a_report_replaces_its_record() {
        let mut b = Board::default();
        // msg = 「要用哪個資料庫？」
        let r = hear(
            &mut b,
            "state=blocked:kind=question:app=migrate:msg=6KaB55So5ZOq5YCL6LOH5paZ5bqr77yf",
        )
        .unwrap();
        assert_eq!(
            (r.state, r.reason),
            (Some(Blocked), Some(BlockReason::Question))
        );
        assert_eq!(r.agent.as_deref(), Some("migrate"));
        assert_eq!(r.detail.as_deref(), Some("要用哪個資料庫？"));
        // 下一則沒寫 msg：就是沒有，不是沿用上一則的。
        let r = hear(&mut b, "state=working:progress=42").unwrap();
        assert_eq!((r.detail, r.activity, r.agent), (None, None, None));
        assert_eq!(
            r.plan,
            Some(Progress {
                done: 42,
                total: 100
            })
        );
        assert!(r.replace);
    }

    #[test]
    fn the_most_urgent_record_speaks_for_the_terminal() {
        let mut b = Board::default();
        hear(&mut b, "state=working:app=make");
        hear(&mut b, "state=blocked:kind=auth:id=deploy/push");
        let r = hear(&mut b, "state=working:id=build").unwrap();
        assert_eq!(
            (r.state, r.reason),
            (Some(Blocked), Some(BlockReason::Login))
        );
        assert_eq!(r.agent.as_deref(), Some("make"), "上一層的 app");
        // 清掉 deploy 連同底下的。
        let r = hear(&mut b, "state=clear:id=deploy").unwrap();
        assert_eq!(r.state, Some(Working));
        // 回到提示列：執行中的作廢，做完的留著。
        hear(&mut b, "state=done:id=test");
        assert_eq!(b.settle().unwrap().state, Some(Done));
        assert_eq!(b.settle(), None);
        assert!(hear(&mut b, "state=clear").unwrap().ended);
    }

    #[test]
    fn malformed_input_is_ignored_as_the_standard_says() {
        let mut b = Board::default();
        for bad in [
            "app=x",                 // 沒有 state
            "state=sleeping",        // 不認得的狀態
            "state=working:id=a//b", // 壞的 id
            "state=working:id=a/b/c/d/e/f/g/h/i",
            "state=working:msg=%%%",  // 值裡有不行的字元：這一對跳過（見下）
            "state=working:msg=A",    // base64 不完整
            "state=working:msg=Gw==", // 解開是 ESC
        ] {
            let got = b.hear(bad.as_bytes());
            let skipped_pair = bad.contains("%%%");
            assert_eq!(got == Heard::Nothing, !skipped_pair, "{bad}");
        }
        // 前後的空白去掉、不認得的鍵不理、重複的以最後一個為準。
        let r = hear(&mut b, " state = idle : FOO=1:future=1:state=done").unwrap();
        assert_eq!(r.state, Some(Done));
        let long = format!("state=working:future={}", "a".repeat(MAX_BYTES));
        assert_eq!(b.hear(long.as_bytes()), Heard::Nothing);
    }

    #[test]
    fn the_older_dialect_still_works() {
        let mut b = Board::default();
        let r = hear(&mut b, "state=blocked;reason=permission;detail=a:b").unwrap();
        assert_eq!(r.detail.as_deref(), Some("a:b"));
        assert!(!r.replace);
        assert_eq!(hear(&mut b, "state=errored").unwrap().state, Some(Errored));
        assert!(hear(&mut b, "end").unwrap().ended);
        assert!(hear(&mut b, "").unwrap().is_empty());
        assert_eq!(b.hear(b"?"), Heard::Query);
    }
}
