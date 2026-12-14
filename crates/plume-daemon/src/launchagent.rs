//! macOS 的 LaunchAgent：登入時啟動 plumed，當掉時由 launchd 重新啟動。
//!
//! 不裝也能用：GUI 與 CLI 找不到 daemon 時會自己啟動它。裝了以後，登入後代理就能在開 Plume
//! 之前透過 `plume spawn` 開會話，plumed 當掉也會自己回來。
//!
//! `KeepAlive.SuccessfulExit = false`：只有不正常結束才重啟。`plume` 要求的 shutdown、SIGTERM、
//! 「已經有一個在跑」都以 0 結束，launchd 不會把它拉回來。
//!
//! 打包成 .app（M5）以後改用 `SMAppService.agent`，這裡的 plist 是給開發版用的。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

/// launchd 的標籤，也是 plist 的檔名。
pub const LABEL: &str = "app.plume.plumed";

/// `~/Library/LaunchAgents`。
pub fn agents_dir() -> Result<PathBuf> {
    let home = std::env::var_os("HOME").context("沒有 HOME")?;
    Ok(PathBuf::from(home).join("Library/LaunchAgents"))
}

pub fn plist_path(dir: &Path) -> PathBuf {
    dir.join(format!("{LABEL}.plist"))
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// plist 的內容。`socket` 是安裝時 `PLUME_SOCKET` 指定的位置（沒有就用預設，不寫進去）。
pub fn plist(plumed: &Path, log: &Path, socket: Option<&Path>) -> String {
    let path = |p: &Path| xml(&p.to_string_lossy());
    let env = match socket {
        Some(s) => format!(
            "\t<key>EnvironmentVariables</key>\n\t<dict>\n\t\t<key>PLUME_SOCKET</key>\n\t\t<string>{}</string>\n\t</dict>\n",
            path(s)
        ),
        None => String::new(),
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{LABEL}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{plumed}</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>KeepAlive</key>
	<dict>
		<key>SuccessfulExit</key>
		<false/>
	</dict>
	<key>ProcessType</key>
	<string>Interactive</string>
	<key>StandardOutPath</key>
	<string>{log}</string>
	<key>StandardErrorPath</key>
	<string>{log}</string>
{env}</dict>
</plist>
"#,
        plumed = path(plumed),
        log = path(log),
    )
}

/// `gui/<uid>`：目前登入使用者的 launchd 網域。
fn domain() -> String {
    // SAFETY：getuid 沒有前置條件、不會失敗。
    format!("gui/{}", unsafe { libc::getuid() })
}

fn launchctl(args: &[&str]) -> Result<std::process::Output> {
    Command::new("/bin/launchctl")
        .args(args)
        .output()
        .context("無法執行 launchctl")
}

/// 寫入 plist；`load` 時再交給 launchd（已載入的先卸下，換成新的設定）。
pub fn install(plumed: &Path, dir: &Path, socket: &Path, load: bool) -> Result<PathBuf> {
    if !plumed.is_file() {
        bail!("找不到 plumed：{}", plumed.display());
    }
    let plumed = std::fs::canonicalize(plumed)?;
    // launchd 不會幫 log 建目錄。
    let parent = socket.parent().context("socket 路徑沒有上層目錄")?;
    plume_ipc::private_dir(parent)?;
    let log = plume_ipc::sibling(socket, "plumed.log");
    let custom = std::env::var_os("PLUME_SOCKET").is_some();
    let body = plist(&plumed, &log, custom.then_some(socket));

    std::fs::create_dir_all(dir).with_context(|| format!("無法建立 {}", dir.display()))?;
    let target = plist_path(dir);
    let tmp = dir.join(format!(".{LABEL}.plist.tmp"));
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(body.as_bytes())?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, &target)?;

    if load {
        let service = format!("{}/{LABEL}", domain());
        // 沒載入時 bootout 會失敗，那是正常的。
        let _ = launchctl(&["bootout", &service]);
        let out = launchctl(&["bootstrap", &domain(), &target.to_string_lossy()])?;
        if !out.status.success() {
            bail!(
                "launchctl bootstrap 失敗：{}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
    }
    Ok(target)
}

/// 從 launchd 卸下並刪掉 plist。回傳原本有沒有裝。
/// 卸下時 launchd 送 SIGTERM：plumed 會先結束所有會話。
pub fn uninstall(dir: &Path, unload: bool) -> Result<bool> {
    if unload {
        let _ = launchctl(&["bootout", &format!("{}/{LABEL}", domain())]);
    }
    let target = plist_path(dir);
    match std::fs::remove_file(&target) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e).with_context(|| format!("無法刪除 {}", target.display())),
    }
}

/// launchd 目前有沒有載入這個標籤。
pub fn loaded() -> bool {
    launchctl(&["print", &format!("{}/{LABEL}", domain())]).is_ok_and(|o| o.status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pla{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn plutil(args: &[&str]) -> String {
        let o = Command::new("/usr/bin/plutil").args(args).output().unwrap();
        assert!(o.status.success(), "plutil {args:?}: {o:?}");
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    }

    /// 只寫到暫存目錄、不交給 launchd：測試不能動到使用者的 LaunchAgents。
    #[test]
    fn writes_a_valid_plist_and_removes_it() {
        let dir = temp_dir("a");
        let socket = dir.join("run/plumed.sock");
        let plumed = std::env::current_exe().unwrap();
        let path = install(&plumed, &dir.join("agents"), &socket, false).unwrap();
        let p = path.to_string_lossy();
        plutil(&["-lint", &p]);
        assert_eq!(plutil(&["-extract", "Label", "raw", &p]), LABEL);
        assert_eq!(
            plutil(&["-extract", "ProgramArguments.0", "raw", &p]),
            std::fs::canonicalize(&plumed).unwrap().to_string_lossy()
        );
        assert_eq!(
            plutil(&["-extract", "KeepAlive.SuccessfulExit", "raw", &p]),
            "false"
        );
        assert_eq!(plutil(&["-extract", "RunAtLoad", "raw", &p]), "true");
        assert!(plutil(&["-extract", "StandardErrorPath", "raw", &p]).ends_with("run/plumed.log"));
        // log 的目錄要先建好（launchd 不會建）。
        assert!(socket.parent().unwrap().is_dir());

        assert!(uninstall(&dir.join("agents"), false).unwrap());
        assert!(!path.exists());
        assert!(!uninstall(&dir.join("agents"), false).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn escapes_paths_and_carries_a_custom_socket() {
        let dir = temp_dir("b");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("p.plist");
        let body = plist(
            Path::new("/Apps/R&D <x>/plumed"),
            Path::new("/tmp/a\"b.log"),
            Some(Path::new("/tmp/s.sock")),
        );
        std::fs::write(&file, body).unwrap();
        let p = file.to_string_lossy();
        plutil(&["-lint", &p]);
        assert_eq!(
            plutil(&["-extract", "ProgramArguments.0", "raw", &p]),
            "/Apps/R&D <x>/plumed"
        );
        assert_eq!(
            plutil(&["-extract", "EnvironmentVariables.PLUME_SOCKET", "raw", &p]),
            "/tmp/s.sock"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refuses_a_missing_binary() {
        let dir = temp_dir("c");
        assert!(
            install(
                Path::new("/nonexistent/plumed"),
                &dir,
                &dir.join("s.sock"),
                false
            )
            .is_err()
        );
        assert!(!dir.exists());
    }
}
