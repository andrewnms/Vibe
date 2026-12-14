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
fn your_title_wins_over_the_agents() {
    let mut c = conversation();
    c.apply_update(&json!({"sessionUpdate": "session_info_update", "title": "Agent's"}), &HashMap::new());
    assert_eq!(c.title.as_deref(), Some("Agent's"));
    let renamed = HashMap::from([("s".to_string(), "Mine".to_string())]);
    c.apply_update(&json!({"sessionUpdate": "session_info_update", "title": "Agent's"}), &renamed);
    assert_eq!(c.title.as_deref(), Some("Mine"));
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

/// A file sent with kkode's `send_file` is rebuilt from the call the agent
/// keeps in its history, so it shows again when the conversation reopens.
#[test]
fn sent_files_come_back_with_the_history() {
    let none = HashMap::new();
    let call = json!({"sessionUpdate": "tool_call", "toolCallId": "t1", "name": "mcp__kkode-terminal__send_file", "title": "kkode-terminal: send_file",
        "kind": "other", "status": "pending", "rawInput": {"path": "/tmp/shot.png", "paths": ["notes.md"], "caption": "Before and after"}});
    let done = json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed",
        "content": [{"type": "content", "content": {"type": "text", "text": "Shown to the user in the chat: /tmp/shot.png (1 KB)"}}]});
    let sent = |c: &Conversation| -> Vec<String> {
        c.turns.iter().flat_map(|t| &t.items).filter_map(|i| if let Item::Tool(t) = i { Some(t) } else { None }).flat_map(|t| t.media.iter().map(|m| m.to_markdown())).collect()
    };

    let mut live = conversation();
    live.apply_update(&call, &none);
    assert!(sent(&live).is_empty(), "nothing shows before kkode has checked the files");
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

    // A call kkode turned down shows nothing.
    let mut failed = conversation();
    failed.apply_update(&call, &none);
    failed.apply_update(&json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "failed"}), &none);
    assert!(sent(&failed).is_empty());
}
