//! 存不存得下來（M5-03）：把資料庫的錯誤翻成使用者看得懂的一句話。
//!
//! 存檔失敗時 plumed 照常跑（終端、代理不受影響），只是 plumed 重啟後少掉最近的內容；
//! 這句話經 `Event::Storage` 與 hello 的回應交給 GUI 與 `plume ls`。視窗底部可能截斷，
//! 所以先說結果，路徑放最後。

use std::path::Path;

use plume_i18n::t;

enum Cause {
    Full,
    Permission,
    Other,
}

fn cause(e: &anyhow::Error) -> Cause {
    let lower = format!("{e:#}").to_lowercase();
    if lower.contains("disk is full") || lower.contains("no space left") {
        Cause::Full
    } else if [
        "readonly",
        "read-only",
        "permission denied",
        "not permitted",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        Cause::Permission
    } else {
        Cause::Other
    }
}

/// 寫入失敗的原因。
pub fn write_problem(db: Option<&Path>, what: &str, e: &anyhow::Error) -> String {
    let at = db.map_or_else(String::new, |p| p.display().to_string());
    match cause(e) {
        Cause::Full => t!("store-full"),
        Cause::Permission => t!("store-no-permission", path = at),
        Cause::Other => t!("store-failed", what = what, e = format!("{e:#}")),
    }
}

/// 資料庫打不開（這次完全不會保存）。
pub fn open_problem(db: &Path, e: &anyhow::Error) -> String {
    let at = db.display().to_string();
    match cause(e) {
        Cause::Full => t!("store-open-full", path = at),
        Cause::Permission => t!("store-open-no-permission", path = at),
        Cause::Other => t!("store-open-failed", e = format!("{e:#}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err(s: &str) -> anyhow::Error {
        anyhow::anyhow!("{s}").context("存回滾")
    }

    #[test]
    fn explains_full_disks_and_permissions() {
        let db = Path::new("/x/plume.db");
        let w = |m: &str| write_problem(Some(db), "存回滾", &err(m));
        assert!(w("database or disk is full").starts_with("磁碟滿了"));
        assert!(w("No space left on device (os error 28)").starts_with("磁碟滿了"));
        assert_eq!(
            w("attempt to write a readonly database"),
            "沒有權限寫入資料庫：終端的回滾與交接存不下來（/x/plume.db）"
        );
        assert!(write_problem(None, "存佈局", &err("boom")).contains("存佈局失敗"));
        let o = |m: &str| open_problem(db, &err(m));
        assert!(
            o("unable to open database file: Permission denied (os error 13)")
                .starts_with("沒有權限開啟資料庫")
        );
        // chflags uchg、沙盒：EPERM。
        assert_eq!(
            o("無法建立 /x/plume.db: Operation not permitted (os error 1)"),
            "沒有權限開啟資料庫：這次不會保存終端與交接（/x/plume.db）"
        );
    }
}
