# English. Keys follow zh-TW/plume.ftl (a test checks both have the same keys).

## 命令面板
group-terminal = Terminal
group-agent = Agents
group-layout = Layout
group-edit = Edit
group-light = Light
group-plume = Plume
cmd-new-pane = New Terminal
cmd-show-changes = Changes
cmd-show-handoffs = Handoffs
close-anyway = Close
close-agent-busy = { $agent } is still working. Close it?
close-agent-busy-detail = Closing the terminal stops it, and unfinished work won't continue.
close-agent-idle = End this conversation with { $agent }?
close-agent-idle-detail = Closing the terminal ends it.
close-program = { $program } is still running. Close it?
close-program-detail = Closing the terminal ends it.
close-tab-ask = Close this tab? { $n } of its terminals are still running something
close-tab-detail = Closing it ends the agents and programs in it.
quit-agents = { $n ->
    [one] An agent is still working. Quit Plume?
   *[other] { $n } agents are still working. Quit Plume?
}
quit-agents-detail = They keep going in the background, but nothing will tell you when one needs you. Hide Plume instead to keep notifications.
quit-local = { $n ->
    [one] Quit Plume and the program running in it?
   *[other] Quit Plume and the { $n } programs running in it?
}
quit-local-detail = Terminals are running inside Plume, so they end when it quits.
quit-now = Quit Plume
quit-put-away = Hide Plume
restart-ask = Restart plumed?
update-ask = Switch plumed to the new version?
update-ask-local = { $n ->
    [one] One terminal is
   *[other] { $n } terminals are
} running inside Plume and will close, stopping what runs in them. Terminals in plumed are not affected.
restart-ask-old = This plumed is too old to switch over. It has to be restarted.
restart-ask-none = Your terminals and their contents are kept.
restart-ask-running = { $n ->
    [one] What is running in one terminal will stop.
   *[other] What is running in { $n } terminals will stop.
} Terminals and their contents are kept and agent conversations can be resumed, but other programs have to be started again.
restart-ask-unknown = Programs running in it will stop and can be started again. Terminals and their contents are kept.
cmd-close-pane = Close Terminal
cmd-next-pane = Next Terminal
cmd-prev-pane = Previous Terminal
cmd-handoff = Hand Off…
cmd-review = Ask Another Agent to Review
cmd-parallel = Run in Parallel…
cmd-broadcast = Broadcast…
cmd-continue-last = Continue the last conversation
cmd-go-to-request = Go to the Terminal That Needs You
layout-solo = Solo
cmd-copy = Copy
cmd-paste = Paste
cmd-select-all = Select All
cmd-find = Find
cmd-find-next = Find Next
cmd-find-previous = Find Previous
cmd-clear-scrollback = Clear Scrollback
cmd-scroll-top = Scroll to Top
cmd-scroll-bottom = Scroll to Bottom
cmd-scroll-page-up = Scroll Page Up
cmd-scroll-page-down = Scroll Page Down
cmd-previous-prompt = Previous Command
cmd-next-prompt = Next Command
cmd-font-bigger = Bigger Text
cmd-font-smaller = Smaller Text
cmd-font-reset = Actual Text Size
menu-open-link = Open Link
menu-copy-link = Copy Link
light-night = Night
light-day = Day
cmd-licenses = Third-Party Licenses
cmd-settings = Settings…
cmd-welcome = Getting Started
cmd-quit = Quit Plume
palette-hint = Type a command: grid, new terminal, night…
palette-none = No matching commands
palette-keys = ↑↓ select · Enter run · Esc close

## 主視窗
terminal = Terminal
workspace = Workspace
list-sep = ,{" "}
err-no-daemon = Not connected to plumed
err-own-path = Can't find Plume's own path: { $e }
err-open-terminal = Couldn't open a terminal: { $e }
hooks-codex-trust = { $m }. Next time Codex starts it will ask whether to trust these hooks: choose Trust
use-this-folder = Use This Folder
err-save-light = Couldn't save the light to the config file: { $e }
restarting-daemon = Restarting plumed…
updating-daemon = Switching plumed to the new version…
daemon-updated = plumed is now the new version. { $n ->
    [one] 1 terminal is
   *[other] { $n } terminals are
} back.
err-update-daemon = plumed did not switch to the new version. Your terminals are unchanged. See plumed.log for the reason
err-old-daemon-alive = The old plumed (pid { $pid }) did not exit
reconnected =
    Reconnected to plumed and reattached { $n ->
        [one] 1 terminal
       *[other] { $n } terminals
    } (plumed pid { $pid })
config-warning = Settings: { $w }
config-warnings = Settings have { $n } problems. First: { $w }
new-agent = New { $agent }
not-to-self = {" "}(not sent to itself)
broadcast-none = Broadcast not sent: no agent would receive it
broadcast-sent = Broadcast sent to { $to }
broadcast-skipped = {" "}({ $n } skipped)
recipient-session = Terminal { $id } · { $agent }
handoff-duplicate-kept = The same handoff already exists: { $label } ({ $state }). No new one was opened
handoff-duplicate = The same handoff already exists: { $label } ({ $state })
run-adopted = { $run }: adopted the changes from { $lane }
run-undone = { $run }: undone. The working tree is as it was before adopting.
prompt-still-there = Sent the key, but the prompt is still there. Check the terminal
reason-permission = Needs your approval
reason-permission-long = Wants permission for an action
reason-question = Has a question for you
reason-login = Needs you to sign in
prompt-go = Go
prompt-deny = Deny
prompt-allow = Allow
state-needs-you = Needs you
state-running = Working
state-done = Done
state-idle = Idle
state-errored = Failed
state-pending = Paused
state-exited = Exited
state-exited-code = Exited { $code }
running-count = { $n } working
hint-resume = {" "}· Enter resumes { $name }
hint-restart = {" "}· Enter restarts
meta-resume = Enter resumes the { $name } session
plan-progress = Plan { $done } / { $total }
meta-plan = Plan { $plan }
meta-tests = Tests { $tests }
meta-failures = { $n } failures in a row
activity-ago = { $act } ({ $min } min ago)
inspector-changes-need-daemon = Changes need plumed: terminals running inside the GUI process don't track the git working tree.
tab-changes = Changes
tab-handoffs = Handoffs
tab-start = Start
status-daemon-unreachable = Can't reach plumed ({ $e })
status-daemon-reconnecting = Lost the connection to plumed. Reconnecting…
status-daemon-old = plumed is an older version. Switch it over to get its terminals back
status-daemon-version = plumed is still running version { $version }. Switching it over keeps programs running.
past-title = Earlier
past-stopped = Where it stopped
past-continue = Continue
past-yesterday = Yesterday { $time }
past-line-today = Carry on
past-line-yesterday = Carry on from yesterday
past-line-earlier = Carry on from last time
past-forget = Stop listing this
past-none = No conversation to continue yet
strip-retry = Try again
strip-restart = Restart it
strip-update = Switch over
status-local-only = Terminals run inside Plume and end when it closes · not connected to plumed ({ $why })

## 設定檔
cfg-no-home = Can't find the home folder; using the default settings
cfg-unreadable = { $path }: can't be read ({ $e }); using the default settings
cfg-bad-toml = TOML syntax error; using the default settings: { $e }
cfg-unknown-section = Unknown section [{ $section }]
cfg-not-a-section = [{ $section }] should be a section
cfg-wrong-type = { $key } has the wrong type; keeping the default
cfg-out-of-range = { $key } = { $v } is outside { $min }–{ $max }; keeping the default
cfg-no-such-value = { $key } = "{ $v }" doesn't exist (choices: { $choices })
cfg-unknown-key = Unknown setting { $key }
cfg-edit-bad-toml = The config file isn't valid TOML, so it was left unchanged: { $e }
cfg-edit-not-section = { $section } in the config file isn't a section, so it was left unchanged
cfg-cant-create = Couldn't create { $path }: { $e }
cfg-cant-write = Couldn't write { $path }: { $e }
cfg-cant-read = Couldn't read { $path }: { $e }
cfg-imported-no-colors = terminal.theme = "imported" but there is no [colors]; following the light instead
cfg-bad-color = { $key } = "{ $v }" is not a color (use #rrggbb)

## 啟動
err-own-path-short = Can't find Plume's own path
err-not-found = Can't find { $path }
keys-unknown-action = [keys] "{ $keys }": unknown action { $action }
keys-bad-keys = [keys] "{ $keys }": invalid keys ({ $e })

## 設定
err-own-path-or-home = Can't find Plume's own path or the home folder
err-no-config-path = Can't find where the config file goes
cli-linked = Linked into { $path }: other terminal apps can use plume too
config-opened = Opened the config file in your text editor. Changes apply within a second of saving
err-cant-open = Couldn't open { $path }
agent-missing = { $cmd } not found. To install:
copy = Copy
agent-known = Integrated
agent-hooks-elsewhere = The hooks point to another plume (moved, or replaced by the app)
update = Update
agent-unknown = Not integrated: Plume can't see when it needs you or is done
agent-integrate = Integrate
cli-everywhere = Other terminal apps can use plume too ({ $path })
cli-other = The plume on your PATH is a different one ({ $path }); Plume's terminals use this one
cli-only-inside = plume works inside Plume; other terminal apps cannot find it yet. Linking it into { $path } fixes that
cli-link = Link
cli-manual = Other terminal apps can't find plume yet. Run this in a terminal (asks for your password):
light-auto = Auto
off = Off
theme-follow = Follow light
theme-light = Light
theme-afternoon = Afternoon
theme-dark = Dark
checking = Checking…
settings-title = Settings
settings-subtitle = Changes apply at once and are saved to the config file
row-language = Language
language-system = System
row-light = Light
row-terminal-theme = Terminal colors
row-font-size = Font size
row-sound = Sound
sound-note = A soft tap when an agent needs you, a close when a handoff is done; at most two every 10 seconds
section-agents-note = Once integrated, Plume knows at once when an agent needs you, finishes or fails (adds hooks to the agent's config)
open = Open
done = Done
hooks-added =
    Added { $n ->
        [one] 1 hook
       *[other] { $n } hooks
    } to { $path }
err-not-found-e = Can't find { $path }: { $e }
theme-imported = Imported

## 開始使用
duration-s = { $s } s
duration-ms = { $m } min { $s } s
not-found = Not found
welcome-integrate = Integrate
welcome-step-agents = Let Plume recognize your agents
welcome-agents-why = Once integrated, Plume knows at once when an agent needs you, finishes or fails.
welcome-step-project = Choose a project
welcome-change-folder = Change…
welcome-git = A git repository: handoffs include what the agent changed.
welcome-not-git = Not a git repository: handoffs still work but won't include changes. A repository is recommended.
welcome-two-same = two { $agent } sessions
welcome-two = { $a } and { $b }
welcome-two-agents = two agents
welcome-step-open = Open two agents side by side
welcome-both-running = Both agents are running.
welcome-open-how = Open { $names } in this project, each in its own terminal: one writes, one reviews.
welcome-open = Open Side by Side
welcome-step-handoff = Your first handoff
welcome-handoff-done = The handoff is done, and the review was pasted back to the first agent.
welcome-handoff-how = Ask the first agent for something small, such as "add an install section to the README". Then hand it to the other agent for review:
welcome-own-handoff-keys = To write your own handoff: { $keys }, or "Hand Off…" in the command palette.
welcome-own-handoff = To write your own handoff: "Hand Off…" in the command palette.
welcome-finished = All done in { $time }
welcome-next = Next: ⌘K lists every command; Run in Parallel lets several agents each try, then you compare; ⌘, opens Settings.
welcome-close = Close Guide
welcome-subtitle = Start two agents and finish your first handoff, in about 5 minutes.
welcome-skip = Skip Guide

## 交接
review-task = Review the changes in this working tree against the base commit
review-accept = List bugs, missing tests and risks, each with file and line; if there are none, say so
hint-task-parallel = What each agent should do
hint-task = What the receiving agent should do
hint-accept = What counts as done (optional)
err-pick-agent = Choose at least one agent
err-agent-missing = { $agent } was not found on this Mac. Install it first, or pick another.
err-needs-daemon = Terminals are running inside Plume without plumed, so handoffs, parallel runs and broadcasts are not available
agent-not-installed = { $agent } (not installed)
err-need-task = Write a task
diff-none = No changes
diff-files = File list
diff-full = Full diff
summary-include = Include last reply
summary-skip = Leave out
perm-read-only = Read-only
perm-write-files = Can edit files
perm-write = Can edit
perm-line-write = It asks for approval as its own settings say
perm-line-open = The handoff asks it not to edit files. That terminal keeps its own permissions.
perm-line-codex = Starts in a read-only sandbox, so it cannot change files
perm-line-claude = Starts without its edit tools. Commands still ask you first.
row-start = Start from
start-as-is = What’s there now (with uncommitted changes)
start-committed = The last commit
note-parallel = Each gets its own worktree; compare and adopt under Handoffs when done
note-handoff = Sent when the receiver is free; its reply is written back to the handoff when it's done
previewing = Previewing…
preview = Preview Full Text
cancel = Cancel
opening-worktrees = Opening worktrees…
sending = Sending…
start = Start
send = Send
retry = Retry
adopt = Adopt
adopt-confirm = Applies { $stat } to { $root } without committing. You can undo it until the worktrees are cleaned.
adopt-undo = Undo adopting
title-parallel = Parallel Run
title-handoff = Handoff
subtitle-parallel = Give the same task to several agents, then compare
subtitle-handoff = Pass work to another agent, no copy and paste
row-from = From
row-agents = Agents
row-to = To
row-task = Task
row-accept = Done when
row-include = Include
row-permission = Permission
route-from-agent = { $agent } in terminal { $id }
route-terminal = terminal { $id }
party-at = { $who } ({ $place })
route-new-in = new { $agent } (terminal { $id })
run-cleaned = Cleaned up
run-adopted-lane = Adopted { $lane }
run-active = In progress
run-pick-one = Done. Pick one to adopt
lane-tests = Tests { $passed }/{ $total }
lane-no-changes = No changes
lane-changes-unknown = Changes unknown
lane-working = Still working
run-meta = { $from } · base { $base }
run-branch = {" "}({ $branch })
clean-warning = Nothing adopted yet: cleaning up discards every lane's changes and branch.
clean-confirm = Clean Up
clean-keep = Keep
clean-worktrees = Clean Up Worktrees
run-note = Note: { $note }
attempt = Attempt { $n }
handoff-new = New handoff
handoffs-empty-long = When you hand work to another agent, the handoff appears here: queued, in progress, and the agent's reply when done.

## 廣播
tutti-all-agents = All agents
tutti-hint = What to tell every agent
tutti-need-text = Write a message
tutti-no-recipients = No agent would receive it
tutti-finding = Finding recipients…
tutti-here = This project
tutti-everywhere = All projects
tutti-no-others-here = No other terminal in this project has an agent open
tutti-no-others = No other terminal has an agent open
tutti-will-receive = Will receive
tutti-skip-why = Skipped: { $why }
tutti-skip = Skipped
tutti-note = Pasted into each agent's input and sent with Enter; recorded in the audit log
tutti-send-to = Send to { $n }
tutti-title = Broadcast
tutti-subtitle = Tell several agents the same thing
row-message = Message
row-recipients = Recipients

## 變更
changes-error = Couldn't read the changes: { $e }
changes-not-git = This terminal isn't in a git repository. When you work in one, changes against HEAD are listed here by file.
changes-detached = detached { $sha }
changes-no-commits = No commits yet
files-count =
    { $n ->
        [one] 1 file
       *[other] { $n } files
    }
diff-back = All files
changes-none = No changes against HEAD.
binary = binary
diff-error = Couldn't read the diff: { $e }
diff-binary = Binary file; contents not shown.
diff-no-difference = No differences against HEAD.
diff-truncated = Too long; showing the first { $n } lines.

## 連線
daemon-no-answer = plumed didn't answer
daemon-unexpected = Unexpected reply: { $reply }
daemon-write-failed = Couldn't write to plumed
ipc-mismatch-pid = { $message }. The running plumed is a different version (usually an older one from before an update). Run plume daemon upgrade to switch it to this version; running programs keep going. If it is too old for that, end it and try again: kill { $pid } (its programs will be paused)
ipc-mismatch = { $message }. The running plumed is a different version (usually an older one from before an update). Run plume daemon upgrade to switch it to this version; running programs keep going
ipc-cant-connect = Couldn't connect to plumed ({ $path })
ipc-bad-hello = Unexpected reply to hello: { $reply }
ipc-cant-open = Couldn't open { $path }
ipc-cant-start = Couldn't start { $path }
ipc-start-timeout = plumed didn't respond within 5 seconds of starting
ipc-bad-message = plumed sent a control message that could not be parsed
ipc-read-failed = Couldn't read from plumed
ipc-closed = plumed closed the connection
ipc-cant-create = Couldn't create { $path }

## 命令列
colon = :{" "}
cli-no-command-near = plume: no command named { $cmd }. Did you mean plume { $near }? (plume help lists all commands)
cli-no-command = plume: no command named { $cmd } (plume help lists all commands)
cli-windows-daemon = plumed for Windows is not available yet
cli-usage = { $msg } (add --help for usage)
cli-needs-value = { $flag } needs a value
cli-unknown-option = Unknown option { $flag }
cli-daemon-usage = Usage: plume daemon [upgrade]
cli-cant-upgrade = plumed was not switched over; running programs are unchanged
cli-need-id = A session ID is required
cli-id-number = A session ID must be a number: { $id }
cli-no-daemon = plumed is not running
cli-no-session = No session { $id }
cli-bad-size = --size should look like 120x40: { $v }
cli-nothing-to-send = Nothing to send
cli-not-running = Nothing is running in session { $id } ({ $state }; plume resume { $id } starts it again)
cli-no-screen = No screen received within 5 seconds
cli-bad-timeout = --timeout must be a number of seconds: { $v }
cli-exited-without-text = The program exited ({ $code }) without "{ $text }" appearing on screen
cli-timeout-text = Timed out: "{ $text }" did not appear on screen
cli-session-closed = The session was closed
cli-bad-until = --until must be idle, working, blocked, done or errored: { $v }
cli-timeout-agent = Timed out: the agent is still { $state }
cli-exited-before = The program exited before the agent reached { $until }
cli-timeout-running = Timed out: the program is still running
cli-need-own = { $what } is required (not inside a Plume terminal)
cli-what-id = A session ID
cli-what-from-id = The sending agent's session ID
cli-what-source-id = The source terminal's session ID
cli-bad-value = Invalid value for { $flag }: { $v }
cli-not-git = Terminal { $id } isn't in a git repository
binary-file = binary file
cli-need-to = Name the receiver: --to <session ID>, or --to claude|codex to start a new agent
cli-one-stdin = Only one option can read from standard input
cli-need-task = A task is required: --task TEXT
cli-bad-diff = --diff must be none, files or full: { $v }
cli-handoff-duplicate = The same handoff already exists: { $label } ({ $state }; same terminal, same base commit). No new one was opened
cli-handoff-waiting = { $label } { $state }{ $dup }. Waiting for it to finish…
cli-waiting-existing = {" "}(the same handoff already exists; waiting for that one)
cli-to-terminal = to terminal { $id }
cli-to-agent-in = to { $agent } (terminal { $id })
cli-to-new = to a new { $agent }
cli-timeout-handoff = Timed out: { $label } is still { $state }
cli-no-reply = (the receiver didn't leave a reply)
cli-need-handoff = Name a handoff, such as h-3 (the ID column of plume handoffs)
cli-bad-handoff = { $v } isn't a handoff ID. Handoff IDs look like h-3
cli-handoff-duplicate-resend = The same handoff already exists: { $label } ({ $state }). Not sent again
cli-task-twice = The task was given twice: --task { $a } and { $b }
cli-need-parallel-task = A task is required: plume parallel "Add a pagination API" --agents claude,codex
cli-waiting-all = Waiting for every agent to finish…
cli-run-started = { $run } started: { $task }
cli-timeout-run =
    Timed out: { $run } is not finished yet
    { $compare }
cli-adopt-hint = Adopt one: plume parallel adopt { $run } <number or agent>
cli-run-none-done = No agent finished { $run }
cli-bad-run = { $v } isn't a parallel run ID. They look like p-3
cli-no-run = No parallel run p-{ $id }
cli-adopted = { $run }: adopted { $lane }; its changes were applied to { $root } (not committed)
cli-clean-hint = To remove the worktrees and branches: plume parallel clean { $run }
cli-cleaned = { $run }: worktrees and branches removed
cli-need-broadcast = Write what to broadcast: plume broadcast "Wait for the main rebase before continuing"
cli-bad-to = --to must be session IDs separated by commas: { $v }
cli-send = send
cli-would-send =
    Would send to { $n ->
        [one] 1 terminal
       *[other] { $n } terminals
    }:
cli-no-targets = No terminal to send to (add --all for other projects)
cli-confirm-recipients =
    Confirm the recipients before broadcasting:
    { $list }
    Then add --yes
cli-broadcast-to =
    Broadcast to { $n ->
        [one] 1 terminal
       *[other] { $n } terminals
    }:
cli-send-prompt =
    "{ $text }"
    Send? [y/N]{" "}
cli-not-sent = Not sent
cli-sent =
    Sent to { $n ->
        [one] 1 terminal
       *[other] { $n } terminals
    } ({ $list })
cli-skipped = { $id } skipped: { $why }
cli-need-request = Name a request, such as q-3 (the AGENT column of plume ls)
cli-bad-request = { $v } isn't a request ID. Request IDs look like q-3
cli-prompt-still-there = Sent the key, but the prompt is still there. Check terminal { $id }
cli-no-home = HOME is not set
cli-integrate-status =
    { $name }: { $n ->
        [0] no Plume hooks installed
        [one] 1 Plume hook installed
       *[other] { $n } Plume hooks installed
    } ({ $path }); skill file { $skill ->
        [yes] present
       *[no] missing
    }
cli-uninstalled =
    { $dry ->
        [yes] (dry run) Would remove
       *[no] Removed
    } { $n ->
        [one] 1 Plume hook
       *[other] { $n } Plume hooks
    } from { $path }
cli-backup = {" "}(backup of the original at { $path })
cli-skill-removed =
    { $dry ->
        [yes] (dry run) Would delete
       *[no] Deleted
    } the skill file { $path }
cli-dry-run = (dry run: nothing was written) { $path } would become:
cli-skill-file = Skill file: { $path }
cli-claude-restart = Takes effect when claude restarts. Outside Plume terminals these hooks do nothing.
cli-codex-trust =
    Codex runs only trusted hooks: next time Codex starts, choose "Trust all and continue" (or type /hooks in Codex) to trust these { $n } hooks.
    Codex outside Plume runs these hooks too (Codex runs hooks in a shared background service); when plume can't find its terminal it records nothing.
cli-uninstall-hint = To remove: plume integrate { $agent } --uninstall

## plumed
agent = the agent
d-already-running = plumed is already running ({ $path })
d-no-request = No pending request { $request } (it may have been answered already)
d-not-permission =
    { $request } isn't a permission request (it's { $kind ->
        [question] a question
        [login] a sign-in
       *[other] something else
    }). Answer it in terminal { $id }
d-terminal-silent = Terminal { $id } didn't respond
d-no-dialog = No { $agent } permission prompt is visible in terminal { $id }, so no keys were sent. Answer it in the terminal
d-other-dialog = The prompt in terminal { $id } is for a different request ({ $agent } may have several waiting), so no keys were sent. Check it in the terminal first
d-no-keys =
    The { $agent } detection rules don't say how to { $allow ->
        [yes] allow
       *[no] deny
    }. Answer it in the terminal
d-past-gone = That conversation can no longer be continued: its record or its folder is gone
d-protocol = Protocol mismatch: plumed is { $daemon }, the client is { $client }
d-hello-first = The first call must be hello
d-upgrade-cant-run = Couldn't run { $path }
d-upgrade-unsupported = { $path } can't take over the running terminals
d-upgrade-already = Already switching
d-bad-call = Couldn't parse the call: { $e }
d-hello-twice = Already said hello
d-already-attached = Already attached to session { $id }
d-not-attached = Not attached to session { $id }
d-restarted = started again
d-session-ended = Session { $id } has ended
d-screen-only = Only plumed itself reports screen detections
d-no-reporter = Can't find the reporter's terminal
d-wrong-uid = Refused a connection from uid { $uid }
d-handoff-restarted = plumed restarted and the handoff was interrupted
d-not-to-self = Can't hand off to itself
d-no-agent-in = No agent in terminal { $id }. To hand off to a new agent, name claude or codex
d-unknown-agent = Don't know how to start { $agent }
d-no-handoff = No handoff h-{ $id }
d-not-draft = { $label } isn't a draft (use retry for failed or cancelled ones)
d-cant-retry = { $label } is { $state } and can't be retried
d-receiver-gone = The receiving terminal { $id } is gone
d-receiver-ended = The receiving terminal { $id } has ended
d-receiver-no-agent = The receiving terminal { $id } no longer has an agent
d-agent-not-started = { $agent } did not start: look in its terminal (it may not be installed)
d-nothing-adopted = Nothing from { $run } has been adopted, so there is nothing to undo
d-undo-lost = The changes adopted from { $lane } are no longer on record, so they cannot be undone (use git to remove them)
d-undo-conflict = The changes from { $lane } could not be removed, and nothing was changed: the same places were edited after adopting ({ $e })
d-receiver-stopped-err = The receiving agent stopped: { $e }
d-receiver-stopped-hooks = The receiving agent stopped without reporting a result (Plume isn't receiving its hooks? plume integrate { $agent })
d-receiver-stopped = The receiving agent stopped without reporting a result
d-receiver-exited = The receiving terminal exited
d-need-agents = Name the agents (for example claude,codex)
d-max-lanes = At most { $n } agents at a time
d-unknown-cwd = Don't know which folder terminal { $id } is in
d-run-not-git = { $path } isn't in a git repository. Parallel runs need worktrees
d-run-no-commit = The repository has no commits yet. Worktrees start from a commit
d-branch-exists = Branch { $branch } already exists
d-worktree-failed = Couldn't open the worktree for { $lane }
d-carried-note = The worktrees start from { $short } plus the uncommitted changes ({ $stat })
d-dirty-note = The original working tree has uncommitted changes ({ $stat }). The worktrees start from { $short } without them
d-run-cleaned = The worktrees of { $run } were already removed
d-no-longer-git = { $path } is no longer a git repository
d-no-lane = { $run } has no { $lane }. Use 1–{ $n } or an agent name
d-already-adopted = { $run } already adopted { $lane }
d-adopt-wait = { $lane } is { $state }. Wait until it finishes to adopt it
d-worktree-gone = The worktree for { $lane } is gone
d-lane-no-changes = { $lane } has no changes
d-clean-wait = { $lane } is still { $state }. Wait until it finishes (or cancel it) before cleaning up
d-clean-force = Nothing adopted yet: cleaning up discards every lane's changes (add --force if you're sure)
d-terminal-lane = terminal { $id } ({ $lane })
d-clean-busy = The agent in { $list } is still working or waiting for you. Stop it (or close that terminal) before cleaning up
d-adopt-conflict =
    Couldn't apply the changes, so nothing was modified (did the original working tree change the same lines?): { $e }
    The changes from { $lane } are still in { $path } (branch { $branch }{ $committed ->
        [yes] { "" }
       *[no] , not committed yet
    }). You can merge them yourself
d-clean-open = { $list } still open in the worktrees. Close them first (⌘W or plume kill ID), or add --force to clean up anyway (those terminals will be left in folders that no longer exist)
d-clean-partial = Some could not be removed: { $errors }
d-tutti-too-long = A broadcast can be at most { $n } characters
d-no-terminal = No terminal { $id }
d-skip-pending = paused
d-skip-ended = ended
d-skip-no-agent = no agent (pasting into a shell would run it as a command)
d-skip-other-agent = not { $agent }
d-skip-blocked = waiting for your answer (pasting would answer the prompt)
d-skip-typing = you are typing there (pasting would run into your unsent text)
d-tutti-tag = Plume broadcast
store-full = The disk is full: terminal scrollback and handoffs can't be saved, so the latest content will be missing after plumed restarts
store-no-permission = No permission to write the database: terminal scrollback and handoffs can't be saved ({ $path })
store-failed = Couldn't save to the database ({ $e })
store-open-full = The disk is full and the database can't be opened: terminals and handoffs won't be saved this time ({ $path })
store-open-no-permission = No permission to open the database: terminals and handoffs won't be saved this time ({ $path })
store-open-failed = Couldn't open the database: terminals and handoffs won't be saved this time ({ $e })
store-newer = The database is version { $version }, newer than this Plume ({ $schema }). Please update Plume

## 交接單（給代理）
hs-draft = draft
hs-queued = queued
hold-busy = The receiving agent is busy. Sent when it is free.
hold-blocked = The receiving agent is waiting for your answer. Sent after you answer.
hold-typing = You have unsent text in the receiving terminal. Sent once you submit or clear it.
hold-earlier = The receiving agent still has an earlier handoff. Sent when that one is done.
hs-sent = sent
hs-running = running
hs-done = done
hs-failed = failed
hs-cancelled = cancelled
h-refused = The handoff is { $state } and can't be { $action }
h-act-send = sent
h-act-cancel = cancelled
h-err-errored = The receiving agent ran into an error
h-err-interrupted = The receiving agent was interrupted
h-err-exited = The receiving agent exited
p-head-lane = [Plume parallel run { $run } · { $label }] { $who } handed you a piece of work. Do it in your own worktree.
p-head-lanes = [Plume parallel run { $run } · { $label }] { $who } also gave the same task to { $others }, each in its own worktree. When you are all done, the user will compare the results and adopt one.
p-head = [Plume handoff { $label }] { $who } handed you a piece of work.
p-task = Task
p-accept = Done when
p-folder = Working folder
p-lane-branch = Branch { $branch }, started from commit { $head }, is yours alone. Don't switch branches or push; committing is optional (the comparison looks at all changes against { $head }).
p-branch = Branch { $branch }, base commit { $head } (`git diff { $head }` shows every change)
p-detached = Detached HEAD, base commit { $head } (`git diff { $head }` shows every change)
p-no-changes = Changes: none (the working tree matches the base commit)
p-changes = Changes: { $stat }
p-more-files = …and { $n } more files
p-not-git = { $path } (not a git repository)
p-last-reply = The sender's last reply
p-output = Terminal output
p-notes = Notes
p-diff = Full diff
p-diff-failed = (Could not get the full diff: { $e }. Run git diff in the folder instead.)
p-diff-truncated = (only the first { $n } of { $total } lines; use git diff for the rest)
p-permission = Permission
p-read-only = Read-only: only read files and run commands that don't change files. Don't modify, create or delete files.
p-write = You may modify files in this working folder.
p-summarize = When done, summarize the result in a few sentences. The summary is written back to the handoff.
duration-hm = { $h } h { $m } min
run-base = base { $base }
col-agent = AGENT
col-state = STATE
col-tests = TESTS
col-changes = CHANGES
col-time = TIME
p-file = { $status } { $name } ({ $counts })

## 代理狀態
a-new-prompt = Got a new prompt
a-subagent-type = Started a subagent ({ $kind })
a-subagent = Started a subagent
a-subagent-what = Started a subagent: { $what }
a-compact = Compacting context
a-denied = Denied. Waiting for your next prompt
a-interrupted = Interrupted. Waiting for your next prompt
a-running = Running { $what }
a-running-command = Running a command
a-editing = Editing { $what }
a-writing = Writing { $what }
a-patching = Editing files
a-reading = Reading { $what }
a-searching = Searching { $what }
a-finding = Finding files { $what }
a-web-fetch = Reading a web page
a-web-search = Searching the web { $what }
a-plan = Updating the plan
a-using = Using { $what }
a-approve-plan = Approve the plan
a-tool = Tool

## 通知
n-agent = The agent
n-exited-working = { $agent } exited while working
n-question = { $agent } has a question for you
n-login = { $agent } needs you to sign in
n-permission = { $agent } needs your permission
n-done = { $agent } is done
n-errored-detail = { $agent } ran into an error: { $detail }
n-errored = { $agent } ran into an error
n-many = { $n } terminals have updates

## git
g-added = added
g-modified = modified
g-deleted = deleted
g-renamed = renamed
g-copied = copied
g-type-changed = type changed
g-untracked = untracked
g-conflicted = conflicted
g-not-installed = git not found (install git first)
g-cant-run = Couldn't run git: { $e }
g-failed = git failed ({ $code }): { $e }
g-not-worktree = { $path } isn't a working tree

## 終端
paste-confirm = This text contains line breaks and may run as soon as it is pasted. Press ⌘V again within 4 seconds to confirm.
find-hint = Find (including scrollback)
find-older = Search up (Enter)
find-newer = Search down (⇧Enter)
find-close = Close (Esc)
scrolled-below =
    { $n ->
        [one] { $n } line below
       *[other] { $n } lines below
    }
find-none = No matches
find-count =
    { $n ->
        [one] 1 match
       *[other] { $n } matches
    }

## 設定視窗
set-general = General
set-appearance = Appearance
set-terminal = Terminal
set-agents = Agents
set-notifications = Notifications
set-handoffs = Handoffs
set-remote = Remote
set-keyboard = Keyboard
set-advanced = Advanced
settings-search = Search settings
settings-no-match = No settings match “{ $query }”
language-note = “Follow system” uses your macOS preferred languages; the command line follows LANG in the terminal
row-cli = Command-line tool
row-privacy = Privacy
privacy-note = Plume collects and sends no data; terminals, handoffs and settings stay on this computer
light-note = Auto: follows the macOS light or dark appearance
row-motion = Motion
motion-note = Only fades and small shifts; none at night or when macOS has Reduce Motion on
row-font-family = Font
font-family-note = Press Enter to apply; missing glyphs fall back to Nerd Fonts and CJK fonts
row-line-height = Line height
row-ligatures = Ligatures
row-scrollback = Scrollback
scrollback-note = Applies to terminals opened from now on
row-system-notifications = System notifications
notifications-note = Plume notifies you when an agent needs you, finishes or fails; banners, sounds and Focus are set in System Settings
open-system-settings = Open System Settings
err-cant-open-system-settings = Couldn’t open System Settings
row-handoff-defaults = Permissions and changes
handoff-defaults-note = Chosen on each handoff: read-only with the file list by default; pick “may edit” to let the receiver change files
row-handoff-language = Handoff language
handoff-language-note = Follows the interface language, including the text the receiving agent reads
row-worktrees = Worktrees
worktrees-note = Parallel runs give each agent a git worktree in the project’s .plume/worktrees, kept until you press Clean Up Worktrees in Handoffs
row-remote = Remote machines
remote-note = Coming in 1.0: connect to Plume on another machine through your ~/.ssh/config and manage its terminals and agents like local ones
row-keys-edit = Change shortcuts
keys-note = Edit [keys] in the config file, e.g. "cmd-shift-c" = "terminal::Copy"; an empty string removes one
keys-in-terminal = In terminals
keys-in-sheet = In sheets and panels
keys-focus-left = Focus left
keys-focus-right = Focus right
keys-focus-up = Focus up
keys-focus-down = Focus down
keys-palette = Command palette
keys-cycle-light = Cycle light
keys-sheet-send = Send
keys-sheet-dismiss = Close
row-config-file = Config file
row-log = Logs
row-log-note = Why something failed or crashed: plumed.log and plume.log
show-in-finder = Show in Finder
row-daemon = plumed
daemon-running = Running (pid { $pid }, { $socket }); terminals live there and keep running when windows close
daemon-none = Not connected to plumed: terminals run in this window and end when it closes
row-version = Version

## 歡迎設定
cmd-onboarding = Welcome setup…
onb-step-welcome = Welcome
onb-step-import = Bring your terminal settings
onb-step-agents = Recognize your agents
onb-step-cli = Command line
onb-step-notify = Notifications
onb-step-workspace = First workspace
onb-welcome-lead = Plume is a terminal for coding agents: you’ll know when an agent needs you, and you can hand work from one agent to another. Take a minute to make it feel like yours.
onb-light-note = The window changes as you choose — this is the preview. You can change it later in Settings → Appearance.
onb-import-lead = Bring over the font, line height and colors from the terminal you use now. Tick what you want, check the preview, then apply.
onb-import-none = No Ghostty, kitty, Alacritty, iTerm2 or WezTerm settings found. You can set the font and colors later in Settings → Terminal.
onb-tool-starship = You use starship: Plume draws Powerline and Nerd Font symbols itself, no extra font needed.
onb-tool-nvim = You use Neovim: true color, underline styles and cursor shapes follow its settings.
onb-tool-autosuggest = You use zsh-autosuggestions: suggestions use color 8, which stays readable in Plume’s colors.
onb-font-missing = not installed on this Mac
onb-colors = Colors
onb-cursor = Cursor
onb-cursor-block = block
onb-cursor-bar = bar
onb-cursor-underline = underline
onb-option = Option key
onb-option-meta = as Meta
onb-option-text = types special characters
onb-scheme-unreadable = { $name } (name only; colors can’t be read)
onb-apply-next = Apply and Continue
onb-applied = Applied
onb-read-only = Only Plume’s config file changes; your original files are read, never modified.
onb-agents-lead = Once recognized, Plume knows right away when an agent needs you, finishes or fails. Plume adds hooks to the agent’s settings and a skill file that teaches it the plume command.
onb-agent-files = Will change: { $files }
onb-cli-lead = Use plume from other terminals and scripts too: look at terminals, hand off work, wait for agents.
onb-notify-lead = Plume only notifies you when it’s worth interrupting:
onb-notify-front = Nothing is sent while Plume is in front — the top of the sidebar and the bottom of the window already show it.
onb-notify-allow = Allow and send a test
onb-notify-sent = Sent. If nothing appeared, turn on Plume in System Settings → Notifications.
onb-test-title = Plume notifications look like this
onb-test-body = When an agent needs you, click to jump to its terminal.
onb-workspace-lead = Pick the folders you want to work in (as many as you like); each opens in a terminal.
onb-recent = Recently changed git repositories
onb-choose-folders = Choose folders…
onb-back = Back
onb-later = Later
onb-next = Next
onb-finish = Done
onb-finish-open =
    Open { $n ->
        [one] 1 folder
       *[other] { $n } folders
    }
onb-skip = Skip

## 收件匣與分頁
inbox = Needs you
inbox-too-long = Too long to show here: read it in the terminal, then decide
waited-now = just now
waited-min = { $n } min
waited-hours = { $n } h
other = Other
cmd-new-tab = New tab
cmd-rename-tab = Name Tab…
cmd-close-tab = Close Tab
cmd-select-tab = Tab { $n }
cmd-sidebar = Sidebar
cmd-full-screen = Full Screen
cmd-zoom-window = Zoom Window
cmd-minimize = Minimize
cmd-about = About Plume
rename-tab-title = Tab name
rename-tab-note = Leave it empty to use the name of its terminal or workspaces
rename-tab-set = Save
cmd-open-project = Open Project…
cmd-new-claude = New Claude Code
cmd-new-codex = New Codex
open-project-button = Open
group-go-to = Go to
tab-run = Parallel { $run }
cmd-next-tab = Next tab
cmd-prev-tab = Previous tab
cmd-move-to-new-tab = Move terminal to new tab

## 自由分割
cmd-split-right = Split right
cmd-split-down = Split down
cmd-zoom = Zoom or restore terminal
cmd-arrange-row = Arrange side by side
cmd-arrange-grid = Arrange in a grid

## 選單列與主選單
menubar-nobody = Nobody is waiting for you
menubar-waiting = Waiting for you ({ $n })
menubar-open = Open Plume
menubar-just-now = just now
menubar-waited = waiting { $min } min
menu-shell = Shell
menu-edit = Edit
menu-view = View
menu-agents = Agents
menu-window = Window
menu-help = Help
cmd-hide = Hide Plume
cmd-hide-others = Hide Others
cmd-show-all = Show All
row-menu-bar = Menu bar
menu-bar-note = A feather: a pink dot when an agent needs you; click it to see who is waiting
menubar-item = { $label } ({ $waited })

## 設定視窗：分組
grp-language = Language
grp-cli = Command line
grp-privacy = Privacy
grp-light = Light and motion
grp-font = Type
grp-colors = Colors and scrollback
grp-agents = Agents found
grp-alerts = Alerts
grp-system-notifications = System notifications
grp-handoffs = Handoff cues
grp-machines = Machines
grp-keys-edit = Customize
grp-files = Files
grp-daemon = Background service
grp-input = Keyboard and clipboard
row-option-as-alt = Option as Alt
option-as-alt-note = When off, Option types special characters (ø, é, @…)
row-clipboard-write = Programs may write the clipboard
clipboard-write-note = When nvim, tmux or a remote program copies text (OSC 52). Reading it is never allowed
ligatures-note = Draw -> != and friends as one glyph (when the font has ligatures)
theme-note = “Follow light”: Plume Light by day, Plume Dark at night
scrollback-lines = { $n } lines
row-this-mac = This Mac
this-mac-note = Terminals and agents run in the background plumed
local = Local
open-config = Open config file
settings-results = Results for “{ $query }”
grp-keys-app = App and windows
grp-keys-terminals = Terminals and splits
grp-keys-focus = Moving focus
grp-keys-handoff = Handoffs
grp-keys-in-terminal = Inside a terminal
grp-keys-other = Other

## 歡迎設定：版面
onb-sub-welcome = Language and light
onb-sub-import = Font, line height, colors
onb-sub-agents = Hooks and skill
onb-sub-cli = The plume command
onb-sub-notify = When to interrupt you
onb-sub-workspace = Project folders
onb-welcome-title = Welcome to Plume
onb-notify-title = When Plume notifies you
onb-light-night = Deep blue-black for late hours
onb-light-day = White paper, pale blue lines
onb-light-auto = Follows the system appearance
onb-import-none-title = No other terminal settings found
onb-tools = Also spotted
onb-not-yet-list = Read, supported later: { $items }
onb-preview = Preview
onb-cli-sample-1 = 1  Claude Code  plume  needs you
onb-cli-sample-2 = 2  Codex        plume  working
onb-notify-waiting-title = Needs you
onb-notify-error-title = Error
onb-notify-done-title = Done
onb-notify-waiting-note = An agent needs approval, an answer or a login: notified right away, the Dock icon bounces
onb-notify-error-note = Failed or ended mid-task: notified, events a few seconds apart are merged
onb-notify-done-note = Finished or a handoff came back: only when you are not looking at that terminal

## 側欄

## 標題列
command-bar = Commands

# 開關旁邊的字
switch-on = On
switch-off = Off
