# 繁體中文（台灣）：介面文字的原文。鍵用英文小寫加連字號，依畫面分段。

## 命令面板
group-terminal = 終端
group-agent = 代理
group-layout = 佈局
group-edit = 編輯
group-light = 光線
group-plume = Plume
cmd-new-pane = 新增終端
cmd-show-changes = 變更
cmd-show-handoffs = 交接
cmd-close-pane = 關閉終端
close-anyway = 關閉
close-agent-busy = { $agent } 還在做事，要關掉它嗎？
close-agent-busy-detail = 關掉終端會讓它停下來，做到一半的事不會繼續。
close-agent-idle = 要結束和 { $agent } 的這段對話嗎？
close-agent-idle-detail = 關掉終端會結束它。
close-program = { $program } 還在跑，要關掉它嗎？
close-program-detail = 關掉終端會結束它。
close-tab-ask = 要關掉這個分頁嗎？裡面有 { $n } 個終端還在跑
close-tab-detail = 關掉會結束裡面的代理和程式。
quit-agents = 還有 { $n } 個代理在做事，要結束 Plume 嗎？
quit-agents-detail = 它們會在背景繼續，但結束之後有人等你時不會通知你。收起 Plume 就還會通知。
quit-local = 要結束 Plume 和裡面的 { $n } 個程式嗎？
quit-local-detail = 終端現在跑在 Plume 裡，結束 Plume 它們也會結束。
quit-now = 結束 Plume
quit-put-away = 收起 Plume
restart-ask = 要重新啟動 plumed 嗎？
update-ask = 要換成新版的 plumed 嗎？
update-ask-local = 現在有 { $n } 個終端跑在 Plume 裡，換過去就會關掉，裡面在跑的東西會停下來。plumed 裡的不受影響。
restart-ask-old = 這個 plumed 太舊，不能直接換成新版，只能重新啟動。
restart-ask-none = 終端和畫面都會留著。
restart-ask-running = { $n } 個終端裡在跑的東西會停下來。終端和畫面會留著，代理的對話接得回來，其他程式要重新執行。
restart-ask-unknown = 裡面在跑的程式會停下來，變成待續。終端和畫面會留著。
cmd-next-pane = 下一個終端
cmd-prev-pane = 上一個終端
cmd-handoff = 交接…
cmd-review = 交給另一個代理審閱
cmd-parallel = 並行執行…
cmd-broadcast = 廣播…
cmd-continue-last = 接著做最近的對話
cmd-go-to-request = 前往等你的終端
layout-solo = 單欄
cmd-copy = 複製
cmd-paste = 貼上
cmd-select-all = 全選
cmd-find = 搜尋
cmd-find-next = 下一個結果
cmd-find-previous = 上一個結果
cmd-clear-scrollback = 清除回滾
cmd-scroll-top = 捲到最上面
cmd-scroll-bottom = 捲到最下面
cmd-scroll-page-up = 往上一頁
cmd-scroll-page-down = 往下一頁
cmd-previous-prompt = 上一個命令
cmd-next-prompt = 下一個命令
cmd-font-bigger = 字大一點
cmd-font-smaller = 字小一點
cmd-font-reset = 原本的字級
menu-open-link = 打開連結
menu-copy-link = 複製連結
light-night = 夜
light-day = 白天
cmd-licenses = 第三方授權
cmd-settings = 設定…
cmd-welcome = 開始使用（引導）
cmd-quit = 結束 Plume
palette-hint = 輸入命令：網格、新增終端、夜…
palette-none = 沒有符合的命令
palette-keys = ↑↓ 選擇 · Enter 執行 · Esc 關閉

## 主視窗
terminal = 終端
workspace = 工作區
list-sep = 、
err-no-daemon = 沒有連上 plumed
err-own-path = 找不到 plume 自己的路徑：{ $e }
err-open-terminal = 無法開終端：{ $e }
hooks-codex-trust = { $m }。下次啟動 Codex 時它會問要不要信任這些 hook：選信任
use-this-folder = 用這個資料夾
err-save-light = 光線沒有記進設定檔：{ $e }
restarting-daemon = 正在重新啟動 plumed…
updating-daemon = 正在把 plumed 換成新版…
daemon-updated = plumed 換成新版了，{ $n } 個終端都接回來了
err-update-daemon = plumed 沒有換成新版，終端照舊。原因在 plumed.log
err-old-daemon-alive = 舊的 plumed（pid { $pid }）沒有結束
reconnected = 重新連上 plumed，接回 { $n } 個終端（plumed pid { $pid }）
config-warning = 設定：{ $w }
config-warnings = 設定有 { $n } 個問題，第一個：{ $w }
new-agent = 新的 { $agent }
not-to-self = （不送給自己）
broadcast-none = 廣播沒有送出：沒有會收到的代理
broadcast-sent = 廣播送給 { $to }
broadcast-skipped = （{ $n } 個沒送）
recipient-session = 終端 { $id } · { $agent }
handoff-duplicate-kept = 已經有同樣的交接 { $label }（{ $state }），沒有開新的
handoff-duplicate = 已經有同樣的交接 { $label }（{ $state }）
run-adopted = { $run }：採用了 { $lane } 的變更
run-undone = { $run }：復原了，工作目錄回到採用之前
prompt-still-there = 送了按鍵，但對話框還在：到終端裡看看
reason-permission = 要你批准
reason-permission-long = 要你允許一個操作
reason-question = 有問題要問你
reason-login = 要你登入
prompt-go = 前往
prompt-deny = 拒絕
prompt-allow = 允許
state-needs-you = 等你
state-running = 執行中
state-done = 做完
state-idle = 空閒
state-errored = 出錯
state-pending = 待續
state-exited = 已結束
state-exited-code = 已結束 { $code }
running-count = { $n } 執行中
hint-resume = {" "}· Enter 接回 { $name }
hint-restart = {" "}· Enter 重新開始
meta-resume = Enter 接回 { $name } 的會話
plan-progress = 計劃 { $done } / { $total }
meta-plan = 計劃 { $plan }
meta-tests = 測試 { $tests }
meta-failures = 連續 { $n } 次失敗
activity-ago = { $act }（{ $min } 分鐘前）
inspector-changes-need-daemon = 變更需要 plumed：在 GUI 程序裡跑的終端不追蹤 git 工作目錄。
tab-changes = 變更
tab-handoffs = 交接
tab-start = 開始
status-daemon-unreachable = 連不上 plumed（{ $e }）
status-daemon-reconnecting = plumed 連線中斷，重新連線中…
status-daemon-old = 背景的 plumed 是更新前的舊版。換成新版，就接得回裡面的終端
status-daemon-version = 背景的 plumed 還是 { $version } 版。換成新版時，在跑的程式不會停
past-title = 之前做的
past-stopped = 停在這裡
past-continue = 接著做
past-yesterday = 昨天 { $time }
past-line-today = 接著做下去
past-line-yesterday = 接著昨天做下去
past-line-earlier = 接著上次做下去
past-forget = 不再列出來
past-none = 還沒有可以接著做的對話
strip-retry = 再試一次
strip-restart = 重新啟動
strip-update = 換成新版
status-local-only = 終端跑在 Plume 裡，關掉就結束 · 沒有連上 plumed（{ $why }）

## 設定檔
cfg-no-home = 找不到家目錄，使用預設設定
cfg-unreadable = { $path }：讀不到（{ $e }），使用預設設定
cfg-bad-toml = TOML 格式錯誤，使用預設設定：{ $e }
cfg-unknown-section = 不認得的區段 [{ $section }]
cfg-not-a-section = [{ $section }] 應該是一個區段
cfg-wrong-type = { $key } 的型別不對，沿用預設值
cfg-out-of-range = { $key } = { $v } 超出範圍 { $min }–{ $max }，沿用預設值
cfg-no-such-value = { $key } = "{ $v }" 不存在（可用：{ $choices }）
cfg-unknown-key = 不認得的設定 { $key }
cfg-edit-bad-toml = 設定檔不是合法的 TOML，沒有改動它：{ $e }
cfg-edit-not-section = 設定檔裡的 { $section } 不是一個區段，沒有改動它
cfg-cant-create = 無法建立 { $path }：{ $e }
cfg-cant-write = 無法寫入 { $path }：{ $e }
cfg-cant-read = 讀不到 { $path }：{ $e }
cfg-imported-no-colors = terminal.theme = "imported" 但沒有 [colors]，改用跟著光線
cfg-bad-color = { $key } = "{ $v }" 不是顏色（要寫成 #rrggbb）

## 啟動
err-own-path-short = 找不到 plume 自己的路徑
err-not-found = 找不到 { $path }
keys-unknown-action = [keys] "{ $keys }"：不認得的動作 { $action }
keys-bad-keys = [keys] "{ $keys }"：按鍵寫法不對（{ $e }）

## 設定
err-own-path-or-home = 找不到 plume 自己的路徑或家目錄
err-no-config-path = 找不到設定檔的位置
cli-linked = 已連結到 { $path }：其他終端機也能用 plume
config-opened = 在文字編輯器裡打開了設定檔；存檔後一秒內套用
err-cant-open = 打不開 { $path }
agent-missing = 沒有找到 { $cmd }。安裝：
copy = 複製
agent-known = 已認得
agent-hooks-elsewhere = hook 指向另一個 plume（搬過家或換成了 App）
update = 更新
agent-unknown = 還沒認得：Plume 看不到它在等你、做完了
agent-integrate = 讓 Plume 認得它
cli-everywhere = 其他終端機也能用 plume（{ $path }）
cli-other = PATH 裡的 plume 是另一個（{ $path }）；Plume 的終端裡用的是這一個
cli-only-inside = Plume 的終端裡可以用 plume；其他終端機還找不到它。連結到 { $path } 就能用
cli-link = 連結
cli-manual = 其他終端機還找不到 plume。在終端機裡跑（要輸入密碼）：
light-auto = 自動
off = 關
theme-follow = 跟著光線
theme-light = 淺色
theme-afternoon = 午後
theme-dark = 深色
checking = 檢查中…
settings-title = 設定
settings-subtitle = 改了立即套用，也寫進設定檔
row-language = 語言
language-system = 跟著系統
row-light = 介面光線
row-terminal-theme = 終端配色
row-font-size = 字級
row-sound = 聲音
sound-note = 等你時輕叩，交接做完時合上；每 10 秒最多兩聲
section-agents-note = 認得之後，代理等你、做完、出錯時 Plume 立即知道（在它的設定檔加上 hook）
open = 打開
done = 完成
hooks-added = 已在 { $path } 加入 { $n } 個 hook
err-not-found-e = 找不到 { $path }：{ $e }
theme-imported = 匯入的

## 開始使用
duration-s = { $s } 秒
duration-ms = { $m } 分 { $s } 秒
not-found = 沒有找到
welcome-integrate = 認得它
welcome-step-agents = 讓 Plume 認得你的代理
welcome-agents-why = 認得之後，代理等你、做完、出錯時 Plume 立即知道。
welcome-step-project = 選一個專案
welcome-change-folder = 換一個…
welcome-git = git 倉庫：交接會帶上代理改了什麼。
welcome-not-git = 不是 git 倉庫：也能交接，但不會帶上變更。建議選一個倉庫。
welcome-two-same = 兩個 { $agent }
welcome-two = { $a } 與 { $b }
welcome-two-agents = 兩個代理
welcome-step-open = 並排打開兩個代理
welcome-both-running = 兩個代理都在跑。
welcome-open-how = 在這個專案開{ $names }，各在一個終端裡：一個寫，一個審閱。
welcome-open = 並排打開
welcome-step-handoff = 第一次交接
welcome-handoff-done = 交接做完了，審閱結果已經貼回第一個代理。
welcome-handoff-how = 請第一個代理做一件小事，例如「在 README 加一段安裝說明」。做完後交給另一個代理審閱：
welcome-own-handoff-keys = 自己寫交接單：{ $keys }，或命令面板的「交接…」。
welcome-own-handoff = 自己寫交接單：命令面板的「交接…」。
welcome-finished = 完成了，用了 { $time }
welcome-next = 之後：⌘K 是所有命令；並行執行讓幾個代理各做一次再比較；⌘, 是設定。
welcome-close = 關掉引導
welcome-subtitle = 跑起兩個代理、完成第一次交接，大約 5 分鐘。
welcome-skip = 略過引導

## 交接
review-task = 審閱這個工作目錄相對基準提交的變更
review-accept = 列出錯誤、遺漏的測試與風險，各附檔案與行號；沒有問題就說沒有
hint-task-parallel = 要每個代理做什麼
hint-task = 要接手者做什麼
hint-accept = 怎樣算做完（可以不寫）
err-pick-agent = 至少選一個代理
err-agent-missing = 這台電腦上找不到 { $agent }：裝好再選它，或換一個
err-needs-daemon = 終端現在跑在 Plume 裡，沒有 plumed，不能交接、並行執行或廣播
agent-not-installed = { $agent }（沒裝）
err-need-task = 要寫任務
diff-none = 不帶變更
diff-files = 檔案清單
diff-full = 完整 diff
summary-include = 帶上最後的回覆
summary-skip = 不帶
perm-read-only = 唯讀
perm-write-files = 可以修改檔案
perm-write = 可以修改
perm-line-write = 需要允許的事，它照自己的設定問你
perm-line-open = 只在交接裡寫明不要改檔案；那個終端自己的權限不變
perm-line-codex = 在唯讀沙盒裡啟動，改不了檔案
perm-line-claude = 啟動時關掉編輯工具；執行命令仍然會先問你
row-start = 起點
start-as-is = 現在的樣子（含沒提交的變更）
start-committed = 上一次提交
note-parallel = 各自一個 worktree；做完在右邊的「交接」比較、採用
note-handoff = 接手者空下來時才送；做完時它的回覆寫回交接單
previewing = 預覽中…
preview = 預覽全文
cancel = 取消
opening-worktrees = 開 worktree 中…
sending = 送出中…
start = 開始
send = 送出
retry = 重試
adopt = 採用
adopt-confirm = 把 { $stat } 套到 { $root }，不會提交；清掉 worktree 之前都可以復原。
adopt-undo = 復原採用
title-parallel = 並行執行
title-handoff = 交接單
subtitle-parallel = 同一個任務交給幾個代理，做完比較
subtitle-handoff = 交給另一個代理，不用複製貼上
row-from = 從
row-agents = 代理
row-to = 交給
row-task = 任務
row-accept = 驗收
row-include = 帶上
row-permission = 權限
route-from-agent = 終端 { $id } 的 { $agent }
route-terminal = 終端 { $id }
party-at = { $who }（{ $place }）
route-new-in = 新的 { $agent }（終端 { $id }）
run-cleaned = 已清掉
run-adopted-lane = 採用了 { $lane }
run-active = 進行中
run-pick-one = 做完了，選一個採用
lane-tests = 測試 { $passed }/{ $total }
lane-no-changes = 沒有變更
lane-changes-unknown = 變更不明
lane-working = 還在做
run-meta = { $from } · 基準 { $base }
run-branch = （{ $branch }）
clean-warning = 還沒採用任何一個：清掉會丟掉每個 lane 的變更與分支。
clean-confirm = 確定清掉
clean-keep = 算了
clean-worktrees = 清掉 worktree
run-note = 注意：{ $note }
attempt = 第 { $n } 次
handoff-new = 新的交接
handoffs-empty-long = 把一段工作交給另一個代理時，交接單會放在這裡：排隊、進行、做完時它的回覆。

## 廣播
tutti-all-agents = 所有代理
tutti-hint = 要對每個代理說的話
tutti-need-text = 要寫內容
tutti-no-recipients = 沒有會收到的代理
tutti-finding = 找收件者…
tutti-here = 這個專案
tutti-everywhere = 所有專案
tutti-no-others-here = 這個專案沒有其他開著代理的終端
tutti-no-others = 沒有其他開著代理的終端
tutti-will-receive = 會收到
tutti-skip-why = 不送：{ $why }
tutti-skip = 不送
tutti-note = 貼進每個代理的輸入框並按 Enter；記進審計日誌
tutti-send-to = 送給 { $n } 個
tutti-title = 廣播
tutti-subtitle = 同一句話告訴幾個代理
row-message = 內容
row-recipients = 收件

## 變更
changes-error = 讀不到變更：{ $e }
changes-not-git = 這個終端不在 git 倉庫裡。在倉庫裡工作時，相對 HEAD 的變更會在這裡依檔案列出。
changes-detached = 分離 { $sha }
changes-no-commits = 還沒有提交
files-count = { $n } 個檔案
diff-back = 所有檔案
changes-none = 相對 HEAD 沒有變更。
binary = 二進位
diff-error = 讀不到 diff：{ $e }
diff-binary = 二進位檔案，不顯示內容。
diff-no-difference = 相對 HEAD 沒有差異。
diff-truncated = 太長，只列出前 { $n } 行。

## 連線
daemon-no-answer = plumed 沒有回應
daemon-unexpected = 意外的回覆：{ $reply }
daemon-write-failed = 寫入 plumed 失敗
ipc-mismatch-pid = { $message }。在跑的 plumed 是別的版本（通常是更新前的舊版）。執行 plume daemon upgrade 換成這一版，在跑的程式不會停；太舊的換不了，就結束它再試：kill { $pid }（在跑的程式會變成「待續」）
ipc-mismatch = { $message }。在跑的 plumed 是別的版本（通常是更新前的舊版）。執行 plume daemon upgrade 換成這一版，在跑的程式不會停
ipc-cant-connect = 無法連上 plumed（{ $path }）
ipc-bad-hello = 握手時收到意外的回覆：{ $reply }
ipc-cant-open = 無法開啟 { $path }
ipc-cant-start = 無法啟動 { $path }
ipc-start-timeout = plumed 啟動後 5 秒內沒有回應
ipc-bad-message = plumed 送來無法解析的控制訊息
ipc-read-failed = 讀取 plumed 失敗
ipc-closed = plumed 關閉了連線
ipc-cant-create = 無法建立 { $path }

## 命令列
colon = ：
cli-no-command-near = plume：沒有 { $cmd } 這個命令；是要 plume { $near } 嗎？（plume help 列出所有命令）
cli-no-command = plume：沒有 { $cmd } 這個命令（plume help 列出所有命令）
cli-windows-daemon = Windows 版的 plumed 在 M2-07
cli-usage = { $msg }（加 --help 看用法）
cli-needs-value = { $flag } 需要一個值
cli-unknown-option = 不認得的選項 { $flag }
cli-daemon-usage = 用法：plume daemon [upgrade]
cli-cant-upgrade = plumed 沒有換成這一版，在跑的程式照舊
cli-need-id = 需要會話 ID
cli-id-number = 會話 ID 要是數字：{ $id }
cli-no-daemon = plumed 沒有在跑
cli-no-session = 沒有會話 { $id }
cli-bad-size = --size 要像 120x40：{ $v }
cli-nothing-to-send = 沒有要送的內容
cli-not-running = 會話 { $id } 沒有程式在跑（{ $state }；plume resume { $id } 重新開始）
cli-no-screen = 5 秒內沒有收到畫面
cli-bad-timeout = --timeout 要是秒數：{ $v }
cli-exited-without-text = 程式結束了（{ $code }），畫面上沒有出現「{ $text }」
cli-timeout-text = 逾時，畫面上沒有出現「{ $text }」
cli-session-closed = 會話被關閉了
cli-bad-until = --until 要是 idle、working、blocked、done、errored：{ $v }
cli-timeout-agent = 逾時，代理還是 { $state }
cli-exited-before = 程式結束了，代理沒有進入 { $until }
cli-timeout-running = 逾時，程式還在跑
cli-need-own = 需要{ $what }（不在 Plume 的終端裡）
cli-what-id = 會話 ID
cli-what-from-id = 交出者的會話 ID
cli-what-source-id = 來源終端的會話 ID
cli-bad-value = { $flag } 的值不對：{ $v }
cli-not-git = 終端 { $id } 不在 git 倉庫裡
binary-file = 二進位檔案
cli-need-to = 要指名接手者：--to <會話 ID>，或 --to claude|codex 開新的代理
cli-one-stdin = 只有一個選項可以從標準輸入讀
cli-need-task = 要寫任務：--task TEXT
cli-bad-diff = --diff 要是 none、files、full：{ $v }
cli-handoff-duplicate = 已經有同樣的交接 { $label }（{ $state }；同一個終端、同一個基準提交），沒有開新的
cli-handoff-waiting = { $label } { $state }{ $dup }，等它做完…
cli-waiting-existing = （已經有同樣的交接，等那一張）
cli-to-terminal = 交給終端 { $id }
cli-to-agent-in = 交給 { $agent }（終端 { $id }）
cli-to-new = 交給新的 { $agent }
cli-timeout-handoff = 逾時，{ $label } 還在{ $state }
cli-no-reply = （接手者沒有留下回覆）
cli-need-handoff = 要指名交接，例如 h-3（plume handoffs 的 ID 欄）
cli-bad-handoff = { $v } 不是交接編號：交接編號長得像 h-3
cli-handoff-duplicate-resend = 已經有同樣的交接 { $label }（{ $state }），沒有再送
cli-task-twice = 任務給了兩次：--task { $a } 與 { $b }
cli-need-parallel-task = 要寫任務：plume parallel "實作分頁 API" --agents claude,codex
cli-waiting-all = 等每個代理做完…
cli-run-started = { $run } 開始：{ $task }
cli-timeout-run =
    逾時，{ $run } 還沒全部做完
    { $compare }
cli-adopt-hint = 採用其中一個：plume parallel adopt { $run } <編號或代理>
cli-run-none-done = { $run } 沒有一個代理做完
cli-bad-run = { $v } 不是並行執行的編號：長得像 p-3
cli-no-run = 沒有並行執行 p-{ $id }
cli-adopted = { $run }：採用 { $lane }，它的變更已經套到 { $root }（還沒提交）
cli-clean-hint = 不要了的 worktree 與分支：plume parallel clean { $run }
cli-cleaned = { $run }：worktree 與分支已經清掉
cli-need-broadcast = 要寫廣播的內容：plume broadcast "等 main rebase 完再繼續"
cli-bad-to = --to 要是會話 ID，用逗號分開：{ $v }
cli-send = 送
cli-would-send = 會送給 { $n } 個終端：
cli-no-targets = 沒有可以送的終端（其他專案的要加 --all）
cli-confirm-recipients =
    廣播要先確認收件者：
    { $list }
    確認後加 --yes
cli-broadcast-to = 廣播給 { $n } 個終端：
cli-send-prompt =
    「{ $text }」
    送出？[y/N]{" "}
cli-not-sent = 沒有送
cli-sent = 送給了 { $n } 個終端（{ $list }）
cli-skipped = { $id } 沒送：{ $why }
cli-need-request = 要指名一個請求，例如 q-3（plume ls 的 AGENT 欄）
cli-bad-request = { $v } 不是請求編號：請求編號長得像 q-3
cli-prompt-still-there = 送出了按鍵，但對話框還在：到終端 { $id } 看看
cli-no-home = 沒有 HOME
cli-integrate-status =
    { $name }：{ $n ->
        [0] 沒有裝 Plume 的 hook
       *[other] 裝了 { $n } 個 Plume 的 hook
    }（{ $path }）；技能文件{ $skill ->
        [yes] 在
       *[no] 不在
    }
cli-uninstalled =
    { $dry ->
        [yes] （試跑）會
       *[no] {""}
    }從 { $path } 拿掉 { $n } 個 Plume 的 hook
cli-backup = （原檔備份在 { $path }）
cli-skill-removed =
    { $dry ->
        [yes] （試跑）會
       *[no] {""}
    }刪掉技能文件 { $path }
cli-dry-run = （試跑：沒有寫入任何檔案）{ $path } 會變成：
cli-skill-file = 技能文件：{ $path }
cli-claude-restart = 重新開始 claude 後生效。在 Plume 以外的終端裡，這些 hook 什麼都不做。
cli-codex-trust =
    Codex 只執行信任過的 hook：下次啟動 Codex 時選「Trust all and continue」（或在 Codex 裡輸入 /hooks），信任這 { $n } 個 hook。
    不在 Plume 裡的 Codex 也會跑這些 hook（Codex 在共用的背景服務裡跑 hook），plume 找不到它的終端就什麼都不記。
cli-uninstall-hint = 拿掉：plume integrate { $agent } --uninstall

## plumed
agent = 代理
d-already-running = plumed 已經在跑（{ $path }）
d-no-request = 沒有等你的請求 { $request }（可能已經回答了）
d-not-permission =
    { $request } 不是權限請求（是{ $kind ->
        [question] 問題
        [login] 登入
       *[other] 別的
    }）：到終端 { $id } 裡回答
d-terminal-silent = 終端 { $id } 沒有回應
d-no-dialog = 終端 { $id } 的畫面上沒有看到 { $agent } 的權限對話框，沒有送出按鍵：到終端裡回答
d-other-dialog = 終端 { $id } 的對話框問的不是這個請求（{ $agent } 可能同時有好幾個在等），沒有送出按鍵：到終端裡看清楚再回答
d-no-keys =
    { $agent } 的檢測清單沒有寫怎麼{ $allow ->
        [yes] 允許
       *[no] 拒絕
    }：到終端裡回答
d-past-gone = 這段對話接不回去了：紀錄或原來的資料夾已經不在
d-protocol = 協議版本不符：plumed 是 { $daemon }，客戶端是 { $client }
d-hello-first = 第一個呼叫必須是 hello
d-upgrade-cant-run = 跑不起來：{ $path }
d-upgrade-unsupported = { $path } 接不住現在的終端
d-upgrade-already = 已經在換了
d-bad-call = 無法解析的呼叫：{ $e }
d-hello-twice = 已經握手過了
d-already-attached = 已經接上會話 { $id }
d-not-attached = 沒有接上會話 { $id }
d-restarted = 重新開始
d-session-ended = 會話 { $id } 已經結束
d-screen-only = 畫面判定只由 plumed 自己做
d-no-reporter = 找不到上報者所在的終端
d-wrong-uid = 拒絕 uid { $uid } 的連線
d-handoff-restarted = plumed 重新啟動，交接中斷了
d-not-to-self = 不能交給自己
d-no-agent-in = 終端 { $id } 裡沒有代理：要交給新的代理，指名 claude 或 codex
d-unknown-agent = 不知道怎麼啟動 { $agent }
d-no-handoff = 沒有交接 h-{ $id }
d-not-draft = { $label } 不是草稿（失敗或取消的用重試）
d-cant-retry = { $label } { $state }，不能重試
d-receiver-gone = 接手的終端 { $id } 不在了
d-receiver-ended = 接手的終端 { $id } 已經結束
d-receiver-no-agent = 接手的終端 { $id } 裡沒有代理了
d-agent-not-started = { $agent } 沒有啟動起來：到它的終端看看（可能沒裝）
d-nothing-adopted = { $run } 還沒有採用任何一個，沒有可以復原的
d-undo-lost = 找不到採用 { $lane } 時套上去的變更，不能復原（可以用 git 自己拿掉）
d-undo-conflict = { $lane } 的變更拿不掉，什麼都沒改：採用之後又改過同一處（{ $e }）
d-receiver-stopped-err = 接手的代理停下來了：{ $e }
d-receiver-stopped-hooks = 接手的代理停下來了，但沒有回報結果（Plume 收不到它的 hook？plume integrate { $agent }）
d-receiver-stopped = 接手的代理停下來了，但沒有回報結果
d-receiver-exited = 接手的終端結束了
d-need-agents = 要指名代理（例如 claude,codex）
d-max-lanes = 一次最多 { $n } 個代理
d-unknown-cwd = 不知道終端 { $id } 在哪個目錄
d-run-not-git = { $path } 不在 git 倉庫裡：並行執行要用 worktree
d-run-no-commit = 倉庫還沒有提交：worktree 要從一個提交開出
d-branch-exists = 分支 { $branch } 已經存在
d-worktree-failed = 開不了 { $lane } 的 worktree
d-carried-note = worktree 從 { $short } 加上沒提交的變更（{ $stat }）開出
d-dirty-note = 原本的工作目錄有沒提交的變更（{ $stat }），worktree 從 { $short } 開出，不包含它們
d-run-cleaned = { $run } 的 worktree 已經清掉了
d-no-longer-git = { $path } 不再是 git 倉庫
d-no-lane = { $run } 沒有 { $lane }：用 1–{ $n } 或代理的名稱
d-already-adopted = { $run } 已經採用了 { $lane }
d-adopt-wait = { $lane } { $state }：等它結束再採用
d-worktree-gone = { $lane } 的 worktree 不在了
d-lane-no-changes = { $lane } 沒有變更
d-clean-wait = { $lane } 還{ $state }：等它結束（或取消）再清
d-clean-force = 還沒有採用任何一個：清掉會丟掉每個 lane 的變更（確定的話加 --force）
d-terminal-lane = 終端 { $id }（{ $lane }）
d-clean-busy = { $list } 裡的代理還在做事或等你回答：先讓它停下來（或關掉那個終端）再清
d-adopt-conflict =
    套不上去，什麼都沒改（原本的工作目錄改了同樣的地方？）：{ $e }
    { $lane } 的變更還在 { $path }（分支 { $branch }{ $committed ->
        [yes] { "" }
       *[no] ，還沒提交
    }），可以自己合併
d-clean-open = { $list } 還開在 worktree 裡：先關掉（⌘W 或 plume kill ID），或加 --force 照清（那些終端會停在已經不存在的資料夾）
d-clean-partial = 有些沒清掉：{ $errors }
d-tutti-too-long = 廣播最多 { $n } 個字
d-no-terminal = 沒有終端 { $id }
d-skip-pending = 待續中
d-skip-ended = 已經結束
d-skip-no-agent = 沒有代理（貼進 shell 會被當成命令執行）
d-skip-other-agent = 不是 { $agent }
d-skip-blocked = 在等你回答（貼上會回答對話框）
d-skip-typing = 你正在那裡打字（貼上會和打到一半的字黏在一起）
d-tutti-tag = Plume 廣播
store-full = 磁碟滿了：終端的回滾與交接存不下來，plumed 重啟後會少掉最近的內容
store-no-permission = 沒有權限寫入資料庫：終端的回滾與交接存不下來（{ $path }）
store-failed = 存不下來：{ $what }失敗（{ $e }）
store-open-full = 磁碟滿了，打不開資料庫：這次不會保存終端與交接（{ $path }）
store-open-no-permission = 沒有權限開啟資料庫：這次不會保存終端與交接（{ $path }）
store-open-failed = 打不開資料庫：這次不會保存終端與交接（{ $e }）
store-newer = 資料庫版本 { $version } 比這個 Plume（{ $schema }）新：請更新 Plume

## 交接單（給代理）
hs-draft = 草稿
hs-queued = 排隊中
hold-busy = 接手的代理還在忙，忙完就送
hold-blocked = 接手的代理在等你回答，答完就送
hold-typing = 你在接手的終端打到一半，送出或清掉那些字就送
hold-earlier = 接手的代理還有前一張交接沒做完，做完就送
hs-sent = 已送出
hs-running = 進行中
hs-done = 完成
hs-failed = 失敗
hs-cancelled = 已取消
h-refused = 交接{ $state }，不能{ $action }
h-act-send = 送出
h-act-cancel = 取消
h-err-errored = 接手的代理出錯了
h-err-interrupted = 接手的代理被中斷了
h-err-exited = 接手的代理結束了
p-head-lane = [Plume 並行執行 { $run } · { $label }] { $who } 把一段工作交給你，在你自己的 worktree 裡做。
p-head-lanes = [Plume 並行執行 { $run } · { $label }] { $who } 把同一個任務也交給了 { $others }，各自在自己的 worktree 裡做；做完後使用者會比較結果，採用其中一個。
p-head = [Plume 交接 { $label }] { $who } 把一段工作交給你。
p-task = 任務
p-accept = 驗收條件
p-folder = 工作目錄
p-lane-branch = 分支 { $branch }，從提交 { $head } 開出，只給你用。不要切換分支、不要 push；可以提交也可以不提交（比較時看的是相對 { $head } 的所有變更）。
p-branch = 分支 { $branch }，基準提交 { $head }（`git diff { $head }` 是完整的變更）
p-detached = 分離的 HEAD，基準提交 { $head }（`git diff { $head }` 是完整的變更）
p-no-changes = 變更：沒有（工作目錄和基準提交相同）
p-changes = 變更：{ $stat }
p-more-files = …還有 { $n } 個檔案
p-not-git = { $path }（不是 git 倉庫）
p-last-reply = 交出者最後的回覆
p-output = 終端輸出
p-notes = 筆記
p-diff = 完整的 diff
p-diff-failed = （拿不到完整的 diff：{ $e }。請在資料夾裡用 git diff 看。）
p-diff-truncated = （只列出前 { $n } 行，共 { $total } 行；其餘用 git diff 看）
p-permission = 權限
p-read-only = 唯讀：只閱讀檔案、執行不會改變檔案的命令；不要修改、建立或刪除檔案。
p-write = 可以修改這個工作目錄裡的檔案。
p-summarize = 完成時用幾句話總結結果；這段總結會寫回交接單。
duration-hm = { $h } 小時 { $m } 分
run-base = 基準 { $base }
col-agent = 代理
col-state = 狀態
col-tests = 測試
col-changes = 變更
col-time = 用時
p-file = { $status } { $name }（{ $counts }）

## 代理狀態
a-new-prompt = 收到新指示
a-subagent-type = 派出子代理（{ $kind }）
a-subagent = 派出子代理
a-subagent-what = 派出子代理：{ $what }
a-compact = 整理上下文
a-denied = 拒絕了，等你的新指示
a-interrupted = 中斷了，等你的新指示
a-running = 正在執行 { $what }
a-running-command = 正在執行命令
a-editing = 正在編輯 { $what }
a-writing = 正在寫 { $what }
a-patching = 正在修改檔案
a-reading = 正在讀 { $what }
a-searching = 正在搜尋 { $what }
a-finding = 正在找檔案 { $what }
a-web-fetch = 正在讀網頁
a-web-search = 正在搜尋網路 { $what }
a-plan = 更新計劃
a-using = 正在使用 { $what }
a-approve-plan = 批准計劃
a-tool = 工具

## 通知
n-agent = 代理
n-exited-working = { $agent } 在工作中結束了
n-question = { $agent } 有問題要問你
n-login = { $agent } 要你登入
n-permission = { $agent } 要你允許
n-done = { $agent } 完成了
n-errored-detail = { $agent } 出錯了：{ $detail }
n-errored = { $agent } 出錯了
n-many = { $n } 個終端有新狀態

## git
g-added = 新增
g-modified = 修改
g-deleted = 刪除
g-renamed = 改名
g-copied = 複製
g-type-changed = 類型改變
g-untracked = 未追蹤
g-conflicted = 衝突
g-not-installed = 找不到 git（要先安裝 git）
g-cant-run = 無法執行 git：{ $e }
g-failed = git 失敗（{ $code }）：{ $e }
g-not-worktree = { $path } 不是工作目錄

## 終端
paste-confirm = 這段文字含換行，貼上後可能直接執行。4 秒內再按一次 ⌘V 確認。
find-hint = 搜尋（含捲動紀錄）
find-older = 往上找（Enter）
find-newer = 往下找（⇧Enter）
find-close = 關閉（Esc）
scrolled-below = 底下還有 { $n } 行
find-none = 沒有符合
find-count = { $n } 個

## 設定視窗
set-general = 一般
set-appearance = 外觀
set-terminal = 終端
set-agents = 代理
set-notifications = 通知
set-handoffs = 交接
set-remote = 遠端
set-keyboard = 鍵盤
set-advanced = 進階
settings-search = 搜尋設定
settings-no-match = 沒有符合「{ $query }」的設定
language-note = 「跟著系統」看 macOS 的偏好語言；命令列看終端機的 LANG
row-cli = 命令列工具
row-privacy = 隱私
privacy-note = Plume 不收集、也不傳送任何資料；終端、交接與設定都只在這台電腦上
light-note = 自動：跟著系統的深淺色
row-motion = 動態
motion-note = 只有淡入和很小的位移；夜裡、或系統設定了「減少動態效果」時不動
row-font-family = 字體
font-family-note = 按 Enter 套用；缺字時找 Nerd Font 與中日文字體
row-line-height = 行高
row-ligatures = 連字
row-scrollback = 回滾行數
scrollback-note = 之後打開的終端用新的行數
row-system-notifications = 系統通知
notifications-note = 代理等你、做完、出錯時送通知；橫幅、聲音與專注模式在系統設定裡調整
open-system-settings = 打開系統設定
err-cant-open-system-settings = 打不開系統設定
row-handoff-defaults = 權限與變更
handoff-defaults-note = 每張交接單上選：預設唯讀、帶上檔案清單；要讓對方改檔案時選「可以改」
row-handoff-language = 交接單的語言
handoff-language-note = 跟著介面語言（交給代理的整段文字也是）
row-worktrees = 工作樹
worktrees-note = 並行執行時每個代理一個 git worktree，放在專案的 .plume/worktrees；在「交接」裡按「清掉 worktree」才會拿掉
row-remote = 遠端機器
remote-note = 1.0 加入：用你的 ~/.ssh/config 連到另一台機器上的 Plume，終端與代理跟本機一樣管理
row-keys-edit = 改快捷鍵
keys-note = 在設定檔的 [keys] 改：例如 "cmd-shift-c" = "terminal::Copy"；空字串取消
keys-in-terminal = 終端裡
keys-in-sheet = 交接單與面板裡
keys-focus-left = 焦點往左
keys-focus-right = 焦點往右
keys-focus-up = 焦點往上
keys-focus-down = 焦點往下
keys-palette = 命令面板
keys-cycle-light = 換光線
keys-sheet-send = 送出
keys-sheet-dismiss = 關閉
row-config-file = 設定檔
row-log = 記錄檔
row-log-note = 當掉、出錯的原因在這裡：plumed.log 與 plume.log
show-in-finder = 在 Finder 顯示
row-daemon = plumed
daemon-running = 執行中（pid { $pid }，{ $socket }）；終端在它那裡，關掉視窗也不會停
daemon-none = 沒有連上 plumed：終端跑在這個視窗裡，關掉就結束
row-version = 版本

## 歡迎設定
cmd-onboarding = 歡迎設定…
onb-step-welcome = 歡迎
onb-step-import = 帶上你的終端設定
onb-step-agents = 認得你的代理
onb-step-cli = 命令列
onb-step-notify = 通知
onb-step-workspace = 第一個工作區
onb-welcome-lead = Plume 是給程式代理用的終端：代理等你時你會知道，一段工作可以交給另一個代理。先花一分鐘把它調成你習慣的樣子。
onb-light-note = 介面跟著換，這就是預覽。之後在設定 → 外觀也能改。
onb-import-lead = 從你現在用的終端帶過來字體、行高與配色。逐項打勾，看右邊的預覽，滿意再套用。
onb-import-none = 沒有找到 Ghostty、kitty、Alacritty、iTerm2 或 WezTerm 的設定。之後在設定 → 終端也能改字體與配色。
onb-tool-starship = 你用 starship：Powerline 與 Nerd Font 的符號 Plume 會自己畫，不用另外裝字體。
onb-tool-nvim = 你用 Neovim：真彩色、底線樣式與游標形狀都照它的設定。
onb-tool-autosuggest = 你用 zsh-autosuggestions：建議的淡灰字用 8 號色，在 Plume 的配色裡看得清楚。
onb-font-missing = 這台電腦沒有裝
onb-colors = 配色
onb-cursor = 游標
onb-cursor-block = 方塊
onb-cursor-bar = 直線
onb-cursor-underline = 底線
onb-option = Option 鍵
onb-option-meta = 當 Meta
onb-option-text = 打特殊字元
onb-scheme-unreadable = { $name }（只有名稱，讀不到顏色）
onb-apply-next = 套用並繼續
onb-applied = 已套用
onb-read-only = 只寫進 Plume 的設定檔；原來的檔案只讀不改。
onb-agents-lead = 認得之後，代理等你、做完、出錯時 Plume 立刻知道。Plume 會在代理的設定檔加上 hook，並放一份技能文件教它用 plume 命令。
onb-agent-files = 會改：{ $files }
onb-cli-lead = 在其他終端機、腳本裡也能用 plume 看終端、交接、等代理做完。
onb-notify-lead = Plume 只在值得打斷你的時候通知：
onb-notify-front = Plume 在前景時不送：側欄最上面與視窗底部就看得到。
onb-notify-allow = 允許並送一則測試通知
onb-notify-sent = 送出了。沒看到的話，到系統設定 → 通知 → Plume 打開。
onb-test-title = Plume 的通知會像這樣
onb-test-body = 代理等你時，點一下就回到那個終端。
onb-workspace-lead = 選要開始工作的資料夾（可以多選），每個打開一個終端。
onb-recent = 最近動過的 git 倉庫
onb-choose-folders = 選資料夾…
onb-back = 上一步
onb-later = 稍後
onb-next = 下一步
onb-finish = 完成
onb-finish-open = 打開 { $n } 個資料夾
onb-skip = 略過

## 收件匣與分頁
inbox = 等你
inbox-too-long = 太長，這裡放不下：到終端看完再決定
waited-now = 剛才
waited-min = { $n } 分鐘
waited-hours = { $n } 小時
other = 其他
cmd-new-tab = 新分頁
cmd-rename-tab = 為分頁取名…
cmd-close-tab = 關閉分頁
cmd-select-tab = 第 { $n } 個分頁
cmd-sidebar = 側欄
cmd-full-screen = 全螢幕
cmd-zoom-window = 縮放視窗
cmd-minimize = 縮到最小
cmd-about = 關於 Plume
rename-tab-title = 分頁的名稱
rename-tab-note = 留空就用裡面終端或工作區的名稱
rename-tab-set = 取名
cmd-open-project = 打開專案…
cmd-new-claude = 新的 Claude Code
cmd-new-codex = 新的 Codex
open-project-button = 打開
group-go-to = 前往
tab-run = 並行 { $run }
cmd-next-tab = 下一個分頁
cmd-prev-tab = 上一個分頁
cmd-move-to-new-tab = 把這個終端移到新分頁

## 自由分割
cmd-split-right = 左右分割
cmd-split-down = 上下分割
cmd-zoom = 放大或還原這個終端
cmd-arrange-row = 重新排成並排
cmd-arrange-grid = 重新排成網格

## 選單列與主選單
menubar-nobody = 沒有人在等你
menubar-waiting = 等你（{ $n }）
menubar-open = 打開 Plume
menubar-just-now = 剛剛
menubar-waited = 等了 { $min } 分鐘
menu-shell = 終端
menu-edit = 編輯
menu-view = 顯示
menu-agents = 代理
menu-window = 視窗
menu-help = 說明
cmd-hide = 隱藏 Plume
cmd-hide-others = 隱藏其他
cmd-show-all = 全部顯示
row-menu-bar = 選單列
menu-bar-note = 羽毛：有人等你時加粉點，點開是等你的清單
menubar-item = { $label }（{ $waited }）

## 設定視窗：分組
grp-language = 語言
grp-cli = 命令列
grp-privacy = 隱私
grp-light = 光線與動態
grp-font = 文字
grp-colors = 配色與回滾
grp-agents = 找到的代理
grp-alerts = 提醒
grp-system-notifications = 系統通知
grp-handoffs = 交接單
grp-machines = 機器
grp-keys-edit = 自訂
grp-files = 檔案
grp-daemon = 背景服務
grp-input = 鍵盤與剪貼簿
row-option-as-alt = Option 當 Alt
option-as-alt-note = 關掉時，Option 用來打特殊字元（ø、é、@…）
row-clipboard-write = 程式可以寫剪貼簿
clipboard-write-note = nvim、tmux 或遠端的程式複製文字時（OSC 52）；讀剪貼簿一律不行
ligatures-note = 把 -> != 之類的符號畫成一個字（字體有連字時）
theme-note = 「跟著光線」：白天是淺色，夜裡是深色
scrollback-lines = { $n } 行
row-this-mac = 這台 Mac
this-mac-note = 終端與代理跑在背景的 plumed 裡
local = 本機
open-config = 打開設定檔
settings-results = 搜尋「{ $query }」
grp-keys-app = App 與視窗
grp-keys-terminals = 終端與分割
grp-keys-focus = 切換焦點
grp-keys-handoff = 交接
grp-keys-in-terminal = 終端裡
grp-keys-other = 其他

## 歡迎設定：版面
onb-sub-welcome = 語言與光線
onb-sub-import = 字體、行高、配色
onb-sub-agents = hook 與技能
onb-sub-cli = plume 指令
onb-sub-notify = 什麼時候叫你
onb-sub-workspace = 專案資料夾
onb-welcome-title = 歡迎使用 Plume
onb-notify-title = 什麼時候通知你
onb-light-night = 深藍黑，給晚上
onb-light-day = 白紙，淡藍的線
onb-light-auto = 跟著系統的淺色與深色
onb-import-none-title = 沒有找到其他終端的設定
onb-tools = 也看出你用了
onb-not-yet-list = 讀到了，Plume 之後支援：{ $items }
onb-preview = 預覽
onb-cli-sample-1 = 1  Claude Code  plume  等你
onb-cli-sample-2 = 2  Codex        plume  執行中
onb-notify-waiting-title = 等你
onb-notify-error-title = 出錯
onb-notify-done-title = 做完
onb-notify-waiting-note = 代理要你允許一個命令、回答問題或登入：立刻通知，Dock 圖示跳一下
onb-notify-error-note = 失敗、在工作中結束：通知，幾秒內發生的合成一則
onb-notify-done-note = 做完或交接回來：只在你沒在看那個終端時通知

## 側欄

## 標題列
command-bar = 命令

# 開關旁邊的字
switch-on = 開
switch-off = 關
