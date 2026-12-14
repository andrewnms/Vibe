//! Projects and task worktrees: creating, merging and removing tasks.

use super::*;

impl Shell {
    pub(super) fn close_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.switcher = false;
        if let Some(v) = self.view(self.focused) {
            window.focus(&v.gx.read(cx).focus);
        }
        cx.notify();
    }

    /// Read each project's worktrees and branch from git. A worktree whose chat has
    /// a title gets a branch named after it, in place of gx/task-k3x9a.
    pub(super) fn refresh_tasks(&mut self, cx: &mut Context<Self>) {
        self.worktree_scan += 1;
        if !self.worktree_loading {
            self.scan_tasks(cx);
        }
    }

    fn scan_tasks(&mut self, cx: &mut Context<Self>) {
        self.worktree_loading = true;
        self.external_loading = true;
        let scan = self.worktree_scan;
        let projects = self.projects.clone();
        let titles: HashMap<PathBuf, String> = self
            .views
            .iter()
                        .filter_map(|v| v.gx.read(cx).conv.title.clone().map(|t| (v.path.clone(), t)))
            .collect();
        let local = cx.background_executor().spawn(async move {
            let mut branches = HashMap::new();
            let mut tasks = HashMap::new();
            for p in projects {
                if let Ok(branch) = git(&p, &["rev-parse", "--abbrev-ref", "HEAD"]) {
                    branches.insert(p.clone(), branch.trim().to_string());
                    let mut copies = list_worktrees(&p);
                    for wt in copies.iter_mut().filter(|wt| wt.managed()) {
                        if let Some(new) = titles.get(&wt.path).and_then(|t| rename_task_branch(&p, &wt.branch, t)) {
                            wt.branch = new;
                        }
                    }
                    tasks.insert(p, copies);
                }
            }
            (branches, tasks)
        });
        let mut projects = self.projects.clone();
        projects.extend(self.views.iter().map(|v| v.path.clone()));
        let background = cx.background_executor().spawn(async move { external_worktrees::discover(&projects) });
        cx.spawn(async move |this, cx| {
            let (mut branches, mut tasks) = local.await;
            if this.update(cx, |this, cx| {
                this.worktree_loading = false;
                if this.worktree_scan == scan {
                    branches.retain(|path, _| this.projects.contains(path));
                    tasks.retain(|path, _| this.projects.contains(path));
                    this.branches = branches;
                    this.tasks = tasks;
                } else {
                    this.scan_tasks(cx);
                }
                cx.notify();
            }).is_err() {
                return;
            }
            let found = background.await;
            let _ = this.update(cx, |this, cx| {
                if this.worktree_scan == scan {
                    this.external_worktrees = found;
                    this.external_loading = false;
                    cx.notify();
                }
            });
        }).detach();
    }

    /// Whether a chat is working (or saving edits) in this folder right now.
    pub(super) fn folder_busy(&self, path: &Path, cx: &gpui::App) -> bool {
        self.views.iter().any(|v| {
            let g = v.gx.read(cx);
            (g.workspace == path && (g.busy() || g.has_unsettled_file_edits()))
                || g.split_chats.iter().any(|(_, chat)| {
                    let chat = chat.read(cx);
                    chat.workspace == path && chat.busy()
                })
        })
    }

    /// "+ New chat": a conversation in the project's folder. If another chat
    /// is already working there, the new one gets a worktree (on its own
    /// worktree on its own branch) so the two can't overwrite each other's
    /// edits. "+ New chat in new worktree" asks for one regardless.
    pub(super) fn new_chat(&mut self, project: PathBuf, want_copy: bool, window: &mut Window, cx: &mut Context<Self>) {
        let is_git = self.branches.contains_key(&project);
        if !is_git && self.worktree_loading && self.folder_busy(&project, cx) {
            let probe = project.clone();
            let task = cx.background_executor().spawn(async move {
                git(&probe, &["rev-parse", "--abbrev-ref", "HEAD"]).is_ok()
            });
            cx.spawn_in(window, async move |this, cx| {
                let is_git = task.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.open_project_chat(project, want_copy, is_git, window, cx);
                });
            }).detach();
        } else {
            self.open_project_chat(project, want_copy, is_git, window, cx);
        }
    }

    fn open_project_chat(&mut self, project: PathBuf, want_copy: bool, is_git: bool, window: &mut Window, cx: &mut Context<Self>) {
        let busy = self.folder_busy(&project, cx);
        if is_git && (want_copy || busy) {
            let why = (busy && !want_copy).then(|| {
                format!("Another chat is working in {}, so this one is in its own worktree. Apply it when it's done.", folder_name(&project))
            });
            self.new_task(project, None, why, window, cx);
        } else {
            self.new_workspace(project, window, cx);
        }
    }

    /// A chat in a new worktree of `project`, branching from the branch
    /// `from` (a checkout of it) is on, or the project's own. `why` is shown
    /// in the new chat.
    pub(super) fn new_task(&mut self, project: PathBuf, from: Option<PathBuf>, why: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.new_task_with_reply(project, from, why, window, cx, None);
    }

    pub(super) fn new_task_with_reply(
        &mut self, project: PathBuf, from: Option<PathBuf>, why: Option<String>,
        window: &mut Window, cx: &mut Context<Self>, reply: Option<std::sync::mpsc::Sender<Result<serde_json::Value, String>>>,
    ) {
        if self.working.is_some() {
            if let Some(reply) = reply {
                let _ = reply.send(Err("A workspace operation is already in progress.".into()));
            }
            return;
        }
        self.working = Some("Creating a worktree…".into());
        self.error = None;
        self.notice = None;
        cx.notify();
        let task = cx.background_executor().spawn(async move { create_worktree(&project, from.as_deref().unwrap_or(&project)) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let result = this.update_in(cx, |this, window, cx| {
                this.working = None;
                let outcome = match result {
                    Ok(path) => {
                        this.refresh_tasks(cx);
                        this.activate_path(path, window, cx);
                        if let (Some(why), Some(v)) = (why, this.view(this.focused)) {
                            v.gx.update(cx, |g, cx| {
                                g.show_flash(why);
                                cx.notify();
                            });
                        }
                        Ok(serde_json::json!({"workspace": this.focused}))
                    }
                    Err(e) => {
                        // Started from a pane, the switcher isn't open to show it.
                        if !this.switcher {
                            if let Some(v) = this.view(this.focused) {
                                let msg = format!("Couldn't create a worktree: {e}");
                                v.gx.update(cx, |g, cx| {
                                    g.show_flash(msg);
                                    cx.notify();
                                });
                            }
                        }
                        this.error = Some(e.clone());
                        Err(e)
                    }
                };
                cx.notify();
                outcome
            }).map_err(|e| e.to_string()).and_then(|result| result);
            if let Some(reply) = reply {
                let _ = reply.send(result);
            }
        })
        .detach();
    }

    /// Apply a worktree: commit what its chat changed and merge its branch into
    /// the branch it came from.
    pub(super) fn merge_task(&mut self, project: PathBuf, wt: Worktree, cx: &mut Context<Self>) {
        if self.working.is_some() {
            return;
        }
        let title = self
            .views
            .iter()
            .filter(|v| v.path == wt.path)
            .find_map(|v| v.gx.read(cx).conv.title.clone())
            .unwrap_or_else(|| wt.branch.trim_start_matches("gx/").to_string());
        if self.folder_busy(&wt.path, cx) {
            self.error = Some("This worktree's chat is still working. Apply it once it's done.".into());
            self.notice = None;
            cx.notify();
            return;
        }
        self.working = Some(format!("Applying to {}…", wt.base.as_deref().unwrap_or("your project")));
        self.error = None;
        self.notice = None;
        cx.notify();
        let task = cx.background_executor().spawn(async move { merge_worktree(&project, &wt, &title) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.working = None;
                match result {
                    Ok(msg) => this.notice = Some(msg),
                    Err(e) => this.error = Some(e),
                }
                this.refresh_tasks(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Discard a worktree (two clicks). Its unapplied work is backed up first.
    pub(super) fn remove_task(&mut self, project: PathBuf, wt: Worktree, window: &mut Window, cx: &mut Context<Self>) {
        if self.confirm_remove.as_ref() != Some(&wt.path) {
            self.confirm_remove = Some(wt.path.clone());
            cx.notify();
            return;
        }
        self.confirm_remove = None;
        // Close its views first, so their agents and terminals stop. A pane
        // showing it shows the project instead.
        let gone: Vec<u64> = self.views.iter().filter(|v| v.path == wt.path).map(|v| v.id).collect();
        if !gone.is_empty() {
            let fallback = self
                .views
                .iter()
                .find(|v| v.path == project && !self.layout.contains(v.id))
                .map(|v| v.id)
                .unwrap_or_else(|| self.open_view(project.clone(), window, cx));
            let mut used_fallback = false;
            for id in &gone {
                if self.layout.contains(*id) {
                    if used_fallback {
                        if let Some(l) = self.layout.clone().remove(*id) {
                            self.layout = l;
                        }
                    } else {
                        self.layout.replace(*id, fallback);
                        used_fallback = true;
                    }
                }
                self.hide(*id, cx);
            }
            self.views.retain(|v| !gone.contains(&v.id));
            if gone.contains(&self.focused) {
                self.focused = self.shown_ids()[0];
            }
            self.switcher = true;
            window.focus(&self.focus);
        }
        self.working = Some(if wt.has_work() { "Discarding…".to_string() } else { "Clearing…".to_string() });
        self.error = None;
        self.notice = None;
        cx.notify();
        let task = cx.background_executor().spawn(async move { remove_worktree(&project, &wt) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.working = None;
                match result {
                    Ok(msg) => this.notice = Some(msg),
                    Err(e) => this.error = Some(e),
                }
                this.refresh_tasks(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn choose_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Open".into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(path) = paths.into_iter().next() {
                    this.update_in(cx, |this, window, cx| this.open_local_project(this.focused, path, window, cx)).ok();
                }
            }
        })
        .detach();
    }
}
