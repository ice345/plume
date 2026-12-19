# Plume：多 Agent 編排工作臺提案 v0.3

> 日期：2026-12-14 · 狀態：已定稿，進入 M0（見 `docs/ROADMAP.md`） · 配套：互動式 UI 提案 `design/prototype/index.html`（v0.3）
> 本版依 `docs/REVISE.md` 修訂。圖標暫緩，之後再定；`design/prototype/icons.html` 保留為先前的探索。

### 本版改了什麼（相對 v0.1 提案與 v0.2 原型）

| 項目 | v0.3 | 之前 |
|---|---|---|
| 操作詞彙 | 工作區、終端、交接、並行執行、廣播訊息、已完成、空閒（§3.3） | 曲目、聲部、Cue、Divisi、Tutti、Fine、Tacet |
| 音樂的位置 | 只留在設計語言（節奏、留白、雙線）、CLI 別名和命令面板搜尋 | 功能名 |
| 雙線 | 只表達**已知計劃**的完成；拿不到計劃就不畫 | 表達進度 |
| 速度記號 | 拿掉；改為具體的活動文字（「正在執行 `cargo test` · 42s」） | Allegro / Andante… |
| 權限 | 快捷鍵只定位、不批准；批准必須指名請求；拒絕後代理停下 | ⌘↵ 批准最早的請求 |
| 右側欄 | 詳情：變更、交接、筆記 | 交接單與鉛筆記 |
| 交接 | 結構化交接單，可預覽、排隊、取消、重試、去重（§3.5） | 引文 + 要求 |
| 終端配色 | 獨立的終端主題 Plume Light / Plume Afternoon / Plume Dark；三層主題（§3.9） | 由介面主色推導 |
| 協議 | `TerminalFrame` 帶 `sequence` 與 `generation`，M0 驗證雙端解析（§2.4、§3.4） | 未定義順序 |
| 首批代理 | Claude Code、Codex | 四個 |
| VT 引擎 | 保留 `VtEngine` 抽象，**暫不**實作第二套引擎 | 同時備好 `alacritty_terminal` 後端 |
| 競品 | 更新 Herdr（原生桌面 App + 手機 App）、Rex（Windows Alpha、iOS 上架）（§1） | 舊資料 |
| 時程 | 一人主力 + Claude Code / Codex 協助，M0–M5 約 **15–20 週**（§7） | 2–3 人，12 週 |
| 指標 | 權限請求不進合併、單獨計時；blocked 判定同時量精確率與召回率（§7） | 只量精確率 |

---

## 0. 結論先行

| 問題 | 結論 |
|---|---|
| Rust + GPUI + libghostty 能不能用？ | **能，保留。** libghostty-vt 在 2026-11-06 發佈 1.0，C ABI 穩定並承諾 semver，Windows x86_64 在官方 CI 完整測試；GPUI 在 2026-12-09 拆出獨立倉庫、Apache-2.0、重新發佈到 crates.io，Zed 本身在 macOS / Windows / Linux 出貨。 |
| 真正的風險在哪？ | ① GPUI 仍是 pre-1.0，API 會 breaking，沒有穩定性承諾；② GPUI 組件生態薄；③ libghostty-vt 只給終端狀態，渲染、字體、PTY 要自己做；④ **daemon 與 GUI 雙端解析的一致性**：重連、尺寸、積壓、順序（§2.4），v0.1 低估了它。 |
| 怎麼控制風險？ | **守護進程優先**（`plumed` 持有 PTY 與狀態，GUI 和 CLI 都是客戶端）；**帶序號的終端幀**（`sequence` + `generation`）；**GPUI 隔離**在三個 crate、鎖 git rev；`VtEngine` 抽象保留但不先做第二套引擎；**M0 兩週技術驗證**，含 IME 與重連，並設換軌條件（§3.8）。 |
| 有沒有更好的選擇？ | 對「終端是熱路徑 + macOS 與 Windows + 小團隊」這組約束，GPUI 仍最合適。**Plan B 是 Tauri 2 + ghostty-web。** 守護進程與 UI 分離，換殼不必重寫核心。 |
| 叫什麼？ | **Plume**，守護進程 `plumed`。圖標暫緩。 |
| 和 Herdr、Rex、Termdock 差在哪？ | 它們已經是成熟的多平臺工作臺（Herdr 有原生桌面 App 與手機 App，Rex 有 Mac、Windows Alpha、iPhone / iPad）。Plume 不能只靠「狀態燈更好看」取勝，而要靠三件事：**① 結構化的交接與審閱；② 多個 worktree 的並行執行與結果比較；③ 低干擾、上下文清楚的注意力管理。** 雙線、水彩和設計語言讓人記住 Plume；這三件事讓人每天用它。 |
| MVP 多久？ | 一人主力、Claude Code 與 Codex 協助：**M0–M5 約 15–20 週**，得到可持續日常使用的 Alpha（§7）。若有 2–3 名 Rust 工程師，範圍受控的 Alpha 約 12 週。 |

判斷標準：**一個沒看過《利茲與青鳥》、也不懂音樂的程式設計師，第一次打開 Plume 就知道怎麼用，同時感覺得到它和 Herdr、Rex 不一樣。**

---

## 1. 參考對象調研（2026-12）

### 1.1 一覽

| | **Rex** | **Herdr** | **Termdock** | **cmux**（補充） |
|---|---|---|---|---|
| 出品 | Superlogical（Mitchell Hashimoto，Ghostty 作者） | herdrdev | Termdock，閉源 | manaflow，開源 |
| 形態 | 原生終端 + 多工器；背景 server 持有 shell / PTY | **原生桌面 App「Herdr」**，代理跑在本機的 `herdr-core` server 而不是窗口裡；最早的 **Herdr TUI** 現在是另一個獨立程式；**手機 App** 經 SSH 連到 `herdr-core` | 桌面 GUI + Rust 背景服務 | 原生 macOS App（Swift/AppKit） |
| 終端內核 | libghostty；server 只轉發 PTY 原始位元組，客戶端各自解析 | `crates/ghostty-vt`（libghostty-vt） | WebGL/GPU 繪製終端（可切回 DOM） | libghostty |
| 平臺 | App：Mac、**Windows Alpha**（early access，Win10 1809+）、**iPhone / iPad（App Store）**；Linux GUI 與 Android 開發中；純 server：Linux、FreeBSD、Windows | 桌面 App：macOS（Apple silicon）、Linux（x86_64、arm64）、Windows（x86_64）；手機：iPhone、iPad、Android | macOS、Windows | 僅 macOS |
| 代理狀態來源 | **OSC 7501**：idle / working / done / blocked（permission / question / login）/ errored | hooks 上報優先，否則按 TOML 檢測清單讀畫面；`blocked` 只在畫面匹配已知 UI 時判定 | hooks（權限請求、提問、計劃） | 終端序列 + hooks |
| 編排能力 | CLI：`split` / `send` / `capture` / `run --wait` / `wait` / `events --json`；Lua 配置 | NDJSON socket API + CLI：`agent wait --until done` 等 | CLI 讓代理開終端、互派任務；排程、webhook、手機接管、code graph、worktree、diff 審閱 | CLI + socket API；內建瀏覽器 |
| 授權 / 價格 | 免費、閉源 | Herdr TUI 在 GitHub 標示 Apache-2.0；桌面 App 的授權待確認 | 免費、閉源 | GPL 系 |

另有：**Paneflow**（Rust + GPUI 的終端多工器，2026-05），證明「GPUI + 終端」有人走通；**Oobo**（AI 編碼會話追蹤工具）。

### 1.2 各自值得學的

- **Rex**：協議優先。狀態用開放的 OSC 序列上報；server 與終端解耦；CLI 全部支持 `--json`，退出碼有規範。
- **Herdr**：狀態檢測的工程細節（hooks 優先、畫面兜底、`blocked` 判定保守）；`herdr-core` 與多個前端（桌面、TUI、手機）共用一個核心，正是 Plume 的 daemon 架構要走的路。
- **Termdock**：工作流。排程、手機接管、從分支或 PR 起 worktree、diff 審閱。
- **cmux**：通知要帶上下文，側欄帶分支、PR、端口等元數據。

### 1.3 Plume 要證明的地方

v0.1 把競品概括為「會亮燈的終端」，這已經不準確：Herdr 有原生桌面 App 與手機 App，Rex 有 Windows 和 iOS 客戶端，Termdock 也有 worktree 與 diff 審閱。Plume 需要在下面三點做到明顯更好：

1. **交接與審閱是一等公民。** 交接單是結構化、可編輯的：交給誰、哪個分支、改了什麼、任務、驗收條件、帶哪些上下文、權限；可預覽、排隊、取消、重試、去重；結果寫回交接單。
2. **並行執行並比較結果。** 同一任務交給多個代理，各自一個 worktree，完成後把測試結果、變更規模、用時放在一起比較，再決定採用哪一個。
3. **低干擾、上下文清楚的注意力管理。** 權限請求立即通知且寫明是誰、在哪、要做什麼；其他事件合併；不搶焦點；快捷鍵不會替你批准任何東西。

---

## 2. 技術選型評估

### 2.1 GPUI（截至 2026-12-14）

**事實**
- 2026-12-09 Zed 宣佈 GPUI 移入獨立倉庫 `zed-industries/gpui`，Apache-2.0，重新發佈 crates.io，文檔站 gpui.rs。Zed 保留核心與合併權。
- 官方**沒有 API 穩定性承諾，也沒有 1.0 路線圖**。第三方報導稱新版本為 0.3.0。
- 舊 crate 0.2.2 曾凍結約一年，期間出現 gpui-ce、gpui-pre 等 fork。
- Zed 在 macOS / Windows / Linux 出貨，GPUI 的 Windows 後端（Win32 + DirectWrite）經過生產驗證。

**風險表**

| 風險 | 可能性 | 影響 | 緩解 |
|---|---|---|---|
| API breaking | 高 | 中 | GPUI 只出現在 3 個 crate；鎖 git rev；每月一個升級 PR；`plume-kit` 吸收變化 |
| 組件生態薄 | 高 | 中 | Plume 需要的控件很少；自建 `plume-kit` 也有利於設計一致 |
| 視覺效果（暈染、紙紋） | 中 | 中 | 預渲染徑向紋理 + 160px 紙紋平鋪；M0 第 1 週驗證；終端內部不疊紙紋 |
| Windows 邊角（IME、高 DPI、多螢幕、字體回退） | 中 | 中 | **第一週起**接入 Windows 編譯與測試；中文 IME 列為 M0 驗收項 |
| 治理 / 單點依賴 | 低 | 高 | Apache-2.0 可 fork；Zed 自己依賴它 |

### 2.2 libghostty-vt（截至 2026-12-14）

**事實**
- 2026-11-06 發佈 1.0，C ABI 穩定，semver 承諾；lib.ghostty.org 顯示最新為 1.1.0。MIT。
- 官方 CI 完整測試 Linux、macOS 13+、iOS、FreeBSD、**Windows x86_64**、Android、WASM。
- 採用者包括 JetBrains IDE 終端、Neovim、herdr、cmux。
- 社區 Rust 綁定 `libghostty-vt` 0.2.0，預設用 Zig 從源碼構建。

**它不給什麼**：GPU 渲染、字體塑形與光柵化、PTY 管理。分別由 GPUI 的文字系統與 `portable-pty` 補上。

| 風險 | 可能性 | 影響 | 緩解 |
|---|---|---|---|
| 社區 Rust 綁定不穩 | 中 | 低 | 用 bindgen 對 `vt.h` 生成 `plume-vt-sys`，鏈接官方預編譯庫 |
| 構建鏈要 Zig | 中 | 低 | 用官方預編譯產物 |
| 自訂 OSC（7501 等）拿不到 | 中 | 中 | 餵給 VT 之前加一個 OSC 嗅探器 |
| 快照 API 不合用 | 中 | 中 | 重連需要快照；不夠用就自寫「網格 → VT 序列」編碼器 |

**後備引擎**：`alacritty_terminal`。v0.3 只保留 `VtEngine` trait，**不先實作第二套引擎**；只有 M0 觸發換軌評估時才做（約 1–2 週）。

### 2.3 備選方案對比

評分 1–5，越高越好。

| 方案 | 終端性能 | 設計表達力 | Windows 成熟度 | 開發速度 | 長期穩定 | 資源占用 | 合計 |
|---|---|---|---|---|---|---|---|
| **A. Rust + GPUI + libghostty-vt**（採用） | 5 | 4 | 4 | 3 | 3 | 5 | **24** |
| B. Tauri 2 + Web UI + ghostty-web（Plan B） | 3 | 5 | 4 | 5 | 4 | 3 | **24** |
| C. Swift/AppKit + WinUI 3 + 共享 Rust 核心 | 5 | 4 | 4 | 1 | 5 | 5 | 24 |
| D. Rust + Iced | 3 | 3 | 3 | 3 | 3 | 4 | 19 |
| E. Rust + Slint | 3 | 3 | 4 | 3 | 4 | 4 | 21 |
| F. Electron + xterm.js | 3 | 5 | 5 | 5 | 4 | 1 | 23（排除） |

A 勝在熱路徑（多面板同時流式輸出）與資源占用；B 是 Plan B；C 對小團隊不現實。

### 2.4 關鍵架構決策

1. **守護進程優先。** `plumed` 持有 PTY、終端狀態、代理狀態、git worktree 與持久化；GUI 和 CLI 都是客戶端。GUI 崩潰不影響代理；代理能用 CLI 互相協作；將來的手機端或 Plan B 的殼直接接上。
2. **雙端解析，但要有明確的順序依據。** daemon 用 libghostty-vt 維護**權威狀態**（檢測、`capture`、重連快照）；GUI 收到原始位元組後本地再解析一次用於渲染（與 Rex 相同）。這條路成立，但必須回答五個問題，M0 就要驗證：

   | 問題 | v0.3 的答案 |
   |---|---|
   | GUI 重連時，快照和後續輸出怎麼接上？ | daemon 發 `Snapshot`，`generation + 1`，`sequence = s` 表示「已包含到第 s 個事件」；之後的增量從 `s + 1` 開始；客戶端丟棄序號 ≤ s 的幀。快照本身不佔序號。 |
   | 多個客戶端視窗大小不同，誰決定 PTY 尺寸？ | 最近一次有輸入的客戶端決定（類似 tmux 的 latest）；其他客戶端按自己的視口裁切顯示。尺寸改變是序列裡的一個事件，不讓 `generation` 加一；兩端各自 reflow，daemon 隨即送一個檢查點。M0 找到並修正了 libghostty 1.0.2 的 reflow 缺陷（見 `docs/upstream/libghostty-patches.md`）；剩下的分歧來自 tracked pin（GUI 端的選取、搜尋高亮也是 pin），約每 16,600 次 resize 一次，由這個檢查點偵測、快照修復。 |
   | GUI 落後於 daemon 時怎麼辦？ | 每個客戶端一個有界佇列；超過閾值就丟棄積壓的增量，改發新快照（`generation + 1`）。 |
   | Resize 和輸出怎麼保證順序？ | Resize 也是一個帶 `sequence` 的幀，和輸出排在同一條序列裡；客戶端按序套用。 |
   | 兩端狀態出現差異怎麼恢復？ | 輸出停下後，daemon 送一個 `Checkpoint`（當下可見網格的雜湊，帶最後一個事件的序號）；客戶端在同一點比對，不一致或發現尾端缺號就請求重同步。M0 的 proptest 隨機產生輸出、resize、丟幀、重連，每個檢查點都比對兩端網格。 |

   若 M0 發現雙端解析的一致性成本太高，備選是 **daemon 單端解析、向 GUI 推送網格差量**；協議的 `FramePayload` 已為此預留變體。
3. **IPC。** macOS 用 Unix domain socket（0600），Windows 用 named pipe（僅當前使用者 ACL）。控制面是 JSON；終端資料走 `TerminalFrame`（§3.4）。CLI 可切換成 NDJSON 模式。
4. **PTY。** `portable-pty`：macOS openpty，Windows ConPTY（Win10 1809+）。
5. **代理狀態：三個來源，按優先級仲裁。** ① 協議：OSC 7501 與 `plume report`；② hooks：`plume integrate <agent>`；③ 畫面兜底：TOML 檢測清單。
6. **進度與活動是一等數據，但不製造虛假的精確**（§3.6）。計劃來自代理上報的待辦清單；測試結果、正在執行的命令、最後一次輸出時間分開記錄；不再把事件頻率換算成速度。
7. **git 是一等數據。** daemon 監看每個 worktree 的變更（檔案、增刪行、diff），供詳情欄的「變更」分頁、交接單和並行比較使用。
8. **持久化。** SQLite 存工作區、終端、會話 ID、交接、筆記、共享上下文；回滾用 zstd 壓縮的環形快照。daemon 重啟後恢復佈局與回滾；進程本身不恢復，支持的代理用 `claude --resume <id>` / `codex resume` 接回，標為「待續」。

---

## 3. MVP 架構拆解

### 3.1 進程與數據流

```
┌──────────────────────────── plume-app (GPUI) ─────────────────────────────┐
│ 工作區列表 │  終端區（單欄 / 並排 / 網格）       │  詳情：變更 · 交接 · 筆記 │
│            │  TerminalElement ← VtEngine(本地)   │  Diff 檢視                │
└─────▲──────┴──────────────────▲──────────────────┴─────────────▲────────────┘
      │ 控制(JSON)              │ TerminalFrame(seq, gen)         │ 事件
      └────────────── UDS / Named Pipe（plume-proto）────────────┘
                                │
┌─────────────────────────────── plumed ─────────────────────────────────────┐
│ Session Manager ─ Terminal[n]: PTY → OSC 嗅探 → VtEngine(libghostty-vt 權威) │
│       │                          └→ Detector(清單) ┐                        │
│ Hook / Report 入口 ─────────────────────────────→ Arbiter → 狀態機          │
│ Progress（計劃 / 測試 / 活動） · Handoff 佇列 · Parallel（worktree）         │
│ Git Watcher（變更、diff）· Notifier（權限立即，其餘 2.4s 合併）· Store       │
└───────────────────────────────▲────────────────────────────────────────────┘
                                │ NDJSON
          plume CLI ← 人 / Claude Code / Codex 的 hooks 與技能
```

### 3.2 Crate 佈局（Cargo workspace）

```
plume/
├─ crates/
│  ├─ plume-proto       # 消息類型、TerminalFrame、版本協商
│  ├─ plume-vt-sys      # bindgen 對 ghostty/vt.h；鏈接官方預編譯庫
│  ├─ plume-vt          # VtEngine trait + libghostty 實現（第二套引擎暫不做）
│  ├─ plume-pty         # portable-pty 封裝：spawn、resize、進程組、ConPTY
│  ├─ plume-agents      # Claude Code、Codex 適配：OSC 7501、hook 載荷、檢測清單、resume
│  ├─ plume-core        # 領域模型與狀態機：Workspace / Terminal / Handoff / ParallelRun；Progress；事件匯流排
│  ├─ plume-git         # worktree 建立與清理、變更與 diff（gix 或 git CLI）
│  ├─ plume-store       # SQLite（rusqlite）+ 回滾快照（zstd）
│  ├─ plumed            # 守護進程（tokio）：IPC、調度、通知、生命週期
│  ├─ plume-cli         # `plume`：給人和代理用；--json；退出碼規範
│  ├─ plume-theme       # 介面 tokens（bluebird resolve 生成）+ 終端主題 + Diff 主題
│  ├─ plume-kit         # GPUI 組件：Row、QuietButton、Field、Tabs、Sheet、TwoLine、ActivityTrace、Palette、HintBar
│  ├─ plume-term-view   # GPUI 終端元素：網格繪製、選取、IME、捲動、連結、髒行快取
│  └─ plume-app         # GPUI 應用殼：窗口、三欄佈局、命令面板、設定、通知
├─ integrations/        # claude / codex：hook 腳本 + 技能文件
├─ manifests/           # 檢測清單（TOML）+ 錄製的畫面樣本
└─ xtask/               # 拉 libghostty 預編譯、生成 tokens、打包、簽名、公證
```

GPUI 只出現在 `plume-kit`、`plume-term-view`、`plume-app`。

### 3.3 領域模型與詞彙

音樂是設計語言，不是操作語言。代碼、介面、CLI、文件一律用開發者熟悉的詞；舊的音樂名保留為 CLI 別名與命令面板的搜尋關鍵字。

| 概念 | 介面 | English UI / 代碼 | 舊名（別名） |
|---|---|---|---|
| 一個 repo / 任務組 | 工作區 | Workspace | Piece |
| 一個終端（可能跑著代理） | 終端 | Terminal | Part |
| 側欄 | 工作區列表 | Workspaces | Score |
| 中間區域 | 終端區 | Terminals | Stage |
| 右側欄 | 詳情（變更 · 交接 · 筆記） | Inspector | Margin |
| 佈局 | 單欄 · 並排 · 網格 | Single · Split · Grid | Solo · Duet · Tutti |
| 同一任務交給多個代理 | 並行執行 | Run in Parallel / `ParallelRun` | Divisi |
| 向多個終端送同一句話 | 廣播訊息 | Broadcast | Tutti |
| 交接 | 交接 | Handoff | Cue |
| 狀態 | 執行中 · 等你 · 已完成 · 空閒 · 待續 · 出錯 | Working · Blocked · Completed · Idle · Interrupted · Errored | Fine · Tacet |
| 正在做什麼 | 活動 | Activity | Allegro 等 |
| 筆記 / 共享規則 | 筆記 · 共享上下文 | Notes · Shared Context | Pencil · Tuning A |

狀態機：

```
Spawning → Working ⇄ Blocked(permission | question | login)
Working → Completed(unseen) → Idle
Blocked --deny--> Idle(awaiting instruction)      # 拒絕後停下，不繼續被拒絕的操作
* → Errored        * → Interrupted(待續) → Working(resume)
```

仲裁：協議信號 > hook 信號 > 畫面清單。協議與 hook 信號帶新鮮度（例如 90 秒無心跳就回落到畫面判定）。`Blocked` 只在協議或 hook 明確上報，或畫面**明確**匹配批准 / 提問 UI 時進入。

### 3.4 協議與 CLI

終端資料幀：

```rust
struct TerminalFrame {
    session_id: SessionId,
    sequence: u64,     // 事件（輸出、resize、結束）各佔一號，從 1 起；快照與檢查點不佔號，帶「最後一個已包含的事件」
    generation: u64,   // 每條客戶端連線各自計數，每送一次快照 +1；客戶端遇到更高的 generation 就等快照
    payload: FramePayload,
}
enum FramePayload {
    Output(Bytes),
    Resize(GridSize),
    Snapshot { size: GridSize, vt: Bytes },  // libghostty 的原生二進位快照
    Exit(i32),
    Checkpoint { grid_hash: u64 },           // 可見網格的雜湊，用來偵測尾端缺號與兩端分歧
    GridDelta(Bytes),                        // 預留：若改為 daemon 單端解析
}
enum ClientMessage { Input(Bytes), Resize(GridSize), Resync }
```

線上格式：`u32 長度 | u8 版本 | u8 種類 | u64 session | u64 sequence | u64 generation | payload`，單幀上限 32 MiB。實作與測試在 `crates/plume-proto`。

控制面（JSON；CLI 的 NDJSON 模式用同一套消息）：

```jsonc
{"v":1,"id":"r1","method":"terminal.spawn","params":{"workspace":"plume-app","agent":"claude","worktree":"feat/auth"}}
{"v":1,"id":"r2","method":"handoff.create","params":{"from":"plume-app/1","to":"plume-app/2","task":"審查 token 刷新的併發問題","acceptance":"所有測試通過，無重複刷新","context":{"summary":true,"output":{"last_lines":20},"diff":true,"shared":true},"permission":"read_only"}}
{"v":1,"event":"terminal.state","params":{"terminal":"plume-app/1","state":"blocked","request":{"id":"q-1842","kind":"permission","detail":"Edit src/auth/session.ts"}}}
{"v":1,"event":"terminal.progress","params":{"terminal":"plume-app/1","plan":{"done":4,"total":7},"tests":{"passed":12,"total":18}}}
{"v":1,"event":"terminal.activity","params":{"terminal":"plume-app/1","text":"正在執行 pnpm test auth","command":"pnpm test auth","since":"2026-12-14T14:31:05Z","last_output":"2026-12-14T14:31:47Z"}}
{"v":1,"event":"worktree.changes","params":{"branch":"feat/auth","files":4,"insertions":149,"deletions":4}}
```

```bash
plume ls --json
plume spawn claude --workspace plume-app --worktree feat/auth
plume send plume-app/2 "請先跑測試"                     # 等終端就緒才送出（排隊）
plume capture plume-app/1 --lines 200 [--format text|vt]
plume wait plume-app/1 --until done|blocked --timeout 10m
plume approve q-1842 | plume deny q-1842                 # 必須指名請求；沒有「批准最早的一個」
plume handoff plume-app/1 --to codex --task "審查併發問題" --accept "測試全過" [--read-only]   # 別名 cue
plume parallel "實作分頁 API" --agents claude,codex        # 別名 divisi；各自一個 worktree
plume broadcast --workspace plume-app "等 main rebase 完再繼續"   # 別名 tutti；人呼叫時先列出收件者確認
plume report --state blocked --reason permission --detail "..."  # 給 hook 用
plume integrate claude|codex [--uninstall]
```

退出碼沿用 Rex 的約定：0 成功、1 失敗、2 參數錯、3 目標不存在或不唯一、4 daemon 不可達、130 中斷。每個終端的環境變數：`PLUME_SOCKET`、`PLUME_WORKSPACE`、`PLUME_TERMINAL`。

### 3.5 交接（Handoff）

交接是 Plume 最值得投入的功能。

```rust
struct Handoff {
    id: HandoffId,
    from: TerminalId,
    to: Target,                 // Terminal(id) | New { agent }
    workspace: WorkspaceId,
    branch: String,
    head: GitSha,               // 交出時的提交，結果比對與去重都用它
    changes: DiffStat,          // 4 files · +149 −4
    task: String,
    acceptance: String,
    context: ContextSpec,       // summary / selected output / git diff / shared context
    permission: Permission,     // ReadOnly（預設）| Write
    state: HandoffState,        // Draft → Queued → Sent → Running → Done{result} | Failed{error} | Cancelled
}
```

- **預覽**：送出前顯示代理實際會收到的全文。
- **排隊與取消**：接手者忙時排隊；排隊中可取消。
- **失敗與重試**：接手者出錯時標為 Failed，原單保留，可重試。
- **去重**：同一 `from`、同一 `head` 已有 Queued / Running 的交接時，不送第二次，改為打開那一張。
- **結果**：接手者完成時把摘要寫回交接單；可以再交回去。
- **權限**：唯讀交接以接手代理的唯讀模式啟動（例如 Codex 的唯讀沙盒）。

### 3.6 進度與活動

| 拿得到的資料 | 畫面上 | 雙線 |
|---|---|---|
| 代理上報待辦清單（Claude Code 的 TodoWrite、Codex 的計劃更新） | 4/7 計劃步驟 | 顯示 |
| 有任務，拿不到計劃 | 執行中 + 活動 | 不顯示 |
| 正在跑測試（解析常見 runner 的摘要行，或 `plume report --tests 12/18`） | 12/18 項測試通過 | 附在計劃之後 |
| 長時間沒有輸出 | 最近活動 · 2 分鐘前 | 不變 |
| 無法判斷 | 狀態未知 | 不顯示 |

活動文字來自 hook 的工具調用（`PreToolUse`：正在編輯 `session.ts`、正在執行 `cargo test`）、正在執行的命令與已用時間（「等待命令執行 · 42s」）、連續失敗計數（「連續 3 次測試失敗」）。活動軌跡（每次工具調用一個刻度）保留，但不換算成速度。

### 3.7 代理整合（MVP：Claude Code、Codex）

| 代理 | 狀態來源（優先級由高到低） | 計劃 | 活動 | Resume |
|---|---|---|---|---|
| Claude Code | OSC 7501；hooks：`UserPromptSubmit`→working、`PreToolUse` / `PostToolUse`→活動與腳步、`Notification`→blocked、`Stop`→done | `TodoWrite` 的 todos | 工具名 + 參數 | `claude --resume <session_id>` |
| Codex CLI | `notify` 回呼（回合結束）；畫面清單 | 計劃更新（畫面解析） | 畫面解析 | `codex resume` |
| 任意 CLI | OSC 7501 / `plume report` | `plume report --progress 3/7` | `plume report --activity "..."` | — |

OpenCode、Antigravity 等放到 MVP 之後；若 Herdr 的檢測清單確認可在署名下使用，可參考移植。

### 3.8 GUI 渲染管線與換軌條件

1. IPC 線程收 `TerminalFrame` → 檢查 `generation` / `sequence` → 本地 `VtEngine::feed()` → 髒行集合。
2. `TerminalElement::paint`：背景色段合併成 quad；每行按（內容雜湊、樣式）快取塑形結果；游標、選取、連結；CJK 回退字體。
3. 幀合併：聚焦終端上限 120fps，非聚焦 30fps，看不見的只解析不繪製。
4. 輸入：GPUI 鍵事件 → libghostty 的鍵盤編碼（含 Kitty keyboard 協議）→ 輸入幀；IME 預編輯文字畫在游標處。

**換軌條件**：M0 結束時，若 GPUI 在 Windows 上中文 IME、高 DPI 或 8 面板幀時間任一項不達標且無可行修補，就切到 Plan B（Tauri + ghostty-web），daemon、協議、CLI、整合全部保留。若雙端解析在重連或 resize 的 fuzz 測試中無法收斂，改為 daemon 單端解析。

### 3.9 主題：三層

| 層 | 負責 | 來源 |
|---|---|---|
| 介面主題 | 側欄、按鈕、背景、分隔線 | `xtask tokens` 調用 `bluebird-design-skill/scripts/resolve.mjs --json` 生成晨、午後、夜三組；CI 檢查 token 漂移 |
| 終端主題 | ANSI 16 色、預設前景與背景、游標、選取 | **Plume Light / Plume Afternoon / Plume Dark**，手調、測試檢查對比度；跟著光線時晨用 Light、午後用 Afternoon、夜用 Dark（底色就是那個光線的卡片色） |
| Diff 主題 | 內建 Diff 檢視：增刪行、行內修改 | 用終端主題的增刪色，另加左側色條與 + / − 記號，不只靠顏色 |

終端主題數值（2026-12-18 調整：底色改成介面卡片色，面板和終端是同一張紙；亮色與一般色分開。
2026-12-19 加上 Plume Afternoon，配午後的象牙色卡片）：

| 語義 | Plume Light | Plume Afternoon | Plume Dark |
|---|---|---|---|
| 背景 / 文字 / 次要 / 淡（8 號） | `#FDFEFD` / `#223349` / `#536378` / `#8593A5` | `#FFFDF8` / `#3A332D` / `#6E6256` / `#968672` | `#161F2B` / `#E3EBF6` / `#A0B2C9` / `#687B93` |
| Blue / Green / Red（一般） | `#165DAD` / `#075F42` / `#A11A38` | `#2B5F8F` / `#3F6B2A` / `#A3333A` | `#79AAF2` / `#6FDCA5` / `#F2899A` |
| Yellow / Cyan / Magenta（一般） | `#855000` / `#006573` / `#824095` | `#8A5A00` / `#1F6F6F` / `#8A4A86` | `#F0C070` / `#55C6D9` / `#C79CF0` |
| Blue / Green / Red（亮） | `#2F74C4` / `#167A55` / `#C2304F` | `#3A71A6` / `#4D7F34` / `#BD4148` | `#89BAFF` / `#82F4B9` / `#FFA3B1` |
| Yellow / Cyan / Magenta（亮） | `#A56800` / `#0B8090` / `#9D58B4` | `#9E6A00` / `#26817F` / `#9E5A9A` | `#FFD385` / `#61D9EC` / `#D8ADFF` |
| 游標 / 選取 | `#2A6FA8` / `#D3E5F3` | `#2B6A93` / `#DDE7EC` | `#8FCFF0` / `#2A4664` |
| Diff 新增 / 刪除背景 | `#DCF3E6` / `#FBE4E8` | `#E3EFD8` / `#F8E2DF` | `#16402F` / `#4A2531` |
| 對比度（一般色對背景，最低） | 6.07:1 | 5.80:1 | 6.97:1 |
| 對比度（亮色對背景，最低） | 4.54:1 | 4.56:1 | — |

- 預設行高 1.2（和一般終端相近）；框線、方塊、點字、Powerline 符號由 Plume 自己畫，任何行高都填滿格子。
- plumed 回答程式對前景、背景、游標、調色盤與深淺的查詢（OSC 10/11/12/4、CSI ? 996 n），深淺改變時通知訂閱的程式（mode 2031）：nvim 等程式自己選淺色或深色。
- 程式自己輸出的 True Color（Claude Code、Codex、Neovim）照原樣顯示；終端主題只決定 16 色和預設前景、背景。
- 終端只對內建 Diff 檢視做增刪著色，不對一般輸出猜測行首的 `+` / `-`。
- 之後加 Plume High Contrast 與匯入使用者的終端配色。
- 紙面與暈染只在介面層；終端內部用實色底。
- 字體：Cormorant Garamond（數字、記號）、Noto Serif TC（標題）、霞鶩文楷 TC（使用者自己寫的字：筆記、交接任務）、系統無襯線（UI）；等寬用系統字體，CJK 回退 PingFang TC 或微軟正黑體。

### 3.10 Windows 專項

- **第一週起**接入 Windows 編譯與測試；允許 macOS 先發佈可用版本，Windows 隨後。
- ConPTY 最低 Win10 1809；pwsh、cmd、Git Bash 開箱即用，WSL 放到 MVP 之後。
- named pipe ACL 只允許當前使用者；daemon 隨登入啟動（計劃任務），macOS 用 LaunchAgent。
- Authenticode 簽名 + MSIX/MSI；macOS 簽名 + 公證。
- 通知：WinRT Toast；macOS 用 UNUserNotificationCenter；Dock / 工作列徽章顯示「等你」的數量。

### 3.11 安全與權限

- socket 0600 / pipe ACL；預設不開網絡端口；無遙測。
- hooks 安裝必須顯式執行，可完整卸載。
- **批准必須指名請求**：`plume approve <request-id>`；GUI 的 ⌘↵ 只定位最早的請求、把焦點放在它的選項上，不代為批准。提示列寫出代理、工作區、分支與請求內容；「允許」不是主按鈕。
- **拒絕即停**：拒絕後終端進入「空閒 · 等你的新指示」，不會繼續被拒絕的操作。
- **廣播先確認**：人呼叫廣播時先列出收件者與各自狀態；代理跨工作區控制需要使用者在設定裡允許。
- 所有 `send`、`broadcast`、`handoff`、`approve`、`deny` 寫入審計日誌。

---

## 4. 設計語言摘要

完整的互動提案見 `design/prototype/index.html`（v0.3）。

1. **色彩：水彩暈染 + 留白，只在介面層。** 玻璃紙底、三處暈染光、3% 紙紋；1px 髮絲線分隔。**藍 = 此刻、可操作**，面積不超過 8%；**粉只代表「需要你」**（2026-12-19 改：原本是計劃線、引文、待續三處；現在計劃線是灰色、引文是天藍、待續是灰色虛線圈，見 PRODUCT §4）。完成時兩條線重合，不用金色、不放煙花。終端用獨立的終端主題。
2. **空間：雙線。** 窗口是「工作區列表 | 終端區 | 詳情」。預設**並排**（一個寫、一個審）；**單欄**吸收「留白」：更多空白，加一行直書寫著當前任務；**網格**保留「總譜」：所有終端同時在場，側欄的活動軌跡最有用。每個終端底部的雙線只表達已知計劃：計劃線（灰色虛線）與實際線（墨色）的間距 = (1 − 已完成 / 計劃步驟) × 24px；代理加步驟時兩線會再分開，照實反映計劃變長了。
3. **動效：一鏡到底與腳步。** 不剪輯：命令面板、交接單、廣播確認都浮在上面，不取代下面；不搶焦點；變化只靠不透明度與不超過 4px 的位移，時長 .15 / .2 / .4s。每次工具調用是一個腳步，畫在活動軌跡上，但不換算成速度。**權限請求立即通知；其他事件以 2.4 秒合併**。聲音預設關閉，打開也只有三種。
4. **資訊層級。** 預設顯示代理名稱、分支、狀態、計劃進度、活動文字與活動軌跡；羅馬數字保留為淡色輔助編號；排練編號、速度與力度記號隱藏；日期只在歷史記錄裡。

---

## 5. 命名與圖標

- **名字：Plume**（已定）。守護進程 `plumed`。待做：crates.io、域名與商標檢索（有一個已歸檔的同名 ActivityPub 部落格引擎）。
- **圖標：** 2026-12-18 依「雙羽」方向做了初版（晨空漸層、一白一粉兩根羽毛羽尖相向，`scripts/icon.swift` 用 CoreGraphics 畫，打包時做成 icns）。REVISE.md 提出「雙羽」（Twin Feather）新方向，並建議為 macOS、Windows、32 / 16px、選單列、README、官網分別製作版本；`design/prototype/icons.html` 保留為 v0.1 的探索。
- **IP 邊界**：產品裡不出現京阿尼的角色、劇照、標準字，也不模仿片名字形；作品只透過**語法**進入產品：色彩、空間、節奏、光。

---

## 6. 與參考產品的差異

| | Herdr / Rex / Termdock | Plume |
|---|---|---|
| 形態 | 都已有成熟的客戶端（Herdr：桌面 + 手機；Rex：Mac、Windows Alpha、iOS；Termdock：mac、Windows） | 原生 GPU GUI；macOS 先發，Windows 第一週起就在 CI 裡；daemon + CLI |
| 交接 | 送一段 prompt 或 send-keys；Termdock 有代理互派任務 | **結構化交接單**：分支、變更、任務、驗收、上下文、權限；預覽、排隊、取消、重試、去重；結果寫回 |
| 並行 | 手動開面板；Termdock 可從分支或 PR 起 worktree | **並行執行**：同一任務、多個代理、各自 worktree；完成後比較測試、變更與用時，再採用一個 |
| 審閱 | Termdock 有 diff 審閱 | 詳情欄的「變更」分頁 + 一鍵「交給 Codex 審閱」，唯讀交接 |
| 注意力 | 依產品而異 | 權限請求立即且帶完整上下文；其他事件合併；不搶焦點；快捷鍵不代為批准 |
| 進度 | working / blocked / done | 狀態 + 已知計劃 + 測試結果 + 具體活動；不暗示剩餘時間 |
| 審美 | 深色終端 + 彩色徽章為主 | 玻璃紙、髮絲線、雙線、光作為狀態；終端保持獨立、可讀 |

---

## 7. MVP 範圍與里程碑

前提：一人主力開發，Claude Code 與 Codex 協助實作。以下是工程規劃估計，實際取決於 M0 的結果和投入時間。

| 階段 | 週期 | 核心目標 | 驗收標準 |
|---|---|---|---|
| **M0 技術驗證** | 2 週 | GPUI 窗口 + libghostty-vt 渲染真 shell（mac、Win）；PTY / ConPTY；中文 IME；`TerminalFrame` 序列、快照與重連原型 | 8 面板 `cat` 大文件時聚焦面板 ≥ 100fps；IME 可用；重連與 resize 的 fuzz 測試中兩端網格一致；達不到則觸發換軌評估（§3.8） |
| **M1 多面板終端** | 3–4 週 | 真正可用的多面板終端：單欄 / 並排 / 網格、捲動、選取、搜尋、字體；session manager 先在進程內 | 能當日常終端用一週；打字延遲 p99 < 10ms |
| **M2 Daemon 與 CLI** | 3–4 週 | session manager 移到 `plumed`；連線恢復；CLI：`ls` / `spawn` / `send` / `capture` / `wait` | 關閉 GUI 後代理繼續跑，重開後畫面一致；daemon 重啟後佈局與回滾恢復 |
| **M3 代理狀態** | 2–3 週 | Claude Code、Codex 適配（hooks + OSC 7501 + 清單兜底）；計劃、測試、活動；提示列；權限定位與指名批准；通知策略 | 錄製樣本上 blocked 判定**精確率 ≥ 98%、召回率 ≥ 95%**（兩者都量）；權限請求從發生到通知 < 1s，不進合併 |
| **M4 交接、Worktree、Diff** | 3–4 週 | 結構化交接單（預覽、排隊、取消、重試、去重）；並行執行與比較；詳情欄的變更分頁與 Diff 檢視 | 一條 Claude Code → Codex 審閱鏈不靠複製貼上就能跑完；並行執行後能比較並採用一個結果 |
| **M5 打磨與打包** | 2–3 週 | 介面主題（晨 / 午後 / 夜）、終端主題、性能、異常處理、設定；dmg 公證、MSIX | 新使用者 5 分鐘內跑起兩個代理並完成一次交接 |
| **合計** | **15–20 週** | **可持續日常使用的 Alpha** | |

**MVP 不做**：Claude Code 與 Codex 以外的代理、SSH / 遠程機器、手機端、排程、code graph、內建瀏覽器、Linux GUI、插件系統、第二套 VT 引擎。

**性能目標**：M1 MacBook Air 上 8 個面板同時輸出時捲動 120fps；daemon 常駐記憶體 < 80MB（8 面板 × 1 萬行回滾）；GUI 冷啟動 < 400ms。

**測試**：VT 一致性沿用 libghostty 自身測試加 vttest；檢測器用錄製畫面做黃金測試，報告精確率與召回率；協議與 `TerminalFrame` 用 cargo-fuzz；macOS 與 Windows CI 截圖對比；吞吐與幀時間基準進 CI。

---

## 8. 決策記錄

第二輪（2026-12-14）已定：

| 問題 | 決定 |
|---|---|
| 午後的終端底色 | 2026-12-19 改：午後的卡片改成象牙色，終端跟著用 Plume Afternoon（同一張紙）；設定裡仍可選 Plume Light |
| 批量允許 | 保留「本次會話都允許」：只對該終端的這次會話、同類操作生效 |
| 拒絕之後 | 代理停下；終端底部出現「讓它再試一次」，也可直接寫新指示 |
| 詳情欄預設分頁 | 預設「變更」；交接送出後自動切到「交接」 |
| Activity 的譯名 | 「活動」 |
| 時程與人力 | 一人主力 + Claude Code / Codex 協助；M0–M5 約 15–20 週 |
| 平臺順序 | **macOS 先發佈**；Windows 從第一週起進 CI，隨後發佈 |
| 授權策略 | **免費、閉源**（同 Rex、Termdock）；檢測清單與整合不以社區貢獻為前提 |
| 名稱檢索 | crates.io、域名、商標檢索**之後再做** |
| 圖標 | 「雙羽」初版（2026-12-18，`scripts/icon.swift`）；正式發佈前可再請設計師精修 |

執行計劃見 `docs/ROADMAP.md`。

---

## 來源

- Herdr：[herdr.dev](https://herdr.dev/) · [herdr.dev/download](https://herdr.dev/download/) · [github.com/ogulcancelik/herdr](https://github.com/ogulcancelik/herdr)（現 herdrdev/herdr）· [herdr.dev/docs/concepts](https://herdr.dev/docs/concepts/) · [herdr.dev/docs/socket-api](https://herdr.dev/docs/socket-api/) · [herdr.dev/docs/agents](https://herdr.dev/docs/agents/) · [docs.rs/herdr](https://docs.rs/herdr)
- Rex：[superlogical.com/rex](https://www.superlogical.com/rex) · [superlogical.com/rex/download](https://www.superlogical.com/rex/download) · [Bitdoze: Superlogical Rex](https://www.bitdoze.com/superlogical-rex/) · [MindStudio: Rex](https://www.mindstudio.ai/blog/rex-terminal-mitchell-hashimoto) · [Kunal Ganglani: Rex tested](https://www.kunalganglani.com/blog/rex-terminal-ai-agent-multiplexer) · [The New Stack](https://thenewstack.io/rex-terminal-coding-agents/)
- Termdock：[termdock.com](https://www.termdock.com/) · [Termdock vs Herdr](https://www.termdock.com/en/compare/termdock-vs-herdr)
- cmux：[manaflow-ai/cmux](https://github.com/manaflow-ai/cmux) · [YC Launch](https://www.ycombinator.com/launches/PbB-cmux-the-open-source-terminal-built-for-coding-agents)
- libghostty：[libghostty 1.0（mitchellh.com）](https://mitchellh.com/writing/libghostty-1-0) · [lib.ghostty.org](https://lib.ghostty.org/) · [AlternativeTo 報導](https://alternativeto.net/news/2026/11/libghostty-1-0-brings-a-stable-c-abi-for-terminals/) · [docs.rs/libghostty-vt](https://docs.rs/libghostty-vt)
- GPUI：[Zed blog: GPUI own repository](https://zed.dev/blog/gpui-own-repository) · [AlphaSignal: GPUI 0.3.0](https://alphasignal.ai/news/zed-spins-off-gpui-0-3-0-as-a-standalone-open-source-rust-ui-framework)
- 其他：[Paneflow（dev.to）](https://dev.to/arthurj-dev/building-a-native-terminal-for-ai-coding-agents-in-rust-gpui-2bg4) · [gpui-terminal](https://docs.rs/gpui-terminal) · [Oobo](https://www.mintlify.com/ooboai/oobo/agents/overview)
- 修訂依據：`docs/REVISE.md`
- 設計語法：`.agents/skills/bluebird-design-skill`
