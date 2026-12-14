//! Messages sent while a turn runs. One meant for now goes into the running
//! turn with ACP's `_session/steering`: the agent reads it at its next step
//! and the turn goes on, as when you type into Claude Code mid-turn. The
//! agent answers the running turn's `session/prompt` only once that work is
//! done too, so the turn stays one turn. The rest wait for the turn to end
//! and go as the next prompt.

use serde_json::{json, Value};

use super::{
    model::{Draft, Item, Pending, Turn},
    Conversation, Event,
};

/// The request that sends a message into the running turn.
pub const STEER: &str = "_session/steering";

impl Conversation {
    /// Hold `draft` until it can go: those meant for now ahead of the rest,
    /// each kind in the order sent.
    pub fn queue(&mut self, draft: Draft) {
        let at = if draft.now { self.queued.iter().take_while(|d| d.now).count() } else { self.queued.len() };
        self.queued.insert(at, draft);
    }

    /// Send each queued message meant for now into the running turn, and
    /// show it there.
    pub fn steer_queued(&mut self) {
        if !self.can_steer || !self.running() || self.acp.is_none() {
            return;
        }
        self.drop_stale();
        let last = self.turns.len() - 1;
        while self.queued.front().is_some_and(|d| d.now) {
            let mut draft = self.queued.pop_front().unwrap();
            if draft.shown_in != Some(last) {
                self.unshow(&mut draft);
                self.turns[last].items.push(Item::Steer { prompt: draft.text.clone(), attachments: draft.attachments.clone() });
                draft.shown_in = Some(last);
            }
            let params = json!({
                "sessionId": draft.session,
                "prompt": draft.blocks,
                // A turn that has just ended is said so, rather than a new
                // one started whose end kkode would never hear about.
                "_meta": {"steering": {"idleBehavior": "promptRequired"}},
            });
            self.request(STEER, params, Pending::Steer(draft));
        }
    }

    /// The agent answered a steer. One it didn't take waits again: for the
    /// turn to reach the agent (a turn just sent), or to go as the next
    /// prompt (a turn that just ended).
    pub fn steer_answered(&mut self, mut draft: Draft, result: &Value, error: Option<String>) {
        if self.session_id.as_deref() != Some(draft.session.as_str()) {
            return;
        }
        if error.is_none() && matches!(result["outcome"].as_str(), Some("injected" | "startedNewTurn")) {
            return;
        }
        if let Some(e) = error {
            self.events.push(Event::Flash(format!("{} couldn't take the message mid-turn, so it goes when the turn ends: {e}", self.agent.label())));
            // Trying again would fail again.
            self.unshow(&mut draft);
            draft.now = false;
        }
        self.queue(draft);
    }

    /// The next waiting message, to go as a new prompt once no turn runs.
    pub fn next_queued(&mut self) -> Option<Draft> {
        self.drop_stale();
        let mut draft = self.queued.pop_front()?;
        // It gets a turn of its own instead of the one it showed in.
        self.unshow(&mut draft);
        Some(draft)
    }

    /// Take `draft` out of the turn it shows in.
    fn unshow(&mut self, draft: &mut Draft) {
        let Some(turn) = draft.shown_in.take().and_then(|t| self.turns.get_mut(t)) else { return };
        if let Some(ix) = turn.items.iter().rposition(|i| matches!(i, Item::Steer { prompt, .. } if *prompt == draft.text)) {
            turn.items.remove(ix);
        }
    }

    /// Forget messages written for a conversation that's no longer open.
    fn drop_stale(&mut self) {
        let session = self.session_id.clone();
        self.queued.retain(|d| session.as_deref() == Some(d.session.as_str()));
    }

    /// Start a turn for `draft`; returns its `session/prompt` params.
    pub fn start_turn(&mut self, draft: Draft) -> Value {
        let mut turn = Turn::new(draft.text, true);
        turn.attachments = draft.attachments;
        self.turns.push(turn);
        json!({"sessionId": draft.session, "prompt": draft.blocks})
    }
}
