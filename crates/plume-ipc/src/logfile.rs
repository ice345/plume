//! log 檔：視窗的 `plume.log`、plumed 的 `plumed.log`，和 socket 放在一起。
//!
//! 兩邊都只管往 stderr 印；這裡決定 stderr 接到哪裡、太大時怎麼辦。

use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// 超過這麼大就換一份新的，舊的留一份。
const MAX: u64 = 5 * 1024 * 1024;

/// 舊的那一份：`plumed.log` → `plumed.log.1`。
fn previous(path: &Path) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(".1");
    p.into()
}

/// stderr 寫的就是 `path` 而且太大了：內容搬到 `<path>.1`，從頭開始寫。
/// 不是用改名字的：檔案可能是 launchd 或上一個 plumed 開的，還要接著寫同一個。
pub fn trim_stderr(path: &Path) {
    if let Err(e) = trim(2, path, MAX) {
        log::warn!("{}：{e}", path.display());
    }
}

fn trim(fd: RawFd, path: &Path, max: u64) -> io::Result<bool> {
    // SAFETY：複製一份描述元，由 File 關閉；原來的不動。
    let file = unsafe {
        let copy = libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3);
        if copy < 0 {
            return Err(io::Error::last_os_error());
        }
        File::from(OwnedFd::from_raw_fd(copy))
    };
    let open = file.metadata()?;
    let Ok(named) = std::fs::metadata(path) else {
        return Ok(false);
    };
    if !open.is_file()
        || (open.dev(), open.ino()) != (named.dev(), named.ino())
        || open.len() <= max
    {
        return Ok(false);
    }
    std::fs::copy(path, previous(path))?;
    // 附加模式：截短之後從頭寫，不會留下一段空的。
    // SAFETY：只讀寫描述元的狀態旗標。
    unsafe {
        let flags = libc::fcntl(file.as_raw_fd(), libc::F_GETFL);
        if flags >= 0 {
            libc::fcntl(file.as_raw_fd(), libc::F_SETFL, flags | libc::O_APPEND);
        }
    }
    file.set_len(0)?;
    Ok(true)
}

/// 從 Finder、Dock 開的 App，stderr 接到 `/dev/null`：改接到 `path`，出錯、當掉的原因才留得下來。
/// 從終端機開的（或自己導到別處的）照原來的。回傳有沒有接過去。
pub fn stderr_to_file(path: &Path) -> io::Result<bool> {
    let null = std::fs::metadata("/dev/null")?.rdev();
    // SAFETY：stat 全零是合法的值；fstat 只寫進它。描述元 2 關著時回 -1。
    let nowhere = unsafe {
        let mut st: libc::stat = std::mem::zeroed();
        libc::fstat(2, &raw mut st) != 0 || st.st_rdev as u64 == null
    };
    if !nowhere {
        return Ok(false);
    }
    if let Some(dir) = path.parent() {
        crate::private_dir(dir).map_err(io::Error::other)?;
    }
    let file = File::options()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)?;
    trim(file.as_raw_fd(), path, MAX)?;
    // SAFETY：兩個描述元都有效；2 換成這個檔案。
    if unsafe { libc::dup2(file.as_raw_fd(), 2) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_long_log_starts_over_and_keeps_one_old_copy() {
        let dir = std::env::temp_dir().join(format!("plume-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("plumed.log");
        let mut f = File::options()
            .create(true)
            .append(true)
            .open(&path)
            .unwrap();
        f.write_all(b"0123456789").unwrap();
        assert!(!trim(f.as_raw_fd(), &path, 10).unwrap(), "not too long yet");
        f.write_all(b"!").unwrap();
        // 別的檔案不動。
        assert!(!trim(f.as_raw_fd(), &dir.join("other"), 10).unwrap());
        assert!(trim(f.as_raw_fd(), &path, 10).unwrap());
        f.write_all(b"new").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert_eq!(std::fs::read(previous(&path)).unwrap(), b"0123456789!");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
