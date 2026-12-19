# Plume Roadmap

> 起點：2026-12-14 · 依據：`docs/PROPOSAL.md` v0.3（§3 架構、§7 里程碑、§8 決策記錄）
> 目標：**15–20 週後有一個可持續日常使用的 macOS Alpha。** 一人主力，Claude Code / Codex 協助。

## 現況

| | |
|---|---|
| 目前階段 | **Beta**（Alpha 的 M0–M5 完成，M5 的真人驗收與簽名公證留著） |
| 下一個關卡 | Beta：像成品（`docs/PRODUCT.md` §2） |
| 平臺 | macOS 先發佈；Windows 從第一週起編譯與無頭測試 |
| 授權 | 免費、閉源；所有 crate `publish = false` |

圖例：`[x]` 完成 · `[~]` 進行中 · `[ ]` 未開始 · `[-]` 延後

---

## 總表

週數以上限排；每一階段結束時都要有能用、能量測的東西。

| 階段 | 週 | 預計 | 一句話 | 關卡 |
|---|---|---|---|---|
| **M0 技術驗證** | 1–2 | 12/14 – 12/27 | 證明 GPUI + libghostty-vt + 帶序號的終端幀可行 | 換軌判斷 |
| **M1 多面板終端** | 3–6 | 12/28 – 1/24 | 一個自己願意天天用的多面板終端 | 自用一週 |
| **M2 Daemon 與 CLI** | 7–10 | 1/25 – 2/21 | 關掉 GUI 終端照跑，重開畫面一致 | 重連一致 |
| **M3 代理狀態** | 11–13 | 2/22 – 3/14 | Claude Code、Codex 的狀態、計劃、活動、權限 | 判定準確率 |
| **M4 交接、Worktree、Diff** | 14–17 | 3/15 – 4/11 | 結構化交接、並行執行、變更檢視 | 審閱鏈跑通 |
| **M5 打磨與打包** | 18–20 | 4/12 – 5/2 | 主題、設定、簽名公證的 dmg | macOS Alpha |

若每階段都取下限（2 + 3 + 3 + 2 + 3 + 2 = 15 週），Alpha 約在 2027-04 上旬。

---

## M0 技術驗證（第 1–2 週）

**要回答的問題**
1. GPUI 能不能畫出又快又正確的終端，包含中文寬字元與 IME？
2. daemon 與 GUI 各自解析同一串位元組，靠 `sequence` / `generation` 能不能在重連、resize、積壓丟棄之後保持一致？
3. 紙面、髮絲線、字體、不透明度動效在 GPUI 上做得出來嗎？
4. 同一套代碼在 Windows 上能不能編譯並通過無頭測試？

**任務**

| ID | 任務 | 產出 | 狀態 |
|---|---|---|---|
| M0-01 | 倉庫：git、Cargo workspace、`rust-toolchain.toml`、fmt / clippy、`.gitignore` | 倉庫骨架 | [x] |
| M0-02 | 工具鏈：專案內的 Zig 0.17.1 + 官方 libghostty-vt 1.0.2 原始碼（`scripts/bootstrap.sh`），能編譯、能連結 | 可重現的構建 | [x] |
| M0-03 | `plume-proto`：`TerminalFrame`、`FramePayload`、二進位編解碼；伺服端序列器、客戶端接收器（丟舊幀、generation 重設、缺號偵測、檢查點） | 協議 crate + 單元測試 | [x] |
| M0-04 | `plume-vt`：`VtEngine` trait + libghostty 實作；引擎原生快照；可見網格雜湊 | 引擎 crate + 測試 | [x] |
| M0-05 | `plume-pty`：`portable-pty` 封裝（spawn、讀、寫、resize、結束碼） | PTY crate + 測試 | [x] |
| M0-06 | 一致性測試：無頭的「daemon 端引擎 → 幀 → 客戶端引擎」；隨機輸出、resize、重連、積壓丟棄；每一步比較網格雜湊 | proptest，CI 必跑 | [x] |
| M0-07 | `plume-term-view`：GPUI 終端元素（網格、顏色、粗斜體、游標、CJK 寬字元、髒行快取） | 元素 crate | [x] |
| M0-08 | `plume-app` 探針：一個窗口跑真 shell，鍵盤輸入經 libghostty 的鍵盤編碼送回 PTY | 可執行的 spike | [x] |
| M0-09 | IME：中文、日文輸入法的預編輯文字畫在游標處，確認後送出 | 手測紀錄 | [x] 使用者手測（2026-12-16） |
| M0-10 | 多面板與幀時間：8 個面板同時 `cat` 大檔，量測聚焦面板 fps 與打字延遲 | 量測數據 | [x] |
| M0-11 | 設計可行性：紙紋（160px 平鋪、3%）、暈染光、髮絲線、襯線字體、不透明度過渡 | 截圖 | [x] |
| M0-12 | Windows CI：GitHub Actions `windows-latest` 編譯 + 無頭測試（含 ConPTY） | CI 綠燈 | [x] |
| M0-13 | M0 報告：數據、問題、換軌判斷 | `docs/M0-REPORT.md` | [x] |

**驗收**
- 8 面板同時輸出時，每一次 vsync 都畫出來（不掉幀）；輸入到回顯套用的處理時間 p99 < 2ms。
  （原為「≥ 100fps、p99 < 10ms」，預設 120Hz 螢幕；60Hz 螢幕上一幀就要 16.7ms，見 M0 報告 §3.3。）
- 中文 IME 可用。
- 一致性測試在隨機輸出、resize、重連、積壓丟棄下，兩端網格雜湊全部一致。
- macOS 與 Windows 的無頭測試都通過。

**換軌條件**（任一成立就在 M0 報告裡提出，由你決定）
- GPUI 的 IME、高 DPI 或 8 面板幀時間無法達標，且沒有可行的修補 → 改用 Plan B（Tauri 2 + ghostty-web），daemon、協議、CLI 不變。
- 雙端解析的一致性測試無法收斂 → 改為 daemon 單端解析、推送網格差量（`FramePayload::GridDelta` 已預留）。

狀態：`[x]` 完成、`[~]` 進行中、`[ ]` 未開始。

**M0 的技術取捨**
- libghostty：官方 libghostty-vt **1.0.2**（穩定 C ABI，2026-12）由 `scripts/bootstrap.sh` 用專案內的 Zig 0.17.1 編譯成靜態庫；Rust 綁定用 libghostty-rs 的 master（git rev 鎖在 `Cargo.toml`，等它發佈 1.x 到 crates.io 再換）。全部包在 `VtEngine` 後面。
  - 不用 crates.io 的 `libghostty-vt` 0.2.2：它釘在 1.0 之前的 Ghostty，需要 Zig 0.15，而 Zig 0.15 在 macOS 27 SDK 上無法連結（SDK 的 `libSystem.tbd` 只列 arm64e）。
  - 快照用引擎原生的二進位快照（`encode_snapshot` / `snapshot::Decoder`），不自己拼 VT 序列。
- GPUI 用 crates.io 的 `gpui` / `gpui_platform` 0.3.0（`=` 鎖版本）。它需要比 1.97 新的 Rust（用到 `str::trim_prefix`），工具鏈鎖 **1.100.1**。
- `gpui_platform` 必須開 `font-kit` feature，否則 macOS 上不畫任何文字（GPUI 只會在 log 裡警告）。
- Metal shader 目前在執行時編譯（`gpui_platform_apple` 的 `runtime_shaders`），開發機不必安裝 Xcode 的 Metal Toolchain；M5 發佈前在 CI 安裝 Metal Toolchain，改回預編譯以縮短啟動時間。
- 建置不讓 Zig 連網：用官方的依賴包 `libghostty-vt-1.0.2-deps.tar.gz` 搭配 `zig build --system`，以及全新的空快取（本機走 HTTPS proxy，Zig 自帶的下載器會拿到 400；Zig 0.17 的快取裡若有套件壓縮檔，建置會崩潰）。

---

## M1 多面板終端（第 3–6 週）

目標：**一個自己願意天天用的多面板終端。** 這一階段的 session manager 先放在 GUI 進程內，介面與資料流照 daemon 的形狀寫，M2 只是把它搬出去。

| ID | 任務 | 狀態 |
|---|---|---|
| M1-01 | 窗口殼：工作區列表 · 終端區 · 詳情欄（先空） | [x] |
| M1-02 | 佈局：單欄 / 並排 / 網格；分割比例可拖；焦點移動鍵位 | [x] |
| M1-03 | 終端：回滾與捲動、選取與複製、貼上（含 bracketed paste）、連結、搜尋 | [x] |
| M1-04 | 字體：等寬字體設定、CJK 回退（PingFang TC）、連字開關、行高 | [x] |
| M1-05 | 終端主題 Plume Light / Plume Dark；介面主題晨 / 午後 / 夜（`xtask tokens` 從 bluebird 生成） | [x] |
| M1-06 | `plume-kit` 基礎組件：Row、QuietButton、Field、Tabs、Palette（命令面板）、HintBar | [x] |
| M1-07 | 設定檔（TOML）與鍵位表 | [x] |
| M1-08 | 性能：非聚焦面板降頻、看不見的只解析不繪製；吞吐與幀時間基準進 CI | [x] |

M1-01、M1-02：三欄窗口殼（工作區列表、終端區、詳情欄先放空狀態），自繪標題列；佈局單欄、並排、網格（看不見的面板照常解析、不繪製）；⌘T 新增、⌘W 關閉（結束子程式）、⌘[ ⌘] 與 ⌘⌥ 方向鍵移動焦點；點狀態列切換光線。8 面板滿載仍 60fps、處理 p99 0.49ms。面板之間的分隔條可拖曳調整欄寬、列高（只動兩側兩格，留最小寬高），雙擊回到平均。

M1-05：`cargo xtask tokens` 呼叫 bluebird skill 的 `resolve.mjs --json`，生成 `plume-theme/src/tokens.rs`（晨、午後、夜的色票、光暈、窗光層、間距、圓角、陰影、動效）；`--check` 檢查漂移（skill 不在 git 裡，只能在本機跑）。設定檔 `[ui] light` 選光線，終端主題預設跟著走（只有夜用 Plume Dark）。字體手動對應到系統字型。介面已套用。

M1-06：`plume-kit` 有 QuietButton、Segmented、Tabs、Row、HintBar、kbd、紙（光暈用模糊陰影近似放射漸層）、卡片、Field（單行輸入：輸入法組字、選取、剪貼簿）、Palette（⌘K 命令面板：標題、分類、英文關鍵字與依序出現的字都搜得到；快捷鍵從實際鍵位表產生）。鍵位表依作用範圍合併（終端與輸入框的 ⌘C 互不影響）。

M1-07：`~/.config/plume/config.toml`（`plume-config`）：介面光線、字體、字級、行高、備援字體、連字、終端主題、scrollback、鍵位（依作用範圍覆蓋、新增，空字串取消）；寫錯的項目只警告、沿用預設，並顯示在狀態列；存檔後一秒內自動套用（scrollback 只影響之後新開的終端）。

M1-04：字體、字級、行高、連字開關（關閉時停用 calt 與 liga）；備援字體預設為 Nerd Font 圖示，再來是蘋方繁體、冬青黑體、微軟正黑體。

M1-03：選取（拖曳、雙擊選字、三擊選行、Shift 延伸）、⌘C 複製（軟換行接回）、⌘V 貼上（libghostty 依 bracketed paste 編碼；可能直接執行的內容要再按一次確認）、⌘A；滑鼠回報給程式（vim、htop：點擊、拖曳、滾輪；按住 Shift 仍可選取）、⌘ 點擊連結（OSC 8 與輸出裡的網址，跨行也認得；只開 http、https、file、mailto）；⌘F 搜尋（含 scrollback；ASCII 不分大小寫；Enter／↑ 往舊的、↓ 往新的，視口自動捲過去；快照重建後自動再找一次）。

**驗收**：自用一週不想換回原本的終端；8 面板捲動時每一次 vsync 都畫出來；輸入處理時間 p99 < 2ms。

---

M1-08：非焦點面板的輸出照樣立刻解析，畫面合併成最多每 50ms 更新一次；看不見的面板只解析不繪製。8 面板滿載（159 MB/s）主執行緒 66.5% → 58.4%，處理 p99 0.49 → 0.28ms，焦點面板仍 60fps。無介面基準 `cargo run --release -p plume-session --example bench -- --check`（解析吞吐、一幀的走訪 p99、整條 PTY 管線、檢查點）在 CI 的 Linux 工作上跑，低於門檻就失敗；開發機：365 MB/s、0.13 ms、182 MB/s。

## M2 Daemon 與 CLI（第 7–10 週）

| ID | 任務 | 狀態 |
|---|---|---|
| M2-01 | `plumed`：tokio、UDS（0600）、生命週期（LaunchAgent）、單實例 | [x] |
| M2-02 | session manager 搬進 daemon；GUI 經 `TerminalFrame` 接收；多客戶端、PTY 尺寸由最近輸入的客戶端決定 | [x] |
| M2-03 | 重連：快照 + 增量；落後的客戶端改發快照；客戶端定期上報網格雜湊 | [x] |
| M2-04 | `plume-store`：SQLite（工作區、終端、會話 ID、筆記）+ 回滾快照（zstd） | [x] |
| M2-05 | `plume` CLI：`ls` / `spawn` / `send` / `capture` / `wait`，`--json`，退出碼規範 | [x] |
| M2-06 | daemon 重啟後恢復佈局與回滾；終端標為「待續」 | [x] |
| M2-07 | Windows：named pipe ACL、ConPTY 路徑進 CI（移到 Windows 發佈前，見「Alpha 之後」） | [→] |

**驗收**：關閉 GUI 後代理繼續跑，重開後畫面一致；daemon 重啟後佈局與回滾恢復；daemon 常駐記憶體 < 80MB（8 面板 × 1 萬行回滾，80 欄）。


M2-01 進度：`plume-ipc`（信封：控制 JSON、終端幀、輸入；socket 路徑；阻塞式客戶端）與 `plume-daemon`（`plumed`）。單實例鎖（`<socket>.lock`，程序結束自動釋放）、目錄 0700 與 socket 0600、再比對連線者的 uid；第一個呼叫必須是 hello，協議版本不同就拒絕；過期的 socket 會被取代；SIGTERM、SIGINT、`shutdown` 都會刪掉 socket 再結束。客戶端找不到 daemon 時自動啟動它（獨立程序群組、log 寫到 `plumed.log`），GUI 關掉也不會跟著結束。LaunchAgent：`plumed launchagent install` 寫入 `~/Library/LaunchAgents/app.plume.plumed.plist` 並交給 launchd（登入時啟動；`KeepAlive.SuccessfulExit=false`，只有當掉才重啟，shutdown、SIGTERM、「已經有一個在跑」都以 0 結束），`uninstall` 卸下並刪掉，`print` 只印出 plist，`status` 查看。不裝也能用（客戶端會自己啟動 daemon）；打包成 .app（M5）後改用 `SMAppService.agent`。

M2-02、M2-03：會話搬進 `plumed`。一個會話可以有多個客戶端：序號共用、佇列各自（慢的客戶端只會讓自己改收快照），PTY 尺寸跟著最近有輸入的客戶端。GUI 一條控制連線（開、列、關、事件），每個面板一條連線（幀、輸入、尺寸）：面板跟不上時 socket 塞住，壓力傳回 daemon 改送快照，GUI 不會被積壓塞滿。關掉 Plume 會話繼續跑，重開時自動接回（快照 + 增量；已結束的會話保留最後畫面）；⌘W 才會結束程式。一致性沿用 M0 的做法：daemon 送檢查點雜湊、客戶端比對，對不上就要快照（等同「客戶端上報雜湊」，方向相反、少一趟來回）。8 面板滿載經 daemon：60fps、主執行緒 58–61%、打字 p99 16.8 ms（和進程內相同，受 vsync 限制）、檢查點 0 不符；plumed 常駐 54 MB（8 面板、回滾滿載）。daemon 重啟後開著的 Plume 自動重連還沒做（狀態列顯示斷線，要重開 Plume），移到 M5-03。

M2-05：`plume ls / spawn / send / capture / wait / kill`（`plume help`），給代理與腳本用，不開視窗。`capture` 照 GUI 的方式接上會話、還原畫面後印出文字（`--all` 含 scrollback），`wait` 等程式結束並傳回它的結束碼，或用 `--text` 等畫面出現某段字。結束碼：0 成功、1 錯誤、2 用法錯誤、3 plumed 沒有在跑、4 沒有這個會話、124 逾時、125 wait 自己出錯；被訊號結束的程式照 shell 慣例回報 128 + 訊號編號。`--json` 的欄位固定（還在跑的 `exit_code` 是 null）。`plume spawn` 開的會話會自動出現在開著的 Plume 裡（新面板，不搶焦點）。`kill` 結束程式並關閉會話。

M2-04、M2-06：`plume-store`（rusqlite bundled + zstd）放在 socket 旁的 `plume.db`（目錄 0700、檔案 0600：裡面有終端內容）。plumed 記下每個終端（程式、參數、目錄、尺寸、狀態）與佈局，每 5 秒把有變化的會話的回滾快照壓縮存進去（8 個 1 萬行的終端一次約 20 ms，1.4 KB 的畫面壓到 0.7 KB），正常結束前再存一次；環境變數只留在記憶體（可能有密碼）。daemon 重啟後每個終端依原來的順序還原成沒有子程式的會話：上次還在跑的標為「待續」（粉），已結束的保留結束碼，關閉的不會回來。待續或已結束的面板按 Enter（或 `plume resume ID`）用原來的程式與目錄重新開始，新的輸出接在原來的回滾後面，中間一條淡淡的「重新開始」分隔線。GUI 的佈局（單欄／並排／網格、分隔條位置）存在 plumed，重開 Plume 或 daemon 重啟後恢復。代理專屬的接回（`claude --resume` 等）要等 M3 認得代理。

M2 驗收：關閉 GUI 後程式繼續跑、重開畫面一致 ✓；daemon 重啟後佈局與回滾恢復 ✓；常駐記憶體：8 個終端 × 1 萬行回滾，80 欄 64 MB ✓（120 欄是 93 MB）。記憶體幾乎全是 libghostty 的格子（每格約 9 位元組，和欄數成正比；空的 plumed 5.5 MB），驗收以 80 欄為準：8 個面板並排時每個大多不超過 80 欄。M2 完成；M2-07 移到 Windows 發佈前做。
---

## M3 代理狀態（第 11–13 週）

| ID | 任務 | 狀態 |
|---|---|---|
| M3-01 | OSC 嗅探器（OSC 7501 等），餵給 VT 之前截取 | [x] |
| M3-02 | `plume integrate claude|codex [--uninstall]`：hooks 與技能文件 | [x] |
| M3-03 | 狀態仲裁：協議 > hook > 畫面清單；新鮮度回落；狀態機（含「拒絕即停」） | [x] |
| M3-04 | 計劃（TodoWrite / Codex 計劃）、測試結果、活動文字、活動軌跡 | [x] |
| M3-05 | 提示列：權限請求帶代理、工作區、分支、內容；⌘↵ 只定位；`plume approve/deny <id>` | [x] |
| M3-06 | 通知：權限立即、其他 2.4s 合併；macOS 通知中心、Dock 徽章 | [x] |
| M3-07 | 檢測清單與錄製畫面樣本；黃金測試報告精確率與召回率 | [x] |
| M3-08 | resume：`claude --resume`、`codex resume` | [x] |

**驗收**：錄製樣本上 blocked 判定精確率 ≥ 98%、召回率 ≥ 95%；權限請求從發生到通知 < 1s。

M3-01、M3-03：新 crate `plume-agents`（只有邏輯）。會話執行緒在餵給 libghostty 之前用嗅探器看一遍輸出（不改動串流，客戶端收到的位元組不變），截到的 OSC 7501（`state=blocked;reason=permission;detail=…`，格式見 `protocol.rs`）交給 plumed。plumed 每個終端一個仲裁器：協議（OSC 7501、`plume report`）> hook（`plume hook`）> 畫面（M3-07）；高優先級的判定 90 秒沒更新、而較低來源在那之後看到不一樣的東西就讓位；「等你」2 秒後畫面改判「執行中」就結束（使用者在終端裡回答了）；「已完成」只在看過（焦點移到那個面板）或新的一輪時變成空閒。每個等你的請求有編號（`q-1`），同一個請求重報不換號。終端前景回到 shell 就忘掉代理（當掉、沒有結束的 hook 也一樣）。終端裡的程式拿到 `PLUME_TERMINAL` 與 `PLUME_SOCKET`。`plume report`、`plume hook claude|codex`（讀標準輸入的載荷，永遠安靜地成功結束、不輸出任何東西）、`plume wait --until blocked,done`、`plume ls` 的 AGENT 欄。側欄與標題列顯示 等你（藍、粗）· 執行中 · 已完成 · 空閒 · 出錯，第二行是活動或請求內容、計劃與測試進度。協議版本 3。

M3-02：`plume integrate claude|codex` 把同一個命令掛到每個事件上（Claude Code 13 個：`~/.claude/settings.json`；Codex 8 個：`~/.codex/hooks.json`，Codex 每次呼叫模型都觸發的兩個不掛），加在使用者自己的 hook 後面、不重排（Codex 用位置辨認信任過的 hook）。命令是 `[ -z "$PLUME_TERMINAL" ] || '<plume>' hook claude 2>/dev/null || true #plume-hook`：在 Plume 以外連 plume 都不啟動，plume 不在了也不會讓代理報錯；`#plume-hook` 是卸載時認自己的記號。寫檔前備份成 `.before-plume`、寫暫存檔再改名，原檔不是合法的 JSON 就拒絕；`--dry-run` 印出結果不寫檔，`--status` 看裝了沒。技能文件 `skills/plume/SKILL.md` 告訴代理它在 Plume 裡、可以用哪些命令，並寫明不要替別的代理回答權限請求。Codex 只執行信任過的 hook，裝好後要在 Codex 裡用 `/hooks` 信任。`plume hook` 啟動不到 5 ms。

M3-07：檢測清單是 TOML（`crates/plume-agents/manifests/claude.toml`、`codex.toml`，內建在執行檔裡）：規則由上往下比對，只看畫面最後幾行，`all` / `any` / `none` 三種條件；「等你」要求對話框的幾個特徵同時出現（問句、`1. Yes`、`No` 選項、取消提示），寧可認不出來也不誤判。選清單：hook 說的代理 > 前景程序名（`claude`、`codex`）> 不知道前景時看 signature；前景是 shell 就不猜（代理結束後畫面還留著）。plumed 在輸出停下來時（檢查點）與每秒（畫面變了的話）看一眼有代理的終端，只取可見畫面的文字；只靠畫面判定時也帶上代理名。錄製：`PLUME_RECORD=<目錄>` 時，hook 或協議改變狀態 0.6 秒後、狀態沒變的話錄下畫面，標註就是那個狀態（`origin=recorded`）。黃金測試 `tests/golden.rs`：合成樣本（14 個）必須全部判對；錄下的樣本列出判錯的；錄下的等你樣本滿 20 個才判定驗收（精確率 ≥ 98%、召回率 ≥ 95%）。

**真實代理驗收（2026-12-16，使用者同意，在使用者真正的設定上，測完還原）**：Claude Code 2.1.341（Haiku）與 Codex 0.164（GPT-6-Luna low）在 Plume 裡跑了 7 輪，錄下 54 個畫面（Claude 32、Codex 22），其中等你 21 個：精確率 100%、召回率 100%，54 個全部判對。錄下的畫面和照文件寫的合成樣本有三處不同，清單已照真實畫面修正：Claude 2.1 的取消提示是「esc to cancel」不是「(esc)」；執行中的狀態列是「⏸ manual mode on · esc to interrupt」、動畫列「✻ Contemplating… (3s · ↓ 228 tokens)」，不在括號裡；auto mode 時沒有「? for shortcuts」。Codex 在窄面板裡「run the following command?」會折行。hook 對應修正：Claude 2.1 在 AskUserQuestion 之後也送 `PermissionRequest`，原本被標成權限請求，改為「問題」（`plume approve` 本來就因為畫面不是權限對話框而拒絕送鍵）。樣本裡只有暫存目錄的路徑，方案名稱已拿掉。

M3-08：資料庫第 2 版，每個終端記下代理的名字、它自己的會話 ID 與工作目錄（hook 的 `session_id`、`cwd`）；代理正常結束（SessionEnd）、離開前景或終端的程式結束時清掉；daemon 結束中不動它（代理是被一起結束的）。daemon 重啟後，待續的終端還記著代理時，側欄寫「Enter 接回 claude 的會話」；重新開始時用檢測清單的 `resume`（`claude --resume {session}`、`codex resume {session}`）在代理的工作目錄執行：原來是 shell 就經它 `-l -c '<命令>; exec <shell> -l'`（代理結束後回到 shell），原來直接跑代理就用同一個執行檔，其他（包了一層的腳本）不猜、照原樣。會話 ID 只接受英數與 `-_.:`（它會進到 shell 命令，hook 與 OSC 的內容不可信），所有參數都加單引號。測試用假的 `claude` 腳本（daemon 的 `agent_command` 或直接跑它）。真實代理：daemon 重啟後 `claude --resume <ID>`、`codex resume <ID>` 都接回原來的對話（模型也還是原來的）。實測找到並修正四個問題：(1) daemon 結束時把「會話結束、關閉」的事件發給客戶端，開著的 Plume 因此拿掉所有面板並退出——結束中不發這兩個事件；(2) 被結束的程式留下的終端模式（替代畫面、滑鼠追蹤、焦點事件、bracketed paste、kitty 鍵盤協定、隱藏游標）會帶給重新開始的程式，接回的若是一般 shell，按鍵會變成控制序列——重新開始前先關掉這些模式，分隔線畫在原有內容的下面（之前畫在游標停的地方，常常在舊介面的輸入框中間）；(3) Codex 接回時不觸發 SessionStart，送出第一個指示前沒有會話 ID，這期間 daemon 再重啟就接不回——接回時 daemon 自己記著代理與會話；(4) 接回用的 `zsh -l -c` 沒有工作控制，代理和 shell 在同一個程序群組，前景一直是 zsh，代理結束了也不知道——前景群組領頭的是 shell 時，改看它在群組裡的子程序。

M3-06：策略在 `plume_agents::notify`（純邏輯，有測試）：等你（新的請求，任何原因）立即通知、同一個請求不重複；完成與出錯從第一個起 2.4 秒內合併成一則（「2 個終端有新狀態：claude 完成了 · codex 出錯了：測試失敗」）。Plume 在前景時不送（提示列與側欄就看得到）。送出端：Dock 徽章是等你的終端數（`NSDockTile`，不需要打包）；等你時 Dock 圖示跳一下（`requestUserAttention` informational）；橫幅：通知中心（UNUserNotificationCenter）只給打包成 .app 的程式用，M5 打包前先用 `osascript display notification`（文字經 argv 傳，不會被當成腳本執行）。`PLUME_NOTIFY=banner|dock|log|off`。量測（`PLUME_NOTIFY=log`，從 `plume report` 開始到 GUI 決定送出）：等你 → 通知 5–16 ms（10 次），驗收要求 < 1 s；合併在第一個事件後 2.5 s 送出。Dock 徽章以 `lsappinfo` 確認：2 → 1 → 清掉。真實代理：Codex 等你時 Dock 徽章是 1（`lsappinfo` 讀到）。橫幅還沒實際跳過：測試時 Plume 一直在前景，照設計不送，列在手測項目。

M3-05：`plume approve q-3` / `plume deny q-3`（協議版本 4 的 `Answer`）：必須指名請求；只回答權限請求（問題、登入要到終端裡回答）；送按鍵之前 plumed 用檢測清單確認畫面上是那個代理的權限對話框，不是就拒絕、不送任何東西；送出後等對話框消失（最多 1.5 秒），還在就告訴呼叫者。每一筆寫進 socket 旁的 `audit.log`（JSON 一行一筆，0600）。按鍵寫在檢測清單裡：Claude Code 允許是 `1`、Codex 是 `y`，拒絕都是 Esc，已在真的代理上確認：`plume approve` 8 次（Claude 5、Codex 3）、`plume deny` 2 次都照預期，從送出到對話框消失 0.12–0.13 秒；畫面對不上時（清單修正前、面板變窄時）拒絕送鍵，一次都沒有誤送。按了沒反應時對話框還在，呼叫者會知道。提示列：有代理等你時在終端區下方，寫出代理、工作區、分支（hook 從代理的工作目錄讀 `.git/HEAD`）、請求內容與編號、還有幾個在等；「前往」是唯一有框的按鈕，「拒絕」「允許」是安靜的按鈕；⌘↵ 把焦點移到最早的請求。

M3-04：計劃來自 TodoWrite 的 todos 與 Codex 的 update_plan（完成幾項 / 共幾項）；測試結果從 Bash 工具的輸出數 cargo test、pytest、jest、vitest、go test 的摘要行；活動文字來自工具呼叫（「正在執行 cargo test」「正在編輯 src/auth.rs」，路徑相對於工作目錄），很久沒有新活動時寫出「N 分鐘前」；連續失敗兩次以上寫出來。活動軌跡：側欄每列底下一條髮絲線，每次工具呼叫一個刻度，按時間排在最近 10 分鐘裡（失敗是紅色、剛發生的是藍色），不換算成速度。

---

## M4 交接、Worktree、Diff（第 14–17 週）

| ID | 任務 | 狀態 |
|---|---|---|
| M4-01 | `plume-git`：worktree 建立與清理、變更監看、diffstat 與 diff | [x] |
| M4-02 | 詳情欄「變更」分頁 + Diff 檢視（終端主題的增刪色 + 色條 + 記號） | [x] |
| M4-03 | 交接領域模型與狀態機：Draft → Queued → Sent → Running → Done / Failed / Cancelled | [x] |
| M4-04 | 交接單 UI：預覽、排隊、取消、重試、去重（同 `from` + 同 `head`）、結果寫回 | [x] |
| M4-05 | 唯讀交接：以接手代理的唯讀模式啟動 | [x] |
| M4-06 | 並行執行：多代理、各自 worktree；完成後比較測試、變更、用時；採用一個 | [x] |
| M4-07 | 廣播：收件者確認；審計日誌 | [x] |
| M4-08 | CLI：`handoff` / `parallel` / `broadcast`（別名 `cue` / `divisi` / `tutti`） | [x] |

**驗收**：一條 Claude Code → Codex 審閱鏈不靠複製貼上就能跑完；並行執行後能比較並採用一個結果。

M4 驗收：審閱鏈 ✓（2026-12-17，真的 Claude Code 與 Codex，見下面）；並行執行後比較並採用 ✓（CLI 與 GUI，假的代理端到端與整合測試）。M4 完成。

M4-01：新 crate `plume-git`，經 git 命令列（不連結 libgit2：使用者的 git 設定、hook、大檔案外掛都照常）。每次都帶 `--no-optional-locks`（不和使用者自己的 git 搶 index 鎖）、`core.quotepath=off`、關掉顏色與會改變輸出格式的設定，環境 `LC_ALL=C`、`GIT_TERMINAL_PROMPT=0`，不繼承 `GIT_DIR` 之類。「變更」是工作目錄相對 HEAD（還沒有提交時相對空的樹）：已追蹤的用 `diff --name-status` 與 `--numstat`（偵測改名），加上沒被忽略的未追蹤檔案（自己數行數；超過 4 MiB 或前 8000 位元組有 NUL 當成二進位）。diff 解析成區塊與行（舊、新行號），超過 2 萬行截斷。worktree：列出（`--porcelain -z`）、建立（分支名先用 `check-ref-format` 檢查、不接受 `-` 開頭）、移除。plumed：每個終端的目錄是 代理報的工作目錄 > 前景程序的工作目錄 > shell 的 > 開終端時的（`plume_pty::process_cwd`：macOS `proc_pidinfo`、Linux `/proc`）；目錄 → 倉庫快取 10 秒。輸出停下來、代理做完一步或狀態變了就標成該算，每秒的 ticker 隔至少 1.5 秒才算一次（代理連續改檔案時不會一直跑 git），在倉庫裡的終端每 30 秒也算一次；摘要（工作目錄、分支、檔案數、增刪行數）或指紋（每個變更檔案的修改時間與大小，行數沒變、內容變了也算）變了就發 `Event::Git`。協議版本 5：`Changes`、`Diff`（路徑必須是工作目錄裡的相對路徑），兩者在 spawn_blocking 裡跑、不擋住連線；`plume ls --json` 帶摘要。CLI：`plume changes [ID] [--json]`、`plume diff [ID] PATH [--json]`（在 Plume 的終端裡可以省略 ID）。

M4-02：詳情欄「變更」分頁列出焦點終端的變更：倉庫名與分支、檔案數與增刪行數，每個檔案一列（記號 M/A/D/R/U/C/!、目錄淡色檔名深色、刪除的加刪除線、增刪數用終端主題的綠與紅、襯線斜體）；分頁標題帶檔案數。點檔案打開 diff：詳情欄加寬到 620px，每行舊、新行號，新增與刪除用終端主題的底色（Plume Light `#DDF6E9` / `#FFE5E9`，Plume Dark `#123B32` / `#49222F`），另有左側色條與 + / − 記號，不只靠顏色；區塊標頭用主聲部的淡底。只畫看得見的行（`uniform_list`）。收到 `Event::Git` 時清單與打開的 diff 都重新拿，檔案不在清單上了就回到清單。截圖用 `PLUME_SHOW_DIFF=<路徑>` 打開一個檔案（不送點擊）。實測（暫存倉庫，晨與夜兩種光線）：改名、刪除、未追蹤都列對；在終端裡改檔案後 diff 約 2 秒內更新。還沒有：逐字差異、鍵盤在清單裡移動（水平捲動、語法上色見下面的「已知問題修正」）。

M4-03：新 crate `plume-handoff`（只有邏輯）：交接單（交出者、接手者、工作目錄與分支、基準提交、變更的檔案、任務、驗收條件、上下文、權限、狀態、結果）、狀態機、去重、接手者收到的全文。plumed（`server/handoff.rs`）：開單時取交出者的工作目錄、git 狀態與它最後的回覆（Stop hook 的 `last_assistant_message`，Claude Code 2.1.47 起與 Codex 都有；`plume report --message` 也可以給）；同一個交出者、同一個基準提交已經有排隊中、已送出或進行中的交接時不開新的，回那一張。送出：交給開著的終端時，接手的代理空閒、做完或出錯時把全文用 bracketed paste 貼進輸入框（拿掉控制字元，ESC 不能提早結束貼上），0.3 秒後按 Enter；它在忙或已經在接另一張就繼續排隊（每秒再看）。交給新的代理時，用檢測清單的 `start` 在交出者的工作目錄、經和交出者同一種 shell 啟動，全文是第一個參數（放在選項前面）；唯讀交接加上 `readonly`：Claude Code `--permission-mode default --disallowedTools Edit,Write,NotebookEdit`（不管使用者預設的模式，每個操作都要問、沒有編輯工具），Codex `--sandbox read-only`。之後依接手者仲裁後的狀態推進：開始工作或等你 → 進行中；送出之後的完成 → 完成，最後的回覆寫回交接單；出錯、被中斷（拒絕即停、Esc）、代理結束、終端結束 → 失敗。草稿、排隊中、已送出可以取消；失敗與取消的可以重試（同一張單，第幾次加一）。存在資料庫第 3 版的 `handoffs`（JSON）；daemon 重啟時沒結束的標成失敗（會話換了），草稿留著。協議版本 6：`Handoff`、`HandoffPreview`、`Handoffs`、`HandoffAct`、`Event::Handoff`。全文寫中文，變更用「修改、未追蹤」之類的字（git 的 U 是衝突，不用記號），結尾請接手者用幾句話總結。實測找到：`HandoffAct` 原本有叫 `id` 的欄位，和呼叫本身攤在同一層的 `id` 撞名，daemon 解析失敗、回覆給 0 號呼叫，客戶端一直等——改名，解析失敗時盡量回給那個呼叫，加了每種請求都能來回的測試。

M4-04：交接單浮在終端區上面（和命令面板一樣，不取代下面的終端）：從（焦點的終端、它的代理與變更）、交給（其他開著代理的終端，與新的 Claude Code、Codex；預設選和交出者不同的代理）、任務、驗收（都是支援輸入法的輸入框；任務欄 Enter 到驗收欄，驗收欄 Enter 送出）、帶上（不帶變更 / 檔案清單 / 完整 diff；帶不帶交出者最後的回覆）、權限（唯讀 / 可以修改檔案）。「預覽全文」向 plumed 要接手者會收到的全文，內容改了預覽就收起來；「送出」開單，plumed 拒絕時留著交接單、寫出原因；已經有同樣的交接時提示列說明、不開新的。⌘⇧H 打開（命令面板裡也有「交接…」與「交給另一個代理審閱」，後者預填審閱的任務與驗收、唯讀），⌘↵ 送出，Esc 或點外面關閉。詳情欄的「交接」分頁：新的在上面，每張寫出編號、狀態（進行中藍、失敗錯誤色）、第幾次、任務、從誰到誰、權限、變更；結果是接手者的話，用粉色的引文線；錯誤用錯誤色。依狀態有「前往」（接手的終端）、「送出」（草稿）、「取消」（排隊中、已送出）、「重試」（失敗、取消）。分頁標題帶進行中的張數。截圖用 `PLUME_SHOW=handoffs|sheet|review|preview`（不送按鍵）。截圖確認（晨、夜；2026-12-17）：交接分頁、空白的交接單、預填的審閱單、預覽全文。截圖時發現交接單與命令面板的底是 98% 不透明，後面終端的字明顯透出來，改為不透明。

M4-05 與審閱鏈（2026-12-17，使用者同意，用暫存的示範倉庫；Claude Code 的 hook 用 `--settings` 指向暫存設定、Codex 的 hook 放在示範倉庫的 `.codex/hooks.json`，都沒動使用者的設定檔）：Claude Code（Haiku）在 Plume 裡改好一個函式、經 hook 回報完成；`plume cue 5 --to codex --task … --accept … --diff full --wait` 開出唯讀的 Codex（`--sandbox read-only`），它看完回報「沒有問題，可以合併」，結果寫回交接單、`--wait` 印出並以 0 結束。示範倉庫裡只有 Claude 改的兩個檔案變了。第一次跑沒過，找到三個問題並修正：
- Codex CLI 在共用的背景服務（`codex app-server`）裡執行 hook，hook 拿到的是服務啟動時的環境（上一次測試留下的 `PLUME_SOCKET`、`PLUME_TERMINAL`），回報全部送錯地方。Codex 的 hook 改成不指名終端（`plume hook codex`，協議版本 9：`Report.session` 可以不給），plumed 依序找：hook 程序的祖先是哪個終端的程序（peer 的 pid 往上找）；代理的會話 ID 已經對上的終端；都不是、且回報帶著指示時，前景是這個代理、工作目錄相同、10 秒內畫面變過、畫面上找得到指示頭尾幾行的片段，而且只有一個終端符合。`SessionStart`（還沒有指示）對不上就丟掉。socket 連不上時改試預設位置。Claude Code 的 hook 照舊靠 `PLUME_TERMINAL`。
- 只靠畫面判定時，「工作中 → 閒著」的閃動被當成被中斷，交接失敗。改成：閒著不改變交接；只有 hook 或協議回報的中斷（Interrupt hook）才算被中斷；接手者只靠畫面判定、閒著超過 20 秒時交接才失敗，原因取畫面上的錯誤（檢測清單新增 `error`：Codex 的 `■ …`、Claude 的 `⎿ API Error …`），沒有就說明可能收不到它的 hook。
- 終端的前景程序名只在 pid 改變時讀一次：shell fork 之後、exec 代理之前讀到的還是 shell 名字，之後一直認不出代理。改為每次輪詢都重讀。
另外 Codex 把 `Interrupt`、`SessionEnd` 的 hook 逾時截短成 3 秒並在啟動時警告，`integrate codex` 寫的逾時照它的上限。

M4-06：並行執行 `p-N`：同一個任務交給幾個代理（最多 6 個，同一個代理可以出現兩次：`claude`、`claude-2`）。在來源終端的倉庫裡，從目前的提交為每個代理開一個 worktree（`<倉庫>/.plume/worktrees/p-N-<名稱>`，分支 `plume/p-N-<名稱>`；`/.plume/` 加進倉庫本機的 `info/exclude`，不出現在變更裡；終端在子目錄時 lane 也從同一個子目錄開始），每個是一張交給新代理、可以修改檔案的交接——送出、推進、結果、重試都沿用交接；lane 之間不去重。全文說明這是並行執行、還交給了誰、分支只給它用、不要切換分支或 push、可以提交也可以不提交。原本的工作目錄有沒提交的變更時開始就說：worktree 不包含它們。lane 結束後量它相對基準提交的所有變更（代理自己提交了也算），記下代理回報的測試與用時；比較表一列一個 lane。採用：把那個 worktree 相對基準提交的變更（含新檔案、二進位）先 `git apply --check`，套得上才套到原本的工作目錄（只改檔案，不動 index）；套不上就什麼都不改，說出分支與位置讓人自己合併。清掉：拿掉 worktree 與分支（還沒採用任何一個時要 `--force`；還有 lane 在進行時不清）。存在資料庫第 4 版的 `runs`；協議版本 7：`Parallel`、`Runs`、`RunAct`、`Event::Run`。CLI：`plume parallel`（別名 `divisi`）`[ID] TASK... [--agents claude,codex] [--accept] [--wait]`、`plume parallel ls | show p-N | adopt p-N LANE | clean p-N [--force]`。測試：假的代理在各自的 worktree 改檔案，量到的變更與測試正確；原本的工作目錄改了同一個檔案時採用被拒絕、什麼都沒改；放掉之後採用成功；清掉後 `.plume` 與分支都不在；daemon 重啟後還在。CLI 端到端用假的 claude / codex（PATH 最前面、非登入 shell，不會開到真的代理）跑過。GUI（2026-12-17）：命令面板的「並行執行…」用同一張交接單（勾選代理，沒有帶上與權限：lane 一定可以修改；交出者有沒提交的變更時先提醒 worktree 不包含它們）；「交接」分頁最上面是並行執行，每個 lane 一列：狀態、測試、變更、用時、回覆的前三行、錯誤，可以前往、採用（做完、有變更、還沒採用時），做完後「清掉 worktree」（還沒採用時先在卡片上確認一次）；lane 的交接不再另外列出，分頁標題的數字把一次並行執行算一個。plumed 的 `Event::Run` 即時更新（CLI 採用或清掉時 GUI 跟著變）。截圖確認：比較、採用後、清掉後、並行執行單。

M4-07：廣播：同一句話貼給幾個終端裡的代理並按 Enter（bracketed paste，和交接一樣拿掉控制字元），開頭寫明 `[Plume 廣播 · 終端 N 的 claude]`。收件者是指名的終端，或所有有代理的終端（可以只限某個代理），不含發的人自己。不送：沒有代理的終端（貼進 shell 會被當成命令執行）、在等你回答的代理（貼上會回答對話框）、待續或已經結束的終端；在工作的代理照送（Claude Code 與 Codex 會排在這一輪之後）。`dry_run` 只列出收件者與會不會送。CLI 先列出確認（`送出？[y/N]`）；不在終端機裡（代理、腳本）時不問，要加 `--yes`，沒加就列出收件者、以用法錯誤結束。每次真的送出都在審計日誌（socket 旁的 `audit.log`）記一筆：誰發的、內容（前 2000 字）、送了誰、沒送誰與原因。協議版本 8：`Broadcast`。CLI：`plume broadcast`（別名 `tutti`）`[--to ID,ID] [--agent NAME] [--yes] [--dry-run] [--json] TEXT...`。GUI（2026-12-17）：命令面板的「廣播…」浮在終端區上面（和交接單一樣 ⌘↵ 送出、Esc 關閉）：內容、收件（所有代理 / Claude Code / Codex），打開時與換收件時用 `dry_run` 列出誰會收到、誰不送與原因，送出鈕寫明送給幾個；送完提示列寫出送給了誰。只看收件者時可以還沒有內容（plumed 只在真的送時要求內容）。


---

## M5 打磨與打包（第 18–20 週）

| ID | 任務 | 狀態 |
|---|---|---|
| M5-01 | 光線狀態與動效收尾；聲音（預設關） | [x] |
| M5-02 | 設定介面；首次啟動引導（5 分鐘跑起兩個代理） | [x] 驗收待真人實測 |
| M5-03 | 異常處理：daemon 不可達（含 daemon 重啟後開著的 Plume 自動重連）、代理崩潰、磁碟滿、權限不足 | [x] |
| M5-04 | macOS：簽名、公證、dmg；自動更新（Sparkle 或自製） | [~] App、dmg、ad-hoc 簽名、圖示、通知中心 |
| M5-07 | 對照 Rex、Herdr、Termdock：終端顯示、介面外框、上線清單（`docs/COMPARE.md`） | [x] 驗收待真人 |
| M5-05 | 第三方授權清單（libghostty MIT、GPUI Apache-2.0、字體 OFL 等）隨附於 App | [x] |
| M5-06 | 使用文件；CLI `--help` 完整 | [x] |

**驗收**：新使用者 5 分鐘內跑起兩個代理並完成一次交接。

M5-03（自動重連，2026-12-17）：GUI 的控制連線斷了（plumed 結束、重啟、升級）就重新連上，間隔 0.3、1、2、3、5、5 秒；plumed 沒在跑就啟動它（會話從資料庫回來，之前在跑的是「待續」）。連上後照原來的順序接回每個終端（daemon 重啟過會話 ID 會變，就照它的順序），代理狀態、變更、交接、並行執行重新讀一次，提示列說「重新連上 plumed，接回 N 個終端」。試完還連不上就停下來，狀態列寫出原因，點一下再試（避免 plumed 一啟動就崩潰時一直重開）。實測：GUI 開著時停掉 plumed，1.2 秒內接回 3 個終端，回滾都在；把 plumed 改名讓它啟動不了，狀態列寫出「無法啟動 …」。實測找到兩個問題：
- GUI 在背景執行緒（macOS 是 GCD 的工作執行緒，擋住所有訊號）上啟動 plumed，plumed 繼承了這個訊號遮罩（std 的 posix_spawn 刻意不重設），SIGTERM、SIGINT 都收不到，停不掉。plumed 啟動時先清掉整個遮罩（之後的執行緒與它跑的 git 都從乾淨的遮罩開始），log 記下原本擋住幾個；回歸測試從擋住所有訊號的執行緒啟動 plumed 再送 SIGTERM。終端裡的程式不受影響：portable-pty 在子程序裡會清掉遮罩。
- 提示列只在有代理等你時才出現，其他時候的提示（採用了、廣播送出、交接重複、採用失敗的原因）都看不到。現在沒有等你的請求時提示列單獨顯示提示；提示分成說明與錯誤兩種顏色。

M5-03 的其他項目（2026-12-17）：
- 啟動時連不上 plumed（找不到、socket 資料夾沒有權限、啟動後沒回應）：終端改在 Plume 裡跑。以前只寫 log，現在狀態列說「終端跑在 Plume 裡，關掉就結束 · 沒有連上 plumed（原因）」。這時不提供「再試」：接上 daemon 會換掉正在用的終端。
- 代理崩潰：代理不見了（前景回到 shell、或終端的程式結束）時狀態本來就會清掉，不會卡在「工作中」；交接裡的接手者不見了，交接會失敗。新增的是通知：代理在工作中或等你時不見了，通知「X 在工作中結束了」（和完成、出錯一起合併；Plume 在前景時不送）。正常做完、閒著之後離開不通知。
- 磁碟滿、權限不足：資料庫寫不進去時 plumed 照常跑（終端、代理不受影響），只是重啟後少掉最近的內容。以前只寫 log（而且磁碟滿時每幾秒寫一次），現在 plumed 記住原因（磁碟滿、沒有權限寫入、資料庫打不開），hello 的回應帶著它、變了就發 `Event::Storage`（協議版本 10）；GUI 在狀態列顯示，`plume ls` 印一行「注意：…」；寫入恢復就清掉。log 只在原因變了時記。訊息先說後果、路徑放最後（狀態列會截斷）。測試：資料庫的頁數上限模擬磁碟滿（SQLITE_FULL）；實測 `chflags uchg plume.db`（EPERM）與不能寫的 socket 資料夾。
- 權限不足的其他訊息：`plumed.log` 打不開時寫出完整路徑。

M5-01（光線、動效、聲音，2026-12-17）：
- 光線：`ui.light = "auto"`（設定裡的「自動」）跟著系統外觀與時間——深色時夜，淺色時中午前晨、之後午後；每秒檢查一次，變了就換（終端配色跟著光線時一起換）。選了某個光線（設定、命令面板、狀態列）就不再自動。換到午後時窗光從上緣落下。
- 動效（PROPOSAL §4.3：只用不透明度與不超過 4px 的位移，.15 / .2 / .4 秒）：命令面板、交接單、廣播確認、設定浮上來時從下面 4px 淡入（0.2 秒）。夜裡、或系統設定了「減少動態效果」（啟動時讀 NSWorkspace）時不做——用 GPUI 的 `reduce_motion`，動畫直接停在結束的樣子。
- 雙線（PROPOSAL §4.2，之前只寫成文字「計劃 3/7」）：代理有計劃時面板底部畫兩條線，計劃線（粉色虛線）在上、實際線（墨色）在下，間距 = (1 − 已完成 / 計劃步驟) × 24px、實際線的長度是完成的比例；進度變了 0.4 秒滑過去；做完時重合並加粗，然後靜止。面板標題列不再重複寫計劃（側欄照舊）。
- 聲音（預設關，`ui.sound = true` 或設定裡打開）：照原型 v0.3 的參數以 A = 440 合成——輕叩（880 + 440 Hz，有請求等你，和立即通知同一時機）、合上（880 Hz 與低半音的 831 Hz 在 0.45 秒內滑到同度，1.2 秒，交接從進行中變成做完時；每個交接最多一次，重開 Plume 時已經做完的不響）、對焦（440 Hz，打開聲音時試聽）。每 10 秒最多兩聲（試聽不算）。第一次用時寫成 WAV 放在 `~/Library/Caches/Plume/sounds`，用 `afplay` 播，不擋介面；其他平台目前不出聲。`PLUME_SOUND=log` 只寫 log（測試用）。
- 實測（假代理，`PLUME_SOUND=log`）：計劃 2/7 → 5/7 → 7/7 截圖，0.1 秒時截到滑到一半的線；等你輕叩、交接做完合上、10 秒內第三聲不響、重開後不再合上；設定裡的「自動」與「聲音」。單元測試：三種聲音的長度、音量、合上滑到 880 Hz、尾巴淡到無聲、macOS `afinfo` 讀得懂 WAV；限制的判斷；自動光線的判斷。
- 還沒驗證：真的聽一次三種聲音（測試裡沒讓它出聲）；夜裡與「減少動態效果」時不做動效（程式碼路徑由 GPUI 處理，沒有截圖驗證）。

已知問題修正（2026-12-17，M3、M4 留下的）：
- Codex 的 shell 工具裡執行的 `plume` 拿到背景服務的舊 `PLUME_TERMINAL`：不指名終端的命令（`report`、`handoff`/`cue`、`parallel`、`changes`、`broadcast` 的發的人）先問 plumed（新的 `Request::Whoami`；不認得的舊版 plumed 照舊用環境變數，所以協議版本不變）。plumed 從呼叫者的程序往上找：在某個終端的程序樹裡就是它；路上經過「不在任何終端裡的 codex」（清單的 `service = true`：Codex 在共用的 `codex app-server` 裡跑工具與 hook）時，找前景是 codex、呼叫者的工作目錄在它的工作目錄裡的終端，最近的只有一個就是它，不然說不知道，CLI 請你指名終端（不拿可能不對的終端去交接）。其他脫離終端的程序（tmux、nohup）照環境變數。Claude Code 在自己的程序裡跑工具，不算共用服務（測試時抓到：測試程式的祖先裡有 claude）。測試：假 codex（測試程式的拷貝，程序名就是 codex）開在兩個目錄，從「背景服務」問、從終端裡問、同一目錄兩個 codex 時不猜。
- Codex 啟動時的對話框卡住「交給新的 Codex」：資料夾信任（「Trust this folder?」）、hook 審查（「Hooks need review」）、更新（「Update available!」）加進 Codex 的畫面清單，認成「等你（問題）」，通知你、提示列寫出要你決定什麼（規則可以寫固定的 `detail`）。文字取自 Codex 0.178 執行檔裡的字串（沒有執行它）；黃金樣本是照這些字寫的合成畫面。Plume 不替你回答。
- 審計日誌補齊 PROPOSAL 寫的範圍：沒送出的允許／拒絕（寫明原因）、`plume send`（沒有接上會話的客戶端送進去的輸入：哪個終端、從哪個終端、內容前 2000 字）、交接（每次送出：編號、第幾次、從誰到誰、權限、任務前 2000 字）。GUI 打字走接上的連線，不記。
- 並行執行的「清掉」拿掉仍有終端開著的 worktree：代理做完後終端通常還在（停在 worktree 裡的 shell），清掉會讓它們停在不存在的資料夾。現在先列出是哪幾個終端（看 shell 與前景程式實際的工作目錄），關掉再清，或加 `--force`。
- Diff：長的行可以左右捲動（寬度取最長的一行）；依副檔名輕量上色（註解、字串、數字、關鍵字；Rust、Python、JS/TS、Go、C 系、Java/Kotlin/Swift、shell、TOML/YAML、JSON、SQL、CSS），跨行的區塊註解與三引號字串在同一個區塊裡記住狀態，舊、新兩邊分開記。不用 tree-sitter 或 syntect：不必帶語法檔與它們的授權。顏色用終端主題的洋紅、青、琥珀與次要墨色，避開代表新增、刪除的綠與紅。截圖確認（晨）；左右捲動要滑動，沒有實測。
- 沒修：在終端裡的 tmux 跑 Codex 時，Codex 的命令照環境變數（tmux 的前景不是 codex，找不到）；對假 shell 貼上時畫面上的 `^[[200~` 是假 shell 不支援 bracketed paste，不是問題。

M5-02（設定與首次啟動引導，2026-12-17）：
- 設定（⌘,、命令面板「設定…」）浮在終端區上面：外觀（介面光線、終端配色、字級）改了就寫回設定檔再照設定檔重新載入，和手改走同一條路；寫入用 `toml_edit`，只動改到的那一項，註解、排版、其他設定原封不動；設定檔寫壞了（不是合法的 TOML）就不寫、說原因。命令面板換光線也記進設定檔。代理：找到了沒有（用登入 shell 的 PATH 找——從 Finder 開的 App 自己的 PATH 裡沒有它們；`$SHELL -l -i -c` 最多等 5 秒；再看常見的安裝位置）、hook 是不是每個事件都有而且指向這個 plume（從開發版換成 App 後要「更新」），按鈕做的事和 `plume integrate` 一樣。命令列：PATH 裡的 plume 是不是這個；不是的話連結到 PATH 裡寫得進去的資料夾（`~/.local/bin`、`/usr/local/bin`、`/opt/homebrew/bin`、`~/bin`），都寫不進去就寫出 `sudo ln -sf …` 讓人複製。設定檔：用預設的文字編輯器打開，沒有就先寫一份全是註解的範本。
- 首次啟動引導是詳情欄的「開始」分頁（不擋終端）：四步看實際狀態打勾——找到的代理都認得了；專案（預設是打開 Plume 的資料夾，可以換，是不是 git 倉庫）；有兩個終端偵測到代理；引導開始後有交接做完了。「並排打開」在專案裡開兩個登入 shell、打進啟動代理的命令（代理結束後回到 shell；不在 PATH 裡的打完整路徑），並排顯示；「交給另一個代理審閱」從第一個代理的終端打開審閱的交接單。都完成就記下看過了（socket 旁的 `welcomed`）、寫出用了多久。第一次連上 plumed 時打開；更新前就做過交接的人不打開；中途可以略過，命令面板「開始使用（引導）」再打開。
- 實測（假代理、假的互動 shell，`PLUME_SHOW=welcome-agents` 代替按鈕）：檢查完代理後並排打開兩個終端，在 shell 準備好之前打進去的命令沒有掉，兩個假代理都跑起來、被偵測到；用 CLI 從 claude 的終端交給 codex 的終端，codex 回報做完，引導打勾完成，記下看過了；重開不再出現。截圖：設定、引導（沒認得）、並排打開、完成。
- 還沒做：M5 的驗收（新使用者 5 分鐘內）要真人用真的代理走一次。

M5-04（打包，2026-12-17；正式簽名、公證、自動更新等有 Apple Developer 帳號再做）：`scripts/package-macos.sh` 編 release、組 `target/package/Plume.app`（`plume` 是主程式、`plumed` 在旁邊、授權清單在 Resources）、簽名、做 dmg（拖進「應用程式」），11 MB。
- 簽名預設 ad-hoc：自己測試不需要帳號，在編出它的 Mac 上直接打得開；從網路下載的第一次要在「系統設定 → 隱私權與安全性」按「強制打開」。`PLUME_SIGN_IDENTITY` 可以指定鑰匙圈裡的憑證（自建的程式碼簽署憑證讓身分固定，重新編譯後系統權限不必重給）。Developer ID、hardened runtime、公證、Sparkle 2 等有帳號再做。
- 暫定：bundle ID `app.plume.Plume`（公開前定案，改了通知權限要重給）；圖示在 2026-12-18 補上（「雙羽」，見 M5-07）；只有 Apple silicon（Intel 要另外編 x86_64 的 libghostty）。
- 從 Finder 開的 App 才會遇到的（實測：`open -n --env` 經 LaunchServices 開）：工作目錄是 `/` → 改從家目錄開始；PATH 裡沒有 plume → plumed 給終端的 PATH 最後補上自己所在的資料夾（終端裡的 `plume`、代理的 hook 都找得到 App 裡的那個）；沒有 LANG → 見 M5-05 的順帶修正。
- 更新之後舊版 plumed 還在跑：握手時協議版本不符。以前 `ensure_daemon` 會再啟動一個、白等 5 秒，GUI 默默改在程序內跑。現在客戶端從 socket 讀出舊 plumed 的 pid（`LOCAL_PEERPID`），回報 `ProtocolMismatch`：命令列寫出 `kill PID`、結束碼 3（`ls`、`handoffs` 以前把它說成「沒有會話」）；GUI 狀態列「plumed 是更新前的舊版 · 點這裡重新啟動它」，點了送 SIGTERM、等它存好放開 socket，再連上新版（終端從資料庫接回，之前在跑的是待續）。
- 還沒做：通知改用通知中心（UNUserNotificationCenter，現在有 bundle 了）；Plume 外面的終端用 `plume` 要自己連結（M5-02 的設定裡提供「安裝命令列工具」）。

M5-06（文件與 `--help`，2026-12-17）：`docs/GUIDE.md` 是給使用者的說明（開始、畫面、快捷鍵、等你、交接、並行執行、廣播、設定、關掉之後、疑難排解）。命令列：
- 每個命令都有自己的說明：`plume 命令 --help`、`-h`、`plume help 命令`（從總說明裡取那個命令的段落，加上結束碼；別名 cue、divisi、tutti 也行）。`spawn` 只看程式之前的 `--help`（`plume spawn vim --help` 是 vim 的）；`--` 之後都不算。
- `plume --version`。打錯的命令（`plume lss`）以前會默默開出視窗，現在說「沒有 lss 這個命令；是要 plume ls 嗎？」、結束碼 2。用法錯誤提示「加 --help 看用法」。
- `plumed --help`（含環境變數 PLUME_SOCKET、PLUME_LOG、PLUME_RECORD）；不認得的參數報錯，不再當成沒給參數直接開始跑。
`scripts/third_party.py` 產生 `THIRD_PARTY_LICENSES.txt`：
- Rust：從 `cargo metadata` 找出 plume 與 plumed 在 macOS（arm64、x86_64）上連結的 crate（不含 dev、build 相依），350 個。可以選的授權依序選 MIT、Apache-2.0、BSD…；全文取自 crate 附的授權檔，40 個 crate（objc2 系列、accesskit 等）只在 Cargo.toml 寫了授權、沒附檔，用 SPDX 標準文字、著作權人寫 authors，清單裡另外列出。GPUI 是 Apache-2.0。
- 不是 Rust 的：從 `ar -t libghostty-vt.a` 看實際連結了什麼——Ghostty（MIT）、simdutf、Highway、Wuffs、uucode（含 Unicode 資料與 Bjoern Hoehrmann 的 UTF-8 解碼器）、Zig 的 compiler_rt；加上 Rust 標準函式庫。全文放在 `third_party/licenses/`。aro、translate-c 只在編譯時用，不列。
- 字體：只用系統字體（Menlo、Hiragino Mincho、Georgia、系統 UI 字體），不隨 App 散布，不需要 OFL。
- 相同的全文合併，共 179 份、334 KB。`plume licenses` 印出（在終端機裡用 `$PAGER` 或 less 翻頁），命令面板的「第三方授權」開一個終端翻閱；打包 App（M5-04）時放進 `Contents/Resources`。CI 的 ubuntu 工作檢查清單跟相依一致（`--check`），升級相依後重新產生。
- 順帶修正：從 Finder 或 Dock 開的 App 沒有 LANG，終端裡的程式會跑在 C locale、中文顯示成位元組碼（之前都從終端機啟動，沒遇到）。環境裡沒有 LANG、LC_CTYPE、LC_ALL 時，照系統的語言與地區補一個 UTF-8 的 LANG（和 Terminal.app、Ghostty 一樣），系統沒有那個 locale 就用 en_US.UTF-8。

M5-07（對照競品打磨，2026-12-18；細節與驗收步驟在 `docs/COMPARE.md`）：
- 終端顯示和真實終端一致：清除時帶的底色（BCE）照畫（nvim 清到行尾不再露出主題底色）；plumed 回答程式對前景、
  背景、游標、調色盤與深淺的查詢（OSC 10/11/12/4、CSI ? 996 n），深淺改變時通知訂閱的程式（mode 2031），
  nvim 自己選淺色或深色（協議 11）；框線、方塊、點字、Powerline 符號自己畫、填滿格子；游標照程式要求的形狀；
  波浪底線；全螢幕程式有自己的底色時面板邊距延伸那個顏色；格子對齊裝置像素。
- 終端配色：底色改成介面卡片色（面板和終端是同一張紙）；亮色與一般色分開，一般色對背景至少 6:1；
  8 號是淡灰（自動建議、註解）。預設行高 1.35 → 1.2。數值在 PROPOSAL §3.9。
- 介面外框：標題列與工具列合一（工作區、分支、路徑、佈局切換）；側欄是工作區摘要、終端清單與底部的新增；
  面板標題寫出倉庫與分支，焦點面板有淡藍框；狀態列寫連線、終端與代理數。按鈕分主次（藍底只給此刻要做的
  那一個）；分段控制與分頁改成 macOS 的樣式；標題一律系統字（明朝體和介面字混在一起顯得亂）。
- 「開始」引導：圓圈序號與連線、進度條、完成的收成摘要；路徑用 ~；訊息不再用藍字（像連結）。
- 拖檔案進終端：插入跳脫過的路徑。
- App 圖示「雙羽」：晨空漸層上一白一粉兩根羽毛，羽尖相向（`scripts/icon.swift` 畫，打包時做成 icns）。
- 通知：打包好的 App 用通知中心（第一次啟動問權限；點通知回到 Plume）；開發版沒有 bundle，照舊用 osascript。
- Metal shader 維持執行時編譯：每台 Mac 都有執行期編譯器；預編譯要 Metal Toolchain，留到 CI 有它時再改。
- 截圖驗證（假 shell、假代理、乾淨的設定）：提示列、nvim（淺、深）、habamax、並排兩個終端、引導、交接單、
  設定、交接分頁。打包好的 App 從 `open` 啟動，接上自己的 plumed。
- 還沒驗證：真的通知（權限詢問、點了回到 Plume）；真人走一次引導（M5 驗收）。

---

## Beta：像成品

依據 `docs/PRODUCT.md`（2026-12-19 定案的決定在 §17）與設計畫布「Plume 1.0 最終成品」（原始檔 `design/final/`）。
一批一批做，每批做完都 fmt、clippy、測試、截圖確認、推上去。

| ID | 批次 | 內容 | 狀態 |
|---|---|---|---|
| B1 | 狀態提醒 | 等你是粉色（點＋外環呼吸三次就停）、出錯是三角、做完是藍點＋粗名、執行中是轉動的細弧、空閒是空心圓、待續是虛線圈；等你的面板有粉框與柔光；側欄等你的列粉底＋左條；標題列「N 等你」（點了到下一個）；提示列粉色；工作區彙總最急的狀態；粉色規則改寫（PRODUCT §4） | [x] |
| B2 | 午後 | 暖象牙色票（xtask 的 override）、窗格光影、終端 Plume Afternoon（PRODUCT §5.2） | [x] |
| B3 | 多語 | `plume-i18n`（Fluent）、介面與通知的字串全部抽出、英文；設定 → 一般 → 語言（跟著系統）；命令列的訊息 | [x] |
| B4 | 設定視窗 | 獨立視窗（⌘,）、九個分類、搜尋、立即套用（PRODUCT §7） | [x] |
| B5 | 歡迎設定 | 六步的全視窗流程；匯入 Ghostty、kitty、Alacritty、iTerm2 的設定（PRODUCT §8） | [x] |
| B6 | 收件匣與工作區 | 收件匣、機器 → 工作區 → 終端的樹、分頁（PRODUCT §3） | [x] |
| B7 | 自由分割 | 任意方向分割、拖動調整、記住佈局 | [x] |
| B8 | 選單列與 Dock | 選單列羽毛（有人等你加粉點、點開是收件匣）、Dock 徽章與跳動（PRODUCT §14） | [x] |

延後到上線發佈前：Apple Developer 簽名、公證、自動更新；名稱與網域。

B1（狀態提醒，2026-12-19）：
- `plume-kit` 的 `Mark` 與 `status_mark`：等你（粉色實心點加淡粉外環，外環擴散、淡出三次共 4.8 秒就停，換一個請求再呼吸三次）、
  出錯（三角形挖出驚嘆號）、做完（藍色實心點）、執行中（3/4 圓的細弧，1.2 秒一圈）、空閒（空心圓）、待續（虛線圈）。
  記號是內嵌的 SVG：細弧用 GPUI 的 `TimedTransformation` 在 GPU 上轉（不重畫視窗，每秒最多 30 幀）；呼吸每秒最多 40 幀，
  只有 4.8 秒。夜裡與「減少動態效果」時都靜止（GPUI 的 reduce_motion）。認不得的狀態不轉，只有確定在做事時才轉。
- 等你：側欄那一列粉底（`voice_b_wash`）加左邊 2px 粉條、名稱變粗；面板粉框加一圈 3px 的粉色柔光（焦點不在它時也有）；
  標題列右邊「◉ N 等你」膠囊，點了到最早的請求（和 ⌘↵ 一樣，不替你回答）；提示列整列粉底，「前往」是粉色的主要按鈕；
  側欄摘要與狀態列的「N 等你」是粉色。做完的名稱變粗、狀態字是藍色。
- 粉色只代表「需要你」：計劃線改成灰色虛線（`line_control`）、交接結果的引文線改成天藍、待續的字改成灰色。
- 截圖確認（晨、午後、夜；五個終端各在一種狀態，假代理：`sh -c '…; sleep'` 加 `plume report`）。
  測試：狀態對應記號、急迫程度的順序。

B2（午後，2026-12-19）：
- 介面色票：`cargo xtask tokens` 給午後加上 `--override`（紙 `#FAF5EC`、卡片 `#FFFDF8`、玻璃 `#F3EBDD`、霧 `#EDE3D2`、
  髮絲線 `#E6D9C4`、控制項邊框 `#8C7A66`、墨 `#3A332D` / `#5F544A` / `#6E6256`、藍 `#2B6A93`、粉 `#A23C63`、錯誤 `#A8443C`），
  左邊青色光暈調淡（0.2）、右下暖光調濃（0.42）。陰影跟著換成棕墨。對比仍由 resolve.mjs 與 plume-theme 的測試檢查；
  xtask 只放過自己給的 override 產生的警告。
- 窗格光影：紙上三道從右上斜照進來的光帶（和垂直差 30°，上端最亮、往下淡掉），在所有內容之下，只出現在背景與空白處；
  換到午後時 0.4 秒淡入，之後不動。
- 終端 Plume Afternoon（數值在 PROPOSAL §3.9）：跟著光線時午後用它；設定的終端配色多一個「午後」，
  設定檔 `terminal.theme = "plume-afternoon"`。測試：三個終端主題的一般色、亮色對底色都至少 4.5:1，8 號至少 3:1。
- 這改掉之前「午後終端維持 Plume Light」的決定：午後的卡片變成象牙色，冷白的終端放在上面會像一塊補丁。
- 還沒做：截圖確認（螢幕鎖定時視窗不重畫，要等解鎖）。

B3（多語，2026-12-19）：
- `plume-i18n`：Fluent（fluent-bundle 0.16），`locales/zh-TW/plume.ftl` 與 `locales/en/plume.ftl` 編進執行檔，
  約 560 個鍵。程式裡用 `t!("鍵", 名稱 = 值)`；英文的複數用 Fluent 的選擇式。找不到的鍵退回英文。
- 範圍：主視窗、命令面板、設定、歡迎引導、交接單與並行執行、廣播、變更與 diff、終端的搜尋與貼上確認、
  狀態列、通知、代理的活動（「正在編輯 …」）、設定檔的警告與範本、命令列的說明與所有訊息、plumed 回的錯誤、
  交給代理的交接單全文（標題、欄位、權限說明）。不翻：日誌（給開發看）、給代理的技能文件（維持英文）、
  畫面判定的規則。
- 選語言：`PLUME_LANG`（測試、截圖用）＞設定檔 `ui.language`＞系統。視窗看 macOS 的偏好語言，命令列看
  `LC_ALL`、`LC_MESSAGES`、`LANG`（都沒有才看 macOS）。中文（不分簡繁，Beta 還沒有簡體）用繁體中文，其他用英文。
- 換語言：設定 → 一般 → 語言（跟著系統、繁體中文、English；語言名稱用它自己的寫法）。寫進設定檔，
  設定檔重新載入時換上並重畫所有視窗。plumed 在每個呼叫前看設定檔有沒有改（只看修改時間），跟著換。
- 舊的 plumed 只會用中文說「協議版本不符」：`plume-ipc` 認中英兩種字樣（`MISMATCH`），plume-i18n 的測試確保
  兩種語言的 `d-protocol` 都含著它。
- 測試：兩種語言的鍵一樣、每一句都排得出來、程式用到的鍵都在而且 `.ftl` 的鍵都有人用（掃 crates 底下的 .rs）、
  英文複數、系統語言的選擇、英文命令列說明和中文列出同樣的命令。測試裡固定用繁體中文（命令列測試設 `PLUME_LANG`，
  測試裡的 plumed 不跟設定檔）。
- 還沒做：偽語言（拉長 40% 抓擠壞的版面）、英文介面的截圖檢查（等螢幕解鎖）。

B4（設定視窗，2026-12-19）：
- 從浮在終端上的面板改成獨立視窗（⌘,；已經開著就拿到前面；Esc、⌘W 關閉）：860×600、最小 640×420，
  紙面背景，左邊九個分類（一般、外觀、終端、代理、通知、交接、遠端、鍵盤、進階），右上搜尋。
- 搜尋比對標籤、分類名稱與每一列的中英文關鍵字（不分大小寫）；有字時列出所有分類裡符合的列，依分類分組；
  搜尋框裡 Esc 先清掉字，再按一次關掉視窗。
- 新增可改的設定：字體（輸入框，Enter 寫入）、行高、連字、回滾行數；設成預設值時從設定檔拿掉那一項。
  原本的語言、光線、配色、字級、聲音、代理、命令列工具、設定檔照舊。
- 鍵盤：列出合併後的鍵位（`key_bindings`，和真正綁定的是同一份），每個動作用命令面板的名稱，
  終端裡、交接單裡的另外標出；可用 `⌘K`、`cmd-k` 或動作名稱搜尋。
- 進階：plumed 的 pid 與 socket（重新連上新的 plumed 時跟著換）、版本。
- 原則：只放真的有作用的設定。交接、遠端、系統通知寫目前的做法（例如交接的權限在每張交接單上選、
  遠端在 1.0），不放還不會生效的開關。
- 測試：搜尋（標籤、中英文關鍵字、分類、⌘K）、每個分類都有名稱與 `PLUME_SHOW=settings-分類`、
  每個預設鍵位都有名稱；i18n 的測試抓到七個不再用的鍵並拿掉。
- 截圖用：`PLUME_SHOW=settings-terminal` 之類直接打開那個分類。
- 還沒做：截圖確認（螢幕鎖定時無法擷取視窗）；PRODUCT §7 裡的開機時打開、恢復工作區、介面密度、側欄與面板標題、
  游標、Option 當 Meta、選取就複製、通知的逐狀態設定、勿擾時段、交接預設值、worktree 自動清理、
  鍵位錄製等，等對應的功能做好再加進來。

B5（歡迎設定與匯入，2026-12-19）：
- `plume_config::import`：讀 Ghostty（`config-file`、主題檔：`~/.config/ghostty/themes` 與 Ghostty.app 內建的，
  設定檔的顏色優先，主題補沒寫的）、kitty（`include`、新舊兩種 `font_family` 寫法、`modify_font cell_height`）、
  Alacritty（`import`，被匯入的先讀、本檔蓋過）、iTerm2（`plutil -extract` 取出描述檔，自己解析 XML plist；
  預設描述檔；PostScript 字體名由 NSFont 查出家族）、WezTerm（只認簡單賦值，`.wezterm.lua` 不執行）。
  整理成字體、字級、行高（換算成 Plume 的倍數）、回滾行數、配色；游標形狀與 Option 鍵讀出來給人看。
  只讀不改。測試用假的檔案系統（`Files`），每種終端一組設定，外加寫進設定檔再讀回來一致。
- 匯入的配色：設定檔新增 `[colors]`（foreground、background、cursor、selection、color0–15）與
  `terminal.theme = "imported"`；沒寫的顏色沿用 Plume Light 或 Plume Dark（看背景深淺），次要文字與 diff 底色
  照新的前景、背景重算（`TerminalTheme::with_colors`）。設定視窗的終端配色在有 `[colors]` 時多一個「匯入的」。
  沒有 `[colors]` 卻選了 imported：警告並改回跟著光線。
- 歡迎設定（`onboarding.rs`）：蓋住整個主視窗的六步（歡迎、帶上終端設定、認得代理、命令列、通知、第一個工作區），
  上面是六步的進度（點了可以跳）與「略過」，下面「上一步／稍後／下一步」。匯入那一步：選終端、逐項打勾、
  右邊用打勾的字體、字級、行高、配色畫一小段終端當預覽，按「套用」才寫進設定檔。代理那一步先列出會改的檔案。
  通知那一步按了才問權限（還沒做歡迎設定時，啟動不再先問）。工作區那一步列最近動過的 git 倉庫（inode 去重，
  APFS 的 ~/Code 與 ~/code 是同一個）。
- 代理與命令列工具的那幾列（檢查、讓 Plume 認得、連結 `plume`）從設定視窗搬到 `setup_ui.rs`，兩邊共用。
- 記號 `onboarded` 放在 socket 旁邊；看過 Alpha 引導（`welcomed`）的算做過，不會再看到。做完或略過之後，
  選了的資料夾各開一個終端，右欄的「開始」引導接著帶第一次交接（專案用選的第一個資料夾）。
- 截圖用：`PLUME_SHOW=onboarding-2` 之類從第幾步打開。命令面板「歡迎設定…」再打開。
- 還沒做：截圖確認（螢幕鎖定）；Terminal.app（偏好設定是封存的物件，之後用 NSKeyedUnarchiver 讀）；
  游標形狀與 Option 當 Meta（libghostty 的 encoder 有 `set_macos_option_as_alt`，要先能用真的鍵盤測）；
  WezTerm 的具名配色（要內建配色表）；「讓代理改 Plume 的設定」（`plume config`，PRODUCT §8.1）。

B6（收件匣、工作區、分頁，2026-12-19）：
- 側欄改成三層：收件匣（所有等你的請求，等最久的在上面；點了前往，權限請求在卡上直接允許、拒絕，
  走提示列同一條路 `answer_request`）、機器（現在只有「這台 Mac」）、工作區（倉庫的根，否則開的資料夾；
  `Spawner.cwds` 記下每個會話開在哪裡，接回時用 plumed 的 `SessionInfo.cwd`）→ 終端。
  機器與工作區的記號取底下最急的（`Mark::urgency`）；工作區可以收起。
- 分頁：`Tab { name, sessions }`，每個終端在剛好一個分頁裡（`tidy_tabs` 每次畫之前對齊：關掉的拿掉、
  新的進目前分頁、空分頁拿掉、焦點在別的分頁就切過去）。單欄、並排、網格與方向鍵、⌘]、⌘[ 都只在目前分頁裡。
  ⌘⇧] ⌘⇧[ 換分頁；「+」開新分頁；命令面板「把這個終端移到新分頁」。分頁跟佈局一起存在 plumed 的佈局 JSON
  （`tabs`、`tab`），不在的會話載入時拿掉。新終端（⌘T、「+」）開在焦點終端的工作區。
- 測試：分頁對齊的各種情況（新終端、關掉、空分頁、焦點在別的分頁、重開後的分頁）。
- 修：B5 在 Windows 上 `reload_config` 用到只在 unix 的欄位（CI 的 Clippy）。
- 還沒做：截圖確認（螢幕解鎖了，但 Plume 的視窗不在畫面上時 GPUI 不重畫，要視窗在前面才看得到）；
  分頁改名、拖動終端到別的分頁；收件匣滑過才出現按鈕；拖資料夾進側欄新增工作區；⌘O 切換工作區；遠端機器（1.0）。

B7（自由分割，2026-12-19）：
- 分頁裡的佈局是一棵樹（`split.rs`）：葉子是終端，節點是一組左右（`Row`）或上下（`Column`）排列的子節點，各有權重。
  同方向的分割攤平成一層、只剩一個子節點的分割收起來；關掉一個終端，空間給前一格。純資料，單元測試涵蓋
  分割、拿掉、自動放、方向鍵的鄰居、閱讀順序、網格、JSON。
- ⌘D 左右、⌘⇧D 上下分割焦點終端；⌘T 與別處開的終端自動放（最大的一格、沿長邊分）；拖空隙調整、雙擊平分；
  ⌘⇧↵ 放大或還原；方向鍵找畫面上那一邊最近的終端；⌘]、⌘[ 照閱讀順序（一列一列）。面板標題滑過才出現
  分割、放大、關閉的按鈕（自己畫的線條圖示，有提示）。標題列從「單欄｜並排｜網格」改成「單欄｜分割」，
  並排與網格變成命令面板的「重新排成…」（舊的 `plume::LayoutDuet`、`LayoutGrid` 動作名稱不變，自訂鍵位照樣有效）。
- 佈局 JSON：每個分頁存 `tree`，加上 `zoom`；B6 的 `sessions` 與 Alpha 的 `layout` 讀得懂（測試涵蓋）。
- 修：點在分隔條、標題列、側欄空白處後，鍵盤焦點留在工作台這一層，終端收不到鍵盤（GPUI 把焦點給可以拿焦點的
  最近一層）→ 放開滑鼠時還給焦點終端。設定視窗的字體欄被說明擠窄、搜尋框兩層框；歡迎設定的預覽超出框、
  色塊壓到預覽；側欄收起的三角形在小字下只剩一點（改成自己畫）；側欄的序號 VII 換行。
- 這一批起，畫面用合成的滑鼠點擊、拖動與按鍵實際操作確認（只在 Plume 是最前面的 App 時送）：拖分隔條、
  上下分割、雙擊平分、單欄、⌘D、⌘⇧D、⌘⇧↵、⌘⌥→、關閉按鈕、重開後恢復佈局都試過。B2～B6 的畫面也一併確認了。
- 還沒做：拖面板換位置、拖到別的分頁；分隔條的鍵盤調整；佈局範本。

B8（選單列與 Dock，2026-12-19）：
- 選單列（`menubar.rs`，macOS）：`NSStatusItem` 放單色的單根羽毛（`scripts/menubar-icon.swift` 畫的 template 圖，
  跟著選單列的深淺）；有人等你時旁邊一個粉點，沒人等你但有出錯時是紅點。點開是收件匣：「等你（N）」、
  每一項「誰 · 工作區 — 要什麼（等了多久）」，等最久的在上面；沒人等你時寫「沒有人在等你」；最後是「打開 Plume」。
  選單在打開的那一刻才排（等了多久是現在的）。點一項經通道回到工作台：Plume 拿到前面、焦點移到那個終端（跨分頁）。
  代理狀態一變就更新（Plume 隱藏或縮小時視窗不重畫，選單列照樣跟著），畫之前也比對一次，有變才送。
  設定 → 通知 → 選單列可以關掉（`ui.menu_bar`，預設開，存檔後立刻拿掉或放回）。
- 主選單（GPUI 的 `set_menus`）：Plume（設定、歡迎設定、隱藏、隱藏其他、全部顯示、結束）、終端、編輯（複製、
  貼上、全選用系統的 os_action）、顯示（命令面板、放大、重新排列、光線）、代理（前往等你的、交接、審閱、並行、廣播）、
  視窗（上一個、下一個終端與分頁）、說明；快捷鍵照目前的鍵位；換語言時重設。新增 ⌘H、⌘⌥H。
- Dock：徽章（等你的數量，0 就拿掉）與跳動（有人等你、Plume 不在前景時）在 M3-06 就有了，這一批確認過。
- 確認：選單列的羽毛、粉點、紅點只截了那一格；選單用 Accessibility 打開、讀項目、點一項（回到 III、跨工作區）；
  主選單的項目與快捷鍵用 Accessibility 讀；設定裡關掉、打開；⌘H；Dock 徽章 2 → 1 → 2 → 拿掉。
  ⌘H 隱藏後有人等你：羽毛照樣加粉點，點選單項把 Plume 叫回來。測試：選單項的文字（截短）、點的顏色、等了多久。
- 修：標題列的工作區名稱與路徑停在打開視窗時的那個（分支卻跟著焦點），提示列也寫那個工作區 → 都改成那個終端所在的
  工作區（B6 有多個工作區之後就不對了）。
- 還沒做：快速終端（PRODUCT §14，全域快捷鍵拉下來的終端）；選單列裡直接允許、拒絕。

打磨（2026-12-19，B1～B8 之後，照 `design/final/` 量過）：
- `plume-kit` 的 `form`：分組的卡片（組名、白卡、細線分隔）、設定列（最少 46 高、名稱 13、說明 11.5／行高 17、
  控制項靠右）、開關（32×19）、色塊圖示與一組 16px 的線條圖示；`Field` 多了小一號、帶圖示的樣子（搜尋框）。
- 設定視窗：每個分類分組成卡片（例如終端 → 字、配色與回滾），側欄的分類有色塊圖示，搜尋結果標出「分類 · 組」；
  連字、聲音、選單列改成開關；鍵盤照用途分組；視窗 920×660。原來文字擠的原因是版面（列高、說明的行高、
  說明和控制項搶同一行），不是字體：介面字體是 SF Pro，中文是蘋方。
- 歡迎設定：左邊是 App 圖示與步驟（做過打勾、連線變藍），上面是「n / 6」與進度條；標題 28、說明 14；
  光線用四張迷你視窗卡片選；匯入、代理、通知、工作區都改成同樣的卡片列；命令列一步有範例。
- 主視窗：標題列中間「搜尋或執行命令 ⌘K」；一般 shell 的名稱是前景程式或 shell（不再都叫「終端」），回到提示字元
  是「空閒」、有程式在跑是「執行中」（原來一律「執行中」卻畫空心圓）；plumed 每兩秒問一次前景程序。交接單的
  「從」也用這個名稱。歡迎設定選了資料夾後，一開始在家目錄、沒用過的那個終端換成選的資料夾。
- `scripts/try-fresh.sh`：用暫存環境從零打開，給人實際點一遍。
- 確認：在假的家目錄從零跑完六步（中文、英文），設定的九個分類，晨、午後、夜，命令面板、交接單都截圖看過。

---

## Alpha 之後

- Windows 發佈（M2-07 named pipe 與 daemon、MSIX、Authenticode 簽名、WinRT 通知、工作列徽章）
- 名稱的 crates.io、域名、商標檢索
- 其他代理（OpenCode、Antigravity 等）、SSH / 遠程、手機端、排程、Linux GUI

---

## 進度日誌

### 2026-12-14
- PROPOSAL v0.3 定稿；第二輪決策見 PROPOSAL §8。原型 v0.3 發佈（第 G 節改為「已定」）。
- 開始 M0。倉庫骨架、`plume-proto`、`plume-pty` 完成並通過測試。
- 協議：proptest 找到「尾端缺號無法偵測」與「重同步快照遺失後卡住」兩個問題 → 加入 `Checkpoint` 幀與接收端的 `seen` 世代；收斂測試 20,000 組通過。
- 工具鏈換軌：社區綁定 0.2.2 → 官方 libghostty-vt 1.0.2 + libghostty-rs master；Zig 0.15.2 → 0.17.1；Rust 1.97.1 → 1.100.1（GPUI 需要）。
- libghostty 1.0.2 改用官方依賴包離線建置（`zig build --system`），`scripts/bootstrap.sh` 一條指令從零建好；Metal shader 改執行時編譯。
- `plume-vt`、`plume-session`、`plume-term-view`、`plume-app` 編譯通過；fmt、clippy（`-D warnings`）、全部測試通過。
- 一致性測試（各 3,000 組）找到 libghostty 快照還原後 reflow 的邊角缺陷 → 協議改為「resize 後立刻送檢查點」，分歧 4/11,591 次 resize，全部自動修好；無 resize 時 0 分歧。詳見 `docs/M0-REPORT.md`。
- 快照成本：1 萬行 scrollback 約 7 MB、編碼 4.4 ms、還原 8.9 ms。修正 scrollback 位元組上限的預設值。
- 探針加上 `--type` 打字延遲量測；`scripts/m0-measure.sh` 一次跑完 GUI 量測與截圖（乾淨 shell，不含個人資訊）。
- 第一輪 GUI：畫面正確（`docs/m0/*.png`），設計可行性到位（M0-11 完成）。修正三個問題：GPUI 需要 `font-kit` 才畫文字；一個終端掛兩份 RenderState 導致雜湊停在舊內容（檢查點抓到的）；圖片 alpha。
- 效能數字無效：量測時開著低電量模式，幀率被鎖在 30（每幀繪製只要 1.1 ms）。待關掉低電量模式重量。
- 重量（關掉低電量模式）：開發機是 60Hz 螢幕，8 面板滿載 60fps 一幀不掉；輸入處理 p99 0.6ms，打字延遲受 vsync 限制（p99 16.4ms）。驗收改為「每次 vsync 都畫出、處理 p99 < 2ms」。面板改為快取視圖，閒置時主執行緒 22% → 0.8%。M0-07、08、10 完成。
- 找到 libghostty 1.0.2 的兩個缺陷並以補丁修正（`scripts/patches/`，`bootstrap.sh` 自動套用；分析見 `docs/upstream/libghostty-patches.md`）：reflow 丟掉空白續行的換行；覆寫跨行寬字元時漏標髒行。resize 後的分歧從每 2,900 次 1 次降到每 16,600 次 1 次（仍由檢查點修好），沒有 resize 時 0 分歧。
- rustc 會把靜態庫打包進 sys crate 的 rlib：`bootstrap.sh` 換庫後會清掉 `libghostty-vt-sys`，CI 的 target 快取鍵也帶補丁雜湊。
- Windows CI 第一輪卡在 ConPTY（啟動時送 `ESC[6n` 等回覆；子進程結束後讀端不會 EOF）→ 測試回覆 DSR、會話在 Windows 上輪詢子進程並關閉 pseudoconsole。第二輪 fmt、clippy、全部測試綠燈（M0-12 完成）。
- M1 全部完成：窗口殼與佈局（可拖分割）、選取複製貼上、連結、⌘F 搜尋、字體與連字、Plume Light / Dark 與晨 / 午後 / 夜、plume-kit 組件與命令面板、設定檔熱重新載入、非焦點面板降頻、CI 性能基準。
- M2-01、M2-02、M2-03、M2-05 完成：`plumed` 持有會話，GUI 與 CLI 都是客戶端；關掉 Plume 會話繼續跑，重開自動接回。8 面板滿載經 daemon 與進程內一樣 60fps。
- CI 基準的整條管線偶爾掉到門檻下（57.8、35.6 MB/s，本機 180）：CI 的 2 核機器上客戶端跟不上、佇列溢位，wire 滿了以後會話執行緒要等下一個訊息或檢查點（最多 250 ms）才補送，一陣輸出的尾巴因此卡住。改為佇列有積壓時每 1 ms 回來看（送不出去就逐步放慢到 50 ms），加上慢讀者的測試（修正前 10 秒都追不上，修正後 1.5 秒內）。GUI 的一陣輸出尾巴也不再晚到。
- M2-04、M2-06 完成：daemon 重啟後終端、回滾、佈局都回來，待續的按 Enter 重新開始。M2 只剩 M2-07（Windows named pipe）。
- 修正 GUI 整個中止的缺陷（M1 起就有）：每秒的統計用「這一秒的焦點面板」減「上一次取樣的面板」，焦點換到累計較少的面板時 `Duration` 相減小於零而 panic；在 macOS 的回呼裡 panic 無法 unwind，程序直接中止。改為焦點換了就重新起算、一律 saturating，workspace 開啟 clippy `unchecked_time_subtraction`；GUI 的 panic 一律印出 backtrace。
- 決定：M2 記憶體驗收以 80 欄為準（通過）；M2-07 移到 Windows 發佈前，macOS 先發，先做 M3。
- M3 開始：M3-01、M3-03 完成。
- M3-02、M3-04 到 M3-08 完成（M3-07 的清單、錄製與黃金測試完成，缺真的錄製樣本）。驗收：等你 → 通知 5–16 ms（< 1 s，通過）；精確率與召回率要等錄下真的 Claude Code / Codex 畫面才能量（需要使用者同意）。合成樣本找到兩個清單問題並修正：窄面板裡選項折行、代理的回答提到「esc to interrupt」被當成執行中。查了 Claude Code（2.1.341）與 Codex（0.164）最新的 hook 文件：兩者都有 `PermissionRequest`（對話框出現前觸發）、`Stop`、`Interrupt`（Esc 或拒絕結束這一輪），事件名幾乎相同，共用一套對應。

### 2026-12-16
- M3 驗收通過：在使用者真正的設定上裝好 hook，Plume 裡跑 Claude Code（Haiku）與 Codex（GPT-6-Luna low），錄下 54 個畫面，等你 21 個，精確率、召回率都是 100%。批准與拒絕的按鍵在兩個代理上確認；`claude --resume`、`codex resume` 接回原來的對話。測完拿掉 hook 與技能文件，兩個設定檔和測試前逐位元組相同。
- 真實畫面和文件不同的三處已改進清單（Claude 2.1 的「esc to cancel」、不在括號裡的「esc to interrupt」、auto mode 的狀態列；Codex 窄面板的折行）；Claude 的 AskUserQuestion 改標為「問題」。
- 實測找到四個 daemon 問題並修正，都加了回歸測試：daemon 結束時開著的 Plume 跟著退出；被結束的程式留下的終端模式帶給重新開始的程式；Codex 接回後到第一個指示前，daemon 再重啟就接不回；`zsh -c` 裡的代理看不到前景。
- 發現 daemon 重啟後開著的 Plume 不會自動重連（M2-02 原本寫「屬於 M2-06」但沒做），移到 M5-03。
- 使用者手測通過：輸入法、快捷鍵、滑鼠。通知橫幅還沒實際跳過。
- M4 開始。M4-01（`plume-git`、plumed 的變更監看、協議版本 5、`plume changes` / `plume diff`）與 M4-02（「變更」分頁與 Diff 檢視）完成。實測發現只比較增刪行數會漏掉「行數不變、內容變了」的修改，改為同時比對檔案指紋，加了回歸測試。
- M4-03 完成：交接單、狀態機、去重、送出（貼進開著的代理，或在交出者的目錄啟動新的代理）、依接手者的狀態推進、結果寫回、存檔。CLI `plume handoff`（別名 `cue`）/ `plume handoffs` / `plume handoff send|cancel|retry`；`--wait` 等接手者做完並印出它的回覆，讓代理自己就能跑審閱鏈。用假的代理測過整條流程；真的 Claude Code / Codex 還沒跑（需要使用者同意）。
- CI：plume-git 在 Windows 上把 `\\?\C:\…` 形式的路徑交給 git，git 不認得；傳給 git 前拿掉這個前綴。
- M4-04 實作完成（交接單、「交接」分頁），螢幕鎖定，截圖確認留到下次。
- M4-06 完成（CLI）：並行執行、各自 worktree、量變更與測試、比較、採用、清掉。
- M4-07、M4-08 完成：廣播（收件者確認、不送給 shell 與在等你回答的代理、審計日誌）；`handoff` / `parallel` / `broadcast` 與別名 `cue` / `divisi` / `tutti` 都有了。
- CI：Windows 上 `#[cfg(unix)]` 的區塊不見後，前面的 `return` 變成多餘的（clippy needless_return）；改成 if / else。
- CI：Windows 上 worktree 的測試多出換行符號的變更——plume-git 讀系統設定（Git for Windows 有 `core.autocrlf=true`，取出時轉成 CRLF），測試自己的 git 不讀，提交時把 CRLF 當成修改。測試倉庫裡寫明 `core.autocrlf=false`；實際使用時代理和 Plume 讀同一份設定，不會這樣。

### 2026-12-18
- 照使用者的截圖修終端顏色：starship 的頭尾、nvim 的底色與深淺（細節在 M5-07）。
- 對照 Rex、Herdr、Termdock 重新設計介面外框與「開始」引導；App 圖示、通知中心、拖檔案進終端。
  對照表、上線清單與驗收步驟寫在 `docs/COMPARE.md`。

### 2026-12-17
- M4-04、M4-05 完成，M4 驗收的審閱鏈用真的 Claude Code → Codex 跑通（細節在 M4-05）。並行執行與廣播的 GUI 還沒做。
- 實測找到三個問題並修正（都有回歸測試）：Codex 在共用背景服務裡跑 hook，環境不是終端的——改由 plumed 認出回報來自哪個終端（協議版本 9）；只靠畫面時「工作中 → 閒著」的閃動讓交接失敗——改成閒著超過 20 秒才失敗、原因取畫面上的錯誤；前景程序名在 exec 之前讀到 shell 之後就不再更新。
- `plume integrate codex` 的命令與逾時變了：之前裝過的要重新執行並在 Codex 裡重新信任 hook。
- 交接單與命令面板的底改為不透明（98% 時後面的字會透出來）。
- M4-06、M4-07 的 GUI：並行執行（命令面板「並行執行…」、「交接」分頁的比較、採用、清掉）與廣播的確認（命令面板「廣播…」）。M4 完成，進入 M5。
- M5 開始。M5-03 的自動重連：daemon 重啟後開著的 Plume 自己接回終端（細節在 M5-03）。順帶修了 GUI 啟動的 plumed 停不掉（繼承了擋住所有訊號的遮罩）與提示列看不到提示。
- M5-03 完成：啟動時連不上 plumed、代理在工作中結束、資料庫存不下來（磁碟滿、沒有權限），都在狀態列或通知說清楚。協議版本 10。
- 已知問題修正：Codex 工具裡的 `plume` 不再用過時的 `PLUME_TERMINAL`；Codex 啟動時的對話框認成「等你」；審計日誌補上沒送出的回答、`send`、交接；清掉 worktree 前先確認沒有終端開在裡面；Diff 可以左右捲動、輕量上色。
- M5-01：光線可以「自動」（跟著系統外觀與時間）；浮層從下面 4px 淡入、午後的窗光從上緣落下，夜裡與「減少動態效果」時不做；面板底部的雙線（計劃線與實際線，做完時重合）；聲音（預設關：等你輕叩、交接做完合上，每 10 秒最多兩聲）。
- M5-02：設定（⌘,）與首次啟動引導（「開始」分頁，四步看實際狀態打勾）。設定改外觀只動設定檔裡的那一項；可以讓 Plume 認得代理、把 plume 連結到 PATH。
- M5-04 的打包：`scripts/package-macos.sh` 做出 Plume.app 與 dmg（ad-hoc 簽名，自己測試不需要帳號）。從 Finder 開的修正（工作目錄、終端找得到 plume）；更新後舊版 plumed 佔著 socket 時，GUI 可以點一下重新啟動它。
- M5-06 完成：使用說明 `docs/GUIDE.md`；每個命令的 `--help`、`plume --version`、打錯命令的提示、`plumed --help`。
- M5-05 完成：第三方授權清單（`THIRD_PARTY_LICENSES.txt`、`plume licenses`、命令面板），CI 檢查它跟相依一致。順帶修了從 Finder 開的 App 終端沒有 LANG。
- 已知、還沒修：Codex 的 shell 工具裡執行的 `plume` 也拿到背景服務的舊 `PLUME_TERMINAL`（例如不給 ID 的 `plume cue`）；在終端裡的 tmux 跑 Codex 時只能靠會話 ID 與畫面對上；Codex 啟動時的更新、資料夾信任、hook 審查對話框會卡住「交給新的 Codex」。（第一、三項 2026-12-17 已修，見 M5 的「已知問題修正」）
