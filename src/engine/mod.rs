//! The conversation engine: one conversation with a coding agent over ACP,
//! without any of the window around it.
//!
//! `Conversation` owns the connection to the agent, the requests waiting on
//! it, what the agent can do and is set to (models, modes, effort, access),
//! and the transcript it streams back. It takes no `gpui::Context` and
//! knows nothing about panes, menus or focus: the desktop view (`chat::Gx`)
//! drives it, reads its state to draw, and handles the `Event`s it raises.
//!
//! Not yet separate: turns still carry decoded images (`media::Media`,
//! `compose::Attachment`) and the view's fold state, and the responses to
//! gx's own requests are still handled by the view (`chat::incoming`).

pub mod format;
pub mod model;
mod steer;
mod updates;

use std::collections::{HashMap, VecDeque};

use serde_json::{json, Value};

use crate::{
    access::Access,
    acp::{Acp, Agent, AuthMethod},
    compose,
};
use model::{ConfigSelect, Draft, ModeOption, ModelOption, Pending, Status, Turn};

/// Something the view should show or do, raised while handling the agent.
#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// A short message that goes away by itself.
    Flash(String),
}

pub struct Conversation {
    pub agent: Agent,
    /// The running agent, once it's started.
    pub acp: Option<Acp>,
    pub status: Status,
    /// Requests sent to the agent and not yet answered, by id.
    pub pending: HashMap<u64, Pending>,
    pub session_id: Option<String>,
    pub title: Option<String>,
    pub turns: Vec<Turn>,
    /// The agent is replaying a reopened conversation.
    pub replaying: bool,
    /// The replayed prompt being put back together, by message id.
    pub last_user_msg: Option<String>,
    /// A message being left out (start-up chatter), so its later chunks are too.
    pub muted_msg: Option<String>,

    pub models: Vec<ModelOption>,
    pub model: Option<String>,
    pub modes: Vec<ModeOption>,
    pub mode: Option<String>,
    /// The agent lists modes the older way (session/set_mode), not as a config option.
    pub legacy_modes: bool,
    /// The agent lists models in the older `models` field, set with `session/set_model`.
    pub legacy_models: bool,
    /// Reasoning effort, when the agent lets you choose it.
    pub effort: Option<ConfigSelect>,
    /// The agent's slash commands.
    pub commands: Vec<compose::Command>,
    /// Context window use from the agent: (tokens used, window size).
    pub context: Option<(u64, u64)>,
    /// The message the agent guesses you'll send next, and the session it
    /// guessed it for (see `suggestion`).
    pub predicted: Option<(String, String)>,
    /// How much the agent may do without asking (see `crate::access`).
    pub access: Access,

    /// What the agent said it can do when it started.
    pub auth_methods: Vec<AuthMethod>,
    pub can_list_sessions: bool,
    pub can_load_sessions: bool,
    pub can_delete_sessions: bool,
    pub can_read_images: bool,
    /// The agent takes messages into a running turn (`_session/steering`).
    pub can_steer: bool,
    /// Messages sent while a turn runs, waiting to go (see `steer`).
    pub queued: VecDeque<Draft>,

    events: Vec<Event>,
}

impl Conversation {
    pub fn new(agent: Agent, title: Option<String>) -> Self {
        Self {
            agent,
            acp: None,
            status: Status::Starting,
            pending: HashMap::new(),
            session_id: None,
            title,
            turns: Vec::new(),
            replaying: false,
            last_user_msg: None,
            muted_msg: None,
            models: Vec::new(),
            model: None,
            modes: Vec::new(),
            mode: None,
            legacy_modes: false,
            legacy_models: false,
            effort: None,
            commands: Vec::new(),
            context: None,
            predicted: None,
            access: Access::default(),
            auth_methods: Vec::new(),
            can_list_sessions: false,
            can_load_sessions: false,
            can_delete_sessions: false,
            can_read_images: false,
            can_steer: false,
            queued: VecDeque::new(),
            events: Vec::new(),
        }
    }

    /// Send `method` to the agent; its answer comes back as `kind`. Does
    /// nothing while the agent isn't running.
    pub fn request(&mut self, method: &str, params: Value, kind: Pending) {
        if let Some(acp) = self.acp.as_mut() {
            let id = if matches!(kind, Pending::NewSession | Pending::Load | Pending::Prompt) {
                acp.conversation_request(method, params)
            } else {
                acp.request(method, params)
            };
            self.pending.insert(id, kind);
        }
    }

    /// What happened since the last call, oldest first.
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// Whether the last turn is still going.
    pub fn running(&self) -> bool {
        self.turns.last().is_some_and(|t| t.running)
    }

    /// The agent's guess at your next message, while it still answers the
    /// conversation in front of you and nothing is running.
    pub fn suggestion(&self) -> Option<&str> {
        let (session, text) = self.predicted.as_ref()?;
        (self.session_id.as_ref() == Some(session) && !self.running()).then_some(text.as_str())
    }

    /// Ask the agent to stop the running turn.
    pub fn cancel(&mut self) {
        let running = self.running();
        if let (Some(acp), Some(session), true) = (self.acp.as_mut(), self.session_id.clone(), running) {
            acp.notify("session/cancel", json!({"sessionId": session}));
        }
    }
}

#[cfg(test)]
mod tests;
