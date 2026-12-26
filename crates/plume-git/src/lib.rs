//! git 的資料（M4-01）：倉庫與 HEAD、相對 HEAD 的變更（含未追蹤的檔案）、單一檔案的 diff、worktree。
//!
//! 用 git 命令列：worktree、設定、各種倉庫格式都照 git 自己的規則。只讀機器可讀的輸出（`-z`、
//! `--porcelain`），使用者的設定不影響結果：不用外部 diff 與 textconv、不上色、路徑不加引號、
//! 不取可有可無的鎖（`--no-optional-locks`：代理同時在跑 git 時不會撞上 `index.lock`）。
//!
//! 「變更」是工作目錄相對 HEAD 的差異（暫存與未暫存的都算），加上沒被忽略的未追蹤檔案（每一行都算新增）。
//! 還沒有提交的倉庫相對空的樹。

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use anyhow::{Context, Result, anyhow, bail};
use plume_i18n::t;
use serde::{Deserialize, Serialize};

/// 單一檔案的 diff 最多幾行（超過就截斷，標 `truncated`）。
pub const MAX_DIFF_LINES: usize = 20_000;
/// 未追蹤的檔案超過這個大小就不數行數（當成二進位）。
const MAX_UNTRACKED_BYTES: u64 = 4 << 20;

/// 一個工作目錄（主工作目錄或某個 worktree）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    root: PathBuf,
    common: PathBuf,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    /// 提交；還沒有提交時是 None。
    pub sha: Option<String>,
    /// 分支名（不含 `refs/heads/`）；分離 HEAD 時是 None。
    pub branch: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Untracked,
    Conflicted,
}

impl Status {
    /// 一個字的記號（變更清單用）。
    pub fn mark(self) -> &'static str {
        match self {
            Self::Added => "A",
            Self::Modified => "M",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Copied => "C",
            Self::TypeChanged => "T",
            Self::Untracked => "U",
            Self::Conflicted => "!",
        }
    }

    /// 寫給人（與代理）看的名字：記號在 git 裡的意思不一樣（git 的 U 是衝突）。
    pub fn name(self) -> String {
        match self {
            Self::Added => t!("g-added"),
            Self::Modified => t!("g-modified"),
            Self::Deleted => t!("g-deleted"),
            Self::Renamed => t!("g-renamed"),
            Self::Copied => t!("g-copied"),
            Self::TypeChanged => t!("g-type-changed"),
            Self::Untracked => t!("g-untracked"),
            Self::Conflicted => t!("g-conflicted"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    /// 相對工作目錄根的路徑（`/` 分隔）。
    pub path: String,
    /// 改名或複製前的路徑。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub status: Status,
    pub insertions: u32,
    pub deletions: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub binary: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffStat {
    pub files: u32,
    pub insertions: u32,
    pub deletions: u32,
}

impl std::fmt::Display for DiffStat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} · +{} −{}",
            t!("files-count", n = self.files),
            self.insertions,
            self.deletions
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changes {
    pub head: Head,
    pub files: Vec<FileChange>,
}

impl Changes {
    pub fn stat(&self) -> DiffStat {
        DiffStat {
            files: self.files.len() as u32,
            insertions: self.files.iter().map(|f| f.insertions).sum(),
            deletions: self.files.iter().map(|f| f.deletions).sum(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineKind {
    Context,
    Add,
    Del,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub kind: LineKind,
    /// 舊檔的行號（新增的行沒有）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old: Option<u32>,
    /// 新檔的行號（刪除的行沒有）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hunk {
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    /// `@@ … @@` 後面的上下文（通常是函式名）。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub section: String,
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDiff {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub binary: bool,
    /// 太長，只給了前 [`MAX_DIFF_LINES`] 行。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    pub hunks: Vec<Hunk>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worktree {
    pub path: PathBuf,
    pub head: Head,
    /// 主工作目錄（第一個）。
    pub main: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// 目錄已經不在了（`git worktree prune` 會清掉）。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prunable: bool,
}

/// 給 git 的路徑：Windows 的 `canonicalize` 給的是 `\\?\C:\…`，git 不認得，拿掉這個前綴
/// （`\\?\UNC\…` 之類的不動）。
fn plain(path: &Path) -> std::borrow::Cow<'_, Path> {
    #[cfg(windows)]
    if let Some(rest) = path.to_str().and_then(|s| s.strip_prefix(r"\\?\"))
        && rest.as_bytes().get(1) == Some(&b':')
    {
        return std::borrow::Cow::Owned(PathBuf::from(rest));
    }
    std::borrow::Cow::Borrowed(path)
}

fn git(dir: &Path) -> Command {
    let mut c = Command::new("git");
    c.arg("-C")
        .arg(plain(dir).as_ref())
        .args([
            "--no-optional-locks",
            "-c",
            "core.quotepath=off",
            "-c",
            "color.ui=never",
            "-c",
            "diff.noprefix=false",
            "-c",
            "diff.mnemonicPrefix=false",
            "-c",
            "diff.relative=false",
        ])
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null());
    c
}

fn output(mut c: Command, ok_codes: &[i32]) -> Result<Output> {
    let out = c.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            anyhow!(t!("g-not-installed"))
        } else {
            anyhow!(t!("g-cant-run", e = e.to_string()))
        }
    })?;
    let code = out.status.code().unwrap_or(-1);
    if !out.status.success() && !ok_codes.contains(&code) {
        bail!(t!(
            "g-failed",
            code = code,
            e = String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out)
}

fn run(c: Command) -> Result<Vec<u8>> {
    Ok(output(c, &[])?.stdout)
}

fn text(c: Command) -> Result<String> {
    Ok(String::from_utf8_lossy(&run(c)?).trim_end().to_owned())
}

/// 執行並從標準輸入餵 `body`；失敗時錯誤是 git 說的話。
fn feed(mut c: Command, body: &[u8]) -> Result<()> {
    use std::io::Write as _;
    c.arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = c
        .spawn()
        .map_err(|e| anyhow!(t!("g-cant-run", e = e.to_string())))?;
    let mut stdin = child.stdin.take().expect("piped stdin");
    let body = body.to_vec();
    // 另一條執行緒寫：內容很大時 git 可能先輸出錯誤，兩邊互等。
    let writer = std::thread::spawn(move || stdin.write_all(&body));
    let out = child.wait_with_output()?;
    let wrote = writer.join().map_err(|_| anyhow!("寫給 git 失敗"))?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    wrote?;
    Ok(())
}

/// 用完就刪的 index 檔。
struct TempIndex(PathBuf);

impl TempIndex {
    fn git(&self, dir: &Path) -> Command {
        let mut c = git(dir);
        c.env("GIT_INDEX_FILE", plain(&self.0).as_ref());
        c
    }
}

impl Drop for TempIndex {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// `-z` 輸出的欄位。
fn fields(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|&b| b == 0)
        .map(|f| String::from_utf8_lossy(f).into_owned())
        .collect()
}

impl Repo {
    /// `dir` 所在的工作目錄；不在 git 倉庫裡是 None（git 不在也是錯誤）。
    pub fn discover(dir: &Path) -> Result<Option<Self>> {
        let mut c = git(dir);
        c.args([
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--git-common-dir",
        ]);
        let out = output(c, &[128])?;
        if !out.status.success() {
            return Ok(None);
        }
        let s = String::from_utf8_lossy(&out.stdout);
        let mut lines = s.lines();
        let (Some(root), Some(common)) = (lines.next(), lines.next()) else {
            // 裸倉庫或在 .git 裡：沒有工作目錄。
            return Ok(None);
        };
        Ok(Some(Self {
            root: PathBuf::from(root),
            common: PathBuf::from(common),
        }))
    }

    /// 工作目錄的根。
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 所有 worktree 共用的 `.git` 目錄（同一個倉庫的不同 worktree 這個相同）。
    pub fn common_dir(&self) -> &Path {
        &self.common
    }

    pub fn head(&self) -> Result<Head> {
        let mut c = git(&self.root);
        c.args(["rev-parse", "--verify", "--quiet", "HEAD"]);
        let out = output(c, &[1])?;
        let sha = out
            .status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
            .filter(|s| !s.is_empty());
        let mut c = git(&self.root);
        c.args(["symbolic-ref", "--quiet", "--short", "HEAD"]);
        let out = output(c, &[1])?;
        let branch = out
            .status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
            .filter(|s| !s.is_empty());
        Ok(Head { sha, branch })
    }

    /// 比對的基準：HEAD，還沒有提交時是空的樹。
    fn base(&self, head: &Head) -> Result<String> {
        match &head.sha {
            Some(sha) => Ok(sha.clone()),
            None => {
                let mut c = git(&self.root);
                c.args(["hash-object", "-t", "tree", "--stdin"]);
                text(c)
            }
        }
    }

    /// 工作目錄相對 HEAD 的變更（含未追蹤、沒被忽略的檔案），依路徑排序。
    pub fn changes(&self) -> Result<Changes> {
        let head = self.head()?;
        let base = self.base(&head)?;
        let files = self.files_against(&base)?;
        Ok(Changes { head, files })
    }

    /// 工作目錄相對某個提交的變更（含未追蹤的）：並行執行比較各個 worktree 時用
    /// （代理可能自己提交了，相對 HEAD 會漏掉）。
    pub fn changes_since(&self, commit: &str) -> Result<Changes> {
        check_rev(commit)?;
        let head = self.head()?;
        let files = self.files_against(commit)?;
        Ok(Changes { head, files })
    }

    fn files_against(&self, base: &str) -> Result<Vec<FileChange>> {
        let diff = |what: &str| -> Result<Vec<String>> {
            let mut c = git(&self.root);
            c.args([
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "-M",
                "-z",
                what,
                base,
                "--",
            ]);
            Ok(fields(&run(c)?))
        };
        let mut files = parse_name_status(&diff("--name-status")?);
        let numstat = parse_numstat(&diff("--numstat")?);
        for f in &mut files {
            if let Some(&(ins, del, bin)) = numstat.get(&f.path) {
                (f.insertions, f.deletions, f.binary) = (ins, del, bin);
            }
        }
        let mut c = git(&self.root);
        c.args(["ls-files", "--others", "--exclude-standard", "-z"]);
        for path in fields(&run(c)?).into_iter().filter(|p| !p.is_empty()) {
            let (insertions, binary) = count_lines(&self.root.join(&path));
            files.push(FileChange {
                path,
                old_path: None,
                status: Status::Untracked,
                insertions,
                deletions: 0,
                binary,
            });
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(files)
    }

    /// 這個工作目錄相對 `commit` 的完整 patch（二進位檔案也在內），含未追蹤的檔案。
    /// 用暫時的 index 算：代理自己暫存到一半的東西不會被動到。
    pub fn snapshot(&self, commit: &str) -> Result<Vec<u8>> {
        check_rev(commit)?;
        let index = self.whole_index()?;
        let mut c = index.git(&self.root);
        c.args([
            "diff",
            "--cached",
            "--no-ext-diff",
            "--no-textconv",
            "--binary",
            "-M",
            commit,
            "--",
        ]);
        run(c)
    }

    /// 把現在的工作目錄（含沒提交、沒追蹤的）存成一個提交，不動分支、index、檔案；
    /// 沒有變更時就是 HEAD。並行執行從這裡開出 worktree：代理看到的是你現在看到的樣子。
    pub fn stash_commit(&self, message: &str) -> Result<Option<String>> {
        let head = self.head()?;
        let Some(sha) = head.sha else {
            return Ok(None);
        };
        let index = self.whole_index()?;
        let mut c = index.git(&self.root);
        c.arg("write-tree");
        let tree = text(c)?;
        let mut c = git(&self.root);
        c.args(["rev-parse", "--verify", &format!("{sha}^{{tree}}")]);
        if text(c)? == tree {
            return Ok(Some(sha));
        }
        let mut c = git(&self.root);
        // 這個提交只在 Plume 開的分支上：不用使用者的名字，也不因為沒設定名字、要簽名而失敗。
        c.args(["-c", "user.name=Plume", "-c", "user.email=plume@localhost"])
            .args(["-c", "commit.gpgSign=false"])
            .args(["commit-tree", &tree, "-p", &sha, "-m", message]);
        for k in ["AUTHOR", "COMMITTER"] {
            c.env(format!("GIT_{k}_NAME"), "Plume")
                .env(format!("GIT_{k}_EMAIL"), "plume@localhost");
        }
        Ok(Some(text(c)?))
    }

    /// 暫時的 index，內容是現在整個工作目錄。
    fn whole_index(&self) -> Result<TempIndex> {
        let index = self.temp_index()?;
        let mut c = index.git(&self.root);
        c.args(["add", "-A"]);
        run(c)?;
        Ok(index)
    }

    /// 複製一份 index（沒變的檔案不必重算），用完就刪。
    fn temp_index(&self) -> Result<TempIndex> {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let mut c = git(&self.root);
        c.args(["rev-parse", "--path-format=absolute", "--git-path", "index"]);
        let real = PathBuf::from(text(c)?);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("plume-index-{}-{n}", std::process::id()));
        // 還沒加過任何東西的倉庫沒有 index：git 會從空的開始。
        let _ = std::fs::remove_file(&path);
        if real.exists() {
            std::fs::copy(&real, &path).with_context(|| format!("無法複製 {}", real.display()))?;
        }
        Ok(TempIndex(path))
    }

    /// 直接套不上時（這邊也改過附近的行）做一次三方合併：合得起來就回傳「套在現在的工作目錄上」的
    /// patch，之後照樣全有或全無地套、照樣能拿掉；有衝突是 None。全程不動檔案與真的 index。
    pub fn merge_patch(&self, patch: &[u8]) -> Result<Option<Vec<u8>>> {
        let index = self.whole_index()?;
        let mut c = index.git(&self.root);
        c.arg("write-tree");
        let before = text(c)?;
        let mut c = index.git(&self.root);
        c.args(["apply", "--cached", "--3way", "--whitespace=nowarn"]);
        if feed(c, patch).is_err() {
            return Ok(None);
        }
        let mut c = index.git(&self.root);
        c.args([
            "diff",
            "--cached",
            "--no-ext-diff",
            "--no-textconv",
            "--binary",
            "-M",
            &before,
            "--",
        ]);
        run(c).map(Some)
    }

    /// 把 patch 套到這個工作目錄（只改檔案，不動 index）。`check`：只看套不套得上，不改。
    /// 套不上時整個不套（git apply 是全有或全無）。
    pub fn apply(&self, patch: &[u8], check: bool) -> Result<()> {
        self.run_apply(patch, if check { &["--check"] } else { &[] })
    }

    /// 把套上去的 patch 拿掉。之後又改過同一處、拿不掉時什麼都不改。
    pub fn unapply(&self, patch: &[u8]) -> Result<()> {
        self.run_apply(patch, &["--reverse"])
    }

    fn run_apply(&self, patch: &[u8], flags: &[&str]) -> Result<()> {
        let mut c = git(&self.root);
        c.args(["apply", "--whitespace=nowarn"]).args(flags);
        feed(c, patch)
    }

    /// 在這個倉庫本機的 `info/exclude` 加上一行（不提交、不影響別人；已經有就不加）。
    pub fn exclude(&self, pattern: &str) -> Result<()> {
        use std::io::Write as _;
        let path = self.common.join("info").join("exclude");
        let cur = std::fs::read_to_string(&path).unwrap_or_default();
        if cur.lines().any(|l| l.trim() == pattern) {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .with_context(|| format!("無法寫入 {}", path.display()))?;
        let sep = if cur.is_empty() || cur.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        writeln!(f, "{sep}{pattern}")?;
        Ok(())
    }

    pub fn branch_exists(&self, branch: &str) -> Result<bool> {
        check_branch(&self.root, branch)?;
        let mut c = git(&self.root);
        c.args(["rev-parse", "--verify", "--quiet"])
            .arg(format!("refs/heads/{branch}"));
        Ok(output(c, &[1])?.status.success())
    }

    /// 刪掉一個分支（沒合併也刪）。
    pub fn delete_branch(&self, branch: &str) -> Result<()> {
        check_branch(&self.root, branch)?;
        let mut c = git(&self.root);
        c.args(["branch", "-D", "--", branch]);
        run(c)?;
        Ok(())
    }

    /// 相對 HEAD 的完整 diff（統一格式的文字，交接時帶給接手的代理），含未追蹤的檔案（整個是新增）。
    /// 太大的未追蹤檔案不放內容，變更清單裡有它。
    pub fn patch(&self) -> Result<String> {
        let head = self.head()?;
        let base = self.base(&head)?;
        let index = self.temp_index()?;
        // 只登記有這些檔案，不把內容寫進倉庫。
        let mut c = index.git(&self.root);
        c.args(["add", "--intent-to-add", "--", "."]);
        run(c)?;
        let mut c = index.git(&self.root);
        c.args([
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "-M",
            "-U3",
            &base,
            "--",
            ".",
        ]);
        for f in self.files_against(&base)? {
            if f.status == Status::Untracked
                && std::fs::metadata(self.root.join(&f.path))
                    .is_ok_and(|m| m.len() > MAX_UNTRACKED_BYTES)
            {
                c.arg(format!(":(exclude,literal){}", f.path));
            }
        }
        Ok(String::from_utf8_lossy(&run(c)?).into_owned())
    }

    /// 一個檔案相對 HEAD 的 diff（未追蹤的檔案整個是新增）。`old_path`：改名前的路徑。
    pub fn diff(&self, path: &str, old_path: Option<&str>) -> Result<FileDiff> {
        let head = self.head()?;
        let base = self.base(&head)?;
        let mut c = git(&self.root);
        c.args(["ls-files", "--error-unmatch", "--", path]);
        let tracked =
            output(c, &[1])?.status.success() || old_path.is_some() || self.in_tree(&base, path)?;
        let mut c = git(&self.root);
        if tracked {
            c.args([
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "-M",
                "-U3",
                &base,
                "--",
            ]);
            if let Some(old) = old_path {
                c.arg(old);
            }
            c.arg(path);
            let out = run(c)?;
            Ok(parse_diff(path, old_path, &out))
        } else {
            // 未追蹤：和空檔案比（有差異時 git 以 1 結束）。
            c.args([
                "diff",
                "--no-index",
                "--no-ext-diff",
                "--no-textconv",
                "-U3",
                "--",
                // git 自己認得 /dev/null（Windows 上也是）。
                "/dev/null",
                path,
            ]);
            let out = output(c, &[1])?.stdout;
            Ok(parse_diff(path, None, &out))
        }
    }

    fn in_tree(&self, base: &str, path: &str) -> Result<bool> {
        let mut c = git(&self.root);
        c.args(["cat-file", "-e", &format!("{base}:{path}")]);
        Ok(output(c, &[1, 128])?.status.success())
    }

    pub fn worktrees(&self) -> Result<Vec<Worktree>> {
        let mut c = git(&self.root);
        c.args(["worktree", "list", "--porcelain", "-z"]);
        Ok(parse_worktrees(&fields(&run(c)?)))
    }

    /// 在 `path` 開一個新的 worktree，從 `base`（預設 HEAD）開出新分支 `branch`。
    pub fn add_worktree(&self, path: &Path, branch: &str, base: Option<&str>) -> Result<Repo> {
        check_branch(&self.root, branch)?;
        if path.exists() {
            bail!("{} 已經存在", path.display());
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("無法建立 {}", parent.display()))?;
        }
        let mut c = git(&self.root);
        c.args(["worktree", "add", "--quiet", "-b", branch])
            .arg(plain(path).as_ref())
            .arg(base.unwrap_or("HEAD"));
        run(c)?;
        Repo::discover(path)?
            .ok_or_else(|| anyhow!(t!("g-not-worktree", path = path.display().to_string())))
    }

    /// 拿掉一個 worktree（不刪分支）。有沒提交的變更時要 `force`。
    pub fn remove_worktree(&self, path: &Path, force: bool) -> Result<()> {
        let mut c = git(&self.root);
        c.args(["worktree", "remove"]);
        if force {
            c.arg("--force");
        }
        c.arg(plain(path).as_ref());
        run(c)?;
        Ok(())
    }
}

/// 給 git 的提交（並行執行記下的基準）：不能被當成選項。
fn check_rev(rev: &str) -> Result<()> {
    if rev.is_empty() || rev.starts_with('-') || rev.contains(char::is_whitespace) {
        bail!("不是提交：{rev:?}");
    }
    Ok(())
}

/// `git check-ref-format --branch`：分支名不合法就拒絕（它也會進到命令列）。
fn check_branch(dir: &Path, branch: &str) -> Result<()> {
    if branch.starts_with('-') {
        bail!("分支名不能以 - 開頭：{branch}");
    }
    let mut c = git(dir);
    c.args(["check-ref-format", "--branch", branch]);
    output(c, &[])
        .map(|_| ())
        .map_err(|_| anyhow!("不合法的分支名：{branch}"))
}

/// 未追蹤檔案的行數與是不是二進位（前 8 KB 有 NUL，或太大）。
fn count_lines(path: &Path) -> (u32, bool) {
    let Ok(meta) = std::fs::metadata(path) else {
        return (0, false);
    };
    if !meta.is_file() {
        return (0, false);
    }
    if meta.len() > MAX_UNTRACKED_BYTES {
        return (0, true);
    }
    let Ok(bytes) = std::fs::read(path) else {
        return (0, false);
    };
    if bytes.iter().take(8000).any(|&b| b == 0) {
        return (0, true);
    }
    let mut n = bytes.iter().filter(|&&b| b == b'\n').count();
    if bytes.last().is_some_and(|&b| b != b'\n') {
        n += 1;
    }
    (n as u32, false)
}

/// `git diff --name-status -z`：`M\0path\0`、`R100\0old\0new\0` …
fn parse_name_status(f: &[String]) -> Vec<FileChange> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < f.len() {
        let code = f[i].as_str();
        if code.is_empty() {
            i += 1;
            continue;
        }
        let status = match code.as_bytes()[0] {
            b'A' => Status::Added,
            b'D' => Status::Deleted,
            b'R' => Status::Renamed,
            b'C' => Status::Copied,
            b'T' => Status::TypeChanged,
            b'U' => Status::Conflicted,
            _ => Status::Modified,
        };
        let two = matches!(status, Status::Renamed | Status::Copied);
        let (old_path, path) = if two {
            (f.get(i + 1).cloned(), f.get(i + 2).cloned())
        } else {
            (None, f.get(i + 1).cloned())
        };
        i += if two { 3 } else { 2 };
        if let Some(path) = path {
            out.push(FileChange {
                path,
                old_path,
                status,
                insertions: 0,
                deletions: 0,
                binary: false,
            });
        }
    }
    out
}

/// `git diff --numstat -z`：`ins\tdel\tpath\0`；改名是 `ins\tdel\t\0old\0new\0`；二進位是 `-\t-\t`。
fn parse_numstat(f: &[String]) -> std::collections::HashMap<String, (u32, u32, bool)> {
    let mut out = std::collections::HashMap::new();
    let mut i = 0;
    while i < f.len() {
        let rec = &f[i];
        let mut parts = rec.splitn(3, '\t');
        let (Some(ins), Some(del), Some(path)) = (parts.next(), parts.next(), parts.next()) else {
            i += 1;
            continue;
        };
        let (path, step) = if path.is_empty() {
            (f.get(i + 2).cloned().unwrap_or_default(), 3)
        } else {
            (path.to_owned(), 1)
        };
        let binary = ins == "-";
        out.insert(
            path,
            (ins.parse().unwrap_or(0), del.parse().unwrap_or(0), binary),
        );
        i += step;
    }
    out
}

fn parse_worktrees(f: &[String]) -> Vec<Worktree> {
    let mut out: Vec<Worktree> = Vec::new();
    let mut cur: Option<Worktree> = None;
    for field in f {
        if field.is_empty() {
            out.extend(cur.take());
            continue;
        }
        let (key, value) = field.split_once(' ').unwrap_or((field.as_str(), ""));
        match key {
            "worktree" => {
                out.extend(cur.take());
                cur = Some(Worktree {
                    path: PathBuf::from(value),
                    head: Head::default(),
                    main: out.is_empty(),
                    locked: false,
                    prunable: false,
                });
            }
            "HEAD" => {
                if let Some(w) = &mut cur {
                    w.head.sha = Some(value.to_owned()).filter(|s| !s.chars().all(|c| c == '0'));
                }
            }
            "branch" => {
                if let Some(w) = &mut cur {
                    w.head.branch = Some(
                        value
                            .strip_prefix("refs/heads/")
                            .unwrap_or(value)
                            .to_owned(),
                    );
                }
            }
            "locked" => {
                if let Some(w) = &mut cur {
                    w.locked = true;
                }
            }
            "prunable" => {
                if let Some(w) = &mut cur {
                    w.prunable = true;
                }
            }
            _ => {}
        }
    }
    out.extend(cur);
    out
}

/// 解析一個檔案的統一 diff。
pub fn parse_diff(path: &str, old_path: Option<&str>, raw: &[u8]) -> FileDiff {
    let text = String::from_utf8_lossy(raw);
    let mut d = FileDiff {
        path: path.to_owned(),
        old_path: old_path.map(str::to_owned),
        ..FileDiff::default()
    };
    let mut lines = 0usize;
    let (mut old_no, mut new_no) = (0u32, 0u32);
    for l in text.split('\n') {
        if let Some(rest) = l.strip_prefix("@@ ") {
            let Some((ranges, section)) = rest.split_once(" @@") else {
                continue;
            };
            let mut it = ranges.split(' ');
            let (os, ol) = range(it.next().unwrap_or("").trim_start_matches('-'));
            let (ns, nl) = range(it.next().unwrap_or("").trim_start_matches('+'));
            (old_no, new_no) = (os, ns);
            d.hunks.push(Hunk {
                old_start: os,
                old_lines: ol,
                new_start: ns,
                new_lines: nl,
                section: section.trim().to_owned(),
                lines: Vec::new(),
            });
            continue;
        }
        if l.starts_with("Binary files ") || l == "GIT binary patch" {
            d.binary = true;
            continue;
        }
        let Some(h) = d.hunks.last_mut() else {
            continue; // 檔頭（diff --git、index、---、+++）
        };
        if lines >= MAX_DIFF_LINES {
            d.truncated = true;
            break;
        }
        let (kind, body) = match l.as_bytes().first() {
            Some(b' ') => (LineKind::Context, &l[1..]),
            Some(b'+') => (LineKind::Add, &l[1..]),
            Some(b'-') => (LineKind::Del, &l[1..]),
            // 「\ No newline at end of file」與結尾的空字串
            _ => continue,
        };
        let line = match kind {
            LineKind::Context => {
                old_no += 1;
                new_no += 1;
                Line {
                    kind,
                    old: Some(old_no - 1),
                    new: Some(new_no - 1),
                    text: body.to_owned(),
                }
            }
            LineKind::Add => {
                new_no += 1;
                Line {
                    kind,
                    old: None,
                    new: Some(new_no - 1),
                    text: body.to_owned(),
                }
            }
            LineKind::Del => {
                old_no += 1;
                Line {
                    kind,
                    old: Some(old_no - 1),
                    new: None,
                    text: body.to_owned(),
                }
            }
        };
        h.lines.push(line);
        lines += 1;
    }
    d
}

/// `12,3` → (12, 3)；`12` → (12, 1)。
fn range(s: &str) -> (u32, u32) {
    match s.split_once(',') {
        Some((a, b)) => (a.parse().unwrap_or(0), b.parse().unwrap_or(0)),
        None => (s.parse().unwrap_or(0), 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn temp_dir() -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "pg{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // macOS 的 /var 是 /private/var 的連結：git 回報的是真正的路徑。
        dir.canonicalize().unwrap()
    }

    /// 測試自己的 git：不讀使用者與系統的設定（簽署、hook 路徑等）。
    fn sh_git(dir: &Path, args: &[&str]) {
        let st = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "init.defaultBranch=main",
            ])
            .args(args)
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(st.success(), "git {args:?}");
    }

    fn write(dir: &Path, path: &str, body: &str) {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    fn repo_with_commit() -> (PathBuf, Repo) {
        let dir = temp_dir();
        sh_git(&dir, &["init", "-q"]);
        // sh_git 不讀系統設定，plume-git 會讀（Git for Windows 的系統設定有 core.autocrlf=true）：
        // 倉庫自己的設定兩邊都讀，寫在這裡，worktree 取出與提交才會一致。
        sh_git(&dir, &["config", "core.autocrlf", "false"]);
        write(&dir, "src/a.rs", "fn a() {\n    1\n}\n");
        write(&dir, "old.txt", "keep\nthis\nfile\nalmost\nthe same\n");
        write(&dir, "gone.txt", "bye\n");
        write(&dir, ".gitignore", "target/\n");
        sh_git(&dir, &["add", "-A"]);
        sh_git(&dir, &["commit", "-q", "-m", "init"]);
        let repo = Repo::discover(&dir.join("src")).unwrap().unwrap();
        (dir, repo)
    }

    #[test]
    fn outside_a_repo_is_none() {
        let dir = temp_dir();
        assert_eq!(Repo::discover(&dir).unwrap(), None);
    }

    #[test]
    fn changes_cover_edits_renames_deletions_and_untracked_files() {
        let (dir, repo) = repo_with_commit();
        assert_eq!(repo.root().canonicalize().unwrap(), dir);
        let head = repo.head().unwrap();
        assert_eq!(head.branch.as_deref(), Some("main"));
        assert_eq!(head.sha.as_ref().map(String::len), Some(40));
        assert!(repo.changes().unwrap().files.is_empty());

        write(&dir, "src/a.rs", "fn a() {\n    2\n}\n\nfn b() {}\n");
        sh_git(&dir, &["mv", "old.txt", "renamed.txt"]);
        std::fs::remove_file(dir.join("gone.txt")).unwrap();
        write(&dir, "new.md", "one\ntwo\nthree");
        write(&dir, "target/build.log", "ignored\n");
        std::fs::write(dir.join("blob.bin"), [0u8, 1, 2, 3]).unwrap();
        let ch = repo.changes().unwrap();
        let got: Vec<_> = ch
            .files
            .iter()
            .map(|f| {
                (
                    f.path.as_str(),
                    f.old_path.as_deref(),
                    f.status,
                    f.insertions,
                    f.deletions,
                    f.binary,
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("blob.bin", None, Status::Untracked, 0, 0, true),
                ("gone.txt", None, Status::Deleted, 0, 1, false),
                ("new.md", None, Status::Untracked, 3, 0, false),
                ("renamed.txt", Some("old.txt"), Status::Renamed, 0, 0, false),
                ("src/a.rs", None, Status::Modified, 3, 1, false),
            ]
        );
        assert_eq!(
            ch.stat(),
            DiffStat {
                files: 5,
                insertions: 6,
                deletions: 2
            }
        );
        assert_eq!(ch.stat().to_string(), "5 個檔案 · +6 −2");
    }

    #[test]
    fn diffs_number_their_lines() {
        let (dir, repo) = repo_with_commit();
        write(&dir, "src/a.rs", "fn a() {\n    2\n}\n\nfn b() {}\n");
        let d = repo.diff("src/a.rs", None).unwrap();
        assert!(!d.binary && !d.truncated);
        assert_eq!(d.hunks.len(), 1);
        let h = &d.hunks[0];
        assert_eq!(
            (h.old_start, h.old_lines, h.new_start, h.new_lines),
            (1, 3, 1, 5)
        );
        let lines: Vec<_> = h
            .lines
            .iter()
            .map(|l| (l.kind, l.old, l.new, l.text.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                (LineKind::Context, Some(1), Some(1), "fn a() {"),
                (LineKind::Del, Some(2), None, "    1"),
                (LineKind::Add, None, Some(2), "    2"),
                (LineKind::Context, Some(3), Some(3), "}"),
                (LineKind::Add, None, Some(4), ""),
                (LineKind::Add, None, Some(5), "fn b() {}"),
            ]
        );

        // 整個工作目錄的 diff（交接用）：已追蹤的檔案，含 a/ b/ 前綴。
        let patch = repo.patch().unwrap();
        assert!(
            patch.starts_with("diff --git a/src/a.rs b/src/a.rs\n"),
            "{patch}"
        );
        assert!(patch.contains("\n-    1\n+    2\n"));

        // 未追蹤的檔案：整個是新增。
        write(&dir, "new.md", "one\ntwo");
        let d = repo.diff("new.md", None).unwrap();
        let lines: Vec<_> = d.hunks[0]
            .lines
            .iter()
            .map(|l| (l.kind, l.new, l.text.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                (LineKind::Add, Some(1), "one"),
                (LineKind::Add, Some(2), "two")
            ]
        );

        // 刪掉的檔案：整個是刪除。
        std::fs::remove_file(dir.join("gone.txt")).unwrap();
        let d = repo.diff("gone.txt", None).unwrap();
        assert_eq!(d.hunks[0].lines[0].kind, LineKind::Del);

        // 二進位。
        std::fs::write(dir.join("blob.bin"), [0u8, 1, 2, 3]).unwrap();
        assert!(repo.diff("blob.bin", None).unwrap().binary);
    }

    #[test]
    fn a_repo_without_commits_compares_with_the_empty_tree() {
        let dir = temp_dir();
        sh_git(&dir, &["init", "-q"]);
        write(&dir, "a.txt", "x\ny\n");
        sh_git(&dir, &["add", "a.txt"]);
        write(&dir, "b.txt", "z\n");
        let repo = Repo::discover(&dir).unwrap().unwrap();
        assert_eq!(repo.head().unwrap().sha, None);
        let ch = repo.changes().unwrap();
        let got: Vec<_> = ch
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.status, f.insertions))
            .collect();
        assert_eq!(
            got,
            [("a.txt", Status::Added, 2), ("b.txt", Status::Untracked, 1)]
        );
        assert_eq!(repo.diff("a.txt", None).unwrap().hunks[0].lines.len(), 2);
    }

    #[test]
    fn worktrees_are_created_listed_and_removed() {
        let (dir, repo) = repo_with_commit();
        let wt_path = temp_dir().join("wt").join("feat-auth");
        assert!(repo.add_worktree(&wt_path, "-x", None).is_err());
        assert!(repo.add_worktree(&wt_path, "bad..name", None).is_err());
        let wt = repo.add_worktree(&wt_path, "feat/auth", None).unwrap();
        assert_eq!(wt.common_dir(), repo.common_dir());
        assert_eq!(wt.head().unwrap().branch.as_deref(), Some("feat/auth"));
        assert_eq!(wt.head().unwrap().sha, repo.head().unwrap().sha);
        write(&wt_path, "src/a.rs", "changed\n");
        assert_eq!(wt.changes().unwrap().files.len(), 1);
        assert!(repo.changes().unwrap().files.is_empty());

        let list = repo.worktrees().unwrap();
        assert_eq!(list.len(), 2);
        assert!(list[0].main && list[0].path.canonicalize().unwrap() == dir);
        assert_eq!(list[1].head.branch.as_deref(), Some("feat/auth"));
        assert!(!list[1].main);

        // 有沒提交的變更：不 force 就不拿掉。
        assert!(repo.remove_worktree(&wt_path, false).is_err());
        repo.remove_worktree(&wt_path, true).unwrap();
        assert!(!wt_path.exists());
        assert_eq!(repo.worktrees().unwrap().len(), 1);
    }

    #[test]
    fn a_worktree_snapshot_applies_to_the_main_checkout() {
        let (dir, repo) = repo_with_commit();
        let base = repo.head().unwrap().sha.unwrap();
        let wt_path = dir.join(".plume/worktrees/p-1-claude");
        repo.exclude("/.plume/").unwrap();
        repo.exclude("/.plume/").unwrap();
        let exclude = std::fs::read_to_string(repo.common_dir().join("info/exclude")).unwrap();
        assert_eq!(exclude.matches("/.plume/").count(), 1, "{exclude}");
        assert!(!repo.branch_exists("plume/p-1-claude").unwrap());
        let wt = repo
            .add_worktree(&wt_path, "plume/p-1-claude", Some(&base))
            .unwrap();
        assert!(repo.branch_exists("plume/p-1-claude").unwrap());
        assert!(
            repo.changes().unwrap().files.is_empty(),
            "the worktree inside the repo is ignored"
        );
        // 代理提交了一部分，又留了沒提交的修改與新檔案。
        write(&wt_path, "src/a.rs", "fn a() {\n    2\n}\n");
        sh_git(&wt_path, &["commit", "-q", "-am", "lane"]);
        write(&wt_path, "old.txt", "keep\nthis\nfile\nalmost\nthe same!\n");
        write(&wt_path, "src/new.rs", "pub fn new() {}\n");
        assert_eq!(wt.changes().unwrap().files.len(), 2, "relative to HEAD");
        let since = wt.changes_since(&base).unwrap();
        let names: Vec<&str> = since.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(names, ["old.txt", "src/a.rs", "src/new.rs"]);
        assert!(wt.changes_since("--output=x").is_err());

        let patch = wt.snapshot(&base).unwrap();
        repo.apply(&patch, true).unwrap();
        repo.apply(&patch, false).unwrap();
        let main = repo.changes().unwrap();
        let names: Vec<&str> = main.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(names, ["old.txt", "src/a.rs", "src/new.rs"]);
        assert_eq!(
            std::fs::read_to_string(dir.join("src/a.rs")).unwrap(),
            "fn a() {\n    2\n}\n"
        );
        // 已經套過：再套一次套不上，什麼都不改。
        let err = repo.apply(&patch, true).unwrap_err().to_string();
        assert!(!err.is_empty());

        repo.remove_worktree(&wt_path, true).unwrap();
        repo.delete_branch("plume/p-1-claude").unwrap();
        assert!(!repo.branch_exists("plume/p-1-claude").unwrap());
    }

    fn index_bytes(dir: &Path) -> Vec<u8> {
        std::fs::read(dir.join(".git/index")).unwrap()
    }

    #[test]
    fn the_full_patch_has_new_files_and_leaves_the_index_alone() {
        let (dir, repo) = repo_with_commit();
        write(&dir, "src/a.rs", "fn a() {\n    2\n}\n");
        write(&dir, "src/new file.rs", "pub fn new() {}\n");
        write(&dir, "target/out.txt", "ignored\n");
        write(&dir, "huge.log", &"x\n".repeat(3 << 20));
        let before = index_bytes(&dir);
        let p = repo.patch().unwrap();
        assert!(p.contains("+    2"), "{p}");
        assert!(p.contains("+pub fn new() {}"), "{p}");
        assert!(p.contains("new file mode"), "{p}");
        assert!(!p.contains("ignored") && !p.contains("huge.log"), "{p}");
        assert_eq!(index_bytes(&dir), before);
        // 量一個 worktree 也不動它的 index（代理自己暫存到一半的東西）。
        let base = repo.head().unwrap().sha.unwrap();
        assert!(!repo.snapshot(&base).unwrap().is_empty());
        assert_eq!(index_bytes(&dir), before);
    }

    #[test]
    fn a_repo_without_commits_gives_a_full_patch_too() {
        let dir = temp_dir();
        sh_git(&dir, &["init", "-q"]);
        write(&dir, "a.txt", "one\n");
        let repo = Repo::discover(&dir).unwrap().unwrap();
        assert!(repo.patch().unwrap().contains("+one"));
    }

    #[test]
    fn the_working_tree_becomes_a_commit_without_moving_anything() {
        let (dir, repo) = repo_with_commit();
        let head = repo.head().unwrap().sha.unwrap();
        assert_eq!(repo.stash_commit("x").unwrap().unwrap(), head, "clean");
        write(&dir, "src/a.rs", "fn a() {\n    2\n}\n");
        write(&dir, "src/new.rs", "pub fn new() {}\n");
        let before = index_bytes(&dir);
        let c = repo.stash_commit("wip").unwrap().unwrap();
        assert_ne!(c, head);
        assert_eq!(repo.head().unwrap().sha.unwrap(), head);
        assert_eq!(index_bytes(&dir), before);
        assert_eq!(repo.changes().unwrap().files.len(), 2);

        // worktree 從它開出：一開始就有沒提交的變更，相對它又沒有變更。
        let path = dir.join(".plume/worktrees/p-1-claude");
        repo.exclude("/.plume/").unwrap();
        let wt = repo.add_worktree(&path, "plume/p-1", Some(&c)).unwrap();
        assert!(path.join("src/new.rs").exists());
        assert!(wt.changes_since(&c).unwrap().files.is_empty());
        // 代理接著改：只有它的修改套回來，你的變更不會再套一次。
        write(&path, "src/new.rs", "pub fn new() -> u8 { 1 }\n");
        let patch = wt.snapshot(&c).unwrap();
        repo.apply(&patch, true).unwrap();
        repo.apply(&patch, false).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("src/new.rs")).unwrap(),
            "pub fn new() -> u8 { 1 }\n"
        );
    }

    #[test]
    fn a_patch_is_merged_when_both_sides_changed_nearby_lines() {
        let (dir, repo) = repo_with_commit();
        let body = |a: &str, z: &str| format!("{a}\nb\nc\nd\n{z}\n");
        write(&dir, "f.txt", &body("a", "z"));
        sh_git(&dir, &["add", "-A"]);
        sh_git(&dir, &["commit", "-q", "-m", "f"]);
        let base = repo.head().unwrap().sha.unwrap();
        repo.exclude("/.plume/").unwrap();
        let path = dir.join(".plume/worktrees/p-1");
        let wt = repo.add_worktree(&path, "plume/p-1", Some(&base)).unwrap();
        write(&path, "f.txt", &body("a", "Z"));
        let patch = wt.snapshot(&base).unwrap();
        // 這邊改了 patch 上下文裡的一行：直接套不上，三方合併可以。
        write(&dir, "f.txt", "a\nb\nC\nd\nz\n");
        assert!(repo.apply(&patch, true).is_err());
        let before = index_bytes(&dir);
        let merged = repo.merge_patch(&patch).unwrap().expect("merges");
        repo.apply(&merged, true).unwrap();
        repo.apply(&merged, false).unwrap();
        let read = || std::fs::read_to_string(dir.join("f.txt")).unwrap();
        assert_eq!(read(), "a\nb\nC\nd\nZ\n");
        repo.unapply(&merged).unwrap();
        assert_eq!(read(), "a\nb\nC\nd\nz\n");
        assert_eq!(index_bytes(&dir), before);
        // 改了同一行：有衝突，不給 patch，檔案不動。
        write(&dir, "f.txt", &body("a", "mine"));
        assert!(repo.merge_patch(&patch).unwrap().is_none());
        assert_eq!(
            std::fs::read_to_string(dir.join("f.txt")).unwrap(),
            body("a", "mine")
        );
    }

    #[test]
    fn verbatim_windows_paths_are_plain_for_git() {
        assert_eq!(plain(Path::new("/tmp/x")).as_ref(), Path::new("/tmp/x"));
        #[cfg(windows)]
        {
            assert_eq!(
                plain(Path::new(r"\\?\C:\Users\a")).as_ref(),
                Path::new(r"C:\Users\a")
            );
            assert_eq!(
                plain(Path::new(r"\\?\UNC\server\share")).as_ref(),
                Path::new(r"\\?\UNC\server\share")
            );
        }
    }

    #[test]
    fn parses_hunk_headers_and_no_newline_markers() {
        let raw = b"diff --git a/x b/x\nindex 1..2 100644\n--- a/x\n+++ b/x\n@@ -3 +3,2 @@ fn main() {\n-a\n\\ No newline at end of file\n+a\n+b\n";
        let d = parse_diff("x", None, raw);
        let h = &d.hunks[0];
        assert_eq!(
            (
                h.old_start,
                h.old_lines,
                h.new_start,
                h.new_lines,
                h.section.as_str()
            ),
            (3, 1, 3, 2, "fn main() {")
        );
        assert_eq!(h.lines.len(), 3);
        assert_eq!(h.lines[2].new, Some(4));
    }
}
