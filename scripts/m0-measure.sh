#!/usr/bin/env bash
# M0 的 GUI 量測（需要螢幕解鎖、終端機有「螢幕錄製」權限才能截圖）。
#   1. 單面板截圖：顏色、粗斜體、底線、反白、CJK 寬字元
#   2. 8 面板：7 個面板跑 flood.py，焦點面板自動打字，量測 fps 與回顯延遲（M0-10）
#   3. 設計可行性範例截圖（M0-11）
# 結果寫到 docs/m0/。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/docs/m0"
mkdir -p "$OUT"
cd "$ROOT"
cargo build --release -p plume-app --bin plume --example design_probe
BIN="$ROOT/target/release/plume"

# 只截視窗所在的範圍：GPUI 把視窗置中在主螢幕的可用區域（扣掉選單列與 Dock）。
read -r SH VX VY VW VH < <(osascript -l JavaScript -e 'ObjC.import("AppKit"); var s=$.NSScreen.mainScreen, f=s.frame, v=s.visibleFrame; [f.size.height, v.origin.x, v.origin.y, v.size.width, v.size.height].map(Math.round).join(" ")')
region() { # 視窗寬 高 → x,y,w,h（左上角為原點）
  local top=$(( SH - VY - VH ))
  echo "$(( VX + (VW - $1) / 2 )),$(( top + (VH - $2) / 2 )),$1,$2"
}

# 乾淨的 shell：不載入使用者的 zsh 設定、不讀歷史，截圖裡不會出現主機名、IP、指令歷史。
CLEAN="$(mktemp -d)"
trap 'rm -rf "$CLEAN"' EXIT
cat > "$CLEAN/.zshrc" <<'RC'
PROMPT='%F{blue}plume%f %# '
RPROMPT=''
unset HISTFILE
SAVEHIST=0
RC
export ZDOTDIR="$CLEAN" SHELL=/bin/zsh
shot() { # 秒數 檔名 視窗寬 視窗高
  sleep "$1"
  screencapture -x -o -R "$(region "$3" "$4")" "$OUT/$2" || echo "截圖失敗（需要螢幕錄製權限）"
}

echo "== 1/3 單面板"
SAMPLE="printf '\\033[1;34mPlume\\033[0m 終端 · M0 探針\\n'; \
printf '\\033[31m紅\\033[32m綠\\033[33m黃\\033[34m藍\\033[35m紫\\033[36m青\\033[0m \\033[1m粗體\\033[0m \\033[3m斜體\\033[0m \\033[4m底線\\033[0m \\033[7m反白\\033[0m \\033[9m刪除線\\033[0m\\n'; \
printf '\\033[38;2;42;111;168m真彩 #2a6fa8\\033[0m  \\033[48;5;153m 256 色背景 \\033[0m  リズと青い鳥\\n'; ls crates"
"$BIN" --panes 1 --bench 6 --cmd "$SAMPLE" 2> "$OUT/single.log" &
shot 4 single.png 1280 820
wait

echo "== 2/3 8 面板 + 打字延遲"
"$BIN" --panes 8 --bench 12 --type --cmd "$ROOT/scripts/flood.py 14" 2> "$OUT/bench-8.log" &
shot 8 bench-8.png 1280 820
wait
grep BENCH "$OUT/bench-8.log" || true
pmset -g 2>/dev/null | grep -q "lowpowermode *1" && echo "注意：低電量模式開著，幀率會被鎖在 30" || true

echo "== 3/3 設計可行性"
"$ROOT/target/release/examples/design_probe" &
PID=$!
shot 3 design.png 1100 680
kill "$PID" 2>/dev/null || true
wait 2>/dev/null || true

echo "完成：$OUT"
