//! The protocol's messages: JSON-RPC requests answered; notifications, and answers to
//! requests (this sends none), taken silently.

use serde_json::{Value, json};

use crate::tools::Server;

/// Versions of the protocol this speaks, newest first.
const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// What comes in while a tool runs, seen to by whoever reads the messages.
pub trait Meanwhile {
    /// While request `id` runs (`done` of `total` steps, its progress asked for with
    /// `token`): takes the messages come meanwhile, and tells whether it is cancelled.
    fn check(&mut self, id: &Value, token: Option<&Value>, done: usize, total: usize) -> bool;

    /// Before a tool is called for request `id`: takes the messages come meanwhile, and
    /// tells whether it is not to run (cancelled already, as one of a batch may be; or
    /// the input closed: the client shutting down).
    fn dropped(&mut self, id: &Value) -> bool;
}

/// Nothing comes meanwhile (one line answered alone, in tests).
#[cfg(test)]
pub struct Quiet;

#[cfg(test)]
impl Meanwhile for Quiet {
    fn check(&mut self, _: &Value, _: Option<&Value>, _: usize, _: usize) -> bool {
        false
    }

    fn dropped(&mut self, _: &Value) -> bool {
        false
    }
}

/// What a line read while request `id` runs is to it.
pub enum Seen {
    /// Its cancelling.
    Cancel,
    /// The cancelling of another request (id): one put off, if it is.
    CancelOther(Value),
    /// A ping, answered now (this).
    Answer(String),
    /// Anything else, answered after it.
    Later,
}

/// What line `line`, read while request `id` runs, is to it.
pub fn seen(line: &[u8], id: &Value) -> Seen {
    let Ok(Value::Object(m)) = serde_json::from_slice::<Value>(line) else {
        return Seen::Later;
    };
    if m.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Seen::Later;
    }
    match (m.get("method").and_then(Value::as_str), m.get("id")) {
        (Some("notifications/cancelled"), None) => {
            match m.get("params").and_then(|p| p.get("requestId")) {
                Some(r) if r == id => Seen::Cancel,
                Some(r) if r.is_string() || r.is_number() => Seen::CancelOther(r.clone()),
                _ => Seen::Later,
            }
        }
        (Some("ping"), Some(pid)) if pid.is_string() || pid.is_number() => {
            Seen::Answer(result(pid.clone(), json!({})).to_string())
        }
        _ => Seen::Later,
    }
}

/// Line `line` without request `id` (cancelled before it ran): None when it has no such
/// request; else what is left of it, None when nothing is (the request alone, or a batch
/// of it only).
pub fn without(line: &[u8], id: &Value) -> Option<Option<Vec<u8>>> {
    let is = |m: &Value| m.get("method").is_some() && m.get("id") == Some(id);
    match serde_json::from_slice::<Value>(line).ok()? {
        m @ Value::Object(_) => is(&m).then_some(None),
        Value::Array(mut batch) => {
            let at = batch.iter().position(is)?;
            batch.remove(at);
            Some((!batch.is_empty()).then(|| Value::Array(batch).to_string().into_bytes()))
        }
        _ => None,
    }
}

/// A notification of the progress of the request whose progress token is `token`.
pub fn progress(token: &Value, done: usize, total: usize) -> String {
    json!({
        "jsonrpc": "2.0",
        "method": "notifications/progress",
        "params": { "progressToken": token, "progress": done, "total": total },
    })
    .to_string()
}

/// What to write back for one line read (bytes, maybe not UTF-8); None when nothing is
/// (a notification, an answer, a request cancelled while it ran).
pub fn answer(server: &mut Server, line: &[u8], meanwhile: &mut dyn Meanwhile) -> Option<String> {
    let message: Value = match serde_json::from_slice(line) {
        Ok(v) => v,
        Err(e) => return Some(error(Value::Null, PARSE_ERROR, &e.to_string()).to_string()),
    };
    match message {
        // A batch (older versions): each answered, in one array; an empty one is no request.
        Value::Array(batch) if batch.is_empty() => {
            Some(error(Value::Null, INVALID_REQUEST, "empty batch").to_string())
        }
        Value::Array(batch) => {
            let answers: Vec<Value> = batch
                .into_iter()
                .filter_map(|m| one(server, m, meanwhile))
                .collect();
            (!answers.is_empty()).then(|| Value::Array(answers).to_string())
        }
        m => one(server, m, meanwhile).map(|a| a.to_string()),
    }
}

fn one(server: &mut Server, message: Value, meanwhile: &mut dyn Meanwhile) -> Option<Value> {
    let Value::Object(message) = message else {
        return Some(error(
            Value::Null,
            INVALID_REQUEST,
            "not a JSON-RPC message",
        ));
    };
    let id = message.get("id").cloned();
    // An id is a string, a number or null; a message with another is answered as of none.
    if id
        .as_ref()
        .is_some_and(|i| !(i.is_string() || i.is_number() || i.is_null()))
    {
        return Some(error(
            Value::Null,
            INVALID_REQUEST,
            "id is not a string or a number",
        ));
    }
    if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Some(error(
            id.unwrap_or(Value::Null),
            INVALID_REQUEST,
            "not JSON-RPC 2.0",
        ));
    }
    let Some(method) = message.get("method") else {
        // An answer to a request of ours (this sends none): taken silently.
        if message.contains_key("result") || message.contains_key("error") {
            return None;
        }
        return Some(error(
            id.unwrap_or(Value::Null),
            INVALID_REQUEST,
            "no method",
        ));
    };
    let Some(method) = method.as_str() else {
        return Some(error(
            id.unwrap_or(Value::Null),
            INVALID_REQUEST,
            "method is not a string",
        ));
    };
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    // A notification (no id) takes no answer.
    let id = id?;
    Some(match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let version = asked
                .filter(|v| VERSIONS.contains(v))
                .unwrap_or(VERSIONS[0]);
            result(
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": engine::brand::NAME,
                        "version": engine::VERSION,
                    },
                    "instructions": crate::tools::INSTRUCTIONS,
                }),
            )
        }
        "ping" => result(id, json!({})),
        "tools/list" => result(id, json!({ "tools": crate::tools::list() })),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(error(id, INVALID_PARAMS, "no tool named"));
            };
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            let token = params
                .get("_meta")
                .and_then(|m| m.get("progressToken"))
                .cloned();
            if meanwhile.dropped(&id) {
                return None;
            }
            let mut cancelled = false;
            let answered = server.call(name, &args, &mut |done, total| {
                cancelled |= meanwhile.check(&id, token.as_ref(), done, total);
                cancelled
            });
            // A request cancelled takes no answer.
            if cancelled {
                return None;
            }
            match answered {
                None => error(id, INVALID_PARAMS, &format!("no tool {name}")),
                Some(Ok(text)) => result(id, tool_result(text, false)),
                Some(Err(e)) => result(id, tool_result(e, true)),
            }
        }
        other => error(id, METHOD_NOT_FOUND, &format!("no method {other}")),
    })
}

/// A tool's answer: its text, or what went wrong (for the agent to read and act on).
fn tool_result(text: String, is_error: bool) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

fn result(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(server: &mut Server, line: &[u8]) -> Option<String> {
        super::answer(server, line, &mut Quiet)
    }

    fn ask(server: &mut Server, line: &str) -> Value {
        serde_json::from_str(&answer(server, line.as_bytes()).unwrap()).unwrap()
    }

    #[test]
    fn seen_meanwhile() {
        let id = json!(4);
        let cancel =
            br#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":4}}"#;
        assert!(matches!(seen(cancel, &id), Seen::Cancel));
        // Of another request: noted, for it not to run.
        assert!(matches!(seen(cancel, &json!(5)), Seen::CancelOther(r) if r == json!(4)));
        // A request taken out of a line: alone, of a batch, the last of one, none such.
        let one = br#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#;
        assert_eq!(without(one, &json!(2)), Some(None));
        assert_eq!(without(one, &json!(3)), None);
        let two = br#"[{"jsonrpc":"2.0","id":2,"method":"ping"},{"jsonrpc":"2.0","id":3,"method":"ping"}]"#;
        let left = without(two, &json!(2)).unwrap().unwrap();
        assert_eq!(without(&left, &json!(3)), Some(None));
        assert_eq!(without(&left, &json!(2)), None);
        // (An answer with that id is no request.)
        assert_eq!(
            without(br#"{"jsonrpc":"2.0","id":2,"result":{}}"#, &json!(2)),
            None
        );
        let Seen::Answer(a) = seen(br#"{"jsonrpc":"2.0","id":"p","method":"ping"}"#, &id) else {
            panic!("ping not answered");
        };
        assert_eq!(serde_json::from_str::<Value>(&a).unwrap()["id"], "p");
        assert!(matches!(seen(b"{", &id), Seen::Later));
        let call = br#"{"jsonrpc":"2.0","id":6,"method":"tools/list"}"#;
        assert!(matches!(seen(call, &id), Seen::Later));
        let p: Value = serde_json::from_str(&progress(&json!("t"), 3, 9)).unwrap();
        assert_eq!(p["params"]["progress"], 3);
        assert_eq!(p["params"]["progressToken"], "t");
    }

    #[test]
    fn messages_not_requests() {
        let mut s = Server::default();
        // Answers to requests are taken silently.
        assert!(answer(&mut s, br#"{"jsonrpc":"2.0","id":1,"result":{}}"#).is_none());
        assert!(
            answer(
                &mut s,
                br#"{"jsonrpc":"2.0","id":1,"error":{"code":1,"message":"x"}}"#
            )
            .is_none()
        );
        let empty = ask(&mut s, "[]");
        assert_eq!(empty["error"]["code"], INVALID_REQUEST);
        let ones = ask(&mut s, "[1]");
        assert_eq!(ones[0]["error"]["code"], INVALID_REQUEST);
        let old = ask(&mut s, r#"{"jsonrpc":"1.0","id":7,"method":"ping"}"#);
        assert_eq!(old["error"]["code"], INVALID_REQUEST);
        assert_eq!(old["id"], 7);
        let bad_id = ask(&mut s, r#"{"jsonrpc":"2.0","id":{},"method":"ping"}"#);
        assert_eq!(bad_id["error"]["code"], INVALID_REQUEST);
        assert_eq!(bad_id["id"], Value::Null);
        let no_method = ask(&mut s, r#"{"jsonrpc":"2.0","id":8}"#);
        assert_eq!(no_method["error"]["code"], INVALID_REQUEST);
        let not_utf8 = answer(
            &mut s,
            b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"\xff\"}",
        )
        .unwrap();
        assert!(not_utf8.contains(&PARSE_ERROR.to_string()));
    }

    #[test]
    fn handshake_and_tools() {
        let mut s = Server::default();
        let init = ask(
            &mut s,
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
        );
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
        let newer = ask(
            &mut s,
            r#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"2099-01-01"}}"#,
        );
        assert_eq!(newer["result"]["protocolVersion"], VERSIONS[0]);
        assert!(
            answer(
                &mut s,
                br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#
            )
            .is_none()
        );
        let tools = ask(
            &mut s,
            r#"{"jsonrpc":"2.0","id":"t","method":"tools/list"}"#,
        );
        assert_eq!(tools["id"], "t");
        assert!(tools["result"]["tools"].as_array().unwrap().len() >= 4);
        let none = ask(
            &mut s,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"class_source","arguments":{"name":"a.B"}}}"#,
        );
        assert_eq!(none["result"]["isError"], true);
        let unknown = ask(&mut s, r#"{"jsonrpc":"2.0","id":4,"method":"nope"}"#);
        assert_eq!(unknown["error"]["code"], METHOD_NOT_FOUND);
        let bad = ask(&mut s, "{");
        assert_eq!(bad["error"]["code"], PARSE_ERROR);
        let batch = ask(
            &mut s,
            r#"[{"jsonrpc":"2.0","id":5,"method":"ping"},{"jsonrpc":"2.0","method":"x"}]"#,
        );
        assert_eq!(batch.as_array().unwrap().len(), 1);
    }
}
