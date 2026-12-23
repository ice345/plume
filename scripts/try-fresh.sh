#!/bin/sh
# 從零試 Plume：在一個全新的暫存環境打開，歡迎設定從第一步開始，不碰你平常的 Plume。
#
#   scripts/try-fresh.sh          建置後從零打開（再跑一次就再從零開始）
#   scripts/try-fresh.sh --clean  關掉試用的 plumed、刪掉暫存環境
#
# 分開的：Plume 的設定檔、資料庫、plumed（自己的 socket）、看過歡迎設定的記號。
# 讀得到的：你平常的終端機設定（Ghostty、kitty、Alacritty、WezTerm、iTerm2），給「帶上你的終端設定」
#   那一步示範匯入；Plume 只讀，不會改它們。
# 和正式版一樣會動到的：第 3 步按「讓 Plume 認得它」會改 ~/.claude、~/.codex（不想改就直接按「下一步」）；
#   第 5 步按「允許」會向系統要通知權限。
set -eu
cd "$(dirname "$0")/.."
DIR="${TMPDIR:-/tmp}/plume-fresh"

# 只關拿著這個暫存環境的 plumed（你平常的 plumed 不動）。
stop_daemon() {
    [ -e "$DIR/plumed.lock" ] || return 0
    for pid in $(lsof -t "$DIR/plumed.lock" 2>/dev/null); do
        case "$(ps -o comm= -p "$pid")" in
        *plumed)
            kill "$pid"
            # 等它收好（最多 3 秒）再刪資料夾。
            n=0
            while kill -0 "$pid" 2>/dev/null && [ $n -lt 30 ]; do
                sleep 0.1
                n=$((n + 1))
            done
            ;;
        esac
    done
}

stop_daemon
case "$DIR" in
*/plume-fresh) rm -rf "$DIR" ;;
esac
if [ "${1:-}" = "--clean" ]; then
    echo "已清掉 ${DIR}"
    exit 0
fi

cargo build --quiet
mkdir -p "$DIR/config"
for app in ghostty kitty alacritty wezterm; do
    if [ -e "$HOME/.config/$app" ]; then
        ln -s "$HOME/.config/$app" "$DIR/config/$app"
    fi
done
echo "從零打開 Plume（暫存環境：${DIR}）"
echo "試完：關掉視窗，再跑 scripts/try-fresh.sh --clean"
# 在 Plume 的終端裡跑也一樣：不帶上外面那個 Plume 的環境變數。
for v in $(env | sed -n 's/^\(PLUME_[A-Z_]*\)=.*/\1/p'); do
    unset "$v"
done
PLUME_SOCKET="$DIR/plumed.sock" XDG_CONFIG_HOME="$DIR/config" exec target/debug/plume
