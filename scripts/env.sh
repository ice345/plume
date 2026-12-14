# source scripts/env.sh：把專案內的工具放到 PATH 前面。
_plume_root="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")/.." && pwd)"
export PATH="$_plume_root/.tools/bin:$PATH"
unset _plume_root
