//! JSON-RPC 2.0, as MCP uses it.
//!
//! Kept separate from the tools and the HTTP client so the framing can be
//! tested without either — the parts of a protocol that go wrong are the
//! edges, and the edges are here.
//!
//! # Notifications have no reply
//!
//! A request carries an `id` and expects a response; a notification has no
//! `id` and must not get one. Replying to a notification is the single most
//! common way an MCP server breaks a client, because the client is not
//! reading for a response and the stray message desynchronises the stream.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// The MCP revision this server implements.
///
/// Reported back in `initialize`. A client asking for a different one is
/// answered with this rather than refused: the surface used here — tools over
/// stdio — has been stable across revisions, and refusing would strand a
/// client that would have worked.
pub const PROTOCOL_VERSION: &str = "2024-11-05";

/// An incoming message.
#[derive(Debug, Clone, Deserialize)]
pub struct Request {
    /// Parsed but not inspected. Kept so a message missing it still fails to
    /// deserialize as the wrong shape rather than silently losing the field,
    /// and so the struct reads as the wire format it mirrors.
    #[serde(default)]
    #[allow(dead_code)]
    pub jsonrpc: String,
    /// Absent on a notification. `null` counts as absent, which some clients
    /// send and the spec treats as a notification.
    #[serde(default)]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

impl Request {
    /// Whether a reply is expected.
    pub fn expects_reply(&self) -> bool {
        !matches!(self.id, None | Some(Value::Null))
    }
}

/// The JSON-RPC error codes.
///
/// The full set rather than only the ones currently raised: a partial list
/// invites inventing a number when a new case appears, and these are fixed by
/// the specification.
#[allow(dead_code)]
pub mod codes {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL_ERROR: i64 = -32603;
}

#[derive(Debug, Serialize)]
pub struct Response {
    pub jsonrpc: &'static str,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorObject>,
}

#[derive(Debug, Serialize)]
pub struct ErrorObject {
    pub code: i64,
    pub message: String,
}

impl Response {
    pub fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn error(id: Value, code: i64, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(ErrorObject {
                code,
                message: message.into(),
            }),
        }
    }
}

/// What `initialize` answers with.
pub fn server_info(name: &str, version: &str) -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "capabilities": {
            // Tools only. No resources, no prompts, no sampling — declaring a
            // capability this server does not implement would have a client
            // calling into nothing.
            "tools": { "listChanged": false }
        },
        "serverInfo": { "name": name, "version": version }
    })
}

/// A tool result, in the shape MCP expects.
///
/// `isError` distinguishes "the tool ran and reported a problem" from "the
/// call itself failed". An assistant handles the two differently: the first
/// is information to relay, the second is a fault to retry or report.
pub fn tool_result(text: impl Into<String>, is_error: bool) -> Value {
    json!({
        "content": [{ "type": "text", "text": text.into() }],
        "isError": is_error
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(raw: &str) -> Request {
        serde_json::from_str(raw).expect("should parse")
    }

    #[test]
    fn a_request_with_an_id_expects_a_reply() {
        assert!(parse(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#).expects_reply());
        // String ids are as valid as numeric ones, and clients use both.
        assert!(parse(r#"{"jsonrpc":"2.0","id":"abc","method":"tools/list"}"#).expects_reply());
    }

    #[test]
    fn a_notification_must_not_get_one() {
        // Replying to a notification desynchronises the stream: the client is
        // not reading for a response, so the stray message lands on the next
        // request's read.
        assert!(
            !parse(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).expects_reply()
        );
    }

    #[test]
    fn a_null_id_counts_as_a_notification() {
        // Some clients send `"id": null` rather than omitting it, and the
        // spec treats that as a notification.
        assert!(!parse(r#"{"jsonrpc":"2.0","id":null,"method":"x"}"#).expects_reply());
    }

    #[test]
    fn an_id_of_zero_still_expects_a_reply() {
        // Zero is falsy in most languages and is a perfectly good id here.
        assert!(parse(r#"{"jsonrpc":"2.0","id":0,"method":"tools/list"}"#).expects_reply());
    }

    #[test]
    fn missing_params_are_an_empty_value_rather_than_an_error() {
        // `tools/list` legitimately has none.
        let request = parse(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#);
        assert!(request.params.is_null());
    }

    #[test]
    fn a_success_response_carries_no_error_key() {
        // A response with both is invalid, and some clients reject it.
        let json = serde_json::to_value(Response::ok(json!(1), json!({"ok": true}))).unwrap();
        assert!(json.get("result").is_some());
        assert!(json.get("error").is_none());
        assert_eq!(json["jsonrpc"], "2.0");
    }

    #[test]
    fn an_error_response_carries_no_result_key() {
        let json =
            serde_json::to_value(Response::error(json!(1), codes::INVALID_PARAMS, "no")).unwrap();
        assert!(json.get("result").is_none());
        assert_eq!(json["error"]["code"], codes::INVALID_PARAMS);
        assert_eq!(json["error"]["message"], "no");
    }

    #[test]
    fn the_server_declares_only_what_it_implements() {
        // Declaring resources or prompts would have a client calling into
        // nothing and reporting the server as broken.
        let info = server_info("aureon", "0.1.0");
        let capabilities = info["capabilities"].as_object().unwrap();
        assert!(capabilities.contains_key("tools"));
        assert!(!capabilities.contains_key("resources"));
        assert!(!capabilities.contains_key("prompts"));
        assert_eq!(info["protocolVersion"], PROTOCOL_VERSION);
    }

    #[test]
    fn a_tool_result_separates_a_reported_problem_from_a_failed_call() {
        let reported = tool_result("no price for MYTOKEN", true);
        assert_eq!(reported["isError"], true);
        assert_eq!(reported["content"][0]["type"], "text");

        let fine = tool_result("{}", false);
        assert_eq!(fine["isError"], false);
    }

    #[test]
    fn a_response_serializes_to_one_line() {
        // The transport is newline-delimited; a pretty-printed response would
        // be read as several malformed messages.
        let json = serde_json::to_string(&Response::ok(json!(1), json!({"a": 1}))).unwrap();
        assert!(!json.contains('\n'));
    }
}
