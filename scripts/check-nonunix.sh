#!/usr/bin/env bash
# 在 Mac 上先看出 Windows 會編不過的地方：在副本裡把 cfg(unix) 反過來，對 plume-app 與 plumed 跑 clippy。
# 抓得到的是 cfg 放錯（多半是在 #[cfg(unix)] 底下插了新的一行，把它從原來那個項目拿走）；
# 真正的 Windows 編譯與測試在 CI。
#
#   scripts/check-nonunix.sh
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
COPY="$ROOT/target/nonunix"
mkdir -p "$COPY"
rsync -a --delete --exclude /target --exclude .git --exclude /.tools --exclude /.agents --exclude /docs "$ROOT/" "$COPY/"
ln -sfn "$ROOT/.tools" "$COPY/.tools"
cd "$COPY"
python3 - <<'P'
import glob
files = [p for d in ("plume-app", "plume-daemon", "plume-session", "plume-pty") for k in ("src", "tests")
         for p in glob.glob(f"crates/{d}/{k}/**/*.rs", recursive=True)]
NO, YES = "not(windows)", "windows"
swaps = [
    ("cfg(all(test, unix))", "cfg(any())"),
    ('cfg(all(test, target_os = "macos"))', "cfg(any())"),
    ("cfg(not(unix))", "cfg(@N)"), ("cfg_attr(not(unix)", "cfg_attr(@N"),
    ("cfg(windows)", "cfg(@N)"), ("cfg(not(windows))", "cfg(@Y)"),
    ("cfg(unix)", "cfg(@Y)"), ("cfg_attr(unix", "cfg_attr(@Y"),
    ("@N", NO), ("@Y", YES),
]
for p in files:
    s = open(p, encoding="utf-8").read()
    for a, b in swaps:
        s = s.replace(a, b)
    open(p, "w", encoding="utf-8").write(s)
P
# 自己的 target：plume-pty、plume-session 也反過來編，和主要的 target 共用的話，主倉庫會拿到反過來的版本。
export CARGO_TARGET_DIR="$ROOT/target/nonunix-target"
cargo clippy --offline -p plume-app --all-targets -- -D warnings
cargo clippy --offline -p plume-daemon --lib --bins -- -D warnings
echo "check-nonunix: ok"
