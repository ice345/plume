//! 並行執行（M4-06）：同一個任務交給幾個代理，各自一個 worktree；做完後比較，採用一個。
//!
//! - 開始：在來源終端的倉庫裡，從你現在看到的樣子（含沒提交的變更）為每個代理開一個 worktree
//!   （`<倉庫>/.plume/worktrees/p-N-<名稱>`，分支 `plume/p-N-<名稱>`；`/.plume/` 加進本機的
//!   `info/exclude`，不會出現在變更裡），各開一張交給新代理的交接（可以修改檔案）。送出、
//!   推進、結果都沿用交接；lane 跟著它的交接。
//! - 量：lane 結束後量它的 worktree 相對基準提交的所有變更，記下代理回報的測試、用時。
//! - 採用：把那個 worktree 相對基準提交的變更（含新檔案、二進位）套到原本的工作目錄
//!   （先檢查套不套得上；套不上就什麼都不改，分支留著讓人自己合併）。
//! - 清掉：拿掉 worktree 與分支。還沒採用任何一個時要明確要求。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use anyhow::{Context as _, Result, anyhow, bail};
use plume_agents::AgentState;
use plume_git::Repo;
use plume_handoff::run::lane_names;
use plume_handoff::{
    DiffMode, Handoff, Lane, Permission, Run, RunRef, RunSpec, Sender, Spec, Target, Tests,
};
use plume_i18n::t;
use plume_ipc::{Event, Response, RunAction};

use super::{State, now_ms};

/// worktree 放在倉庫裡的這個目錄。
const DIR: &str = ".plume/worktrees";
/// 一次最多幾個代理。
const MAX_LANES: usize = 6;

#[derive(Default)]
pub(super) struct Runs {
    map: BTreeMap<u64, Run>,
    next: u64,
    /// 正在量（ticker 不再開一個）。
    measuring: bool,
}

impl Runs {
    fn next_id(&self) -> u64 {
        self.next.max(1)
    }

    pub(super) fn needs_measure(&self) -> bool {
        !self.measuring
            && self
                .map
                .values()
                .any(|r| !r.cleaned && r.lanes.iter().any(|l| l.state.finished() && !l.measured))
    }
}

impl State {
    /// daemon 啟動時讀回並行執行（在讀回交接之後：lane 跟上它的交接）。
    pub(super) fn load_runs(&self) {
        let Some((rows, last)) = self.read_store("讀取並行執行", |s| {
            Ok((s.runs(self.workspace)?, s.last_run_id()?))
        }) else {
            return;
        };
        let mut changed = Vec::new();
        {
            let book = self.handoffs.lock().unwrap();
            let mut runs = self.runs.lock().unwrap();
            runs.next = last.max(0) as u64 + 1;
            for (id, body) in rows {
                match serde_json::from_str::<Run>(&body) {
                    Ok(mut r) => {
                        let mut c = false;
                        for l in r.lanes.clone() {
                            if let Some(h) = book.get(l.handoff) {
                                c |= r.follow(h);
                            }
                        }
                        if c {
                            changed.push(r.clone());
                        }
                        runs.map.insert(r.id, r);
                    }
                    Err(e) => log::warn!("並行執行 p-{id} 讀不出來：{e}"),
                }
            }
        }
        for r in changed {
            self.save_run(&r);
        }
    }

    fn save_run(&self, r: &Run) {
        match serde_json::to_string(r) {
            Ok(body) => {
                self.with_store("記下並行執行", |s| {
                    s.save_run(self.workspace, r.id as i64, &body)
                });
            }
            Err(e) => log::warn!("並行執行 {} 存不下來：{e}", r.label()),
        }
    }

    fn announce_run(&self, r: &Run) {
        if self.stopping.load(Ordering::Relaxed) {
            return;
        }
        self.save_run(r);
        let _ = self.events.send(Event::Run {
            run: Box::new(r.clone()),
        });
    }

    /// lane 的交接改了：lane 跟著改。
    pub(super) fn run_follow(&self, h: &Handoff) {
        let Some(rr) = &h.run else {
            return;
        };
        let r = {
            let mut runs = self.runs.lock().unwrap();
            let Some(r) = runs.map.get_mut(&rr.id) else {
                return;
            };
            if !r.follow(h) {
                return;
            }
            r.clone()
        };
        self.announce_run(&r);
    }

    /// 開始一次並行執行（阻塞：跑 git、開 worktree）。
    pub(super) fn parallel_create(self: &Arc<Self>, spec: RunSpec) -> Result<Response> {
        let task = spec.task.trim().to_owned();
        if task.is_empty() {
            bail!(t!("err-need-task"));
        }
        if spec.agents.is_empty() {
            bail!(t!("d-need-agents"));
        }
        if spec.agents.len() > MAX_LANES {
            bail!(t!("d-max-lanes", n = MAX_LANES));
        }
        for a in &spec.agents {
            let ok = self
                .detector
                .manifest(a)
                .is_some_and(|m| m.start("", false).is_some());
            if !ok {
                bail!(t!("d-unknown-agent", agent = a));
            }
        }
        let from = self.entry(spec.from)?;
        let cwd = self
            .session_dir(&from)
            .ok_or_else(|| anyhow!(t!("d-unknown-cwd", id = spec.from)))?;
        let repo = self
            .repos
            .find(&cwd)
            .ok_or_else(|| anyhow!(t!("d-run-not-git", path = cwd.display().to_string())))?;
        let changes = repo.changes()?;
        let head = changes
            .head
            .sha
            .clone()
            .ok_or_else(|| anyhow!(t!("d-run-no-commit")))?;
        // 代理從你現在看到的樣子開始：沒提交的變更先存成一個提交（不動你的分支、index 與檔案），
        // worktree 從它開出。之後量變更、採用都相對它，所以不會把你的變更再套一次。
        let dirty = !changes.files.is_empty();
        let base = if dirty && !spec.committed_only {
            repo.stash_commit("Plume: 並行執行開始時的工作目錄")?
                .unwrap_or_else(|| head.clone())
        } else {
            head.clone()
        };
        // 終端在倉庫的子目錄裡時，lane 也從 worktree 的同一個子目錄開始。
        let rel = cwd
            .strip_prefix(repo.root())
            .map(Path::to_path_buf)
            .unwrap_or_default();
        repo.exclude("/.plume/")?;
        let id = {
            let mut runs = self.runs.lock().unwrap();
            let id = runs.next_id();
            runs.next = id + 1;
            id
        };
        let names = lane_names(&spec.agents);
        let mut opened: Vec<(PathBuf, String)> = Vec::new();
        for name in &names {
            let path = repo.root().join(DIR).join(format!("p-{id}-{name}"));
            let branch = format!("plume/p-{id}-{name}");
            let res = repo.branch_exists(&branch).and_then(|exists| {
                if exists {
                    bail!(t!("d-branch-exists", branch = &branch));
                }
                repo.add_worktree(&path, &branch, Some(&base))
            });
            if let Err(e) = res {
                for (p, b) in &opened {
                    let _ = repo.remove_worktree(p, true);
                    let _ = repo.delete_branch(b);
                }
                return Err(e.context(t!("d-worktree-failed", lane = name.as_str())));
            }
            opened.push((path, branch));
        }

        let now = now_ms();
        let sender = Sender {
            session: spec.from,
            terminal: from.terminal,
            agent: from.agent.lock().unwrap().arbiter.status().agent.clone(),
        };
        let acceptance = spec.acceptance.trim().to_owned();
        let short = &head[..head.len().min(7)];
        let mut run = Run {
            id,
            from: sender.clone(),
            task: task.clone(),
            acceptance: acceptance.clone(),
            root: repo.root().to_path_buf(),
            base: base.clone(),
            branch: changes.head.branch.clone(),
            lanes: Vec::new(),
            adopted: None,
            cleaned: false,
            note: dirty.then(|| {
                let stat = changes.stat().to_string();
                if spec.committed_only {
                    t!("d-dirty-note", stat = stat, short = short)
                } else {
                    t!("d-carried-note", stat = stat, short = short)
                }
            }),
            created: now,
            updated: now,
        };
        // 交接與並行執行在同一段鎖裡放進去（先交接、後並行執行，和別處的順序一樣）：
        // 送出交接要先拿交接的鎖，所以一送出、宣布，lane 就跟得上。
        let handoffs: Vec<Handoff> = {
            let mut book = self.handoffs.lock().unwrap();
            let handoffs = spec
                .agents
                .iter()
                .zip(&names)
                .zip(&opened)
                .map(|((agent, name), (path, branch))| {
                    let lane_spec = Spec {
                        from: spec.from,
                        to: Target::New {
                            agent: agent.clone(),
                        },
                        task: task.clone(),
                        acceptance: acceptance.clone(),
                        summary: false,
                        output: None,
                        notes: None,
                        diff: DiffMode::None,
                        permission: Permission::Write,
                        draft: false,
                    };
                    let dir = Some(path.join(&rel))
                        .filter(|d| d.is_dir())
                        .unwrap_or_else(|| path.clone());
                    let worktree = plume_handoff::Worktree {
                        root: path.clone(),
                        branch: Some(branch.clone()),
                        head: Some(base.clone()),
                        ..Default::default()
                    };
                    book.insert_new(|hid| {
                        let mut h = Handoff::new(
                            hid,
                            &lane_spec,
                            sender.clone(),
                            Some(dir),
                            Some(worktree),
                            None,
                            now,
                        );
                        h.run = Some(RunRef {
                            id,
                            others: names.iter().filter(|n| *n != name).cloned().collect(),
                        });
                        run.lanes.push(Lane {
                            name: name.clone(),
                            agent: agent.clone(),
                            handoff: hid,
                            worktree: path.clone(),
                            branch: branch.clone(),
                            state: h.state,
                            stat: None,
                            tests: None,
                            took: None,
                            result: None,
                            error: None,
                            measured: false,
                        });
                        h
                    })
                })
                .collect();
            self.runs.lock().unwrap().map.insert(id, run.clone());
            handoffs
        };
        log::info!("並行執行 {}：{} 個代理", run.label(), run.lanes.len());
        self.announce_run(&run);
        for h in &handoffs {
            self.announce(h);
        }
        self.kick();
        Ok(Response::Run { run: Box::new(run) })
    }

    pub(super) fn run_list(&self) -> Response {
        Response::Runs {
            runs: self.runs.lock().unwrap().map.values().cloned().collect(),
        }
    }

    /// 量結束了的 lane：相對基準提交的變更、代理回報的測試（阻塞：跑 git）。
    pub(super) fn measure_runs(&self) {
        let todo: Vec<(u64, usize, PathBuf, String, u64)> = {
            let mut runs = self.runs.lock().unwrap();
            if runs.measuring {
                return;
            }
            runs.measuring = true;
            runs.map
                .values()
                .filter(|r| !r.cleaned)
                .flat_map(|r| {
                    r.lanes
                        .iter()
                        .enumerate()
                        .filter(|(_, l)| l.state.finished() && !l.measured)
                        .map(|(i, l)| (r.id, i, l.worktree.clone(), r.base.clone(), l.handoff))
                })
                .collect()
        };
        let mut results = Vec::new();
        for (run, i, worktree, base, handoff) in todo {
            let stat = Repo::discover(&worktree)
                .ok()
                .flatten()
                .and_then(|r| r.changes_since(&base).ok())
                .map(|c| c.stat());
            let session = self
                .handoffs
                .lock()
                .unwrap()
                .get(handoff)
                .and_then(|h| h.to_session);
            let tests = session
                .and_then(|s| self.entry(s).ok())
                .and_then(|e| e.agent.lock().unwrap().arbiter.status().tests)
                .map(|p| Tests {
                    passed: p.done,
                    total: p.total,
                });
            results.push((run, i, stat, tests));
        }
        let changed: Vec<Run> = {
            let mut runs = self.runs.lock().unwrap();
            runs.measuring = false;
            let mut changed: Vec<u64> = Vec::new();
            for (run, i, stat, tests) in results {
                if let Some(l) = runs.map.get_mut(&run).and_then(|r| r.lanes.get_mut(i)) {
                    l.stat = stat;
                    l.tests = tests.or(l.tests);
                    l.measured = true;
                    if !changed.contains(&run) {
                        changed.push(run);
                    }
                }
            }
            changed
                .iter()
                .filter_map(|id| runs.map.get(id).cloned())
                .collect()
        };
        for r in changed {
            self.announce_run(&r);
        }
    }

    /// 採用時套上去的 patch 留在哪裡（socket 旁邊）。
    fn adopted_patch(&self, run: u64) -> PathBuf {
        plume_ipc::sibling(&self.socket, &format!("adopted-p-{run}.patch"))
    }

    /// 採用一個 lane、復原、清掉 worktree（阻塞：跑 git）。
    pub(super) fn run_act(self: &Arc<Self>, id: u64, action: RunAction) -> Result<Response> {
        let run = self
            .runs
            .lock()
            .unwrap()
            .map
            .get(&id)
            .cloned()
            .ok_or_else(|| anyhow!(t!("cli-no-run", id = id)))?;
        if run.cleaned {
            bail!(t!("d-run-cleaned", run = run.label()));
        }
        let main = Repo::discover(&run.root)?
            .ok_or_else(|| anyhow!(t!("d-no-longer-git", path = run.root.display().to_string())))?;
        let update = |f: &dyn Fn(&mut Run)| -> Run {
            let mut runs = self.runs.lock().unwrap();
            let r = runs.map.get_mut(&id).expect("run exists");
            f(r);
            r.updated = now_ms();
            r.clone()
        };
        let run = match action {
            RunAction::Adopt { lane } => {
                let i = run.pick(&lane).ok_or_else(|| {
                    anyhow!(t!(
                        "d-no-lane",
                        run = run.label(),
                        lane = &lane,
                        n = run.lanes.len()
                    ))
                })?;
                if let Some(a) = run.adopted {
                    bail!(t!(
                        "d-already-adopted",
                        run = run.label(),
                        lane = &run.lanes[a].name
                    ));
                }
                let l = &run.lanes[i];
                if !l.state.finished() {
                    bail!(t!("d-adopt-wait", lane = &l.name, state = l.state.name()));
                }
                let wt = Repo::discover(&l.worktree)?
                    .ok_or_else(|| anyhow!(t!("d-worktree-gone", lane = &l.name)))?;
                let mut patch = wt.snapshot(&run.base)?;
                if patch.is_empty() {
                    bail!(t!("d-lane-no-changes", lane = &l.name));
                }
                let mut fits = main.apply(&patch, true);
                // 你在這段時間也改過附近：合得起來就用合好的那一份，有衝突才放棄。
                if fits.is_err()
                    && let Ok(Some(merged)) = main.merge_patch(&patch)
                    && !merged.is_empty()
                    && main.apply(&merged, true).is_ok()
                {
                    patch = merged;
                    fits = Ok(());
                }
                fits.map_err(|e| {
                    // 代理通常沒有自己提交：變更只在資料夾裡，分支上什麼都沒有。
                    let uncommitted = wt.changes().map_or(true, |c| !c.files.is_empty());
                    anyhow!(t!(
                        "d-adopt-conflict",
                        e = e.to_string(),
                        lane = &l.name,
                        path = l.worktree.display().to_string(),
                        branch = &l.branch,
                        committed = if uncommitted { "no" } else { "yes" }
                    ))
                })?;
                // 先留著這份 patch：「復原」拿掉的就是套上去的這些，不是 worktree 之後又變了的。
                let kept = self.adopted_patch(id);
                std::fs::write(&kept, &patch).with_context(|| format!("{}", kept.display()))?;
                main.apply(&patch, false)?;
                log::info!("並行執行 {}：採用 {}", run.label(), l.name);
                update(&|r| r.adopted = Some(i))
            }
            RunAction::Undo => {
                let Some(l) = run.adopted.map(|i| &run.lanes[i]) else {
                    bail!(t!("d-nothing-adopted", run = run.label()));
                };
                let kept = self.adopted_patch(id);
                let patch =
                    std::fs::read(&kept).map_err(|_| anyhow!(t!("d-undo-lost", lane = &l.name)))?;
                main.unapply(&patch).map_err(|e| {
                    anyhow!(t!("d-undo-conflict", lane = &l.name, e = e.to_string()))
                })?;
                let _ = std::fs::remove_file(&kept);
                log::info!("並行執行 {}：復原採用", run.label());
                update(&|r| r.adopted = None)
            }
            RunAction::Clean {
                discard,
                open_terminals,
            } => {
                if let Some(l) = run.lanes.iter().find(|l| l.state.active()) {
                    bail!(t!("d-clean-wait", lane = &l.name, state = l.state.name()));
                }
                let worktrees: Vec<PathBuf> =
                    run.lanes.iter().map(|l| l.worktree.clone()).collect();
                let open = self.terminals_in(&worktrees);
                let names = |open: &[&(u64, PathBuf)]| {
                    open.iter()
                        .map(|(id, dir)| {
                            let lane = run.lanes.iter().find(|l| &l.worktree == dir);
                            t!(
                                "d-terminal-lane",
                                id = *id,
                                lane = lane.map_or("?", |l| l.name.as_str())
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(&t!("list-sep"))
                };
                // 交接做完之後使用者可能又叫它做別的（交接單停在「已完成」）：代理還在做事、
                // 或停下來等人，拿掉資料夾會毀掉它正在寫的東西。這個沒有例外。
                let busy: Vec<_> = open
                    .iter()
                    .filter(|(id, _)| {
                        self.entry(*id).is_ok_and(|e| {
                            matches!(
                                e.agent.lock().unwrap().arbiter.status().state,
                                AgentState::Working | AgentState::Blocked
                            )
                        })
                    })
                    .collect();
                if !busy.is_empty() {
                    bail!(t!("d-clean-busy", list = names(&busy)));
                }
                if run.adopted.is_none() && !discard {
                    bail!(t!("d-clean-force"));
                }
                // 代理做完了，終端通常還開著（停在 worktree 裡的 shell）：拿掉資料夾會讓它們停在
                // 不存在的地方。先說，加 --force 才照清。
                if !open.is_empty() && !open_terminals {
                    bail!(t!(
                        "d-clean-open",
                        list = names(&open.iter().collect::<Vec<_>>())
                    ));
                }
                let mut errors = Vec::new();
                for l in &run.lanes {
                    if l.worktree.exists()
                        && let Err(e) = main.remove_worktree(&l.worktree, true)
                    {
                        errors.push(format!("{}：{e:#}", l.name));
                        continue;
                    }
                    if main.branch_exists(&l.branch).unwrap_or(false)
                        && let Err(e) = main.delete_branch(&l.branch)
                    {
                        errors.push(format!("{}：{e:#}", l.name));
                    }
                }
                // 空了的 .plume/worktrees、.plume 也拿掉（不是空的就留著）。
                let _ = std::fs::remove_dir(run.root.join(DIR));
                let _ = std::fs::remove_dir(run.root.join(".plume"));
                if !errors.is_empty() {
                    bail!(t!("d-clean-partial", errors = errors.join("; ")));
                }
                let _ = std::fs::remove_file(self.adopted_patch(id));
                log::info!("並行執行 {}：清掉 worktree", run.label());
                update(&|r| r.cleaned = true)
            }
        };
        self.announce_run(&run);
        Ok(Response::Run { run: Box::new(run) })
    }
}
