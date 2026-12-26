//! 畫面檢測（M3-07）：按檢測清單比對終端畫面上的文字。
//!
//! 清單是 TOML（`manifests/*.toml`，內建在執行檔裡）。選哪一份：hook 說了代理是誰就用那份；
//! 否則看終端前景的程序名；都不知道時，畫面要符合清單的 `signature` 才用。
//! 規則由上往下比對，第一條符合的就是答案；只看畫面最後 `tail` 行。

use std::path::{Path, PathBuf};

use regex::Regex;
use serde::Deserialize;

use crate::{AgentState, Ask, BlockReason, Report};

/// 內建的清單。
pub const BUILTIN: &[(&str, &str)] = &[
    ("claude.toml", include_str!("../manifests/claude.toml")),
    ("codex.toml", include_str!("../manifests/codex.toml")),
];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestToml {
    name: String,
    #[serde(default)]
    processes: Vec<String>,
    signature: Option<String>,
    #[serde(default)]
    resume: Vec<String>,
    #[serde(default)]
    start: Vec<String>,
    #[serde(default)]
    readonly: Vec<String>,
    /// 代理把錯誤印在畫面上的樣子（擷取群組 `detail` 是錯誤內容）。
    error: Option<String>,
    /// 代理在共用的背景服務裡跑工具與 hook（環境是服務啟動時的，不是終端的）。
    #[serde(default)]
    service: bool,
    #[serde(default)]
    rules: Vec<RuleToml>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleToml {
    state: String,
    reason: Option<String>,
    #[serde(default = "default_tail")]
    tail: usize,
    #[serde(default)]
    all: Vec<String>,
    #[serde(default)]
    any: Vec<String>,
    #[serde(default)]
    none: Vec<String>,
    approve: Option<String>,
    deny: Option<String>,
    /// 對話框開始的那一行（取選項之前最後一個符合的）。
    dialog: Option<String>,
    /// 沒有 `detail` 擷取群組時的請求內容（畫面上的字是英文、或不好擷取時）。
    detail: Option<String>,
}

fn default_tail() -> usize {
    24
}

#[derive(Debug)]
struct Rule {
    state: AgentState,
    reason: Option<BlockReason>,
    tail: usize,
    all: Vec<Regex>,
    any: Vec<Regex>,
    none: Vec<Regex>,
    approve: Option<String>,
    deny: Option<String>,
    dialog: Option<Regex>,
    detail: Option<String>,
}

#[derive(Debug)]
pub struct Manifest {
    pub name: String,
    processes: Vec<String>,
    signature: Option<Regex>,
    resume: Vec<String>,
    start: Vec<String>,
    readonly: Vec<String>,
    error: Option<Regex>,
    service: bool,
    rules: Vec<Rule>,
}

/// 會話 ID 只能是這些字元（它會進到 shell 命令裡；hook 與 OSC 7501 的內容不可信）。
fn valid_session(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
        && !id.starts_with('-')
}

/// 一次比對的結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detection {
    pub agent: String,
    pub state: AgentState,
    pub reason: Option<BlockReason>,
    /// 規則裡 `detail` 擷取群組的內容。
    pub detail: Option<String>,
    /// 批准、拒絕要送的按鍵（只有對話框規則有）。
    pub approve: Option<String>,
    pub deny: Option<String>,
    /// 對話框的內容：從標題（或上面的線）到第一個選項之前。清單沒寫、或開頭捲出畫面時是 None。
    pub dialog: Option<String>,
}

/// 對話框的第一個選項：內容到這裡為止。
fn first_option(line: &str) -> bool {
    line.trim_start_matches(|c: char| !c.is_alphanumeric())
        .strip_prefix("1.")
        .is_some_and(|rest| rest.trim_start().starts_with("Yes"))
}

/// 框線（╭ │ ─ ╌ …）：不是命令的一部分。命令裡的 `|` 不是框線。
fn is_border(c: char) -> bool {
    ('\u{2500}'..='\u{257f}').contains(&c)
}

/// 去掉框線與所有空白：折行、縮排、邊框不影響比對。
fn squeeze(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && !is_border(*c))
        .collect()
}

impl Detection {
    /// 畫面上的對話框問的是不是這個請求。分不清楚時答「不是」：寧可不送按鍵，讓使用者自己到終端裡回答。
    /// `cwd` 是代理的工作目錄（對話框寫的檔案路徑相對於它）。
    pub fn asks(&self, ask: &Ask, cwd: Option<&str>) -> bool {
        let Some(dialog) = &self.dialog else {
            return false;
        };
        let lines: Vec<&str> = dialog
            .lines()
            .map(|l| l.trim_matches(|c: char| c.is_whitespace() || is_border(c)))
            .collect();
        match ask {
            Ask::Command(cmd) => asks_command(dialog, &lines, &squeeze(cmd)),
            // 只看標題下面那一行（最前面兩行）：再下去是檔案的內容，裡面可能剛好寫著別的路徑。
            Ask::File(path) => lines
                .iter()
                .filter(|l| !l.is_empty())
                .take(2)
                .any(|l| same_file(l, path, cwd)),
        }
    }
}

/// 命令要一字不差（不看空白與折行）：`touch a` 不是 `touch ab`，也不是後面還接著別的命令的那個。
fn asks_command(dialog: &str, lines: &[&str], want: &str) -> bool {
    // Claude Code：命令在兩條虛線之間。
    let dashed: Vec<usize> = dialog
        .lines()
        .enumerate()
        .filter(|(_, l)| l.trim().chars().count() >= 10 && l.trim().chars().all(|c| c == '╌'))
        .map(|(i, _)| i)
        .collect();
    if let (Some(&a), Some(&b)) = (dashed.first(), dashed.last())
        && a < b
    {
        return squeeze(&lines[a + 1..b].concat()) == want;
    }
    // 沒有虛線：一段（中間沒有空行）連起來剛好是它。Codex 的命令前面有「$ 」。
    lines
        .split(|l| l.is_empty())
        .map(|p| squeeze(&p.concat()))
        .any(|p| p == want || p.strip_prefix('$') == Some(want))
}

/// 對話框上的一行是不是這個檔案。寫的是相對路徑：接在代理的工作目錄後面要剛好是它；
/// 有寫資料夾時，是它的結尾也可以（代理換過工作目錄）。
fn same_file(line: &str, path: &str, cwd: Option<&str>) -> bool {
    if line.is_empty() || line.chars().any(is_border) {
        return false;
    }
    let (shown, full) = (Path::new(line), Path::new(path));
    if shown == full {
        return true;
    }
    if shown.is_absolute() || !full.ends_with(shown) {
        return false;
    }
    shown.components().count() > 1 || cwd.is_none_or(|c| Path::new(c).join(shown) == full)
}

impl Detection {
    /// 當成畫面來源的上報（帶上代理名：沒有 hook 時，側欄與 `plume ls` 也要知道是誰）。
    pub fn report(&self) -> Report {
        Report {
            agent: Some(self.agent.clone()),
            state: Some(self.state),
            reason: self.reason,
            detail: self.detail.clone(),
            ..Report::default()
        }
    }
}

fn compile(list: &[String], what: &str) -> Result<Vec<Regex>, String> {
    list.iter()
        .map(|p| Regex::new(p).map_err(|e| format!("{what}：{p}：{e}")))
        .collect()
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self, String> {
        let m: ManifestToml = toml::from_str(text).map_err(|e| e.to_string())?;
        let rules = m
            .rules
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let what = format!("{} 的第 {} 條規則", m.name, i + 1);
                let state = AgentState::parse(&r.state)
                    .filter(|s| *s != AgentState::Unknown)
                    .ok_or_else(|| format!("{what}：不認得的狀態 {}", r.state))?;
                let reason = match &r.reason {
                    Some(x) => Some(
                        BlockReason::parse(x).ok_or_else(|| format!("{what}：不認得的原因 {x}"))?,
                    ),
                    None => None,
                };
                if r.all.is_empty() && r.any.is_empty() {
                    return Err(format!("{what}：沒有任何條件"));
                }
                Ok(Rule {
                    state,
                    reason,
                    tail: r.tail.max(1),
                    all: compile(&r.all, &what)?,
                    any: compile(&r.any, &what)?,
                    none: compile(&r.none, &what)?,
                    approve: r.approve.clone(),
                    deny: r.deny.clone(),
                    dialog: match &r.dialog {
                        Some(d) => {
                            Some(Regex::new(d).map_err(|e| format!("{what} 的 dialog：{e}"))?)
                        }
                        None => None,
                    },
                    detail: r.detail.clone(),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        if !m.resume.is_empty() && !m.resume.iter().any(|a| a.contains("{session}")) {
            return Err(format!("{} 的 resume 沒有 {{session}}", m.name));
        }
        if !m.start.is_empty() && !m.start.iter().any(|a| a == "{prompt}") {
            return Err(format!("{} 的 start 沒有 {{prompt}}", m.name));
        }
        Ok(Self {
            resume: m.resume,
            start: m.start,
            readonly: m.readonly,
            error: match &m.error {
                Some(e) => {
                    let re = Regex::new(e).map_err(|e| format!("{} 的 error：{e}", m.name))?;
                    if !re.capture_names().any(|n| n == Some("detail")) {
                        return Err(format!("{} 的 error 沒有 detail 擷取群組", m.name));
                    }
                    Some(re)
                }
                None => None,
            },
            signature: match &m.signature {
                Some(s) => {
                    Some(Regex::new(s).map_err(|e| format!("{} 的 signature：{e}", m.name))?)
                }
                None => None,
            },
            name: m.name,
            processes: m.processes,
            service: m.service,
            rules,
        })
    }

    /// 代理在共用的背景服務裡跑工具與 hook（清單的 `service = true`）：服務程序不在任何終端裡，
    /// 它的環境（`PLUME_TERMINAL`）是服務啟動時的。
    pub fn has_service(&self) -> bool {
        self.service
    }

    /// 接回某個會話的命令列（argv）；清單沒寫、或會話 ID 不像會話 ID 時是 None。
    pub fn resume(&self, session: &str) -> Option<Vec<String>> {
        if self.resume.is_empty() || !valid_session(session) {
            return None;
        }
        Some(
            self.resume
                .iter()
                .map(|a| a.replace("{session}", session))
                .collect(),
        )
    }

    /// 交接給新的代理：啟動它、全文是第一個指示的命令列（argv）。`readonly`：用它的唯讀模式。
    /// 清單沒寫時是 None。
    pub fn start(&self, prompt: &str, readonly: bool) -> Option<Vec<String>> {
        if self.start.is_empty() {
            return None;
        }
        let mut argv: Vec<String> = self
            .start
            .iter()
            .map(|a| {
                if a == "{prompt}" {
                    prompt.to_owned()
                } else {
                    a.clone()
                }
            })
            .collect();
        if readonly {
            argv.extend(self.readonly.iter().cloned());
        }
        Some(argv)
    }

    /// 畫面最後 30 行裡最後一個錯誤訊息（清單的 `error`；截成一行、最多 200 字）。
    pub fn error_in(&self, screen: &str) -> Option<String> {
        let re = self.error.as_ref()?;
        let lines: Vec<&str> = screen.lines().collect();
        let tail = lines[lines.len().saturating_sub(30)..].join("\n");
        let last = re.captures_iter(&tail).last()?;
        let text = last.name("detail")?.as_str().trim();
        let mut out: String = text.chars().take(200).collect();
        if text.chars().count() > 200 {
            out.push('…');
        }
        (!out.is_empty()).then_some(out)
    }

    /// 前景程序名是不是這個代理。
    pub fn is_process(&self, name: &str) -> bool {
        self.processes.iter().any(|p| p == name)
    }

    /// 比對畫面文字（整個可見畫面，一行一列）。
    pub fn detect(&self, screen: &str) -> Option<Detection> {
        let lines: Vec<&str> = screen.trim_end().lines().collect();
        for r in &self.rules {
            let tail = lines[lines.len().saturating_sub(r.tail)..].join("\n");
            if !r.all.iter().all(|p| p.is_match(&tail))
                || (!r.any.is_empty() && !r.any.iter().any(|p| p.is_match(&tail)))
                || r.none.iter().any(|p| p.is_match(&tail))
            {
                continue;
            }
            let detail = r
                .all
                .iter()
                .chain(&r.any)
                .find_map(|p| p.captures(&tail)?.name("detail"))
                .map(|m| m.as_str().trim().to_owned())
                .filter(|d| !d.is_empty())
                .or_else(|| r.detail.clone());
            return Some(Detection {
                agent: self.name.clone(),
                state: r.state,
                reason: r.reason,
                detail,
                approve: r.approve.clone(),
                deny: r.deny.clone(),
                dialog: r.dialog.as_ref().and_then(|d| {
                    // 整個畫面：很長的命令，對話框的開頭會在 tail 以外。
                    let end = lines.iter().rposition(|l| first_option(l))?;
                    let above = lines[..end].join("\n");
                    let start = d.find_iter(&above).last()?.start();
                    Some(above[start..].to_owned())
                }),
            });
        }
        None
    }
}

/// 所有清單。
#[derive(Debug)]
pub struct Detector {
    manifests: Vec<Manifest>,
}

impl Detector {
    /// 內建的清單（寫錯是程式的錯：測試會抓到）。
    pub fn builtin() -> Self {
        Self {
            manifests: BUILTIN
                .iter()
                .map(|(file, text)| {
                    Manifest::parse(text).unwrap_or_else(|e| panic!("內建清單 {file}：{e}"))
                })
                .collect(),
        }
    }

    /// 加上使用者自己寫的清單（`*.toml`，照檔名排序）：同名的取代內建的，其他的排在內建的後面。
    /// 寫錯的不用，回傳（檔案, 原因）。資料夾不存在就是沒有。
    pub fn with_user_manifests(mut self, dir: &Path) -> (Self, Vec<(PathBuf, String)>) {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "toml"))
            .collect();
        files.sort();
        let mut errors = Vec::new();
        for f in files {
            let parsed = std::fs::read_to_string(&f)
                .map_err(|e| e.to_string())
                .and_then(|text| Manifest::parse(&text));
            match parsed {
                Ok(m) => match self.manifests.iter_mut().find(|old| old.name == m.name) {
                    Some(old) => *old = m,
                    None => self.manifests.push(m),
                },
                Err(e) => errors.push((f, e)),
            }
        }
        (self, errors)
    }

    pub fn manifest(&self, name: &str) -> Option<&Manifest> {
        self.manifests.iter().find(|m| m.name == name)
    }

    /// 這個終端該用哪份清單：`agent`（hook 說的）> 前景程序名 > 畫面符合 signature（不知道前景程序時）。
    pub fn pick(
        &self,
        agent: Option<&str>,
        process: Option<&str>,
        screen: &str,
    ) -> Option<&Manifest> {
        if let Some(a) = agent {
            return self.manifest(a);
        }
        // 知道前景程序：是代理就用它的清單，不是（例如回到了 shell）就不猜——
        // 代理結束後它的畫面還留著，不能再拿來判斷。
        if let Some(p) = process {
            return self
                .manifests
                .iter()
                .find(|m| m.processes.iter().any(|x| x == p));
        }
        self.manifests
            .iter()
            .find(|m| m.signature.as_ref().is_some_and(|s| s.is_match(screen)))
    }

    /// 該用的清單比對出的結果；認不出來是 None。
    pub fn detect(
        &self,
        agent: Option<&str>,
        process: Option<&str>,
        screen: &str,
    ) -> Option<Detection> {
        self.pick(agent, process, screen)?.detect(screen)
    }

    /// 前景程序是不是某個清單認得的代理。
    pub fn knows_process(&self, process: &str) -> bool {
        self.by_process(process).is_some()
    }

    /// 這個程序名是哪個代理。
    pub fn by_process(&self, process: &str) -> Option<&Manifest> {
        self.manifests.iter().find(|m| m.is_process(process))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_manifests_add_agents_and_replace_builtin_ones() {
        let dir = std::env::temp_dir().join(format!("plume-manifests-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let write = |f: &str, t: &str| std::fs::write(dir.join(f), t).unwrap();
        write(
            "aider.toml",
            "name = \"aider\"\nprocesses = [\"aider\"]\n[[rules]]\nstate = \"blocked\"\nreason = \"question\"\nany = ['\\(Y\\)es']\n",
        );
        write(
            "codex.toml",
            "name = \"codex\"\nprocesses = [\"my-codex\"]\n",
        );
        write("broken.toml", "name = 3");
        write("notes.txt", "not a manifest");
        let (d, errors) = Detector::builtin().with_user_manifests(&dir);
        assert_eq!(d.manifest("aider").unwrap().processes, ["aider"]);
        assert_eq!(d.manifest("codex").unwrap().processes, ["my-codex"]);
        assert!(d.manifest("claude").is_some());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].0.ends_with("broken.toml"));
        let _ = std::fs::remove_dir_all(&dir);
        let (d, errors) = Detector::builtin().with_user_manifests(&dir);
        assert!(errors.is_empty() && d.manifest("codex").is_some());
    }

    #[test]
    fn builtin_manifests_compile() {
        let d = Detector::builtin();
        assert!(d.manifest("claude").is_some());
        assert!(d.manifest("codex").is_some());
        assert!(d.knows_process("claude"));
        assert!(!d.knows_process("zsh"));
        // 只有 Codex 在共用的背景服務裡跑工具。
        assert!(d.by_process("codex").unwrap().has_service());
        assert!(!d.by_process("claude").unwrap().has_service());
    }

    #[test]
    fn rules_need_all_none_and_any() {
        let m = Manifest::parse(
            r#"
name = "t"
[[rules]]
state = "blocked"
reason = "question"
tail = 2
all = ['(?m)^Q: (?P<detail>.+)$']
any = ['\[y/n\]', '\[Y/n\]']
none = ['answered']
approve = "y"
[[rules]]
state = "working"
all = ['busy']
"#,
        )
        .unwrap();
        let d = m.detect("noise\nQ: delete it?\n[y/n]\n").unwrap();
        assert_eq!(
            (d.state, d.reason, d.detail.as_deref(), d.approve.as_deref()),
            (
                AgentState::Blocked,
                Some(BlockReason::Question),
                Some("delete it?"),
                Some("y")
            )
        );
        // 只看最後 2 行：問題捲上去了就不算。
        assert!(m.detect("Q: delete it?\n[y/n]\nmore\nmore\n").is_none());
        assert!(m.detect("Q: x\n[y/n] answered\n").is_none());
        assert_eq!(m.detect("busy\n").unwrap().state, AgentState::Working);
        assert!(
            Manifest::parse("name = \"x\"\n[[rules]]\nstate = \"sleeping\"\nall = ['a']\n")
                .is_err()
        );
        assert!(Manifest::parse("name = \"x\"\n[[rules]]\nstate = \"idle\"\n").is_err());
        assert!(
            Manifest::parse("name = \"x\"\n[[rules]]\nstate = \"idle\"\nall = ['(']\n").is_err()
        );
        assert!(Manifest::parse("name = \"x\"\nbogus = 1\n").is_err());
    }

    #[test]
    fn codex_startup_dialogs_wait_for_you() {
        let d = Detector::builtin();
        let codex = d.manifest("codex").unwrap();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("manifests/samples/codex");
        for (file, words) in [
            ("startup-trust.txt", "信任這個資料夾"),
            ("startup-hooks.txt", "審查"),
            ("startup-update.txt", "更新"),
        ] {
            let text = std::fs::read_to_string(dir.join(file)).unwrap();
            let screen = text.split_once('\n').unwrap().1;
            let got = codex.detect(screen).unwrap();
            assert_eq!(
                (got.state, got.reason),
                (AgentState::Blocked, Some(BlockReason::Question)),
                "{file}"
            );
            // 沒有擷取群組：用規則寫好的說明。
            assert!(got.detail.as_deref().unwrap().contains(words), "{file}");
            // 不是權限對話框：plume approve 不會送按鍵。
            assert!(got.approve.is_none() && got.deny.is_none());
        }
    }

    #[test]
    fn errors_on_screen_become_the_reason() {
        let d = Detector::builtin();
        let codex = d.manifest("codex").unwrap();
        let screen = "  完成時用幾句話總結結果。\n\
                      ■ The 'gpt-6-astra' model is not supported when using Codex with a ChatGPT account.\n\
                      › Ask Codex to do anything\n\
                      ? for shortcuts\n";
        assert_eq!(
            codex.error_in(screen).as_deref(),
            Some(
                "The 'gpt-6-astra' model is not supported when using Codex with a ChatGPT account."
            )
        );
        assert_eq!(codex.error_in("• 沒有發現錯誤。\n› Ask Codex\n"), None);
        let claude = d.manifest("claude").unwrap();
        assert_eq!(
            claude
                .error_in("⏺ 看一下\n  ⎿  API Error: 529 Overloaded\n❯ \n")
                .as_deref(),
            Some("API Error: 529 Overloaded")
        );
        // 太早的錯誤（30 行以前）不算。
        let old = format!("■ old\n{}", "x\n".repeat(40));
        assert_eq!(codex.error_in(&old), None);
        assert!(
            Manifest::parse("name = 'x'\nerror = '■ (.+)'\n").is_err(),
            "要有 detail"
        );
    }

    #[test]
    fn resume_commands_only_take_plain_session_ids() {
        let d = Detector::builtin();
        let c = d.manifest("claude").unwrap();
        assert_eq!(
            c.resume("0b9f2c1e-77aa-4d1e-9b43-5c1f0e2d9a10").unwrap(),
            ["claude", "--resume", "0b9f2c1e-77aa-4d1e-9b43-5c1f0e2d9a10"]
        );
        assert_eq!(
            d.manifest("codex").unwrap().resume("abc").unwrap(),
            ["codex", "resume", "abc"]
        );
        for bad in [
            "",
            "a b",
            "x;rm -rf ~",
            "$(id)",
            "--help",
            "a'b",
            &"x".repeat(129),
        ] {
            assert_eq!(c.resume(bad), None, "{bad}");
        }
        assert!(Manifest::parse("name = \"x\"\nresume = [\"x\"]\n").is_err());
    }

    #[test]
    fn handoffs_start_agents_with_the_prompt_first() {
        let d = Detector::builtin();
        let c = d.manifest("claude").unwrap();
        assert_eq!(
            c.start("review it", false).unwrap(),
            ["claude", "review it"]
        );
        assert_eq!(
            c.start("review it", true).unwrap(),
            [
                "claude",
                "review it",
                "--permission-mode",
                "default",
                "--disallowedTools",
                "Edit,Write,NotebookEdit"
            ]
        );
        assert_eq!(
            d.manifest("codex").unwrap().start("x", true).unwrap(),
            ["codex", "x", "--sandbox", "read-only"]
        );
        assert!(Manifest::parse("name = \"x\"\nstart = [\"x\"]\n").is_err());
        assert_eq!(
            Manifest::parse("name = \"x\"\n").unwrap().start("p", true),
            None
        );
    }

    #[test]
    fn picks_by_agent_then_process_then_signature() {
        let d = Detector::builtin();
        assert_eq!(
            d.pick(Some("codex"), Some("claude"), "").unwrap().name,
            "codex"
        );
        assert_eq!(d.pick(None, Some("claude"), "").unwrap().name, "claude");
        assert_eq!(
            d.pick(None, None, "OpenAI Codex (v0.164)").unwrap().name,
            "codex"
        );
        assert!(
            d.pick(None, Some("zsh"), "claude · ? for shortcuts")
                .is_none()
        );
        assert!(d.pick(None, None, "$ ls").is_none());
        assert!(d.pick(Some("my-agent"), None, "claude").is_none());
    }

    fn sample(agent: &str, file: &str) -> Detection {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("manifests/samples")
            .join(agent)
            .join(file);
        let text = std::fs::read_to_string(path).unwrap();
        let screen = text.split_once('\n').unwrap().1;
        Detector::builtin()
            .manifest(agent)
            .unwrap()
            .detect(screen)
            .unwrap()
    }

    #[test]
    fn the_dialog_must_ask_for_the_same_command() {
        let cmd = |c: &str| Ask::command(c).unwrap();
        for (agent, file, right) in [
            ("claude", "rec-1797404676048-blocked.txt", "touch c2"),
            ("claude", "rec-1797404371232-blocked.txt", "mkdir sub"),
            ("codex", "rec-1797404863734-blocked.txt", "touch k2"),
            ("codex", "rec-1797404888482-blocked.txt", "touch k5"),
            ("codex", "permission-command.txt", "pnpm install left-pad"),
        ] {
            let d = sample(agent, file);
            assert!(d.asks(&cmd(right), None), "{file}：{:?}", d.dialog);
            // 前一個請求、只差一個字、後面還有別的：都不是。
            for wrong in [
                "touch c1",
                "touch k1",
                "touch",
                "touch c22",
                "mkdir sub && rm -rf ~",
            ] {
                assert!(!d.asks(&cmd(wrong), None), "{file}：{wrong}");
            }
        }
        // 上面的對話紀錄寫著 touch c1（使用者的指示），對話框問的是 touch c2。
        let d = sample("claude", "rec-1797404676048-blocked.txt");
        assert!(!d.dialog.unwrap().contains("touch c1"));
    }

    #[test]
    fn wrapped_and_long_commands_are_compared_whole() {
        let m = Detector::builtin();
        let claude = m.manifest("claude").unwrap();
        let rule = "─".repeat(40);
        let dash = "╌".repeat(40);
        let screen = |cmd: &str| {
            format!(
                "⏺ Bash(cargo test)\n{rule}\n Bash command\n Run it\n\n{dash}\n{cmd}\n{dash}\n\n \
                 Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n esc to cancel\n"
            )
        };
        let d = claude
            .detect(&screen(" git push --force origin\n main && echo done"))
            .unwrap();
        assert!(d.asks(
            &Ask::command("git push --force origin main && echo done").unwrap(),
            None
        ));
        assert!(!d.asks(&Ask::command("git push --force origin main").unwrap(), None));
        assert!(!d.asks(&Ask::command("cargo test").unwrap(), None));
        // 開頭捲出畫面：核對不了，不送。
        let mut long = screen(&" x\n".repeat(200));
        long = long.split_once(" Bash command").unwrap().1.to_owned();
        long = long
            .lines()
            .skip(8)
            .map(|l| format!("{l}\n"))
            .collect::<String>();
        let d = claude.detect(&long).unwrap();
        assert_eq!(d.dialog, None);
        assert!(!d.asks(&Ask::command(&"x\n".repeat(200)).unwrap(), None));
        assert!(Ask::command(&"x".repeat(Ask::MAX + 1)).is_none());
    }

    #[test]
    fn the_dialog_must_ask_for_the_same_file() {
        let d = sample("claude", "rec-1797404367389-blocked.txt");
        let file = |p: &str| Ask::file(p).unwrap();
        assert!(d.asks(&file("/work/app/notes.md"), Some("/work/app")));
        // 別的資料夾裡同名的檔案。
        assert!(!d.asks(&file("/work/app/docs/notes.md"), Some("/work/app")));
        assert!(!d.asks(&file("/work/app/other.md"), Some("/work/app")));
        let d = sample("claude", "permission-edit.txt");
        assert!(d.asks(&file("/w/src/auth/session.ts"), Some("/elsewhere")));
        assert!(!d.asks(&file("/w/src/other/session.ts"), Some("/w")));
        // 計劃沒有對話框的開頭：不能代為回答。
        assert_eq!(sample("claude", "plan.txt").dialog, None);
    }

    #[test]
    fn screen_reports_name_the_agent() {
        let d = Detector::builtin();
        let got = d
            .detect(
                None,
                Some("codex"),
                "• Working (1s • esc to interrupt)\n› Ask Codex",
            )
            .unwrap();
        let r = got.report();
        assert_eq!(
            (r.agent.as_deref(), r.state),
            (Some("codex"), Some(AgentState::Working))
        );
    }
}
