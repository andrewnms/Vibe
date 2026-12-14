//! Best-effort account quota for the selected local agent. Never store credentials.
use std::{collections::HashMap, sync::{Mutex, OnceLock}, time::{Duration, Instant}};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Window { pub label: String, pub left: u8 }
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Reading { Loading, Unavailable(&'static str), Ready(Vec<Window>) }
struct Entry { reading: Reading, requested: Instant }
/// By account kind, not agent id: your own Claude Code entry shares the built-in's limits.
static CACHE: OnceLock<Mutex<HashMap<&'static str, Entry>>> = OnceLock::new();

pub(crate) fn reading(agent: &crate::acp::Agent, remote: bool) -> Reading {
    if remote { return Reading::Unavailable("Usage isn't shown for remote agents"); }
    let kind = if agent.id() == "codex" { "codex" } else if agent.is_claude_code() { "claude" } else {
        return Reading::Unavailable("This agent doesn't report usage");
    };
    let cache = CACHE.get_or_init(Default::default);
    let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
    if cache.get(kind).is_none_or(|e| e.requested.elapsed() >= Duration::from_secs(300)) {
        cache.insert(kind, Entry { reading: Reading::Loading, requested: Instant::now() });
        let agent = agent.clone();
        std::thread::spawn(move || {
            let reading = match if kind == "codex" { codex() } else { claude(&agent) } {
                Ok(windows) if !windows.is_empty() => Reading::Ready(windows),
                Ok(_) => Reading::Unavailable("No usage limits reported"),
                Err(why) => Reading::Unavailable(why),
            };
            if let Some(cache) = CACHE.get() {
                if let Some(entry) = cache.lock().unwrap_or_else(|e| e.into_inner()).get_mut(kind) { entry.reading = reading; }
            }
            crate::wake::poke();
        });
    }
    cache.get(kind).map(|e| e.reading.clone()).unwrap_or(Reading::Loading)
}
fn left(used: f64) -> Option<u8> {
    (used.is_finite() && (0. ..=1_000_000.).contains(&used)).then(|| (100. - used).clamp(0., 100.).round() as u8)
}
fn codex_windows(v: &Value) -> Vec<Window> {
    [ ("primary_window", "Session"), ("secondary_window", "Weekly") ].into_iter().filter_map(|(key, fallback)| {
        let w = v.get("rate_limit")?.get(key)?;
        let used = w.get("used_percent")?.as_f64()?;
        let label = match w.get("limit_window_seconds").and_then(Value::as_u64) {
            Some(seconds) if seconds >= 604_800 => "Weekly".to_string(),
            Some(seconds) if seconds >= 3600 && seconds % 3600 == 0 => format!("{}h", seconds / 3600),
            _ => fallback.to_string(),
        };
        Some(Window { label, left: left(used)? })
    }).collect()
}
fn codex() -> Result<Vec<Window>, &'static str> {
    const SIGNED_OUT: &str = "Codex isn't signed in";
    let home = std::env::var_os("CODEX_HOME").map(std::path::PathBuf::from).or_else(|| dirs::home_dir().map(|h| h.join(".codex"))).ok_or(SIGNED_OUT)?;
    let auth = std::fs::read(home.join("auth.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).ok_or(SIGNED_OUT)?;
    let token = auth.pointer("/tokens/access_token").and_then(Value::as_str).filter(|v| !v.is_empty()).ok_or(SIGNED_OUT)?;
    let account = auth.pointer("/tokens/account_id").and_then(Value::as_str).filter(|v| !v.is_empty()).ok_or(SIGNED_OUT)?;
    let http: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).max_redirects(0).build().into();
    let result = http.get("https://chatgpt.com/backend-api/wham/usage")
        .header("Authorization", &format!("Bearer {token}"))
        .header("ChatGPT-Account-Id", account).header("Accept", "application/json").call();
    result.ok().and_then(|mut r| r.body_mut().read_to_string().ok())
        .and_then(|s| serde_json::from_str(&s).ok()).map(|v| codex_windows(&v)).ok_or("Couldn't reach Codex usage")
}
fn claude_lines(text: &str) -> Vec<Window> {
    let re = regex::Regex::new(r"(?m)^Current (session|week \(([^)]+)\)):\s*(\d+(?:\.\d+)?)%\s*used\b").unwrap();
    let mut windows = Vec::new();
    for m in re.captures_iter(text) {
        let label = match m.get(2).map(|v| v.as_str()) {
            None => "5h".to_string(), Some("all models") => "Weekly".to_string(), Some(name) => format!("{name} weekly"),
        };
        if let Some(percent) = m.get(3).and_then(|x| x.as_str().parse().ok()).and_then(left) {
            if !windows.iter().any(|w: &Window| w.label == label) { windows.push(Window { label, left: percent }); }
        }
    }
    windows.sort_by_key(|w| if w.label == "5h" { 0 } else if w.label == "Weekly" { 1 } else { 2 });
    windows
}
fn claude(agent: &crate::acp::Agent) -> Result<Vec<Window>, &'static str> {
    const FAILED: &str = "Claude Code /usage failed";
    // The CLI the chat's adapter runs (its login), else whichever is installed.
    let executable = agent.env().into_iter().find_map(|(k, v)| (k == "CLAUDE_CODE_EXECUTABLE").then(|| v.into()))
        .or_else(|| std::env::var_os("CLAUDE_CODE_EXECUTABLE").map(Into::into))
        .or_else(|| crate::platform::executable("claude"))
        .ok_or("Claude Code CLI not found")?;
    let mut process = match std::process::Command::new(executable)
        .args(["--print", "--no-session-persistence", "--strict-mcp-config", "--setting-sources", "", "--settings", r#"{"disableAllHooks":true}"#, "--tools", "", "--", "/usage"])
        .current_dir(std::env::temp_dir()).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn() {
        Ok(p) => p, Err(_) => return Err("Couldn't start Claude Code"),
    };
    let start = Instant::now();
    loop {
        match process.try_wait() {
            Ok(Some(status)) if status.success() => return process.wait_with_output().map(|o| claude_lines(&String::from_utf8_lossy(&o.stdout))).map_err(|_| FAILED),
            Ok(Some(_)) | Err(_) => return Err(FAILED),
            _ if start.elapsed() >= Duration::from_secs(20) => { let _ = process.kill(); let _ = process.wait(); return Err("Claude Code /usage timed out"); }
            _ => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn parse_reported_windows() {
        let v = serde_json::json!({"rate_limit":{"primary_window":{"used_percent":25,"limit_window_seconds":18000},"secondary_window":{"used_percent":99,"limit_window_seconds":604800}}});
        assert_eq!(codex_windows(&v), vec![Window { label:"5h".into(), left:75 }, Window { label:"Weekly".into(), left:1 }]);
        assert_eq!(claude_lines("Current session: 20% used\nCurrent week (all models): 35% used"), vec![Window { label:"5h".into(), left:80 }, Window { label:"Weekly".into(), left:65 }]);
        // Live output on a Max plan with no 5-hour window: weekly lines only.
        assert_eq!(claude_lines("Current week (all models): 26% used \u{b7} resets Dec 19\nCurrent week (Fable): 2% used \u{b7} resets Dec 19"),
            vec![Window { label:"Weekly".into(), left:74 }, Window { label:"Fable weekly".into(), left:98 }]);
        assert!(codex_windows(&serde_json::json!({"rate_limit":{"primary_window":{"used_percent":null}}})).is_empty());
    }
}
