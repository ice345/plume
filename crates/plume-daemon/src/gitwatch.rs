//! 終端所在的 git 工作目錄與它的變更（M4-01）。
//!
//! 終端的目錄：代理報的工作目錄 > 前景程序的工作目錄 > shell 的 > 開終端時的。
//! 什麼時候重算：輸出停下來（檢查點）、代理做完一步或狀態變了、接回時標成「該算了」，
//! 每秒的 ticker 看到該算了、離上次至少 [`MIN_GAP`] 才算（代理連續改檔案時不會一直跑 git）；
//! 在倉庫裡的終端每 [`PERIOD`] 也算一次（別的程式改了檔案）。算完摘要變了才發 `Event::Git`。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use plume_git::Repo;
use plume_ipc::GitSummary;

/// 兩次重算之間至少隔多久。
pub const MIN_GAP: Duration = Duration::from_millis(1500);
/// 沒有動靜時多久算一次。
pub const PERIOD: Duration = Duration::from_secs(30);
/// 目錄 → 倉庫的快取多久有效（`git rev-parse` 一次幾毫秒，但每秒每個終端都問就浪費）。
const DISCOVER_TTL: Duration = Duration::from_secs(10);

/// 一個終端的狀態。
#[derive(Debug, Default)]
pub struct Watch {
    /// 上次發出去的摘要。
    pub summary: Option<GitSummary>,
    /// 上次的變更指紋（見 [`fingerprint`]）：行數沒變、內容變了也要通知。
    pub print: u64,
    /// 有動靜，該重算了。
    pub dirty: bool,
    /// 上次算完的時間；還沒算過是 None。
    pub last: Option<Instant>,
    /// 正在算（同一個終端不同時算兩次）。
    pub busy: bool,
}

impl Watch {
    /// 現在該不該算：沒算過、有動靜且離上次夠久、或在倉庫裡且太久沒算。
    pub fn due(&self, now: Instant) -> bool {
        if self.busy {
            return false;
        }
        match self.last {
            None => true,
            Some(t) => {
                let gap = now.saturating_duration_since(t);
                (self.dirty && gap >= MIN_GAP) || (self.summary.is_some() && gap >= PERIOD)
            }
        }
    }
}

/// 目錄 → 倉庫（含「不是倉庫」）的快取。
#[derive(Default)]
pub struct Repos {
    cache: Mutex<HashMap<PathBuf, (Option<Repo>, Instant)>>,
}

impl Repos {
    pub fn find(&self, dir: &Path) -> Option<Repo> {
        let now = Instant::now();
        if let Some((repo, at)) = self.cache.lock().unwrap().get(dir)
            && now.saturating_duration_since(*at) < DISCOVER_TTL
        {
            return repo.clone();
        }
        let repo = match Repo::discover(dir) {
            Ok(r) => r,
            Err(e) => {
                log::debug!("git：{}：{e:#}", dir.display());
                None
            }
        };
        let mut cache = self.cache.lock().unwrap();
        if cache.len() > 256 {
            cache.retain(|_, (_, at)| now.saturating_duration_since(*at) < DISCOVER_TTL);
        }
        cache.insert(dir.to_path_buf(), (repo.clone(), now));
        repo
    }
}

/// 變更的指紋：每個檔案的路徑、狀態、增刪行數，加上工作目錄裡那個檔案的修改時間與大小。
/// 改了一行已經新增的內容時行數不變，但修改時間變了。
pub fn fingerprint(root: &Path, changes: &plume_git::Changes) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    changes.head.sha.hash(&mut h);
    for f in &changes.files {
        f.path.hash(&mut h);
        f.old_path.hash(&mut h);
        f.status.mark().hash(&mut h);
        (f.insertions, f.deletions, f.binary).hash(&mut h);
        if let Ok(m) = std::fs::symlink_metadata(root.join(&f.path)) {
            m.len().hash(&mut h);
            m.modified().ok().hash(&mut h);
        }
    }
    h.finish()
}

/// diff 要的路徑：相對工作目錄、不往上跳（它會進到 git 的命令列）。
pub fn check_path(path: &str) -> anyhow::Result<()> {
    let p = Path::new(path);
    if path.is_empty()
        || p.is_absolute()
        || path.starts_with('-')
        || p.components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        anyhow::bail!("不是工作目錄裡的相對路徑：{path}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_waits_for_a_gap_and_a_reason() {
        let t0 = Instant::now();
        let mut w = Watch::default();
        assert!(w.due(t0));
        w.last = Some(t0);
        assert!(
            !w.due(t0 + Duration::from_secs(60)),
            "不在倉庫、沒動靜：不算"
        );
        w.dirty = true;
        assert!(!w.due(t0 + Duration::from_millis(500)));
        assert!(w.due(t0 + MIN_GAP));
        w.busy = true;
        assert!(!w.due(t0 + MIN_GAP));
        w.busy = false;
        w.dirty = false;
        w.summary = Some(GitSummary::default());
        assert!(!w.due(t0 + MIN_GAP));
        assert!(w.due(t0 + PERIOD));
    }

    #[test]
    fn diff_paths_stay_inside_the_worktree() {
        assert!(check_path("src/a.rs").is_ok());
        assert!(check_path("a b/c.txt").is_ok());
        for bad in ["", "/etc/passwd", "../x", "a/../../x", "-x", "./a"] {
            assert!(check_path(bad).is_err(), "{bad}");
        }
    }
}
