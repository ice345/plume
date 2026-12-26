# Plume

多代理編排工作臺（macOS 先發佈，Windows 隨後）。免費、閉源。

- 提案：`docs/PROPOSAL.md`（v0.3，含決策記錄 §8）
- 使用說明：`docs/GUIDE.md`
- 路線圖與進度：`docs/ROADMAP.md`；M0 報告：`docs/M0-REPORT.md`
- 互動式 UI 提案：`design/prototype/index.html`

## 建置

需要 Rust 1.100（`rust-toolchain.toml` 會自動選用）與 Xcode Command Line Tools。

```bash
scripts/bootstrap.sh      # 一次即可：下載 Zig 0.17.1，編譯官方 libghostty-vt 1.0.2 到 .tools/ghostty-vt
cargo test --workspace    # 協議、PTY、引擎一致性、會話端到端
scripts/check-nonunix.sh  # 在 Mac 上先看出 Windows 會編不過的 cfg（幾秒）
cargo build --release -p plume-app -p plume-daemon   # plume 與 plumed 要放在同一個目錄
target/release/plume --panes 4
```

從零試一次（歡迎設定從第一步開始，不動平常的 Plume）：`scripts/try-fresh.sh`。它用暫存的設定檔、資料庫與 plumed，
讀得到你平常終端機的設定（示範匯入，只讀）；試完 `scripts/try-fresh.sh --clean`。歡迎設定第 3 步按「讓 Plume 認得它」
和正式版一樣會改 `~/.claude`、`~/.codex`，不想改就直接按「下一步」。

打包成 App：`scripts/package-macos.sh` → `target/package/Plume.app` 與 `Plume-<版本>.dmg`（預設 ad-hoc 簽名，自己測試不需要
Apple Developer 帳號；`PLUME_SIGN_IDENTITY` 可以指定鑰匙圈裡的憑證）。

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
plume --bench 10 --daemon      同上，但會話經過 plumed（不加時量測在 GUI 程序裡跑，和 M0、M1 的數字可比）
```

`scripts/m0-measure.sh` 一次跑完 M0 的 GUI 量測與截圖（8 面板 + 打字延遲、設計可行性範例），結果寫到 `docs/m0/`。需要解鎖的螢幕與「螢幕錄製」權限。

## plumed 與命令列

終端會話跑在 `plumed` 裡：關掉 Plume，終端與代理繼續跑，下次打開自動接回（⌘W 關面板才會結束程式）。
`plume` 找不到 daemon 時會自己啟動同一個目錄裡的 `plumed`。socket 在 `~/Library/Application Support/Plume/plumed.sock`
（目錄 0700、socket 0600），`PLUME_SOCKET` 可以改；`PLUME_DAEMON=0` 讓 GUI 不用 daemon。

更新之後，`plume daemon` 看在跑的是哪一版，`plume daemon upgrade`（或視窗底部的「換成新版」）換成新的 plumed，終端裡的程式不會停。

想在登入時就啟動 plumed（當掉時 launchd 會重新啟動它）：`plumed launchagent install`，移除用 `plumed launchagent uninstall`。

命令列給代理與腳本用（`plume help` 看全部）：

```sh
id=$(plume spawn -- cargo test)       # 開一個會話，印出 ID；開著的 Plume 會多一個面板
plume wait $id --text "test result"   # 等畫面出現某段字
plume capture $id --json              # 畫面文字（--all 含 scrollback）
plume send $id --enter "q"            # 輸入
plume wait $id; echo $?               # 等程式結束，傳回它的結束碼
plume kill $id                        # 結束程式並關閉會話
plume resume $id                      # 待續或已結束的會話：用原來的程式與目錄重新開始
```

代理狀態（M3）：在 Plume 的終端裡，程式可以自己上報，側欄與標題列顯示 等你 · 執行中 · 已完成 · 空閒 · 出錯：

```sh
printf '\033]7501;state=blocked;reason=question;detail=%s\007' "要用哪個資料庫？"   # OSC 7501
plume report --state working --activity "跑遷移" --plan 2/5                          # 或用命令列（ID 預設是自己的終端）
plume wait $id --until blocked,done --timeout 600                                     # 等代理停下來
plume ls                                                                              # AGENT 欄：claude:blocked q-3
plume approve q-3                                                                     # 或 deny：必須指名請求
```

`approve` / `deny` 送按鍵之前，plumed 先確認畫面上真的是那個代理的權限對話框，不是就不送；每一筆寫進 socket 旁的 `audit.log`。
GUI 在有代理等你時，側欄最上面是「等你」（誰、等了多久、請求的全文，可以直接允許或拒絕）；⌘↵ 把焦點移到等最久的請求（再按一次是下一個），不代為回答。
Plume 不在前景時：等你立即通知（Dock 圖示跳一下），完成、出錯、代理在工作中結束（崩潰、被中斷）2.4 秒內合併成一則；Dock 徽章是等你的終端數。

變更（M4）：plumed 追蹤每個終端所在的 git 工作目錄，輸出停下來或代理做完一步時重算相對 HEAD 的變更（含未追蹤的檔案）。
GUI 的右欄「變更」依檔案列出，點一個檔案看 diff。命令列：

```sh
plume changes $id          # README.md  +3 −1 …（在 Plume 的終端裡可以省略 ID）
plume diff $id src/lib.rs  # 一個檔案相對 HEAD 的 diff；--json 給程式用
```

交接（M4）：把一段工作交給另一個代理，不用複製貼上。交接單帶著工作目錄、分支、基準提交、變更的檔案、
交出者最後的回覆、任務與驗收條件；預設唯讀。接手者空下來時才送，做完時它的回覆寫回交接單。

```sh
plume handoff $id --to codex --task "審閱 auth 的修改" --accept "指出會讓測試失敗的地方" --preview  # 先看全文
plume handoff $id --to codex --task "審閱 auth 的修改" --wait     # 在這個目錄開新的 Codex（唯讀沙盒），等它的回覆
plume cue --to 3 --task "接著寫測試" --write                      # 在 Plume 的終端裡：交給終端 3 裡的代理
plume handoffs                                                   # h-1 done 1 codex:4 審閱 auth 的修改
plume handoff retry h-2                                          # 失敗或取消的重試；草稿用 send，排隊中的用 cancel
```

在 Plume 裡：⌘⇧H 打開交接單（或命令面板的「交給另一個代理審閱」），右欄的「交接」看進度與回覆。

並行執行：同一個任務交給幾個代理，各自在倉庫裡的 worktree（`.plume/worktrees/p-N-代理`）從目前的提交開始做，
做完後比較，採用一個。

```sh
plume divisi $id 加上分頁 API --agents claude,codex --wait   # 等全部做完，印出比較：狀態、測試、變更、用時
plume parallel adopt p-1 codex                               # 把 codex 的變更套到原本的工作目錄（套不上就不改）
plume parallel adopt p-1 --undo                              # 把採用的變更拿掉（清掉 worktree 之前）
plume parallel clean p-1                                     # 拿掉 worktree 與分支
```

在 Plume 裡：命令面板的「並行執行…」勾選代理、寫任務；「交接」分頁最上面每個代理一列（狀態、測試、變更、用時、它的回覆），
可以前往它的終端、採用一個、清掉 worktree（還沒採用就清掉會再問一次）。

廣播：同一句話貼給每個有代理的終端（先列出收件者確認；不送給 shell 與在等你回答的代理；記進審計日誌）。

```sh
plume tutti 等 main rebase 完再繼續           # 列出收件者，確認後送出
plume broadcast --agent codex --yes 先停下來  # 代理或腳本呼叫時加 --yes
```

在 Plume 裡：命令面板的「廣播…」，寫內容、選所有代理或只給 Claude Code / Codex，下面列出誰會收到、誰不送與原因，⌘↵ 送出。
`PLUME_NOTIFY=dock` 只用 Dock、`off` 都不要。
daemon 重啟前還在跑的代理：終端待續時寫著「Enter 接回 claude」，重新開始時在代理的工作目錄執行 `claude --resume <會話>`
（Codex 是 `codex resume <會話>`），代理結束後回到原來的 shell。代理正常結束的終端照原樣重新開始。打包成 .app 之前，橫幅經 `osascript` 送出（通知中心記在「工序指令編寫程式」名下）。

Claude Code 與 Codex 不用改：`plume integrate claude`（或 `codex`）裝上 hook，代理的狀態、活動、計劃就會出現在 Plume。
hook 加在使用者自己的 hook 後面，原檔備份成 `.before-plume`；`--dry-run` 先看會改成什麼，`--uninstall` 拿掉。
Codex 只執行信任過的 hook：裝好後第一次啟動 Codex 會出現「Hooks need review」，選「Trust all and continue」（或用 `/hooks`）；
信任紀錄由 Codex 寫在 `~/.codex/config.toml`，`--uninstall` 不會動它。
Codex CLI 在共用的背景服務（`codex app-server`）裡執行 hook，hook 拿到的是服務啟動時的環境，不是終端的：
所以 Codex 的 hook 不指名終端，由 plumed 認出它來自哪裡——hook 程序的祖先是哪個終端、代理的會話已經對上哪個終端，
都不是的話，看哪個終端的前景是 Codex、工作目錄相同、剛剛畫面上出現了這個指示。不在 Plume 裡的 Codex 也會跑這些 hook，
plumed 對不上就什麼都不記。2026-12-17 以前裝過的，重新執行 `plume integrate codex` 並在 Codex 裡重新信任 hook。
接手交接的代理沒有 hook、只靠畫面判斷時，閒下來超過 20 秒就當作停了：交接標成失敗，原因是畫面上的錯誤（如果有）。
沒有 hook 時，plumed 看終端畫面（`crates/plume-agents/manifests/*.toml` 的檢測清單）判斷代理是不是在等你；hook 與協議優先。
`PLUME_RECORD=<目錄> plumed` 會在 hook 改變狀態時錄下當時的畫面，標註成黃金測試的樣本（放進 `manifests/samples/<代理>/`，
`cargo test -p plume-agents --test golden -- --nocapture` 印出精確率與召回率）。樣本就是你的畫面，分享前自己看過。

終端、回滾與佈局存在 socket 旁的 `plume.db`（SQLite，0600）。plumed 結束再啟動（不是換版）後終端依原來的順序回來：上次還在跑的標為「待續」，
在面板按 Enter（或 `plume resume`）重新開始，新的輸出接在原來的回滾後面。
資料庫寫不進去（磁碟滿、沒有權限）時 plumed 照常跑，視窗底部與 `plume ls` 會說明原因；plumed 重啟後會少掉最近的內容。
GUI 開著時 plumed 結束或重啟，GUI 會自己重新連上、接回終端；啟動時連不上 plumed 則終端改在 GUI 裡跑（關掉就結束），視窗底部會說原因。

結束碼：0 成功、1 錯誤、2 用法錯誤、3 plumed 沒有在跑、4 沒有這個會話、124 逾時；`wait` 傳回程式的結束碼（被訊號結束是 128 + 訊號編號）。

## 第三方授權

`THIRD_PARTY_LICENSES.txt` 列出 plume 與 plumed 連結的所有第三方元件與授權全文，編進 `plume`（`plume licenses`、命令面板的「第三方授權」）。
由 `python3 scripts/third_party.py` 產生；升級 Rust 相依、libghostty-vt 或 Zig 後重新產生（CI 用 `--check` 檢查）。
不是 Rust 的元件（libghostty-vt 與它連結進去的 C/C++/Zig 程式碼）列在腳本的 `OTHERS`，全文在 `third_party/licenses/`。

## 結構

| crate | 內容 | GPUI |
|---|---|---|
| `plume-proto` | `TerminalFrame`（sequence / generation / 檢查點）、編解碼、送出端佇列、接收端狀態機 | — |
| `plume-pty` | PTY：macOS openpty、Windows ConPTY | — |
| `plume-vt` | `VtEngine` trait 與 libghostty-vt 實作（快照、網格雜湊） | — |
| `plume-session` | 一個終端會話：PTY + 權威引擎 + 序號器 + 每個客戶端一個佇列 | — |
| `plume-ipc` | 和 plumed 說話的協議（控制 JSON、終端幀、輸入）與阻塞式客戶端 | — |
| `plume-store` | 持久資料：工作區、終端、筆記（SQLite）與回滾快照（zstd） | — |
| `plume-agents` | 代理狀態：OSC 7501 嗅探、hook 載荷、狀態仲裁 | — |
| `plume-git` | 經 git 命令列：相對 HEAD 的變更、diff 解析、worktree | — |
| `plume-handoff` | 交接單、狀態機、去重、接手者收到的全文 | — |
| `plume-daemon` | `plumed`：持有所有會話、多客戶端、保存與還原、LaunchAgent | — |
| `plume-term-view` | GPUI 終端元素：網格、游標、輸入法、鍵盤編碼、終端主題 | ✓ |
| `plume-app` | GUI 與 `plume` 命令列 | ✓ |

GPUI 只出現在 `plume-term-view` 與 `plume-app`（之後加上 `plume-kit`）。

## 設定

`~/.config/plume/config.toml`（Windows：`%APPDATA%\Plume\config.toml`），每一項都可以省略：

```toml
[ui]
light = "day"           # 介面光線：day（白天）、night（夜）、auto（跟著系統的深淺色）
sound = false           # 聲音：等你時輕叩、交接做完時合上（每 10 秒最多兩聲；macOS）
menu_bar = true         # 選單列的羽毛：有人等你加粉點，點開是等你的清單（macOS）
language = "auto"       # 介面語言：auto（跟著系統；命令列跟著 LANG）、zh-TW、en

[font]
family = "Menlo"
size = 13
line_height = 1.35
fallback = ["Symbols Nerd Font Mono", "PingFang TC"]
ligatures = true        # 連字

[terminal]
theme = "auto"          # 跟著介面光線（白天 plume-light、夜 plume-dark）；另有 plume-afternoon；
                        # 或指定其中一個；"imported"：用 [colors]
scrollback = 10000

[colors]                # 匯入的配色（歡迎設定或手寫）；沒寫的沿用 Plume 的
foreground = "#cdd6f4"
background = "#1e1e2e"
cursor = "#f5e0dc"
selection = "#585b70"
color0 = "#45475a"      # color0–color15：ANSI 16 色

[keys]                  # 動作名稱見 crates/plume-app/src/main.rs 的 DEFAULT_KEYS 與 plume-kit 的 field::KEYS
"cmd-shift-c" = "terminal::Copy"
"cmd-a" = ""            # 空字串：取消這個按鍵的預設鍵位（終端與輸入框都取消）
```

存檔後一秒內自動套用。寫錯的項目會顯示在視窗底部（也會印到 stderr），並沿用預設值。

## 介面 tokens

`crates/plume-theme/src/tokens.rs` 由 bluebird 設計 skill 生成，不要手改：

```sh
cargo xtask tokens          # 重新生成（需要 Node ≥ 18，skill 放在 .agents/skills/bluebird-design-skill）
cargo xtask tokens --check  # 檢查有沒有漂移
```

看畫面（macOS）：不開視窗，把主視窗、設定、歡迎設定的各種樣子畫成 PNG（假的家目錄與假的代理狀態，沒有個人資訊；
不寫 `PLUME_SHOT` 就全部畫，場景名稱在 `crates/plume-app/src/shots.rs` 的 `SCENES`）：

```sh
PLUME_SHOTS=/tmp/plume-shots PLUME_SHOT=main,night cargo test -p plume-app --bin plume shots::shots -- --ignored
```

