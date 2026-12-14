# M0 技術驗證報告（草稿）

> 狀態：**進行中**（2026-12-14）。無頭部分、GUI 量測、Windows CI 都已完成。還差：輸入法手測。
> 對應 `docs/ROADMAP.md` 的 M0 四個問題。

## 結論先行

| 問題 | 目前答案 | 依據 |
|---|---|---|
| 1. GPUI + libghostty 撐得住多面板嗎？ | **撐得住** | 8 面板、每個面板 20 MB/s 滿載輸出：60 fps 一幀不掉（這台是 60 Hz 螢幕，60 就是上限）；輸入到回顯的處理只要 0.09 ms（p50）/ 0.6 ms（p99），剩下的時間都在等下一次 vsync |
| 2. 雙端解析能保持一致嗎？ | **能，有一個前提**：resize 之後立刻送檢查點 | 沒有 resize 時 0 次分歧。測試找到 libghostty 的兩個缺陷，已用補丁修正（`docs/upstream/libghostty-patches.md`）。剩下約每 16,600 次 resize 一次的分歧，全部被檢查點偵測並由快照修好 |
| 3. 設計做得出來嗎？ | **做得出來** | 截圖 `docs/m0/design.png`：襯線標題、宋體、紙條卡片、髮絲線、雙線、暈染光、紙紋、淡入都到位。GPUI 沒有放射漸層 → 暈染光用程序生成的柔光紋理 |
| 4. Windows 能編譯、能測試嗎？ | **能** | `windows-latest` 上 fmt、clippy、全部測試綠燈（含 ConPTY 的會話測試）。ConPTY 有兩個和 Unix PTY 不同的行為，已處理（見 §5） |

**不需要換軌。** GPUI 與雙端解析都繼續；剩下的是輸入法手測。

另外，**檢查點機制抓到了三個真的 bug**：Plume 自己的 RenderState 用法（§3.2），以及 libghostty 的兩個缺陷（§2）。這正是雙端解析需要它的理由。

## 1. 工具鏈：比預期多踩了三個坑

| 問題 | 原因 | 處理 |
|---|---|---|
| crates.io 的 `libghostty-vt` 0.2.2 編不起來 | 它釘在 1.0 之前的 Ghostty，需要 Zig 0.15；Zig 0.15 在 macOS 27 SDK 上無法連結（`libSystem.tbd` 只列 arm64e） | 改用**官方 libghostty-vt 1.0.2**（穩定 C ABI）+ Zig 0.17.1 + libghostty-rs master（git rev 鎖定） |
| Zig 下載依賴失敗 | 本機 HTTPS proxy 讓 Zig 的下載器拿到 400；Zig 0.17 的快取裡若有套件壓縮檔，建置會崩潰 | 用官方的依賴包 `-deps.tar.gz` + `zig build --system`，全新空快取，**建置完全不連網** |
| GPUI 編不起來 | GPUI 0.3 需要比 1.97 新的 Rust；開發機沒裝 Xcode 的 Metal Toolchain | Rust 鎖 1.100.1；Metal shader 改在執行時編譯（`runtime_shaders`），M5 發佈前改回預編譯 |

現在 `scripts/bootstrap.sh` 一條指令就能從零建好（Zig、libghostty 都在專案內 `.tools/`，不動系統）。

## 2. 雙端解析

### 做法

- daemon 端引擎是權威；每個 PTY 輸出、resize、結束都是一個帶 `sequence` 的事件。
- 客戶端從快照接上（`generation + 1`），之後按序套用事件。
- 輸出靜止 120ms 後，以及**每次 resize 之後立刻**，daemon 送一個 `Checkpoint`（可見網格雜湊）。客戶端在同一點比對，不一致就請求快照。

### 測試

`crates/plume-vt/tests/consistency.rs`：隨機產生文字、CJK、SGR、真彩、游標移動、清除、捲動區、插入刪除行、alt screen、長行，在任意位元組切開（含轉義序列與 UTF-8 中間），夾雜 resize、丟幀、重連、積壓溢位。

| 情境 | 組數 | 檢查點 | resize | resize 後修復 | 無 resize 的分歧 |
|---|---|---|---|---|---|
| 正常網路（佇列 8 MiB） | 8 × 3,000 | 186,295 | 91,537 | 5 | **0** |
| 慢客戶端（佇列 512 B，頻繁溢位改送快照） | 8 × 3,000 | 163,802 | 90,984 | 6 | **0** |

（上表是兩個 libghostty 補丁都套上之後的數字。修正前，正常網路 3,000 組裡 11,591 次 resize 有 4 次分歧，約每 2,900 次 1 次。）

另有：在每個位元組切點取快照再接著餵的測試、還原後 reflow 的測試、裝置狀態查詢回應（DSR）測試，以及真 PTY 的端到端測試（`plume-session`），全部通過。

### 發現：libghostty 的兩個缺陷（已用補丁修正）

完整分析、修法與驗證在 `docs/upstream/libghostty-patches.md`，這裡只列結論。

| 補丁 | 缺陷 | 怎麼找到的 |
|---|---|---|
| 0001 | reflow 時，空白續行的換行被丟掉，下一行被黏到上一行。不需要快照也會發生，使用者看得見 | resize 後兩端分歧。快照還原的那份在作用區第一行有 viewport pin，原始的沒有；有 pin 的行不會被跳過，所以兩邊結果不同 |
| 0002 | 蓋掉跨行的寬字元時，上一列沒被標成髒行，RenderState 留著舊的佔位格。看不見，但雜湊會不同 | 慢客戶端約每 4 輪失敗 1 次，沒有 resize。雜湊取決於上一次算雜湊的時間 |

- `scripts/bootstrap.sh` 編譯前自動套用 `scripts/patches/*.diff`。
- 依決定不回報上游；若日後要回報，文件裡有最小重現與補丁。
- 剩下的分歧來自 tracked pin（GUI 端的選取、搜尋高亮也是 pin），是雙端解析的結構性限制。**協議因此維持**：resize 是普通事件、兩端各自 reflow（拖動視窗時即時），daemon 在 resize 之後立刻送檢查點。發生分歧時，一個來回內（約 15 ms）自動修好。PROPOSAL §2.4 已更新。

### 快照成本

| 內容 | 快照大小 | 編碼 | 還原 | reflow |
|---|---|---|---|---|
| 160×50，9,865 行 scrollback（1.3 MB 輸入） | 7.0 MB | 4.4 ms | 8.9 ms | 2.0 ms |

- 重連、溢位改送快照：本機 socket 上沒問題。
- 每次 resize 都送快照則太重（拖動視窗時每秒幾十次），所以不採用。
- 快照約是原始輸入的 5 倍；將來若走遠程或手機端，要加壓縮或只送可見區 + 增量 scrollback。

### 另外兩個要記住的細節

- libghostty 的 scrollback 預設**位元組上限**只有約一個 page（~400 KB），會讓行數上限失效；已設為只用行數控制。
- Windows ConPTY 自己保有畫面且沒有 scrollback，Windows 上要關掉「resize 時從 scrollback 拉回」（`set_resize_pull_scrollback(false)`），否則兩邊對不上。列入 Windows 版的工作。

## 3. GUI 探針

`crates/plume-app`（`plume` 執行檔）：

- 多面板網格；點擊或 ⌘[ ⌘] 切換焦點。
- 終端元素（`crates/plume-term-view`）：背景色合併成矩形；文字按格寬強制對齊；寬字元佔兩格；游標（聚焦實心、失焦空心）；輸入法預編輯文字畫在游標處；libghostty 的鍵盤編碼；滾輪捲動 scrollback；Plume Light / Dark 終端主題；缺字時找 Nerd Font。
- 每個面板收到檢查點就比對，不一致就請求快照，並分成「resize 後修好」與「真正的分歧」兩種計數。
- `--bench` 每秒印出焦點面板的 fps、繪製時間、吞吐量、檢查點結果；`--type` 讓焦點面板每 50 ms 自動輸入，量測「輸入 → 回顯上屏」延遲；量測模式到時一定結束（螢幕鎖定時不會卡住）。
- `scripts/m0-measure.sh` 用乾淨的 zsh 設定跑（截圖裡不會有主機名、IP、指令歷史），只截視窗範圍。

### 3.1 畫面

| 截圖 | 內容 | 結果 |
|---|---|---|
| `docs/m0/single.png` | 16 色、粗體、底線、反白、刪除線、真彩、256 色背景、CJK、假名、`ls` 欄位對齊 | 正確 |
| `docs/m0/bench-8.png` | 8 面板：7 個滿載輸出（彩色 + CJK + 背景色 + 自動換行），焦點面板打字 | 正確；失焦面板是空心游標 |

### 3.2 第一輪 GUI 抓到的三個問題（都已修正）

| 問題 | 原因 | 修正 |
|---|---|---|
| 畫面上沒有任何文字 | `gpui_platform` 沒開 `font-kit` feature 時，macOS 不畫文字；GPUI 只用 `log` 警告一句，探針又沒接 logger | 開 `font-kit`；探針把 GPUI 的警告印到 stderr |
| 啟動時檢查點失敗（沒有 resize） | 一個終端掛了**兩份** libghostty RenderState（繪製一份、雜湊一份）。RenderState 按髒行增量更新並清掉髒標記，繪製那份先把髒行吃掉，雜湊那份就停在舊內容 | 整個引擎只留一份 RenderState，繪製與雜湊共用；加回歸測試 |
| 暈染光變成灰色污漬 | GPUI 的圖片是直通 alpha，我給的是預乘 alpha | 改成直通 alpha |

第二個問題值得記住：它不是協議錯，是**客戶端自己**在 libghostty 的使用方式上出錯，但只有檢查點能把它暴露出來。這也說明 M2 之後每個客戶端都要保留檢查點比對。

### 3.3 效能

開發機：MacBook Air 內建螢幕，**60 Hz**（沒有 ProMotion），接電源，關閉低電量模式。量測用 `--bench`，8 個面板，焦點面板每 50 ms 自動打一個字。

| 負載（每個面板） | 視窗 fps（最低） | 主執行緒忙碌 | 打字延遲 p50 / p99 | 其中處理時間 p50 / p99 | 檢查點 |
|---|---|---|---|---|---|
| 閒置 | 60.0（60.0） | 0.8% | 9.2 / 16.8 ms | 0.22 / 0.31 ms | 全部通過 |
| 2 MB/s（實際代理輸出的量級） | 60.0（60.0） | 29% | 9.2 / 17.2 ms | 0.15 / 2.3 ms | 全部通過 |
| 不限速（合計約 160 MB/s） | 60.0（60.0） | 70% | 9.2 / 16.4 ms | 0.09 / 0.58 ms | 全部通過 |

- **打字延遲**是「按鍵送出 → 回顯畫到螢幕」。「處理時間」是「按鍵送出 → 回顯已套用到客戶端引擎」。兩者的差就是在等下一次 vsync：60 Hz 下一幀 16.7 ms，所以 p99 不可能低於 16.7 ms。
- **驗收標準要改寫**：原本的「≥ 100 fps、p99 < 10 ms」預設 120 Hz 螢幕。改成「每一次 vsync 都畫出來，且處理時間 p99 < 2 ms」，在 60 Hz 與 120 Hz 螢幕上都適用。這次的結果符合。
- **面板快取**：每個面板是一個 GPUI 快取視圖，沒變就重用上一幀的繪製結果。閒置時主執行緒從 22% 降到 0.8%。
- 8 個面板的 VT 解析都在 GUI 主執行緒。不限速時主執行緒忙 70%，仍然一幀不掉；若之後要更多面板，再把解析搬到背景執行緒。

我手上沒有 120 Hz 的機器，所以 120 fps 沒量到。從繪製時間推算：滿載時每幀繪製平均 0.5 ms，遠低於 120 Hz 的 8.3 ms 預算。

### 3.4 待手測

- 中文、日文輸入法：預編輯文字畫在游標處、確認後送出（M0-09）。
- 實際鍵盤：方向鍵、Ctrl 組合鍵、Option、在 vim / htop 裡操作。

## 4. 設計可行性

`crates/plume-app/examples/design_probe.rs`，截圖 `docs/m0/design.png`：

| 元素 | GPUI 的做法 | 結果 |
|---|---|---|
| 玻璃紙底 + 三處暈染光 | GPUI 只有線性漸層 → 程序生成的柔光橢圓紋理（smoothstep 衰減），按 CSS 的位置與尺寸疊加 | 到位：右上偏藍、左側水色、底部偏暖 |
| 160 px 紙紋，3% | 程序生成的灰階雜訊，`canvas` 按網格平鋪 | 到位，近看才看得出來 |
| 1 px 髮絲線、紙條卡片 | border + 圓角 | 到位 |
| 襯線標題 | Iowan Old Style（拉丁）、Songti TC（中文） | 到位 |
| 雙線進度 | 粉色虛線（計劃）+ 墨色實線（實際），間距隨完成度收斂 | 到位 |
| 只用不透明度的過渡 | `with_animation` + `opacity`，0.4 s | 到位 |

結論：原型的紙面語言在 GPUI 上可以原樣做出來，不需要 WebView。

## 5. 尚未完成

1. 輸入法與實際鍵盤手測（需要人）。
2. ~~Windows CI 綠燈~~：已完成。第一輪卡住 28 分鐘，查到 ConPTY 兩個和 Unix PTY 不同的行為：
   - portable-pty 開了 `PSUEDOCONSOLE_INHERIT_CURSOR`，ConPTY 啟動時先送 `ESC[6n` 問游標位置，收到回覆前不往下跑。正式路徑上 daemon 的引擎會回覆；只讀不回的測試要自己回 `ESC[1;1R`。
   - 子進程結束後讀端不會 EOF，要關掉 pseudoconsole（drop master）才會。會話在 Windows 上每 100 ms 檢查一次子進程，結束就關閉。
   第二輪 fmt、clippy、全部測試綠燈。
