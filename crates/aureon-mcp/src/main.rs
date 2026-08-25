//! Aureon as an MCP server.
//!
//! Lets an assistant — Claude, or anything else that speaks the Model Context
//! Protocol — read an account's crypto history, tax figures, portfolio and
//! forecasts, and answer "what would happen if I sold this" without doing it.
//!
//! ```text
//! AUREON_TOKEN=… aureon-mcp
//! ```
//!
//! Speaks JSON-RPC over stdio, one message per line. **stdout carries the
//! protocol and nothing else** — every diagnostic goes to stderr, because a
//! stray log line on stdout is an unparseable message that kills the session.
//!
//! # What it will not do
//!
//! There is no tool that places an order, enables a bot, or moves money — not
//! behind a flag, not read-only. Aureon's order path requires a deliberate
//! action in a client that shows the demo-mode banner, and routing around
//! that through a chat transcript would defeat the point of having it.
//!
//! Tools that change a transaction history — and therefore change what
//! someone owes — are off unless `AUREON_MCP_ALLOW_WRITES` is set. See
//! [`tools`] for the reasoning.

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

mod client;
mod protocol;
mod tools;

use protocol::{codes, Request, Response};

const NAME: &str = "aureon";
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[tokio::main]
async fn main() {
    let server = std::env::var("AUREON_SERVER")
        .unwrap_or_else(|_| "http://127.0.0.1:8080".to_string())
        .trim_end_matches('/')
        .to_string();

    let allow_writes = std::env::var("AUREON_MCP_ALLOW_WRITES")
        .map(|value| matches!(value.trim(), "1" | "true" | "yes"))
        .unwrap_or(false);

    // Everything about the server goes to stderr. stdout is the protocol.
    eprintln!("aureon-mcp {VERSION} → {server}");
    eprintln!(
        "{}",
        if allow_writes {
            "Write tools are ENABLED: an assistant can import, edit and delete \
             transactions, which changes your tax figures."
        } else {
            "Read-only. Set AUREON_MCP_ALLOW_WRITES=true to let an assistant \
             import and edit transactions."
        }
    );
    if std::env::var("AUREON_TOKEN").is_err() {
        eprintln!(
            "No AUREON_TOKEN set — account tools will fail. Sign in with \
             `aureon login` and pass the token from ~/.aureon/token."
        );
    }

    let client = client::Client::new(server);
    let offered = tools::available(allow_writes);

    let stdin = BufReader::new(tokio::io::stdin());
    let mut lines = stdin.lines();
    let mut stdout = tokio::io::stdout();

    while let Ok(Some(line)) = lines.next_line().await {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        let request: Request = match serde_json::from_str(line) {
            Ok(request) => request,
            Err(error) => {
                // A parse failure has no id to answer against, so the spec
                // says to reply with a null one rather than staying silent.
                let response = Response::error(Value::Null, codes::PARSE_ERROR, error.to_string());
                write(&mut stdout, &response).await;
                continue;
            }
        };

        let expects_reply = request.expects_reply();
        let id = request.id.clone().unwrap_or(Value::Null);
        let response = handle(&request, &client, &offered, allow_writes).await;

        // A notification gets nothing back. Replying to one desynchronises
        // the stream, because the client is not reading for a response.
        if expects_reply {
            write(
                &mut stdout,
                &response.unwrap_or_else(|| Response::ok(id, json!({}))),
            )
            .await;
        }
    }

    eprintln!("aureon-mcp: stdin closed, exiting");
}

async fn write(stdout: &mut tokio::io::Stdout, response: &Response) {
    let Ok(mut body) = serde_json::to_vec(response) else {
        eprintln!("aureon-mcp: could not serialize a response");
        return;
    };
    body.push(b'\n');

    if let Err(error) = stdout.write_all(&body).await {
        eprintln!("aureon-mcp: could not write to stdout: {error}");
        return;
    }
    // Flushed per message: a client waits for a complete line, and a buffered
    // response would look like a hung server.
    let _ = stdout.flush().await;
}

async fn handle(
    request: &Request,
    client: &client::Client,
    offered: &[tools::Tool],
    allow_writes: bool,
) -> Option<Response> {
    let id = request.id.clone().unwrap_or(Value::Null);

    match request.method.as_str() {
        "initialize" => Some(Response::ok(id, protocol::server_info(NAME, VERSION))),

        // Sent after initialize; acknowledges nothing and expects nothing.
        "notifications/initialized" | "initialized" => None,

        "ping" => Some(Response::ok(id, json!({}))),

        "tools/list" => {
            let listed: Vec<Value> = offered
                .iter()
                .map(|tool| {
                    json!({
                        "name": tool.name,
                        "description": tool.description,
                        "inputSchema": (tool.schema)(),
                    })
                })
                .collect();
            Some(Response::ok(id, json!({ "tools": listed })))
        }

        "tools/call" => {
            let name = request.params.get("name").and_then(Value::as_str);
            let Some(name) = name else {
                return Some(Response::error(
                    id,
                    codes::INVALID_PARAMS,
                    "a tool call needs a name",
                ));
            };

            let arguments = request
                .params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));

            if !offered.iter().any(|tool| tool.name == name) {
                // A tool that exists but is not offered gets the reason,
                // rather than reading as a missing feature.
                let hidden = tools::all().into_iter().any(|tool| tool.name == name);
                let message = if hidden && !allow_writes {
                    format!(
                        "`{name}` changes stored data and is disabled. The user can enable \
                         it by setting AUREON_MCP_ALLOW_WRITES=true and restarting this \
                         server — that is their decision to make, not something to work \
                         around."
                    )
                } else {
                    format!("no tool named `{name}`")
                };
                return Some(Response::ok(id, protocol::tool_result(message, true)));
            }

            let outcome = client.call(name, &arguments).await;
            Some(match outcome {
                Ok(text) => Response::ok(id, protocol::tool_result(text, false)),
                // A failed tool is reported through the result rather than as
                // a protocol error: the call itself succeeded, and the
                // assistant should relay what went wrong.
                Err(error) => Response::ok(id, protocol::tool_result(error, true)),
            })
        }

        // Declared unsupported rather than answered with an empty list, so a
        // client does not treat "no resources" as "resources are available
        // and there are none".
        other => Some(Response::error(
            id,
            codes::METHOD_NOT_FOUND,
            format!("this server does not implement `{other}`"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(method: &str, params: Value) -> Request {
        serde_json::from_value(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        }))
        .unwrap()
    }

    fn notification(method: &str) -> Request {
        serde_json::from_value(json!({ "jsonrpc": "2.0", "method": method })).unwrap()
    }

    fn client() -> client::Client {
        client::Client::new("http://127.0.0.1:1".to_string())
    }

    #[tokio::test]
    async fn initialize_reports_the_protocol_and_the_server() {
        let offered = tools::available(false);
        let response = handle(
            &request("initialize", json!({})),
            &client(),
            &offered,
            false,
        )
        .await
        .expect("initialize expects a reply");

        let result = response.result.unwrap();
        assert_eq!(result["protocolVersion"], protocol::PROTOCOL_VERSION);
        assert_eq!(result["serverInfo"]["name"], NAME);
    }

    #[tokio::test]
    async fn the_initialized_notification_gets_no_reply() {
        let offered = tools::available(false);
        assert!(handle(
            &notification("notifications/initialized"),
            &client(),
            &offered,
            false
        )
        .await
        .is_none());
    }

    #[tokio::test]
    async fn tools_list_offers_only_what_is_enabled() {
        let read_only = tools::available(false);
        let response = handle(
            &request("tools/list", json!({})),
            &client(),
            &read_only,
            false,
        )
        .await
        .unwrap();

        let listed = response.result.unwrap()["tools"]
            .as_array()
            .cloned()
            .unwrap();
        assert_eq!(listed.len(), read_only.len());
        assert!(listed
            .iter()
            .all(|tool| tool["name"] != "crypto_delete_transaction"));
        // And every entry carries the schema an assistant needs to call it.
        assert!(listed
            .iter()
            .all(|tool| tool["inputSchema"]["type"] == "object"));
    }

    #[tokio::test]
    async fn a_disabled_write_tool_explains_itself_rather_than_looking_missing() {
        // "No such tool" would invite an assistant to look for another way in;
        // naming the setting makes it the user's decision.
        let read_only = tools::available(false);
        let response = handle(
            &request(
                "tools/call",
                json!({ "name": "crypto_delete_transaction", "arguments": {} }),
            ),
            &client(),
            &read_only,
            false,
        )
        .await
        .unwrap();

        let result = response.result.unwrap();
        assert_eq!(result["isError"], true);
        let text = result["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("AUREON_MCP_ALLOW_WRITES"), "{text}");
        assert!(text.contains("their decision"), "{text}");
    }

    #[tokio::test]
    async fn an_unknown_tool_is_reported_as_such() {
        let offered = tools::available(true);
        let response = handle(
            &request("tools/call", json!({ "name": "make_me_rich" })),
            &client(),
            &offered,
            true,
        )
        .await
        .unwrap();

        let result = response.result.unwrap();
        assert_eq!(result["isError"], true);
        assert!(result["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("no tool named"));
    }

    #[tokio::test]
    async fn a_call_with_no_name_is_an_invalid_params_error() {
        // A protocol-level fault rather than a tool result: nothing was run.
        let offered = tools::available(false);
        let response = handle(
            &request("tools/call", json!({})),
            &client(),
            &offered,
            false,
        )
        .await
        .unwrap();
        assert_eq!(response.error.unwrap().code, codes::INVALID_PARAMS);
    }

    #[tokio::test]
    async fn an_unimplemented_method_says_so_rather_than_returning_nothing() {
        // An empty result would read as "resources exist and there are none".
        let offered = tools::available(false);
        let response = handle(
            &request("resources/list", json!({})),
            &client(),
            &offered,
            false,
        )
        .await
        .unwrap();
        assert_eq!(response.error.unwrap().code, codes::METHOD_NOT_FOUND);
    }

    #[tokio::test]
    async fn ping_is_answered() {
        let offered = tools::available(false);
        let response = handle(&request("ping", json!({})), &client(), &offered, false)
            .await
            .unwrap();
        assert!(response.result.is_some());
    }

    #[tokio::test]
    async fn a_tool_whose_server_is_unreachable_reports_it_as_a_tool_error() {
        // The call itself succeeded; the thing it called did not. An
        // assistant handles those differently.
        let offered = tools::available(false);
        let response = handle(
            &request("tools/call", json!({ "name": "crypto_portfolio" })),
            &client(),
            &offered,
            false,
        )
        .await
        .unwrap();

        let result = response.result.unwrap();
        assert_eq!(result["isError"], true);
        assert!(response.error.is_none(), "not a protocol fault");
    }
}
