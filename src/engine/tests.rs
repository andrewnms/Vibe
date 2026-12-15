//! The engine on its own: updates in, transcript and settings out.

use serde_json::json;

use super::{model::Item, *};

fn conversation() -> Conversation {
    let mut c = Conversation::new(Agent::default_agent(), None);
    c.session_id = Some("s".into());
    c
}

#[test]
fn streamed_text_joins_one_reply() {
    let mut c = conversation();
    let none = HashMap::new();
    for chunk in ["Hel", "lo"] {
        c.apply_update(&json!({"sessionUpdate": "agent_message_chunk", "messageId": "m1", "content": {"type": "text", "text": chunk}}), &none);
    }
    assert_eq!(c.turns.len(), 1);
    match &c.turns[0].items[..] {
        [Item::Text { text, .. }] => assert_eq!(text, "Hello"),
        _ => panic!("expected one text item"),
    }
}

#[test]
fn tool_calls_update_in_place() {
    let mut c = conversation();
    let none = HashMap::new();
    c.apply_update(&json!({"sessionUpdate": "tool_call", "toolCallId": "t1", "title": "Read", "kind": "read", "status": "pending", "rawInput": {"path": "a.rs"}}), &none);
    c.apply_update(&json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed"}), &none);
    let tools: Vec<_> = c.turns[0].items.iter().filter_map(|i| if let Item::Tool(t) = i { Some(t) } else { None }).collect();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].status, "completed");
    assert_eq!(tools[0].title, "Read a.rs");
}

#[test]
fn config_and_usage() {
    let mut c = conversation();
    let none = HashMap::new();
    c.apply_update(&json!({"sessionUpdate": "config_option_update", "configOptions": [
        {"id": "model", "currentValue": "b", "options": [{"value": "a", "name": "A"}, {"value": "b", "name": "B"}]},
        {"id": "mode", "currentValue": "plan", "options": [{"value": "plan", "name": "Plan"}]},
    ]}), &none);
    assert_eq!(c.model.as_deref(), Some("b"));
    assert_eq!(c.models.len(), 2);
    assert_eq!(c.mode.as_deref(), Some("plan"));
    c.apply_update(&json!({"sessionUpdate": "usage_update", "used": 10, "size": 100}), &none);
    assert_eq!(c.context, Some((10, 100)));
}

#[test]
fn a_model_without_effort_levels_drops_the_old_effort() {
    let mut c = conversation();
    let model = |current: &str| json!({"id": "model", "currentValue": current, "options": [{"value": "opus", "name": "Opus"}, {"value": "haiku", "name": "Haiku"}]});
    let effort = json!({"id": "effort", "category": "thought_level", "currentValue": "xhigh", "options": [{"value": "high", "name": "High"}, {"value": "xhigh", "name": "Xhigh"}]});
    c.read_config(&json!({"configOptions": [model("opus"), effort]}));
    assert_eq!(c.effort.as_ref().and_then(|e| e.current_name()), Some("Xhigh"));
    c.read_config(&json!({"configOptions": [model("haiku")]}));
    assert_eq!(c.model.as_deref(), Some("haiku"));
    assert!(c.effort.is_none(), "Haiku has no effort levels, so none is offered or shown");
    // A reply without config options changes nothing.
    c.read_config(&json!({}));
    assert_eq!(c.model.as_deref(), Some("haiku"));
}

#[test]
fn your_title_wins_over_the_agents() {
    let mut c = conversation();
    c.apply_update(&json!({"sessionUpdate": "session_info_update", "title": "Agent's"}), &HashMap::new());
    assert_eq!(c.title.as_deref(), Some("Agent's"));
    let renamed = HashMap::from([("s".to_string(), "Mine".to_string())]);
    c.apply_update(&json!({"sessionUpdate": "session_info_update", "title": "Agent's"}), &renamed);
    assert_eq!(c.title.as_deref(), Some("Mine"));
}

#[test]
fn the_agents_guess_at_your_next_message() {
    let mut c = conversation();
    let none = HashMap::new();
    let guess = |text: &str| json!({"sessionUpdate": "prompt_suggestions_update", "suggestions": [{"prompt": [{"type": "text", "text": text}]}]});
    c.apply_update(&guess(" Run the tests \n"), &none);
    assert_eq!(c.suggestion(), Some("Run the tests"));

    c.turns.push(model::Turn::new("Run the tests".into(), true));
    assert_eq!(c.suggestion(), None, "hidden while a turn runs");
    c.turns.last_mut().unwrap().running = false;

    c.session_id = Some("other".into());
    assert_eq!(c.suggestion(), None, "a guess stays with its own conversation");
    c.session_id = Some("s".into());

    c.apply_update(&json!({"sessionUpdate": "prompt_suggestions_update", "suggestions": []}), &none);
    assert_eq!(c.suggestion(), None, "an empty list withdraws it");
    c.apply_update(&guess("   "), &none);
    assert_eq!(c.suggestion(), None);
}

#[test]
fn interleaved_thinking_does_not_split_the_reply() {
    let mut c = conversation();
    let none = HashMap::new();
    let msg = |c: &mut Conversation, s: &str| c.apply_update(&json!({"sessionUpdate": "agent_message_chunk", "messageId": "m1", "content": {"type": "text", "text": s}}), &none);
    let thought = |c: &mut Conversation, s: &str| c.apply_update(&json!({"sessionUpdate": "agent_thought_chunk", "messageId": "m1-0", "content": {"type": "text", "text": s}}), &none);
    msg(&mut c, "I'll ");
    thought(&mut c, "by exploring ");
    msg(&mut c, "start ");
    thought(&mut c, "the repo");
    msg(&mut c, "now.");
    match &c.turns[0].items[..] {
        [Item::Text { text, .. }, Item::Thought { text: th }] => {
            assert_eq!(text, "I'll start now.");
            assert_eq!(th, "by exploring the repo");
        }
        other => panic!("expected one reply and one thought, got {} items", other.len()),
    }
    // A tool call ends the run: what follows starts fresh.
    c.apply_update(&json!({"sessionUpdate": "tool_call", "toolCallId": "t1", "title": "Read", "kind": "read"}), &none);
    thought(&mut c, "next");
    msg(&mut c, "Done.");
    assert_eq!(c.turns[0].items.len(), 5);
}

/// A file sent with gx's `send_file` is rebuilt from the call the agent
/// keeps in its history, so it shows again when the conversation reopens.
#[test]
fn sent_files_come_back_with_the_history() {
    let none = HashMap::new();
    let call = json!({"sessionUpdate": "tool_call", "toolCallId": "t1", "name": "mcp__gx-terminal__send_file", "title": "gx-terminal: send_file",
        "kind": "other", "status": "pending", "rawInput": {"path": "/tmp/shot.png", "paths": ["notes.md"], "caption": "Before and after"}});
    let done = json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed",
        "content": [{"type": "content", "content": {"type": "text", "text": "Shown to the user in the chat: /tmp/shot.png (1 KB)"}}]});
    let sent = |c: &Conversation| -> Vec<String> {
        c.turns.iter().flat_map(|t| &t.items).filter_map(|i| if let Item::Tool(t) = i { Some(t) } else { None }).flat_map(|t| t.media.iter().map(|m| m.to_markdown())).collect()
    };

    let mut live = conversation();
    live.apply_update(&call, &none);
    assert!(sent(&live).is_empty(), "nothing shows before gx has checked the files");
    live.apply_update(&done, &none);
    assert_eq!(sent(&live), ["![](</tmp/shot.png>)", "[notes.md](<notes.md>)"]);

    let mut reopened = conversation();
    reopened.replaying = true;
    reopened.apply_update(&json!({"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": "Show me"}}), &none);
    reopened.apply_update(&call, &none);
    reopened.apply_update(&done, &none);
    assert_eq!(sent(&reopened), sent(&live));
    let Some(Item::Tool(tool)) = reopened.turns[0].items.first() else { panic!("expected the call") };
    assert!(tool.makes_media());
    assert_eq!(tool.caption(), Some("Before and after"));

    // A call gx turned down shows nothing.
    let mut failed = conversation();
    failed.apply_update(&call, &none);
    failed.apply_update(&json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "failed"}), &none);
    assert!(sent(&failed).is_empty());
}

// ---------- a message sent while a turn runs ----------

use super::{model::{Draft, Pending}, steer::STEER};
use crate::acp::Incoming;

/// A conversation in the middle of a turn, wired to `cat`, which hands back
/// every message gx writes to the agent.
fn mid_turn(can_steer: bool) -> Conversation {
    let mut c = conversation();
    c.acp = Some(Acp::spawn(std::path::Path::new("cat"), &[], &[], std::path::Path::new(".")).unwrap());
    c.can_steer = can_steer;
    c.turns.push(Turn::new("fix the bug".into(), true));
    c
}

fn draft(text: &str, now: bool) -> Draft {
    Draft { session: "s".into(), text: text.into(), attachments: Vec::new(), blocks: vec![json!({"type": "text", "text": text})], now, shown_in: None }
}

/// The next `n` messages gx sent the agent.
fn wire(c: &Conversation, n: usize) -> Vec<Value> {
    let mut out = Vec::new();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while out.len() < n && std::time::Instant::now() < until {
        out.extend(c.acp.as_ref().unwrap().drain().into_iter().filter_map(|m| if let Incoming::Message(v) = m { Some(v) } else { None }));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    out
}

/// Take the steer `gx` is waiting on, as the agent's answer would.
fn steer_pending(c: &mut Conversation) -> Draft {
    let id = *c.pending.iter().find(|(_, p)| matches!(p, Pending::Steer(_))).expect("a steer waiting on the agent").0;
    let Some(Pending::Steer(draft)) = c.pending.remove(&id) else { unreachable!() };
    draft
}

fn steers(c: &Conversation) -> Vec<&str> {
    c.turns.iter().flat_map(|t| &t.items).filter_map(|i| if let Item::Steer { prompt, .. } = i { Some(prompt.as_str()) } else { None }).collect()
}

#[test]
fn a_message_mid_turn_goes_into_the_running_turn() {
    let mut c = mid_turn(true);
    c.queue(draft("also check the tests", true));
    c.steer_queued();

    let sent = wire(&c, 1);
    assert_eq!(sent.len(), 1, "one request, and no session/cancel");
    assert_eq!(sent[0]["method"], STEER);
    assert_eq!(sent[0]["params"]["sessionId"], "s");
    assert_eq!(sent[0]["params"]["prompt"], json!([{"type": "text", "text": "also check the tests"}]));
    assert_eq!(sent[0]["params"]["_meta"]["steering"]["idleBehavior"], "promptRequired");
    // It shows at once, in the turn that is still running.
    assert_eq!(c.turns.len(), 1);
    assert!(c.running());
    assert_eq!(steers(&c), ["also check the tests"]);
    assert!(c.queued.is_empty());

    let taken = steer_pending(&mut c);
    c.steer_answered(taken, &json!({"outcome": "injected"}), None);
    assert_eq!(steers(&c), ["also check the tests"]);
    assert!(c.queued.is_empty() && c.running() && c.turns.len() == 1, "the turn's one session/prompt answer ends it");
}

#[test]
fn a_steer_that_misses_the_turn_goes_as_the_next_prompt() {
    let mut c = mid_turn(true);
    c.queue(draft("and the docs", true));
    c.steer_queued();
    let taken = steer_pending(&mut c);
    // The turn ended before the agent got the steer.
    c.turns[0].running = false;
    c.steer_answered(taken, &json!({"outcome": "promptRequired", "reason": "noRunningTurn"}), None);

    let next = c.next_queued().expect("it waits to go");
    assert!(steers(&c).is_empty(), "it isn't left in the turn it missed");
    let params = c.start_turn(next);
    assert_eq!(params, json!({"sessionId": "s", "prompt": [{"type": "text", "text": "and the docs"}]}));
    assert_eq!(c.turns.len(), 2);
    assert_eq!(c.turns[1].prompt, "and the docs");
    assert!(c.running());
}

#[test]
fn a_steer_before_the_agent_has_the_turn_is_tried_again() {
    let mut c = mid_turn(true);
    c.queue(draft("one more thing", true));
    c.steer_queued();
    wire(&c, 1);
    let taken = steer_pending(&mut c);
    c.steer_answered(taken, &json!({"outcome": "promptRequired", "reason": "noRunningTurn"}), None);
    assert!(c.queued.front().is_some_and(|d| d.now));
    assert_eq!(steers(&c), ["one more thing"], "it stays where you sent it");

    c.steer_queued();
    assert_eq!(wire(&c, 1)[0]["method"], STEER);
    assert_eq!(steers(&c), ["one more thing"], "shown once");

    // Still waiting when that turn ends and the next starts: it moves along.
    let taken = steer_pending(&mut c);
    c.turns[0].running = false;
    c.turns.push(Turn::new("next".into(), true));
    c.steer_answered(taken, &json!({"outcome": "promptRequired", "reason": "noRunningTurn"}), None);
    c.steer_queued();
    assert!(!c.turns[0].items.iter().any(|i| matches!(i, Item::Steer { .. })));
    assert!(matches!(&c.turns[1].items[..], [Item::Steer { prompt, .. }] if prompt == "one more thing"));
}

#[test]
fn a_refused_steer_waits_for_the_turn_to_end() {
    let mut c = mid_turn(true);
    c.queue(draft("stop", true));
    c.steer_queued();
    let taken = steer_pending(&mut c);
    c.steer_answered(taken, &Value::Null, Some("Session not found".into()));
    assert!(steers(&c).is_empty());
    assert!(matches!(c.take_events()[..], [Event::Flash(_)]));
    assert!(c.queued.front().is_some_and(|d| !d.now), "not steered again");
    c.steer_queued();
    assert!(c.pending.is_empty());
}

#[test]
fn without_steering_the_turn_is_stopped_and_the_message_goes_next() {
    let mut c = mid_turn(false);
    c.queue(draft("do this instead", true));
    c.steer_queued();
    assert!(c.pending.is_empty() && steers(&c).is_empty(), "nothing goes into the turn");
    c.cancel();
    let sent = wire(&c, 1);
    assert_eq!(sent[0]["method"], "session/cancel");
    assert_eq!(sent[0]["params"]["sessionId"], "s");
    c.turns[0].running = false;
    let next = c.next_queued().unwrap();
    let params = c.start_turn(next);
    assert_eq!(params["prompt"][0]["text"], "do this instead");
}

#[test]
fn messages_for_now_go_before_ones_for_later() {
    let mut c = conversation();
    c.queue(draft("later 1", false));
    c.queue(draft("now 1", true));
    c.queue(draft("later 2", false));
    c.queue(draft("now 2", true));
    let order: Vec<_> = std::iter::from_fn(|| c.next_queued()).map(|d| d.text).collect();
    assert_eq!(order, ["now 1", "now 2", "later 1", "later 2"]);
}

#[test]
fn queued_messages_stay_with_their_conversation() {
    let mut c = mid_turn(true);
    c.queue(draft("for the old chat", true));
    c.session_id = Some("other".into());
    c.steer_queued();
    assert!(c.pending.is_empty());
    assert!(c.next_queued().is_none());
}

#[test]
fn a_reply_goes_on_above_a_message_sent_into_it() {
    let mut c = conversation();
    let none = HashMap::new();
    let chunk = |id: Option<&str>, text: &str| json!({"sessionUpdate": "agent_message_chunk", "messageId": id, "content": {"type": "text", "text": text}});
    c.apply_update(&chunk(Some("m1"), "Reading "), &none);
    c.turns[0].items.push(Item::Steer { prompt: "skip the docs".into(), attachments: Vec::new() });
    c.apply_update(&chunk(Some("m1"), "the file."), &none);
    c.apply_update(&chunk(Some("m2"), "Skipping them."), &none);
    c.apply_update(&chunk(None, " Done."), &none);
    let items: Vec<String> = c.turns[0].items.iter().map(|i| match i {
        Item::Text { text, .. } => text.clone(),
        Item::Steer { prompt, .. } => format!("you: {prompt}"),
        _ => String::new(),
    }).collect();
    assert_eq!(items, ["Reading the file.", "you: skip the docs", "Skipping them. Done."]);
}
