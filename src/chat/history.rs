//! Every agent's conversations: the ones started in GX, which enter history
//! before their adapter lists them, and the last list each agent gave.

use super::*;

/// Prompts that started with this were gx's own hidden sessions (commit
/// messages); keep them out of the history.
const SIDE_MARK: &str = "[gx]";

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct History {
    rows: Vec<LocalChat>,
    /// What each agent last listed, so its chats show while another is in use.
    #[serde(default)]
    listed: Vec<LocalChat>,
    /// How the sidebar is filtered and folded, the same in every pane.
    #[serde(default)]
    pub(crate) view: SidebarView,
    /// Counts changes, so what's drawn from this is only worked out again then.
    #[serde(skip)]
    pub(crate) revision: u64,
    /// When the other agents were last asked for their lists.
    #[serde(skip)]
    asked: Option<Instant>,
    #[serde(skip)]
    pub(crate) titles: HashMap<String, String>,
}

impl gpui::Global for History {}

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct SidebarView {
    /// Only this agent's chats.
    pub(crate) agent: Option<String>,
    /// Only this project's chats.
    pub(crate) folder: Option<String>,
    pub(crate) collapsed: HashSet<String>,
    /// Projects showing all their chats.
    #[serde(skip)]
    pub(crate) expanded: HashSet<String>,
}

/// How long the other agents' lists are trusted before asking again.
const ASK_AGAIN: Duration = Duration::from_secs(60);

#[derive(serde::Serialize, serde::Deserialize)]
struct LocalChat {
    agent: String,
    row: SessionRow,
    /// The title is the agent's name for the chat, not gx's guess from
    /// the first message.
    #[serde(default)]
    named: bool,
}

impl History {
    pub(crate) fn load() -> Self {
        let mut history: Self = load_state("chat-history")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        history.titles = load_state("titles")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        // Older gx saved its guess from the first message as if you had
        // named the chat, which kept the agent's name from ever showing.
        let guesses: Vec<String> = history
            .titles
            .iter()
            .filter(|(id, title)| history.rows.iter().any(|e| &e.row.id == *id && e.row.title == **title))
            .map(|(id, _)| id.clone())
            .collect();
        for id in guesses {
            history.set_title(&id, None);
        }
        history
    }

    pub(crate) fn set_title(&mut self, id: &str, title: Option<String>) {
        self.revision += 1;
        match title {
            Some(title) => {
                self.titles.insert(id.to_string(), title);
            }
            None => {
                self.titles.remove(id);
            }
        }
        if let Ok(contents) = serde_json::to_string(&self.titles) {
            save_state("titles", &contents);
        }
    }

    pub(crate) fn save(&mut self) {
        self.revision += 1;
        if let Ok(contents) = serde_json::to_string(self) {
            save_state("chat-history", &contents);
        }
    }

    /// Every agent's chats, newest first. `live` is the list
    /// the pane's own agent is giving now.
    fn rows_for(&self, live: &[SessionRow], hidden: &[String]) -> Vec<SessionRow> {
        let with_agent = |entries: &'_ [LocalChat]| {
            entries
                .iter()
                .map(|entry| SessionRow { agent: entry.agent.clone(), ..entry.row.clone() })
                .collect::<Vec<_>>()
        };
        let mut seen: HashMap<(String, String), usize> = HashMap::new();
        let mut rows: Vec<SessionRow> = Vec::new();
        // Rows whose title is still gx's guess from the first message.
        let mut guessed: Vec<bool> = Vec::new();
        let local = self.rows.iter().map(|entry| !entry.named);
        for (mut row, guess) in with_agent(&self.rows)
            .into_iter()
            .zip(local)
            .chain(live.iter().cloned().map(|row| (row, false)))
            .chain(with_agent(&self.listed).into_iter().map(|row| (row, false)))
        {
            if hidden.contains(&row.id) {
                continue;
            }
            let time = |u: &Option<String>| u.as_deref().and_then(history_timestamp);
            match seen.get(&(row.agent.clone(), row.id.clone())) {
                // Continued outside GX since: the later time counts.
                Some(&i) => {
                    if time(&row.updated) > time(&rows[i].updated) {
                        rows[i].updated = row.updated;
                    }
                    if guessed[i] && !self.titles.contains_key(&row.id) {
                        rows[i].title = chat_title(&row.title);
                        guessed[i] = false;
                    }
                }
                None => {
                    seen.insert((row.agent.clone(), row.id.clone()), rows.len());
                    row.title = self
                        .titles
                        .get(&row.id)
                        .cloned()
                        .unwrap_or_else(|| chat_title(&row.title));
                    rows.push(row);
                    guessed.push(guess);
                }
            }
        }
        rows.sort_by_cached_key(|row| {
            std::cmp::Reverse(row.updated.as_deref().and_then(history_timestamp))
        });
        rows
    }

    /// Keep what `agent` listed.
    pub(crate) fn set_listed(&mut self, agent: &str, rows: &[SessionRow]) {
        let replaced = |entry: &LocalChat| entry.agent == agent;
        if self.listed.iter().filter(|entry| replaced(entry)).map(|entry| &entry.row).eq(rows) {
            return;
        }
        self.listed.retain(|entry| !replaced(entry));
        self.listed.extend(rows.iter().map(|row| LocalChat {
            agent: agent.to_string(),
            row: row.clone(),
            named: true,
        }));
        self.save();
    }

    /// Whether to ask the other agents again; says yes once per interval.
    pub(crate) fn due(&self) -> bool {
        self.asked.is_none_or(|at| at.elapsed() >= ASK_AGAIN)
    }
}

/// The conversations in one `session/list` reply, without the ones there is
/// nothing to reopen from.
pub(crate) fn listed_rows(
    agent: &str,
    result: &Value,
    titles: &HashMap<String, String>,
) -> Vec<SessionRow> {
    result["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            let id = s["sessionId"].as_str()?;
            let listed = s["title"].as_str().unwrap_or_default();
            let title = titles.get(id);
            // A session the agent made for a new chat that was never
            // prompted has only a placeholder title. Nothing can be
            // reopened from it, so keep it out of history. A title
            // saved here still names it after a rename or first prompt.
            if listed.trim_start().starts_with(SIDE_MARK) || (title.is_none() && is_placeholder_title(listed)) {
                return None;
            }
            Some(SessionRow {
                agent: agent.to_string(),
                id: id.to_string(),
                title: title.cloned().unwrap_or_else(|| listed.to_string()),
                cwd: s["cwd"].as_str().unwrap_or_default().to_string(),
                updated: s["updatedAt"].as_str().map(str::to_string),
            })
        })
        .collect()
}

/// Ask every other installed agent for its conversations, out of sight.
/// Agents that would first have to be downloaded are left alone.
pub(crate) fn ask_other_agents(current: String, cwd: PathBuf, cx: &mut App) {
    if cfg!(test) || !cx.global::<History>().due() {
        return;
    }
    cx.global_mut::<History>().asked = Some(Instant::now());
    cx.spawn(async move |cx| {
        let found = cx.background_executor().spawn(async move {
            Agent::all()
                .into_iter()
                .filter(|agent| agent.id() != current)
                .filter_map(|agent| agent.find_installed().map(|launch| (agent, launch)))
                .collect::<Vec<_>>()
        });
        for (agent, (bin, args)) in found.await {
            let cwd = cwd.clone();
            cx.spawn(async move |cx| {
                let Ok(acp) = Acp::connect(agent.id(), &bin, &args, &agent.env(), &cwd) else { return };
                let Some(pages) = list_all(acp, cx).await else { return };
                cx.update_global::<History, _>(|history, _| {
                    let rows: Vec<_> = pages
                        .iter()
                        .flat_map(|page| listed_rows(agent.id(), page, &history.titles))
                        .collect();
                    history.set_listed(agent.id(), &rows);
                })
                .ok();
            })
            .detach();
        }
    })
    .detach();
}

/// Every page of an agent's `session/list`; None if it can't list or fails.
/// The agent is stopped when this returns.
async fn list_all(mut acp: Acp, cx: &mut gpui::AsyncApp) -> Option<Vec<Value>> {
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut waiting = acp.request(
        "initialize",
        json!({
            "protocolVersion": 1,
            "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false},
            "clientInfo": {"name": "Vibe", "version": env!("CARGO_PKG_VERSION")}
        }),
    );
    let mut initialized = false;
    let mut cursors = HashSet::new();
    let mut pages = Vec::new();
    while Instant::now() < deadline {
        for incoming in acp.drain() {
            let Incoming::Message(message) = incoming else { return None };
            if message.get("method").is_some() || message["id"].as_u64() != Some(waiting) {
                continue;
            }
            let result = message.get("result")?;
            if !initialized {
                initialized = true;
                result["agentCapabilities"]["sessionCapabilities"].get("list").filter(|l| !l.is_null())?;
                waiting = acp.request("session/list", json!({}));
                continue;
            }
            pages.push(result.clone());
            match result["nextCursor"].as_str().filter(|c| cursors.insert(c.to_string())) {
                Some(cursor) => waiting = acp.request("session/list", json!({"cursor": cursor})),
                None => return Some(pages),
            }
        }
        cx.background_executor().timer(Duration::from_millis(50)).await;
    }
    None
}

impl Gx {
    pub(crate) fn publish_history(&mut self, cx: &mut Context<Self>) {
        let (Some(id), Some(turn)) = (&self.conv.session_id, self.conv.turns.first()) else {
            return;
        };
        let history = cx.global_mut::<History>();
        let agent = self.conv.agent.id().to_string();
        let before = history.rows.iter().position(|e| e.agent == agent && e.row.id == *id).map(|i| history.rows.remove(i));
        // The agent's name once it gave one, else a guess from the first message.
        let (title, named) = match before {
            Some(entry) => (entry.row.title, entry.named),
            None => match self.conv.title.clone().filter(|t| !is_placeholder_title(t)) {
                Some(title) => (title, true),
                None => (chat_title(&turn.prompt), false),
            },
        };
        self.conv.title = Some(history.titles.get(id).cloned().unwrap_or_else(|| title.clone()));
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let row = SessionRow {
            agent: agent.clone(),
            id: id.clone(),
            title,
            cwd: self.workspace.to_string_lossy().into_owned(),
            updated: Some(timestamp.as_secs().to_string()),
        };
        history.rows.insert(0, LocalChat { agent, row, named });
        history.save();
    }

    /// The agent named this conversation: its row in the history takes the name.
    pub(crate) fn keep_agent_title(&mut self, title: &str, cx: &mut Context<Self>) {
        let (Some(id), title) = (&self.conv.session_id, title.trim()) else { return };
        if is_placeholder_title(title) {
            return;
        }
        let agent = self.conv.agent.id();
        let history = cx.global_mut::<History>();
        if let Some(entry) = history.rows.iter_mut().find(|e| e.agent == agent && e.row.id == *id) {
            if entry.named && entry.row.title == title {
                return;
            }
            entry.row.title = title.to_string();
            entry.named = true;
            history.save();
        }
    }

    pub(crate) fn history_rows(&self, cx: &App) -> Vec<SessionRow> {
        cx.global::<History>().rows_for(&self.sessions, &self.hidden)
    }

    pub(crate) fn forget_history(&self, id: &str, cx: &mut Context<Self>) {
        let history = cx.global_mut::<History>();
        history.rows.retain(|entry| entry.row.id != id);
        history.listed.retain(|entry| entry.row.id != id);
        history.set_title(id, None);
        history.save();
    }
}

/// Whether a session's title is only the placeholder its agent gives a
/// session that has no messages yet. Such a session has nothing to reopen, so
/// it stays out of history. OpenCode calls them "New session - <timestamp>";
/// others leave the title out or call it "Untitled".
pub(crate) fn is_placeholder_title(title: &str) -> bool {
    let title = title.trim();
    if title.is_empty() {
        return true;
    }
    let lower = title.to_ascii_lowercase();
    if matches!(lower.as_str(), "untitled" | "new session" | "new conversation") {
        return true;
    }
    // e.g. "New session - 2026-12-04T05:52:20.130Z"
    lower.strip_prefix("new session - ").is_some_and(|rest| {
        let bytes = rest.as_bytes();
        bytes.len() >= 20
            && bytes[4] == b'-'
            && bytes[7] == b'-'
            && bytes[10] == b't'
            && rest.ends_with('z')
    })
}

/// Make a short task label from the request's action and subject. Also used
/// for older adapter entries that still use the prompt as their title.
pub(crate) fn chat_title(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    // Referencing an older chat often brings its entire title into the prompt.
    let text = if text.to_lowercase().starts_with("the earlier chat ") {
        text.split_once('"')
            .and_then(|(_, rest)| rest.split_once('"'))
            .map_or(text.as_str(), |(_, request)| request)
    } else {
        &text
    };
    let text = text.trim_matches(|c: char| {
        c.is_whitespace() || matches!(c, '“' | '”' | '"' | '`' | '#' | '>')
    });
    let lower = text.to_ascii_lowercase();
    let actions = [
        "add",
        "build",
        "change",
        "check",
        "compare",
        "create",
        "debug",
        "design",
        "explain",
        "fix",
        "improve",
        "implement",
        "move",
        "remove",
        "rename",
        "replace",
        "review",
        "switch",
        "test",
        "update",
    ];
    let last_request = [
        "we should ",
        "please ",
        "can you ",
        "could you ",
        "i want to ",
        "i need to ",
    ]
    .iter()
    .filter_map(|prefix| {
        lower
            .rmatch_indices(prefix)
            .next()
            .map(|(i, _)| i + prefix.len())
    })
    .filter(|start| {
        actions
            .iter()
            .any(|verb| lower[*start..].starts_with(&format!("{verb} ")))
    })
    .max();
    let request = last_request.map_or(text, |start| &text[start..]);
    let end = [
        ". ",
        "! ",
        "? ",
        "; ",
        ", ",
        " so that ",
        " so users ",
        " so i ",
        " because ",
        " and then ",
    ]
    .iter()
    .filter_map(|sep| request.find(sep))
    .min()
    .unwrap_or(request.len());
    let words = request[..end]
        .split_whitespace()
        .take_while(|word| !word.contains("://"))
        .take(8)
        .collect::<Vec<_>>();
    let mut title = words.join(" ");
    if title.chars().count() > 58 {
        let limit = title.char_indices().nth(58).map_or(title.len(), |(i, _)| i);
        title.truncate(title[..limit].rfind(' ').unwrap_or(limit));
    }
    let title = title.trim_matches(|c: char| c.is_whitespace() || ".,!?;:`\u{2026}".contains(c));
    let Some(first) = title.chars().next() else {
        return "New conversation".into();
    };
    format!("{}{}", first.to_uppercase(), &title[first.len_utf8()..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_focus_on_the_requested_work() {
        assert_eq!(
            chat_title("Could you add port forwarding so users can share their apps?"),
            "Add port forwarding"
        );
        assert_eq!(
            chat_title(
                "the earlier chat \"Build public sharing\" is old. We should switch to Cloudflare Quick Tunnels!"
            ),
            "Switch to Cloudflare Quick Tunnels"
        );
        assert_eq!(
            chat_title("💡 Please fix café navigation, it gets stuck."),
            "Fix café navigation"
        );
        assert_eq!(chat_title(""), "New conversation");
    }

    #[test]
    fn placeholder_titles_mark_chats_with_nothing_to_reopen() {
        assert!(is_placeholder_title(""));
        assert!(is_placeholder_title("Untitled"));
        assert!(is_placeholder_title("New session"));
        assert!(is_placeholder_title("New session - 2026-12-04T05:52:20.130Z"));
        assert!(is_placeholder_title("New conversation"));
        assert!(!is_placeholder_title("Fix the sidebar"));
        assert!(!is_placeholder_title("New session - planning"));
        assert!(!is_placeholder_title("New session - 2026-12-04"));
    }

    #[test]
    fn local_worktree_chats_appear_before_the_adapter_lists_them() {
        let row = |id: &str, cwd: &str, title: &str, updated: &str| SessionRow {
            agent: "codex".into(),
            id: id.into(),
            cwd: cwd.into(),
            title: title.into(),
            updated: Some(updated.into()),
        };
        let mut history = History {
            rows: vec![LocalChat {
                agent: "codex".into(),
                row: row("new", "/worktrees/new", "Fix tunnel sharing", "1796360400"),
                named: false,
            }],
            ..History::default()
        };
        let old = row(
            "old",
            "/worktrees/new",
            "Please check the build",
            "2026-11-01T12:00:00Z",
        );
        let rows = history.rows_for(&[old.clone()], &[]);
        assert_eq!(
            rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
            ["new", "old"]
        );
        assert_eq!(rows[0].cwd, "/worktrees/new");
        assert_eq!(rows[1].title, "Check the build");
        // Another agent's chats show beside the live agent's.
        history.listed.push(LocalChat {
            agent: "claude".into(),
            row: row("other", "/repo", "Fix login", "2026-10-01T12:00:00Z"),
            named: true,
        });
        let rows = history.rows_for(&[old.clone()], &[]);
        assert_eq!(
            rows.iter().map(|row| (row.agent.as_str(), row.id.as_str())).collect::<Vec<_>>(),
            [("codex", "new"), ("codex", "old"), ("claude", "other")]
        );
        history.listed.clear();

        // The agent's own name replaces gx's guess from the first message.
        let named = row("new", "/worktrees/new", "Tunnel sharing fix", "2026-11-02T12:00:00Z");
        assert_eq!(history.rows_for(&[named], &[])[0].title, "Tunnel sharing fix");

        history.titles.insert("new".into(), "Public links".into());
        let stale = row(
            "new",
            "/worktrees/new",
            "Original prompt",
            "2026-11-02T12:00:00Z",
        );
        let rows = history.rows_for(&[old, stale], &[]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].title, "Public links");
    }
}
