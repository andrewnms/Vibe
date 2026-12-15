//! gx's built-in MCP server: tools the agent can call to use the terminal
//! drawer and to show the user files in the chat.
//!
//! It speaks MCP's streamable HTTP transport on 127.0.0.1, on a random port,
//! and only answers requests that carry a token gx made for the
//! conversation. The token reaches the agent with the server's address, so
//! other programs on the computer can't type into the user's terminal.
//!
//! Requests arrive on a background thread; each tool call is queued for the
//! UI thread, which owns the terminals, and the HTTP thread waits for its
//! answer.

use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc, Mutex, Weak},
    thread,
    time::Duration,
};

use serde_json::{json, Value};

pub const NAME: &str = "gx-terminal";

/// One tool call waiting for the UI thread.
pub struct Call {
    pub tool: String,
    pub args: Value,
    pub reply: mpsc::Sender<Result<String, String>>,
    pub cancelled: Arc<AtomicBool>,
}

pub struct Server {
    pub port: u16,
    access: Arc<Mutex<Access>>,
    pub inbox: Arc<Mutex<VecDeque<Call>>>,
}

struct Access {
    token: String,
    calls: Vec<(Value, Weak<AtomicBool>)>,
}

impl Access {
    fn cancel(&mut self) {
        for (_, flag) in self.calls.drain(..) {
            if let Some(flag) = flag.upgrade() {
                flag.store(true, Ordering::Release);
            }
        }
    }
}

impl Server {
    pub fn start() -> std::io::Result<Server> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let inbox: Arc<Mutex<VecDeque<Call>>> = Arc::default();
        let access = Arc::new(Mutex::new(Access { token: random_token(), calls: Vec::new() }));
        let (t, q) = (access.clone(), inbox.clone());
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (t, q) = (t.clone(), q.clone());
                thread::spawn(move || {
                    let _ = serve(stream, &t, &q);
                });
            }
        });
        Ok(Server { port, access, inbox })
    }

    /// The server as ACP's `mcpServers` entry.
    pub fn to_acp(&self) -> Value {
        json!({
            "type": "http",
            "name": NAME,
            "url": format!("http://127.0.0.1:{}/mcp", self.port),
            "headers": [{"name": "Authorization", "value": format!("Bearer {}", self.access.lock().unwrap().token)}],
        })
    }

    /// Credentials belong to a single ACP conversation.
    pub fn new_session(&self) {
        let mut access = self.access.lock().unwrap();
        access.cancel();
        access.token = random_token();
    }

    pub fn take_calls(&self) -> Vec<Call> {
        self.inbox.lock().unwrap().drain(..).collect()
    }
}

fn random_token() -> String {
    use rand::RngCore;
    let mut bytes = [0u8; 24];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// ---------- HTTP ----------

fn serve(stream: TcpStream, access: &Mutex<Access>, inbox: &Mutex<VecDeque<Call>>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut out = stream;
    // Keep the connection for as many requests as the client sends.
    loop {
        let mut request_line = String::new();
        if reader.read_line(&mut request_line)? == 0 {
            return Ok(());
        }
        let mut parts = request_line.split_whitespace();
        let (method, path) = (parts.next().unwrap_or_default().to_string(), parts.next().unwrap_or_default().to_string());
        let mut length = 0usize;
        let mut auth = String::new();
        let mut close = false;
        let mut origin = None;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line)? == 0 {
                return Ok(());
            }
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            if let Some((k, v)) = line.split_once(':') {
                match k.trim().to_ascii_lowercase().as_str() {
                    "content-length" => length = v.trim().parse().unwrap_or(0),
                    "authorization" => auth = v.trim().to_string(),
                    "origin" => origin = Some(v.trim().to_string()),
                    "connection" => close = v.trim().eq_ignore_ascii_case("close"),
                    _ => {}
                }
            }
        }
        if length > 8 << 20 {
            out.write_all(b"HTTP/1.1 413 Content Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
            return Ok(());
        }
        let mut body = vec![0u8; length.min(8 << 20)];
        reader.read_exact(&mut body)?;

        let (status, payload) = if path.split('?').next() != Some("/mcp") {
            (404, String::new())
        } else if origin.is_some() {
            // Native ACP clients send no Origin. Browser pages cannot use this endpoint.
            (403, String::new())
        } else if auth != format!("Bearer {}", access.lock().unwrap().token) {
            (401, String::new())
        } else if method == "POST" {
            match serde_json::from_slice::<Value>(&body) {
                Ok(msg) => match handle_authorized(&msg, inbox, Some((access, &auth))) {
                    Some(reply) => (200, reply.to_string()),
                    None => (202, String::new()),
                },
                Err(_) => (400, String::new()),
            }
        } else if method == "DELETE" {
            (200, String::new())
        } else {
            // No server-initiated stream: these tools only answer requests.
            (405, String::new())
        };
        let reason = match status {
            200 => "OK",
            202 => "Accepted",
            400 => "Bad Request",
            401 => "Unauthorized",
            404 => "Not Found",
            403 => "Forbidden",
            _ => "Method Not Allowed",
        };
        let mut head = format!("HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\n", payload.len());
        if status == 200 && !payload.is_empty() {
            head.push_str("Content-Type: application/json\r\n");
        }
        if close {
            head.push_str("Connection: close\r\n");
        }
        head.push_str("\r\n");
        out.write_all(head.as_bytes())?;
        out.write_all(payload.as_bytes())?;
        out.flush()?;
        if close {
            return Ok(());
        }
    }
}

// ---------- MCP ----------

/// The JSON-RPC reply to one message, or None for a notification.
#[cfg(test)]
pub fn handle(msg: &Value, inbox: &Mutex<VecDeque<Call>>) -> Option<Value> {
    handle_authorized(msg, inbox, None)
}

fn handle_authorized(msg: &Value, inbox: &Mutex<VecDeque<Call>>, authorization: Option<(&Mutex<Access>, &str)>) -> Option<Value> {
    if msg["method"] == "notifications/cancelled" {
        if let Some((access, auth)) = authorization {
            let access = access.lock().unwrap();
            if auth == format!("Bearer {}", access.token) {
                for (id, flag) in &access.calls {
                    if *id == msg["params"]["requestId"] {
                        if let Some(flag) = flag.upgrade() { flag.store(true, Ordering::Release); }
                    }
                }
            }
        }
        return None;
    }
    let id = msg.get("id")?.clone();
    let method = msg["method"].as_str().unwrap_or_default();
    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": msg["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": NAME, "title": "gx terminal", "version": env!("CARGO_PKG_VERSION")},
            "instructions": "gx supplies tools for its visible terminal drawer and its chat. \
                To inspect the user's terminal, use terminal_list and terminal_read. \
                To show the user a file, image, screenshot or video, use send_file.",
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": catalog()})),
        "tools/call" => {
            let name = msg["params"]["name"].as_str().unwrap_or_default().to_string();
            let args = msg["params"]["arguments"].clone();
            if let Err(error) = validate_args(&name, &args) {
                Err((-32602, error))
            } else {
                let (tx, rx) = mpsc::channel();
                let cancelled = Arc::new(AtomicBool::new(false));
                if let Some((access, auth)) = authorization {
                    let mut access = access.lock().unwrap();
                    if auth != format!("Bearer {}", access.token) {
                        return Some(json!({"jsonrpc": "2.0", "id": id, "result": {
                            "content": [{"type": "text", "text": "This conversation has ended."}],
                            "isError": true
                        }}));
                    }
                    access.calls.retain(|(_, flag)| flag.strong_count() > 0);
                    access.calls.push((id.clone(), Arc::downgrade(&cancelled)));
                }
                inbox.lock().unwrap().push_back(Call { tool: name, args, reply: tx, cancelled: cancelled.clone() });
                crate::wake::poke();
                let outcome = rx.recv_timeout(Duration::from_secs(60)).unwrap_or_else(|_| {
                    cancelled.store(true, Ordering::Release);
                    Err("gx didn't answer in time".into())
                });
                Ok(match outcome {
                    Ok(text) => json!({"content": [{"type": "text", "text": text}]}),
                    Err(text) => json!({"content": [{"type": "text", "text": text}], "isError": true}),
                })
            }
        }
        _ => Err((-32601, format!("Method not found: {method}"))),
    };
    Some(match result {
        Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
        Err((code, message)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
    })
}

fn validate_args(name: &str, args: &Value) -> Result<(), String> {
    let tool = catalog().into_iter().find(|tool| tool["name"] == name).ok_or_else(|| format!("Unknown tool: {name}"))?;
    let schema = &tool["inputSchema"];
    let empty = serde_json::Map::new();
    let args = if args.is_null() { &empty } else { args.as_object().ok_or("arguments must be an object")? };
    for key in schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if !args.contains_key(key) { return Err(format!("{name} requires {key}")); }
    }
    for (key, value) in args {
        let property = &schema["properties"][key];
        let valid = match property["type"].as_str() {
            Some("string") => value.is_string(),
            Some("boolean") => value.is_boolean(),
            Some("integer") => value.is_i64() || value.is_u64(),
            Some("array") => value.as_array().is_some_and(|a| a.iter().all(Value::is_string)),
            _ => true,
        };
        if !valid { return Err(format!("Invalid {key} for {name}")); }
    }
    Ok(())
}

pub(crate) fn catalog() -> Vec<Value> {
    let obj = |props: Value, required: &[&str]| json!({"type": "object", "properties": props, "required": required});
    vec![
        json!({
            "name": "terminal_run",
            "description": "Run a shell command in a new tab of gx's terminal drawer, in the project folder, where the user can watch it. Waits for it to finish (up to timeout_secs) and returns the exit code and output. Long-running commands such as dev servers keep running in their tab; check them later with terminal_read.",
            "inputSchema": obj(
                json!({
                    "command": {"type": "string", "description": "Shell command line"},
                    "timeout_secs": {"type": "integer", "description": "How long to wait before returning, 1-55 (default 30)"},
                    "lines": {"type": "integer", "description": "Most output lines to return (default 200)"}
                }),
                &["command"],
            ),
        }),
        json!({
            "name": "terminal_list",
            "description": "List the terminal drawer's tabs: id, title, whether it's the user's shell or an agent command, and whether it's still running.",
            "inputSchema": obj(json!({}), &[]),
        }),
        json!({
            "name": "terminal_read",
            "description": "Read a terminal tab's recent output, scrollback included. Defaults to the tab in front, which is usually the one the user means.",
            "inputSchema": obj(
                json!({
                    "tab": {"type": "integer", "description": "Tab id from terminal_list (default: the tab in front)"},
                    "lines": {"type": "integer", "description": "Most lines to return, from the end (default 200)"}
                }),
                &[],
            ),
        }),
        json!({
            "name": "terminal_write",
            "description": "Type into a running terminal tab, e.g. to answer a prompt. Send \"\\u0003\" with enter=false for Ctrl-C to stop a program.",
            "inputSchema": obj(
                json!({
                    "tab": {"type": "integer", "description": "Tab id (default: the tab in front)"},
                    "text": {"type": "string"},
                    "enter": {"type": "boolean", "description": "Press Return afterwards (default true)"}
                }),
                &["text"],
            ),
        }),
        json!({
            "name": "send_file",
            "description": "Show the user a file in the chat, as part of your reply. Images (png, jpg, gif, webp) appear inline, videos (mp4, mov, webm) as a card that plays in their player, and any other file as a card they can open or reveal in Finder. Use it whenever you want the user to see a file, image, screenshot or video, rather than only naming its path; there's no need to also link it in your reply. Paths may be absolute, start with ~/, or be relative to the project folder.",
            "annotations": {"readOnlyHint": true},
            "inputSchema": obj(
                json!({
                    "path": {"type": "string", "description": "The file to show"},
                    "paths": {"type": "array", "items": {"type": "string"}, "description": "More files to show with it"},
                    "caption": {"type": "string", "description": "A short line shown under the files"}
                }),
                &["path"],
            ),
        }),
        json!({
            "name": "rename_chat",
            "description": "Rename this conversation. Conversations are named automatically, so use this only when the user asks for a new name. The name shows at the top of the chat and in the user's list of conversations; keep it to 2 to 6 words, like \"Fix login redirect\".",
            "inputSchema": obj(json!({"title": {"type": "string", "description": "The new name"}}), &["title"]),
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol() {
        let inbox = Mutex::new(VecDeque::new());
        let init = handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}}), &inbox).unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
        assert!(handle(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}), &inbox).is_none());
        let list = handle(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}), &inbox).unwrap();
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), catalog().len());
        let bad = handle(&json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "nope"}}), &inbox).unwrap();
        assert!(bad["error"].is_object());
        assert!(validate_args("terminal_write", &json!({"tab": 1})).is_err());
        assert!(validate_args("terminal_read", &json!({"tab": "wrong"})).is_err());
        assert!(validate_args("send_file", &json!({"path": "a.png", "paths": ["b.mov"], "caption": "Before and after"})).is_ok());
        assert!(validate_args("send_file", &json!({"caption": "no file"})).is_err());
        assert!(validate_args("send_file", &json!({"path": "a.png", "paths": "b.mov"})).is_err());
        assert!(validate_args("send_file", &json!({"path": "a.png", "paths": [1]})).is_err());
        assert!(validate_args("rename_chat", &json!({"title": "Fix login redirect"})).is_ok());
        assert!(validate_args("rename_chat", &json!({})).is_err());
    }

    #[test]
    fn calls_reach_the_ui_thread_with_their_arguments() {
        let inbox = Arc::new(Mutex::new(VecDeque::<Call>::new()));
        let queue = inbox.clone();
        let worker = thread::spawn(move || {
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            loop {
                if let Some(call) = queue.lock().unwrap().pop_front() {
                    assert_eq!(call.tool, "terminal_run");
                    assert_eq!(call.args, json!({"command": "ls"}));
                    call.reply.send(Ok("done".into())).unwrap();
                    return;
                }
                assert!(std::time::Instant::now() < deadline);
                thread::sleep(Duration::from_millis(5));
            }
        });
        let answer = handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
            "name": "terminal_run", "arguments": {"command": "ls"}
        }}), &inbox).unwrap();
        worker.join().unwrap();
        assert_eq!(answer["result"]["content"][0]["text"], "done");
    }

    #[test]
    fn http_round_trip_needs_the_token() {
        let server = Server::start().unwrap();
        let send = |auth: &str| {
            let mut s = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
            let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
            write!(s, "POST /mcp HTTP/1.1\r\nHost: x\r\nAuthorization: {auth}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            out
        };
        assert!(send("Bearer wrong").starts_with("HTTP/1.1 401"));
        let ok = send(&format!("Bearer {}", server.access.lock().unwrap().token));
        assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
        assert!(ok.contains("terminal_read"));
        let old_token = format!("Bearer {}", server.access.lock().unwrap().token);
        server.new_session();
        assert!(send(&old_token).starts_with("HTTP/1.1 401"));
    }
}
