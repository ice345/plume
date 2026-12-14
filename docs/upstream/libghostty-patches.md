# libghostty 的兩個缺陷與 Plume 的補丁

> 狀態：**Plume 已自行修正**（2026-12-14）。補丁在 `scripts/patches/`，`scripts/bootstrap.sh` 編譯時自動依序套用。
> 依決定不向 Ghostty 回報；本文件供 review。
> 對應版本：libghostty-vt 1.0.2。

兩個缺陷都是 M0 的雙端解析隨機測試找到的：

| 補丁 | 缺陷 | 使用者看得見嗎 | 對 Plume 的影響 |
|---|---|---|---|
| 0001 | reflow 時，空白續行的換行被丟掉，下一行被黏到上一行 | 看得見：放寬視窗後兩行變一行 | 快照還原的那份和原始的 reflow 結果不同 → resize 後兩端分歧 |
| 0002 | 蓋掉跨行的寬字元時，上一列沒被標成髒行 | 看不見（只差一個不可見的佔位標記） | 雜湊取決於上次更新 RenderState 的時間 → 沒有 resize 也誤報分歧 |

第 1–9 節講 0001，第 10 節講 0002。

---

# 補丁 0001：空白續行的換行被丟掉

`src/terminal/PageList.zig` 第 1815 行附近，`scripts/patches/0001-reflow-keep-line-end-of-blank-continuation.diff`。

## 1. 摘要

- **現象**：調整終端寬度時，libghostty 有時會把下一行黏到上一行的尾巴。
- **觸發條件**：某個邏輯行結束在「空白的續行」上。續行是指上一行自動換行（軟換行）過來的那一行。
- **原因**：reflow 時，空白續行被整行跳過，那一行的換行也跟著丟了。
- **為何連帶影響快照**：如果那一行剛好掛著一個 tracked pin，reflow 就不會跳過它，缺陷也就不會出現。快照還原出來的終端在作用區第一行有一個 pin，原始終端沒有。於是同樣的內容，兩邊 reflow 出不同結果。這就是 M0 雙端解析測到的「resize 後 11,591 次裡分歧 4 次」。
- **修法**：補一行。空白行一律計入換行（第 4 節）。
- **結果**：
  - 隨機測試：resize 後的分歧從約每 2,900 次 1 次，降到約每 16,600 次 1 次（兩個補丁都套上，48,000 組、182,521 次 resize 裡 11 次）。
  - 針對性掃描：分歧從 1601/2430 降到 7/2430。
  - 剩下的 7 個是另一個原因：pin 本身會改變 reflow（第 6 節）。隨機測試剩下的 11 次，我推測是同一種，但沒有逐一確認。協議原本就有的「resize 後立刻送檢查點」都能修好，所以這個機制保留。

## 2. 最小重現（不需要快照）

20 欄的終端，送進：

```
abcdefghijklmnopqrst   20 個字剛好寫滿
U                      第 21 個字換到下一行（上一行標記為軟換行）
\x08 \x1b[K            退一格、清到行尾：U 被刪掉，留下一個空白續行
\r\n NEXT              換行，寫 NEXT
```

| | 第 1 行 | 第 2 行 | 第 3 行 |
|---|---|---|---|
| 放寬前（20 欄） | `abcdefghijklmnopqrst` | （空白續行） | `NEXT` |
| 放寬到 30 欄，上游 1.0.2 | `abcdefghijklmnopqrstNEXT` | | |
| 放寬到 30 欄，補丁後 | `abcdefghijklmnopqrst` | `NEXT` | |

`NEXT` 前面有 `\r\n`，它是新的一行。上游的結果把它併進了上一行，是錯的。

這個重現只用到 libghostty 的 `PageList`，Ghostty 本體用的是同一份程式碼，理論上也會發生。我沒有在 Ghostty app 上驗證。

測試：`crates/plume-vt/tests/consistency.rs` 的 `reflow_keeps_line_end_of_blank_continuation`。

## 3. 根因

調整欄數時，`PageList.resizeCols` 逐行呼叫 `ReflowCursor.reflowRow`，把舊的行寫進新寬度的頁面。換行不會立刻寫出，而是先記在 `new_rows`，等到下一個有內容的行出現時才補上。這樣做是為了讓尾端的空白行永遠不會被寫出。

一般的行在結尾處理換行：

```zig
if (!src_row.wrap) {
    self.new_rows += 1;   // 這一行不是軟換行 → 邏輯行在這裡結束
}
```

空白行則提早返回：

```zig
if (cols_len == 0) {
    // If this blank row was a wrap continuation somehow
    // then we won't need to write it since it should be
    // a part of the previously written row.
    if (!src_row.wrap_continuation) self.new_rows += 1;
    return;
}
```

原註解的想法是：空白續行沒有內容要寫，它屬於上一行。這點沒錯，但它忽略了一件事：**這一行也是那個邏輯行的結尾**。

`cols_len == 0` 只會發生在非軟換行的行上。軟換行的行保留所有欄位，`cols_len` 等於欄數，不可能是 0。所以走進這個分支的行，一定結束了它的邏輯行。對續行跳過 `new_rows += 1`，等於把邏輯行的結尾弄丟了。下一個有內容的行就會接著寫在同一個邏輯行裡。

同一個檔案裡的 `reflowBlankRow` 也處理空白行，而它的換行是對的：一律 `new_rows += 1`。所以這裡應該只是疏漏，不是刻意的設計。

## 4. 修法

```diff
         if (cols_len == 0) {
-            // If this blank row was a wrap continuation somehow
-            // then we won't need to write it since it should be
-            // a part of the previously written row.
-            if (!src_row.wrap_continuation) self.new_rows += 1;
+            // A blank row is never wrapped (wrapped rows keep every
+            // column), so it ends its line even when it continues the
+            // previous row. Count the line break either way; skipping it
+            // for a wrap continuation glued the next row onto this line.
+            self.new_rows += 1;
             return;
         }
```

**為什麼是對的**
- 走進這個分支的行都不是軟換行（第 3 節），所以都是邏輯行的結尾，都該計入換行。
- 換行仍然是延後寫出的。空白續行本身不會變成一行輸出：如果它後面再也沒有內容，這個換行永遠不會被寫出。

**影響範圍**
- 只影響「空白續行」這一種行。修正前，它們的下一行被錯誤地併上來；修正後，下一行獨立成行。
- 其他行的 reflow 結果不變：補丁前後，其他 8 個一致性測試和 6,000 組隨機測試全部通過。

**在 Plume 怎麼套用**
- `scripts/bootstrap.sh` 解壓官方原始碼後，依序套用 `scripts/patches/*.diff`，再編譯。
- 編譯產物上的版本戳記會帶補丁的雜湊。補丁一改，就會自動重新編譯。
- CI 的快取鍵也包含 `scripts/patches/**`。
- libghostty 是 MIT 授權，修改後隨產品發佈沒問題，發佈時保留它的授權聲明即可。

## 5. 為什麼快照會讓兩邊不一樣

`reflowRow` 會檢查這一行上有沒有 tracked pin。有 pin 的行，`cols_len` 至少延伸到 pin 所在的欄，所以**不會被當成空白行**。這是刻意的設計：要讓 pin 在 reflow 後還落在合法的格子上。

快照還原時，`PageList` builder 的 `finish()` 會把 viewport pin 放在作用區第一行：

```zig
// Set our viewport up to the active
const viewport_pin = try self.pool.pins.create(self.pool.alloc);
viewport_pin.* = active_top;
```

全新建立的終端，viewport pin 在整份 page list 的最頂端（`.node = first`）。

M0 的反例剛好符合這個條件：
1. 一條軟換行的長行跨過 scrollback 和作用區的邊界；
2. 作用區被清空，作用區第一行變成這條長行的空白續行；
3. 放寬視窗。

這時兩邊的處理不同：
- **還原的那份**：這一行有 pin，照一般行處理，換行保留了。
- **原始的那份**：這一行沒有 pin，被當成空白行跳過，換行丟了，下一行被黏上來。

**實驗證明**：在原始終端的作用區第一行用 `track_grid_ref` 掛一個 pin，它的 reflow 結果就和還原的那份完全一樣（`tracked_pins_change_reflow_and_a_snapshot_heals_it`）。

## 6. 補丁之後剩下的分歧

補丁修好了換行，但 pin 仍會改變 reflow。有 pin 的空白續行，會把空白格寫到 pin 所在的欄為止。如果上一行在新寬度下剛好寫滿，這一格就會多換出一行。

| 寬度掃描（縮到 5–40 欄，再放寬到更寬的每一個寬度） | 分歧 |
|---|---|
| 上游 1.0.2 | 1601 / 2430 |
| 補丁後 | 7 / 2430（6→15、10→35、12→30、20→30、22→33、24→36、26→39，都是剛好寫滿） |

這 7 個逐一驗證過：給原始終端掛上同一個 pin，結果就和還原的那份一樣。

**上游可以怎麼修**（Plume 沒有做，因為改動比較深，而協議已經能處理）
- 快照還原時，把 viewport pin 放在和全新終端相同的位置（page list 最頂端），而不是作用區第一行；
- 或者在 viewport 沒有被釘住時（`viewport != .pin`），reflow 不把 viewport pin 當成內容。

這只能讓「還原」和「原始」對齊。對 Plume 來說，GUI 端引擎上的選取範圍、搜尋高亮也都是 tracked pin，daemon 那邊沒有。所以只要 GUI 在 resize 時有選取，兩邊的 reflow 就可能不同。這是雙端解析的結構性限制，不是 bug。

## 7. Plume 的完整對策

1. **修正上游缺陷**：補丁 0001。它消除了絕大多數分歧，也修好了使用者看得見的「行被黏起來」。
2. **resize 後立刻送檢查點**：daemon 每次 resize 都立刻送出網格雜湊；GUI 比對不符就請求快照，一個來回就修好。這一層攔住第 6 節的剩餘情況和 GUI 端 pin 造成的差異。
3. **測試**：
   - `reflow_keeps_line_end_of_blank_continuation`：缺陷本身，同時確認補丁有套上；
   - `regression_bce_resize_after_snapshot`：M0 找到的反例，現在要求兩端完全一致；
   - `tracked_pins_change_reflow_and_a_snapshot_heals_it`：pin 造成的分歧，以及快照能修好它；
   - `dual_parse_stays_consistent`、`slow_client_recovers_through_snapshots`：隨機測試，統計 resize 後被修復的次數。
4. **之後可以考慮**：resize 時清掉選取範圍（不少終端都這麼做），減少 GUI 端 pin 造成的差異。

## 8. 驗證數據

| | 上游 1.0.2 | 補丁後 |
|---|---|---|
| 最小重現（第 2 節） | `NEXT` 被黏到上一行 | 正確 |
| M0 反例：原始端與還原端 | 不同（29 行 vs 30 行，游標位置不同） | 相同 |
| 寬度掃描 | 1601 / 2430 分歧 | 7 / 2430 分歧 |
| 隨機測試，正常網路 | 3,000 組、11,591 次 resize，4 次分歧（每 2,898 次 1 次） | 8 × 3,000 組、91,537 次 resize，5 次分歧 |
| 隨機測試，慢客戶端 | 3,000 組、3,367 次 resize，0 次 | 8 × 3,000 組、90,984 次 resize，6 次分歧 |
| 隨機測試，沒有 resize 的分歧 | 0 | 0（補丁 0002 之前，慢客戶端約每 4 輪失敗 1 次，見第 10 節） |

隨機測試每次的種子不同，所以兩欄的 resize 次數不一樣。補丁後的分歧全部被 resize 後的檢查點偵測、由快照修好。

## 9. 升級 libghostty 時

- `bootstrap.sh` 套用補丁時用 `--forward`。如果上游已經改了這段程式碼，補丁會套不上，`bootstrap.sh` 會直接停下來，不會靜靜地編出沒修正的版本。
- 如果上游已經修了：刪掉補丁檔，確認 `reflow_keeps_line_end_of_blank_continuation` 仍然通過。
- 如果上游沒修、但程式碼改了：照第 4 節的邏輯重寫補丁。
- 不論哪種情況，resize 後的檢查點都不要拿掉（第 6 節）。

---

# 補丁 0002：清掉上一列的佔位格時沒有標成髒行

`src/terminal/Terminal.zig` 第 2339、2364 行附近，`scripts/patches/0002-mark-previous-row-dirty-when-clearing-spacer-head.diff`。

## 10.1 現象

0001 修好之後，慢客戶端的隨機測試大約每 4 輪（每輪 3,000 組）失敗 1 次，而且**沒有 resize**。

差異只有一格：第 1 列最後一格。
- daemon 那份：「寬字元換行佔位格」（spacer head）；
- 從快照還原的那份：一般空白格。

兩邊文字完全一樣。最小輸入單獨重播 5,000 次都不會失敗，必須在中間插一次檢查點才會出現。

## 10.2 重現

```
\e[7m                 反白
149 個 ASCII 字       第 0 列寫滿，第 1 列寫到第 69 欄
6 個中文字            第 6 個在第 79 欄放不下 → 第 1 列行尾留下佔位格，字換到第 2 列
（算一次雜湊）         RenderState 更新，記下第 1 列
\r_                   回到第 2 列開頭，用 _ 蓋掉那個中文字
```

| | 終端本身的第 1 列第 79 格 | RenderState 看到的 |
|---|---|---|
| 中間算過一次雜湊 | 一般空白格 | **佔位格（舊值）** |
| 中間沒算過 | 一般空白格 | 一般空白格 |

同樣的位元組，雜湊結果卻取決於中間有沒有算過一次雜湊。

測試：`hash_does_not_depend_on_when_it_was_computed`。

## 10.3 根因

`Terminal.writeCell` 用新字元蓋掉寬字元時，會清掉它的尾格。如果這個寬字元是從上一列換行過來的，還會把**上一列**行尾的佔位格改回一般格：

```zig
const head_cell = self.screens.active.cursorCellEndOfPrev();
if (head_cell.wide == .spacer_head) head_cell.wide = .narrow;
```

這裡只改了格子，沒有把上一列標成髒行。游標所在的這一列會因為寫入而變髒，上一列不會。

RenderState 只重讀髒行，所以如果它在覆寫之前已經更新過，就會一直留著上一列的舊佔位格。

視覺上看不出差別：佔位格和一般空白格畫出來一樣。Ghostty 本體的渲染器大概因此沒人注意到。但 Plume 的檢查點雜湊會算進這個欄位，於是誤報分歧。

## 10.4 修法

兩處都一樣，改完格子後把上一列標成髒行：

```diff
                     const head_cell = self.screens.active.cursorCellEndOfPrev();
-                    if (head_cell.wide == .spacer_head) head_cell.wide = .narrow;
+                    if (head_cell.wide == .spacer_head) {
+                        head_cell.wide = .narrow;
+                        // The head is on the previous row, which nothing
+                        // else marks dirty: mark it so render state sees it.
+                        self.screens.active.cursor.page_pin.up(1).?.markDirty();
+                    }
```

`cursorCellEndOfPrev` 自己就是用 `cursor.page_pin.up(1).?` 找到上一列的，所以這裡同樣的呼叫一定成功。`Pin.markDirty` 只是設定該列的 dirty 旗標。

影響範圍：只是多標一列髒行，下一次 RenderState 更新時多重讀這一列。內容與行為都不變。

## 10.5 給 Plume 的教訓

RenderState 是增量更新的，它的正確性取決於 libghostty 有沒有把每個被改到的列都標成髒行。只要上游漏標一處，以 RenderState 算出的雜湊就會偏離終端的真實內容。

這類漏標正是檢查點能抓到的東西：它比對的是兩邊的 RenderState。daemon 和 GUI 各自增量更新，更新時機又不同，漏標就會變成雜湊不符。發生時，客戶端會請求快照，一個來回就修好。所以就算還有沒發現的漏標，也不會讓畫面長期錯下去。

M0 的隨機測試會把這種情況當成失敗（沒有 resize 卻分歧），所以新的漏標一出現就會被發現。
