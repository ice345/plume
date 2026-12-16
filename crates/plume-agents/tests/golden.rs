//! 畫面檢測的黃金測試（M3-07）：`manifests/samples/<代理>/*.txt` 每個檔案是一個畫面，
//! 第一行 `#! state=… [reason=…] origin=synthetic|recorded` 是標註。
//!
//! - synthetic：照代理介面寫的樣本，表達清單應有的行為，必須全部判對。
//! - recorded：從真的代理錄下來的（`PLUME_RECORD`，標註來自 hook）。「等你」的精確率與召回率
//!   要達到 M3 的驗收（≥ 98%、≥ 95%）；錄到的等你樣本不到 20 個時只報告、不判定。
//!
//! `cargo test -p plume-agents --test golden -- --nocapture` 印出報告。

use std::collections::BTreeMap;
use std::path::Path;

use plume_agents::AgentState;
use plume_agents::screen::Detector;

struct Sample {
    agent: String,
    file: String,
    state: AgentState,
    reason: Option<String>,
    recorded: bool,
    text: String,
}

fn load() -> Vec<Sample> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("manifests/samples");
    let mut out = Vec::new();
    let mut agents: Vec<_> = std::fs::read_dir(&root).unwrap().flatten().collect();
    agents.sort_by_key(|e| e.file_name());
    for agent in agents {
        if !agent.path().is_dir() {
            continue;
        }
        let mut files: Vec<_> = std::fs::read_dir(agent.path()).unwrap().flatten().collect();
        files.sort_by_key(|e| e.file_name());
        for f in files {
            let path = f.path();
            if path.extension().is_none_or(|e| e != "txt") {
                continue;
            }
            let raw = std::fs::read_to_string(&path).unwrap();
            let (head, text) = raw.split_once('\n').unwrap_or((&raw, ""));
            let head = head
                .strip_prefix("#!")
                .unwrap_or_else(|| panic!("{}：第一行要是 #! 標註", path.display()));
            let fields: BTreeMap<&str, &str> = head
                .split_whitespace()
                .filter_map(|kv| kv.split_once('='))
                .collect();
            let state = AgentState::parse(fields.get("state").copied().unwrap_or(""))
                .unwrap_or_else(|| panic!("{}：沒有 state", path.display()));
            out.push(Sample {
                agent: agent.file_name().to_string_lossy().into_owned(),
                file: f.file_name().to_string_lossy().into_owned(),
                state,
                reason: fields.get("reason").map(|s| s.to_string()),
                recorded: fields.get("origin") == Some(&"recorded"),
                text: text.to_string(),
            });
        }
    }
    out
}

#[derive(Default)]
struct Counts {
    tp: u32,
    fp: u32,
    fn_: u32,
    tn: u32,
}

impl Counts {
    fn precision(&self) -> f64 {
        if self.tp + self.fp == 0 {
            1.0
        } else {
            f64::from(self.tp) / f64::from(self.tp + self.fp)
        }
    }
    fn recall(&self) -> f64 {
        if self.tp + self.fn_ == 0 {
            1.0
        } else {
            f64::from(self.tp) / f64::from(self.tp + self.fn_)
        }
    }
}

#[test]
fn golden_samples() {
    let d = Detector::builtin();
    let samples = load();
    assert!(!samples.is_empty(), "沒有樣本");
    let mut wrong_synthetic = Vec::new();
    let mut wrong_recorded = Vec::new();
    let mut blocked: BTreeMap<(String, bool), Counts> = BTreeMap::new();
    for s in &samples {
        let got = d.detect(Some(&s.agent), None, &s.text);
        let state = got.as_ref().map_or(AgentState::Unknown, |g| g.state);
        let reason = got
            .as_ref()
            .and_then(|g| g.reason)
            .map(|r| r.as_str().to_string());
        let right = state == s.state
            && (s.state != AgentState::Blocked || s.reason.is_none() || reason == s.reason);
        if !right {
            let line = format!(
                "{}/{}：標註 {:?} {:?}，判成 {:?} {:?}",
                s.agent, s.file, s.state, s.reason, state, reason
            );
            if s.recorded {
                // 錄下來的只報告：標註來自 hook，畫面可能晚了一步。
                wrong_recorded.push(line);
            } else {
                wrong_synthetic.push(line);
            }
        }
        let c = blocked.entry((s.agent.clone(), s.recorded)).or_default();
        match (s.state == AgentState::Blocked, state == AgentState::Blocked) {
            (true, true) => c.tp += 1,
            (false, true) => c.fp += 1,
            (true, false) => c.fn_ += 1,
            (false, false) => c.tn += 1,
        }
    }
    eprintln!("\n等你（blocked）的判定：");
    eprintln!("代理    來源       樣本  TP  FP  FN  TN  精確率   召回率");
    for ((agent, recorded), c) in &blocked {
        eprintln!(
            "{agent:<7} {:<9} {:>5} {:>3} {:>3} {:>3} {:>3}  {:>6.1}%  {:>6.1}%",
            if *recorded { "recorded" } else { "synthetic" },
            c.tp + c.fp + c.fn_ + c.tn,
            c.tp,
            c.fp,
            c.fn_,
            c.tn,
            c.precision() * 100.0,
            c.recall() * 100.0
        );
    }
    if !wrong_recorded.is_empty() {
        eprintln!(
            "錄下來的樣本有 {} 個判得和標註不同：\n{}",
            wrong_recorded.len(),
            wrong_recorded.join("\n")
        );
    }
    assert!(wrong_synthetic.is_empty(), "{}", wrong_synthetic.join("\n"));

    let mut rec = Counts::default();
    for ((_, recorded), c) in &blocked {
        if *recorded {
            rec.tp += c.tp;
            rec.fp += c.fp;
            rec.fn_ += c.fn_;
            rec.tn += c.tn;
        }
    }
    if rec.tp + rec.fn_ < 20 {
        eprintln!(
            "錄下來的等你樣本只有 {} 個（要 20 個以上才判定驗收）。",
            rec.tp + rec.fn_
        );
        return;
    }
    assert!(
        rec.precision() >= 0.98,
        "精確率 {:.1}% < 98%",
        rec.precision() * 100.0
    );
    assert!(
        rec.recall() >= 0.95,
        "召回率 {:.1}% < 95%",
        rec.recall() * 100.0
    );
}
