//! The line-delimited transport's guard (`docs/user/mcp.md`, "Malformed messages"): every line a client sends is
//! checked before the SDK sees it, and a line that cannot be a request is answered here, with
//! what is wrong and how to send it right. The SDK drops some of these without an answer (a line
//! that is not JSON, JSON nested too deep) and answers others with the name of the method as the
//! only text; a client that waits for its answer would wait for ever.

use std::sync::Arc;

use rmcp::ServiceExt;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

use crate::{Logica, Shared};

/// The longest message accepted, in bytes. A capture's samples never travel in a message.
pub const MAX_MESSAGE: usize = 32 << 20;

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

pub fn error_value(id: Value, code: i64, message: String) -> Value {
    error(id, code, message)
}

fn error(id: Value, code: i64, message: String) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// The top-level `"id"` of a message that does not parse (too deep, cut off), found by scanning:
/// a client that sent it is waiting for the answer with this id.
fn scrape_id(line: &str) -> Value {
    let b = line.as_bytes();
    let (mut depth, mut i) = (0usize, 0usize);
    while i < b.len() {
        match b[i] {
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth = depth.saturating_sub(1),
            b'"' => {
                let start = i + 1;
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                let key = line.get(start..i.min(line.len())).unwrap_or("");
                let rest = line.get(i + 1..).unwrap_or("").trim_start();
                if depth == 1 && key == "id" && rest.starts_with(':') {
                    let value = rest[1..].trim_start();
                    let end = match value.strip_prefix('"') {
                        Some(rest) => rest.find('"').map(|n| n + 2),
                        None => value.find([',', '}', ' ']).or(Some(value.len())),
                    };
                    return end
                        .and_then(|e| serde_json::from_str::<Value>(&value[..e]).ok())
                        .filter(|v| v.is_string() || v.is_number())
                        .unwrap_or(Value::Null);
                }
            }
            _ => {}
        }
        i += 1;
    }
    Value::Null
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

/// Checks one line. Ok is the parsed message; Err is the answer to send instead of passing it on.
/// A notification that is wrong gets no answer (there is no id to answer to): `Err(Null)`.
pub fn check(line: &str) -> Result<Value, Value> {
    let msg: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => {
            let text = e.to_string();
            let why = if text.contains("recursion limit") {
                "The message nests JSON deeper than 128 levels, which Logica does not read. Send the arguments less nested."
                    .to_string()
            } else {
                format!("The message is not valid JSON ({text}). Send one JSON object per line.")
            };
            let code = if text.contains("recursion limit") { INVALID_REQUEST } else { PARSE_ERROR };
            return Err(error(scrape_id(line), code, why));
        }
    };
    let Some(obj) = msg.as_object() else {
        let why = format!(
            "A JSON-RPC message is one JSON object, not {}. Batches are not supported; send one message per line.",
            kind(&msg)
        );
        return Err(error(Value::Null, INVALID_REQUEST, why));
    };
    let id = obj.get("id").cloned();
    let answer_to = || id.clone().filter(|v| v.is_string() || v.is_number()).unwrap_or(Value::Null);
    if obj.get("jsonrpc") != Some(&json!("2.0")) {
        let said = obj.get("jsonrpc").map_or("no jsonrpc field".to_string(), |v| format!("jsonrpc {v}"));
        let why = format!("The message has {said}; Logica speaks JSON-RPC 2.0, so set \"jsonrpc\": \"2.0\".");
        return Err(error(answer_to(), INVALID_REQUEST, why));
    }
    // answers from the client to the server's own requests pass through
    if obj.contains_key("result") || obj.contains_key("error") {
        return Ok(msg);
    }
    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        let why = match obj.get("method") {
            None => "The message has no \"method\". A request is {\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}."
                .to_string(),
            Some(m) => format!("The \"method\" must be a string, not {}.", kind(m)),
        };
        return Err(error(answer_to(), INVALID_REQUEST, why));
    };
    if let Some(id) = &id
        && !(id.is_string() || id.is_number())
    {
        let why = format!("The \"id\" must be a string or a number, not {}.", kind(id));
        return Err(error(Value::Null, INVALID_REQUEST, why));
    }
    let params = obj.get("params").unwrap_or(&Value::Null);
    let needs = |ok: bool, what: &str| -> Result<(), Value> {
        if ok {
            return Ok(());
        }
        match &id {
            Some(id) => Err(error(
                id.clone(),
                INVALID_PARAMS,
                format!(
                    "The {method} request needs params with {what}; the params sent are {}.",
                    kind(params)
                ),
            )),
            None => Err(Value::Null),
        }
    };
    let string_at = |k: &str| params.get(k).is_some_and(Value::is_string);
    let object_or_absent = |k: &str| params.get(k).is_none_or(|v| v.is_null() || v.is_object());
    match method {
        "tools/call" => {
            needs(
                params.is_object() && string_at("name") && object_or_absent("arguments"),
                "the tool's \"name\" (a string) and optionally its \"arguments\" (an object)",
            )?;
        }
        "prompts/get" => {
            needs(
                params.is_object() && string_at("name") && object_or_absent("arguments"),
                "the prompt's \"name\" (a string) and optionally its \"arguments\" (an object)",
            )?;
        }
        "resources/read" | "resources/subscribe" | "resources/unsubscribe" => {
            needs(params.is_object() && string_at("uri"), "the resource's \"uri\" (a string)")?;
        }
        _ => {}
    }
    Ok(msg)
}

/// Makes the SDK's own errors say something: a method it does not know is named in a sentence.
pub fn tidy_reply(line: &str) -> String {
    let Ok(mut v) = serde_json::from_str::<Value>(line) else { return line.to_string() };
    let Some(e) = v.get_mut("error").and_then(Value::as_object_mut) else { return line.to_string() };
    let code = e.get("code").and_then(Value::as_i64);
    let message = e.get("message").and_then(Value::as_str).unwrap_or("").to_string();
    if code == Some(METHOD_NOT_FOUND) && !message.contains(' ') {
        e.insert(
            "message".into(),
            format!("Logica does not know the method \"{message}\". Its tools are listed by tools/list.")
                .into(),
        );
        return v.to_string();
    }
    line.to_string()
}

/// One line from `r`, without its newline; `Ok(None)` at the end. A line longer than
/// [`MAX_MESSAGE`] is read to its end and reported as `Err(length)`.
async fn read_frame<R: AsyncRead + Unpin>(
    r: &mut BufReader<R>,
) -> std::io::Result<Option<Result<String, usize>>> {
    let mut buf: Vec<u8> = Vec::new();
    let mut total = 0usize;
    loop {
        let chunk = r.fill_buf().await?;
        if chunk.is_empty() {
            return Ok(if total == 0 {
                None
            } else if total > MAX_MESSAGE {
                Some(Err(total))
            } else {
                Some(Ok(String::from_utf8_lossy(&buf).into_owned()))
            });
        }
        let (take, done) = match chunk.iter().position(|&c| c == b'\n') {
            Some(n) => (n + 1, true),
            None => (chunk.len(), false),
        };
        total += take;
        if total <= MAX_MESSAGE {
            buf.extend_from_slice(&chunk[..take]);
        }
        r.consume(take);
        if done {
            return Ok(Some(if total > MAX_MESSAGE {
                Err(total)
            } else {
                Ok(String::from_utf8_lossy(&buf).trim_end_matches(['\n', '\r']).to_string())
            }));
        }
    }
}

/// Serves one client over a line-delimited byte stream (stdio) until it disconnects.
pub async fn serve_lines<R, W>(shared: Arc<Shared>, input: R, mut output: W) -> std::io::Result<()>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (sdk_side, mine) = tokio::io::duplex(1 << 20);
    let (mut from_sdk, mut to_sdk) = {
        let (r, w) = tokio::io::split(mine);
        (BufReader::new(r), w)
    };
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
    let writer = tokio::spawn(async move {
        while let Some(line) = out_rx.recv().await {
            if output.write_all(line.as_bytes()).await.is_err()
                || output.write_all(b"\n").await.is_err()
                || output.flush().await.is_err()
            {
                return;
            }
        }
    });
    // the handshake needs the lines below to flow, so the service runs beside them
    let serving = tokio::spawn(async move {
        let service = Logica::new(shared)
            .serve(sdk_side)
            .await
            .map_err(|e| std::io::Error::other(format!("The MCP connection could not start: {e}")))?;
        service
            .waiting()
            .await
            .map(|_| ())
            .map_err(|e| std::io::Error::other(format!("The MCP connection ended badly: {e}")))
    });
    // what the SDK says goes out, tidied
    let tx = out_tx.clone();
    let replies = tokio::spawn(async move {
        let mut line = String::new();
        loop {
            line.clear();
            match from_sdk.read_line(&mut line).await {
                Ok(0) | Err(_) => return,
                Ok(_) => {
                    let l = line.trim_end();
                    if !l.is_empty() && tx.send(tidy_reply(l)).is_err() {
                        return;
                    }
                }
            }
        }
    });
    let mut input = BufReader::new(input);
    while let Some(frame) = read_frame(&mut input).await? {
        let line = match frame {
            Ok(l) if l.trim().is_empty() => continue,
            Ok(l) => l,
            Err(n) => {
                let why = format!(
                    "The message is {n} bytes; Logica reads at most {MAX_MESSAGE}. Captures' samples never travel in a message; ask for a range or a page."
                );
                let _ = out_tx.send(error(Value::Null, INVALID_REQUEST, why).to_string());
                continue;
            }
        };
        match check(&line) {
            Ok(_) => {
                if to_sdk.write_all(line.as_bytes()).await.is_err() || to_sdk.write_all(b"\n").await.is_err()
                {
                    break;
                }
            }
            Err(Value::Null) => {}
            Err(answer) => {
                let _ = out_tx.send(answer.to_string());
            }
        }
    }
    // the client is gone: let the SDK finish what it is doing
    // the end of the input must reach the SDK as an end (dropping the half would not)
    let _ = to_sdk.shutdown().await;
    let result = serving.await.unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())));
    let _ = replies.await;
    drop(out_tx);
    let _ = writer.await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(r: Result<Value, Value>) -> Option<i64> {
        r.err().and_then(|e| e["error"]["code"].as_i64())
    }

    #[test]
    fn the_id_is_found_in_a_message_that_does_not_parse() {
        let deep =
            format!("{{\"jsonrpc\":\"2.0\",\"id\":42,\"params\":{}0{}}}", "[".repeat(300), "]".repeat(300));
        assert_eq!(scrape_id(&deep), json!(42));
        let deep = format!(
            "{{\"params\":{{\"id\":9,\"a\":{}0{}}},\"id\":\"x y\"}}",
            "[".repeat(300),
            "]".repeat(300)
        );
        assert_eq!(scrape_id(&deep), json!("x y"));
        assert_eq!(scrape_id("{\"a\":\"id\",\"b\":1"), Value::Null);
        assert_eq!(scrape_id("nonsense"), Value::Null);
    }

    #[test]
    fn what_cannot_be_a_request_is_answered_with_why() {
        let e = check("not json").unwrap_err();
        assert_eq!(e["error"]["code"], PARSE_ERROR);
        assert!(e["error"]["message"].as_str().unwrap().contains("not valid JSON"), "{e}");
        assert_eq!(code(check("[]")), Some(INVALID_REQUEST));
        assert_eq!(code(check("{}")), Some(INVALID_REQUEST));
        let e = check(r#"{"jsonrpc":"1.0","id":5,"method":"tools/list"}"#).unwrap_err();
        assert_eq!(e["id"], 5);
        assert!(e["error"]["message"].as_str().unwrap().contains("JSON-RPC 2.0"), "{e}");
        let e = check(r#"{"jsonrpc":"2.0","id":7,"method":"tools/call"}"#).unwrap_err();
        assert_eq!((e["id"].clone(), e["error"]["code"].clone()), (json!(7), json!(INVALID_PARAMS)));
        assert!(e["error"]["message"].as_str().unwrap().contains("\"name\""), "{e}");
        assert_eq!(
            code(check(
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"s","arguments":[1]}}"#
            )),
            Some(INVALID_PARAMS)
        );
        assert_eq!(
            code(check(r#"{"jsonrpc":"2.0","id":1,"method":"resources/read","params":{"uri":5}}"#)),
            Some(INVALID_PARAMS)
        );
        assert_eq!(
            code(check(r#"{"jsonrpc":"2.0","id":{"a":1},"method":"tools/list"}"#)),
            Some(INVALID_REQUEST)
        );
        // a bad notification has no one to answer
        assert_eq!(check(r#"{"jsonrpc":"2.0","method":"tools/call"}"#), Err(Value::Null));
        // good ones pass, also with unknown methods (the SDK answers those) and answers
        assert!(check(r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"s"}}"#).is_ok());
        assert!(check(r#"{"jsonrpc":"2.0","id":1,"method":"no/such"}"#).is_ok());
        assert!(check(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#).is_ok());
    }

    #[test]
    fn a_bare_method_name_in_an_error_becomes_a_sentence() {
        let out = tidy_reply(r#"{"jsonrpc":"2.0","id":6,"error":{"code":-32601,"message":"no/such"}}"#);
        assert!(out.contains("does not know the method \\\"no/such\\\""), "{out}");
        let same = r#"{"jsonrpc":"2.0","id":6,"error":{"code":-32000,"message":"x"}}"#;
        assert_eq!(tidy_reply(same), same);
    }
}
