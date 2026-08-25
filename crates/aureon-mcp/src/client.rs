//! Turning a tool call into an Aureon API request.
//!
//! Every tool maps to an endpoint the web UI and the CLI already use, so an
//! assistant sees the same figures a person would — there is no separate
//! calculation here that could drift from the one on screen.
//!
//! Replies are passed through as JSON rather than prose. An assistant reads
//! structured data more reliably than a formatted table, and summarising here
//! would mean deciding on its behalf which fields matter — including, in the
//! case of a tax figure, which caveats to drop.

use serde_json::{json, Value};

pub struct Client {
    server: String,
    http: reqwest::Client,
}

impl Client {
    pub fn new(server: String) -> Self {
        Self {
            server,
            http: reqwest::Client::builder()
                // Long enough for a multi-year ledger over a slow price feed;
                // short enough that a wedged server does not hang the session.
                .timeout(std::time::Duration::from_secs(120))
                .build()
                .expect("the http client should build"),
        }
    }

    fn token(&self) -> Option<String> {
        // The environment first, then the file the CLI writes — so an
        // assistant configured with a token works, and one launched beside a
        // signed-in CLI also works.
        if let Ok(token) = std::env::var("AUREON_TOKEN") {
            let token = token.trim().to_string();
            if !token.is_empty() {
                return Some(token);
            }
        }
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .ok()?;
        let raw =
            std::fs::read_to_string(std::path::Path::new(&home).join(".aureon").join("token"))
                .ok()?;
        let token = raw.trim().to_string();
        (!token.is_empty()).then_some(token)
    }

    /// Run one tool and return its reply as JSON text.
    pub async fn call(&self, name: &str, arguments: &Value) -> Result<String, String> {
        let text = |key: &str| {
            arguments
                .get(key)
                .and_then(Value::as_str)
                .map(str::to_string)
        };
        let integer = |key: &str| arguments.get(key).and_then(Value::as_i64);

        match name {
            "crypto_portfolio" => self.get("/api/v1/crypto/portfolio", true).await,

            "crypto_ledger" => self.get("/api/v1/crypto/ledger", true).await,

            "crypto_report" => {
                let language = text("language").unwrap_or_else(|| "en".to_string());
                // No year: the most recent one with transactions, which is
                // what "how did I do" almost always means.
                let year = match integer("year") {
                    Some(year) => year,
                    None => self.latest_year().await?,
                };
                self.get(
                    &format!("/api/v1/crypto/report/{year}?language={language}"),
                    true,
                )
                .await
            }

            "crypto_transactions" => {
                let mut path = format!(
                    "/api/v1/crypto/transactions?limit={}",
                    integer("limit").unwrap_or(50).clamp(1, 500)
                );
                if let Some(year) = integer("year") {
                    path.push_str(&format!("&year={year}"));
                }
                if let Some(asset) = text("asset") {
                    path.push_str(&format!("&asset={asset}"));
                }
                if let Some(venue) = text("venue") {
                    path.push_str(&format!("&venue={venue}"));
                }
                self.get(&path, true).await
            }

            "crypto_simulate" => {
                let asset = text("asset").ok_or("simulate needs an asset")?;
                self.post(
                    "/api/v1/crypto/simulate",
                    &json!({
                        "asset": asset,
                        "quantity": text("quantity"),
                        "proceeds": text("proceeds"),
                    }),
                )
                .await
            }

            "crypto_gain_cap" => {
                let asset = text("asset").ok_or("gain_cap needs an asset")?;
                let cap = text("cap").ok_or("gain_cap needs a cap")?;
                self.post(
                    "/api/v1/crypto/gain-cap",
                    &json!({ "asset": asset, "cap": cap }),
                )
                .await
            }

            "market_forecast" => {
                let symbol = text("symbol").ok_or("forecast needs a symbol")?;
                let mut path = format!(
                    "/api/v1/predictions/forecast?symbol={symbol}&asset_class={}&timeframe={}\
                     &limit=300&horizon_steps=24&include_news=true&language={}",
                    text("asset_class").unwrap_or_else(|| "stock".to_string()),
                    text("timeframe").unwrap_or_else(|| "d1".to_string()),
                    text("language").unwrap_or_else(|| "en".to_string()),
                );
                if let Some(exchange) = text("exchange") {
                    path.push_str(&format!("&exchange={exchange}"));
                }
                // Public: a forecast is not account data.
                self.get(&path, false).await
            }

            "market_news" => {
                let mut path = format!(
                    "/api/v1/news/wire?limit={}",
                    integer("limit").unwrap_or(20).clamp(1, 120)
                );
                if let Some(regions) = text("regions") {
                    path.push_str(&format!("&regions={regions}"));
                }
                if let Some(symbols) = text("symbols") {
                    path.push_str(&format!("&symbols={symbols}"));
                }
                if let Some(query) = text("query") {
                    path.push_str(&format!("&query={}", urlencode(&query)));
                }
                self.get(&path, false).await
            }

            "crypto_import" => {
                let csv = text("csv").ok_or("import needs the file contents")?;
                self.post(
                    "/api/v1/crypto/import",
                    &json!({
                        "csv": csv,
                        "format": text("format"),
                        "label": text("label"),
                        "dry_run": arguments
                            .get("dry_run")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    }),
                )
                .await
            }

            "crypto_add_transaction" => self.post("/api/v1/crypto/transactions", arguments).await,

            "crypto_delete_transaction" => {
                let id = text("id").ok_or("delete needs a transaction id")?;
                self.delete(&format!("/api/v1/crypto/transactions/{}", urlencode(&id)))
                    .await
            }

            other => Err(format!("no tool named `{other}`")),
        }
    }

    /// The most recent year with transactions.
    async fn latest_year(&self) -> Result<i64, String> {
        let body = self.get("/api/v1/crypto/ledger", true).await?;
        let parsed: Value = serde_json::from_str(&body).map_err(|error| error.to_string())?;
        parsed
            .pointer("/result/years")
            .and_then(Value::as_array)
            .and_then(|years| years.last())
            .and_then(|entry| entry.pointer("/report/year"))
            .and_then(Value::as_i64)
            .ok_or_else(|| {
                "there are no crypto transactions yet — import an exchange export first".to_string()
            })
    }

    async fn get(&self, path: &str, authed: bool) -> Result<String, String> {
        let mut request = self.http.get(format!("{}{path}", self.server));
        if authed {
            request = request.bearer_auth(self.require_token()?);
        }
        self.send(request).await
    }

    async fn post(&self, path: &str, body: &Value) -> Result<String, String> {
        self.send(
            self.http
                .post(format!("{}{path}", self.server))
                .bearer_auth(self.require_token()?)
                .json(body),
        )
        .await
    }

    async fn delete(&self, path: &str) -> Result<String, String> {
        self.send(
            self.http
                .delete(format!("{}{path}", self.server))
                .bearer_auth(self.require_token()?),
        )
        .await
    }

    fn require_token(&self) -> Result<String, String> {
        self.token().ok_or_else(|| {
            "no Aureon session token. The user needs to run `aureon login` and start this \
             server with AUREON_TOKEN set — it cannot sign in on their behalf."
                .to_string()
        })
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> Result<String, String> {
        let response = request.send().await.map_err(|error| {
            format!(
                "could not reach the Aureon server at {} — is it running? ({error})",
                self.server
            )
        })?;

        let status = response.status();
        let body = response.text().await.unwrap_or_default();

        if status.is_success() {
            return Ok(body);
        }

        // The server's own message says what to change; the status rarely does.
        let detail = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|value| {
                value
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default();

        Err(if detail.is_empty() {
            format!("the Aureon server returned {status}")
        } else {
            detail
        })
    }
}

/// Percent-encode everything that is not unreserved.
///
/// A search term or a transaction id goes into a query string or a path, and
/// an `&` in either would silently truncate the value into a different request.
fn urlencode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ampersand_cannot_truncate_a_query() {
        // Without encoding, `a&limit=9999` would become a second parameter.
        assert_eq!(urlencode("a&limit=9999"), "a%26limit%3D9999");
    }

    #[test]
    fn a_slash_cannot_escape_a_path_segment() {
        // A transaction id goes into the path; `../` would reach elsewhere.
        assert_eq!(urlencode("../../admin"), "..%2F..%2Fadmin");
    }

    #[test]
    fn unreserved_characters_are_left_alone() {
        assert_eq!(urlencode("BTC-USD_2026.01~x"), "BTC-USD_2026.01~x");
    }

    #[test]
    fn non_ascii_is_percent_encoded_per_byte() {
        // A Japanese search term has to survive the trip.
        assert_eq!(urlencode("日経"), "%E6%97%A5%E7%B5%8C");
    }

    #[tokio::test]
    async fn an_unknown_tool_is_refused_before_any_request() {
        let client = Client::new("http://127.0.0.1:1".to_string());
        let error = client.call("nonexistent", &json!({})).await.unwrap_err();
        assert!(error.contains("no tool named"));
    }

    #[tokio::test]
    async fn a_tool_missing_a_required_argument_says_which() {
        let client = Client::new("http://127.0.0.1:1".to_string());
        let error = client
            .call("crypto_simulate", &json!({}))
            .await
            .unwrap_err();
        assert!(error.contains("asset"), "{error}");
    }

    #[tokio::test]
    async fn an_unreachable_server_names_the_address_it_tried() {
        // So a user can see it is pointed at the wrong place.
        let client = Client::new("http://127.0.0.1:1".to_string());
        let error = client
            .call("market_forecast", &json!({ "symbol": "AAPL" }))
            .await
            .unwrap_err();
        assert!(error.contains("127.0.0.1:1"), "{error}");
    }

    #[tokio::test]
    async fn a_missing_token_explains_that_it_cannot_sign_in_itself() {
        // An assistant told only "unauthorized" would try to work around it.
        std::env::remove_var("AUREON_TOKEN");
        std::env::set_var("HOME", "/nonexistent-home-for-this-test");
        std::env::set_var("USERPROFILE", "/nonexistent-home-for-this-test");

        let client = Client::new("http://127.0.0.1:1".to_string());
        let error = client
            .call("crypto_portfolio", &json!({}))
            .await
            .unwrap_err();
        assert!(error.contains("aureon login"), "{error}");
        assert!(error.contains("cannot sign in on their behalf"), "{error}");
    }
}
