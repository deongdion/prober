//! The protocol's messages: JSON-RPC requests answered, notifications taken silently.

use serde_json::{Value, json};

use crate::tools::Server;

/// Versions of the protocol this speaks, newest first.
const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// What to write back for one line read (None for notifications only).
pub fn answer(server: &mut Server, line: &str) -> Option<String> {
    let message: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => return Some(error(Value::Null, PARSE_ERROR, &e.to_string()).to_string()),
    };
    match message {
        // A batch (older versions): each answered, in one array.
        Value::Array(batch) => {
            let answers: Vec<Value> = batch.into_iter().filter_map(|m| one(server, m)).collect();
            (!answers.is_empty()).then(|| Value::Array(answers).to_string())
        }
        m => one(server, m).map(|a| a.to_string()),
    }
}

fn one(server: &mut Server, message: Value) -> Option<Value> {
    let id = message.get("id").cloned();
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        // An answer to a request of ours (this sends none), or not a message.
        return id.map(|id| error(id, INVALID_REQUEST, "not a request"));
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
            match server.call(name, &args) {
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

    fn ask(server: &mut Server, line: &str) -> Value {
        serde_json::from_str(&answer(server, line).unwrap()).unwrap()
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
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#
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
