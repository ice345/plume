# Plume

多代理編排工作臺（macOS 先發佈，Windows 隨後）。免費、閉源。

- 提案：`docs/PROPOSAL.md`（v0.3，含決策記錄 §8）
- 路線圖與進度：`docs/ROADMAP.md`；M0 報告：`docs/M0-REPORT.md`
- 互動式 UI 提案：`design/prototype/index.html`

## 建置

需要 Rust 1.100（`rust-toolchain.toml` 會自動選用）與 Xcode Command Line Tools。

```bash
scripts/bootstrap.sh      # 一次即可：下載 Zig 0.17.1，編譯官方 libghostty-vt 1.0.2 到 .tools/ghostty-vt
cargo test --workspace    # 協議、PTY、引擎一致性、會話端到端
cargo run -p plume-app --release -- --panes 4
```

`bootstrap.sh` 不動系統環境，所有工具都在 `.tools/`（已列入 `.gitignore`）；libghostty 用官方依賴包離線建置。
已有 Zig 0.17 時可用 `PLUME_ZIG=zig scripts/bootstrap.sh` 跳過下載。
libghostty 編譯前會套用 `scripts/patches/*.diff`（上游缺陷的修正，說明見 `docs/upstream/libghostty-patches.md`）；補丁一變，再跑一次 `bootstrap.sh` 就會重新編譯。

## 探針程式（M0）

```text
plume                          一個面板，登入 shell
plume --panes 8                8 個面板（⌘[ ⌘] 切換焦點，點擊也可以）
plume --dark                   終端用 Plume Dark
plume --cmd 'cat big.txt'      每個面板先跑這個指令，之後回到 shell
plume --bench 10               跑 10 秒，每秒印出聚焦面板的幀數、繪製時間、檢查點結果
plume --bench 10 --type        同上，焦點面板自動打字，量測「輸入 → 回顯上屏」延遲（p50 / p99）
```

`scripts/m0-measure.sh` 一次跑完 M0 的 GUI 量測與截圖（8 面板 + 打字延遲、設計可行性範例），結果寫到 `docs/m0/`。需要解鎖的螢幕與「螢幕錄製」權限。

## 結構

| crate | 內容 | GPUI |
|---|---|---|
| `plume-proto` | `TerminalFrame`（sequence / generation / 檢查點）、編解碼、送出端佇列、接收端狀態機 | — |
| `plume-pty` | PTY：macOS openpty、Windows ConPTY | — |
| `plume-vt` | `VtEngine` trait 與 libghostty-vt 實作（快照、網格雜湊） | — |
| `plume-session` | 一個終端會話：PTY + 權威引擎 + 序號器 + 佇列（M2 搬進 `plumed`） | — |
| `plume-term-view` | GPUI 終端元素：網格、游標、輸入法、鍵盤編碼、終端主題 | ✓ |
| `plume-app` | GUI（目前是 M0 探針） | ✓ |

GPUI 只出現在 `plume-term-view` 與 `plume-app`（之後加上 `plume-kit`）。

## 設定

`~/.config/plume/config.toml`（Windows：`%APPDATA%\Plume\config.toml`），每一項都可以省略：

```toml
[ui]
light = "morning"       # 介面光線：morning（晨）、afternoon（午後）、night（夜）

[font]
family = "Menlo"
size = 13
line_height = 1.35
fallback = ["Symbols Nerd Font Mono", "PingFang TC"]
ligatures = true        # 連字

[terminal]
theme = "auto"          # 跟著介面光線（只有夜用 plume-dark）；或 "plume-light"、"plume-dark"
scrollback = 10000

[keys]                  # 動作名稱見 crates/plume-app/src/main.rs 的 DEFAULT_KEYS 與 plume-kit 的 field::KEYS
"cmd-shift-c" = "terminal::Copy"
"cmd-a" = ""            # 空字串：取消這個按鍵的預設鍵位（終端與輸入框都取消）
```

存檔後一秒內自動套用。寫錯的項目會顯示在狀態列（也會印到 stderr），並沿用預設值。

## 介面 tokens

`crates/plume-theme/src/tokens.rs` 由 bluebird 設計 skill 生成，不要手改：

```sh
cargo xtask tokens          # 重新生成（需要 Node ≥ 18，skill 放在 .agents/skills/bluebird-design-skill）
cargo xtask tokens --check  # 檢查有沒有漂移
```

