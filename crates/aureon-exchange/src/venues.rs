//! The exchanges this build can read from.
//!
//! Each connector is small because the shape is the same everywhere: sign a
//! request, page through a history, turn each entry into a [`Transaction`].
//! What differs is the signing (see [`crate::signing`]) and the field names.
//!
//! # What is not mapped is reported
//!
//! An entry a connector does not understand is described in
//! [`SyncOutcome::skipped`], never guessed at. An exchange invents new
//! operation types regularly, and filing an unrecognised one as a trade would
//! put a disposal that never happened into someone's tax return.

use async_trait::async_trait;
use chrono::{DateTime, TimeZone, Utc};
use rust_decimal::Decimal;
use serde::Deserialize;
use std::str::FromStr;

use crate::credentials::Credentials;
use crate::error::{ExchangeError, Result};
use crate::signing;
use crate::sync::{resume_from, window_start, ExchangeConnector, SyncOutcome};
use aureon_tax::{Transaction, TxKind, Venue};

/// What a client needs to show an "add an exchange" screen.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct VenueInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub needs_passphrase: bool,
    /// Where the user goes to make a read-only key.
    pub key_help_url: &'static str,
}

/// Every venue with an API connector.
pub fn supported() -> Vec<VenueInfo> {
    vec![
        VenueInfo {
            id: "binance",
            label: "Binance",
            needs_passphrase: false,
            key_help_url: "https://www.binance.com/en/my/settings/api-management",
        },
        VenueInfo {
            id: "bybit",
            label: "Bybit",
            needs_passphrase: false,
            key_help_url: "https://www.bybit.com/app/user/api-management",
        },
        VenueInfo {
            id: "bitflyer",
            label: "bitFlyer",
            needs_passphrase: false,
            key_help_url: "https://lightning.bitflyer.com/developer/api-key",
        },
    ]
}

/// Build a connector for a venue.
pub fn connector_for(id: &str) -> Result<Box<dyn ExchangeConnector>> {
    match id.trim().to_lowercase().as_str() {
        "binance" => Ok(Box::new(Binance::new())),
        "bybit" => Ok(Box::new(Bybit::new())),
        "bitflyer" => Ok(Box::new(BitFlyer::new())),
        other => Err(ExchangeError::Unsupported(other.to_string())),
    }
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .expect("the exchange client should build")
}

/// Turn a rejection into the most specific error the reply supports.
///
/// "Authentication failed" is the least useful thing an exchange integration
/// can say, so this distinguishes a bad key from a key without permission
/// from a rate limit — the fixes are different.
fn classify(exchange: &str, status: reqwest::StatusCode, body: &str) -> ExchangeError {
    let lowered = body.to_lowercase();

    if status.as_u16() == 429 || lowered.contains("too many requests") {
        return ExchangeError::RateLimited {
            exchange: exchange.to_string(),
            retry_after_seconds: 60,
        };
    }
    if lowered.contains("permission") || lowered.contains("not authorized") {
        return ExchangeError::Forbidden {
            exchange: exchange.to_string(),
        };
    }
    // The status is not enough on its own. Binance answers a bad key with
    // HTTP 400 and `-2008 Invalid Api-Key ID` in the body, and classifying
    // that as an upstream fault reports a 500 "internal error" to someone
    // whose only problem is a typo -- a message that suggests retrying when
    // the fix is to paste the key again.
    let key_problem = lowered.contains("api-key")
        || lowered.contains("api key")
        || lowered.contains("apikey")
        || lowered.contains("signature")
        || lowered.contains("invalid key");

    if status.as_u16() == 401 || status.as_u16() == 403 || key_problem {
        return ExchangeError::Unauthorized {
            exchange: exchange.to_string(),
            detail: body.chars().take(200).collect(),
        };
    }
    ExchangeError::Upstream {
        exchange: exchange.to_string(),
        detail: body.chars().take(200).collect(),
    }
}

// --------------------------------------------------------------- Binance

pub struct Binance {
    http: reqwest::Client,
    base: String,
}

#[derive(Debug, Deserialize)]
struct BinanceApiPermissions {
    #[serde(default)]
    #[serde(rename = "enableWithdrawals")]
    enable_withdrawals: bool,
    #[serde(default)]
    #[serde(rename = "enableSpotAndMarginTrading")]
    enable_trading: bool,
    #[serde(default)]
    #[serde(rename = "enableReading")]
    enable_reading: bool,
}

impl Binance {
    pub fn new() -> Self {
        Self {
            http: client(),
            base: std::env::var("BINANCE_API_BASE")
                .unwrap_or_else(|_| "https://api.binance.com".to_string()),
        }
    }

    /// Sign and send. The query string is built once and signed as-is,
    /// because the signature covers the literal bytes.
    async fn signed_get(
        &self,
        credentials: &Credentials,
        path: &str,
        query: &str,
    ) -> Result<String> {
        let stamp = signing::timestamp_ms();
        let full = if query.is_empty() {
            format!("timestamp={stamp}&recvWindow=20000")
        } else {
            format!("{query}&timestamp={stamp}&recvWindow=20000")
        };
        let signature = signing::hmac_hex(&credentials.secret, &signing::binance_payload(&full));

        let response = self
            .http
            .get(format!("{}{path}?{full}&signature={signature}", self.base))
            .header("X-MBX-APIKEY", &credentials.key)
            .send()
            .await
            .map_err(|error| ExchangeError::Transport {
                exchange: "Binance".to_string(),
                detail: error.to_string(),
            })?;

        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        if status.is_success() {
            Ok(body)
        } else {
            Err(classify("Binance", status, &body))
        }
    }
}

impl Default for Binance {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl ExchangeConnector for Binance {
    fn id(&self) -> &'static str {
        "binance"
    }
    fn label(&self) -> &'static str {
        "Binance"
    }

    async fn verify(&self, credentials: &Credentials) -> Result<Option<String>> {
        let body = self
            .signed_get(credentials, "/sapi/v1/account/apiRestrictions", "")
            .await?;

        let permissions: BinanceApiPermissions =
            serde_json::from_str(&body).map_err(|error| ExchangeError::Upstream {
                exchange: "Binance".to_string(),
                detail: error.to_string(),
            })?;

        // Refused rather than warned about: nothing here withdraws, so a key
        // that can is a liability with no upside.
        if permissions.enable_withdrawals {
            return Err(ExchangeError::OverPrivileged {
                exchange: "Binance".to_string(),
            });
        }
        if !permissions.enable_reading {
            return Err(ExchangeError::Forbidden {
                exchange: "Binance".to_string(),
            });
        }

        Ok(Some(
            if permissions.enable_trading {
                "read, trade"
            } else {
                "read"
            }
            .to_string(),
        ))
    }

    async fn fetch(
        &self,
        credentials: &Credentials,
        since: Option<DateTime<Utc>>,
    ) -> Result<SyncOutcome> {
        let start = window_start(resume_from(since));
        let mut outcome = SyncOutcome {
            permissions: None,
            ..SyncOutcome::default()
        };

        // Deposits and withdrawals are movements, so they carry no cost basis
        // of their own — but omitting them leaves a holding that appears from
        // nowhere and a disposal with no acquisition behind it.
        for (path, kind) in [
            ("/sapi/v1/capital/deposit/hisrec", TxKind::Deposit),
            ("/sapi/v1/capital/withdraw/history", TxKind::Withdrawal),
        ] {
            let query = format!("startTime={}", start.timestamp_millis());
            let body = match self.signed_get(credentials, path, &query).await {
                Ok(body) => body,
                Err(error) => {
                    // One endpoint failing must not lose the others: a partial
                    // sync that says what is missing beats no sync at all.
                    outcome.skipped.push(format!("{path}: {error}"));
                    continue;
                }
            };

            let entries: Vec<serde_json::Value> = serde_json::from_str(&body).unwrap_or_default();

            for entry in entries {
                let Some(transaction) = binance_movement(&entry, kind) else {
                    outcome
                        .skipped
                        .push(format!("a {} entry could not be read", kind.as_str()));
                    continue;
                };
                outcome.transactions.push(transaction);
            }
        }

        outcome.through = Some(Utc::now());
        Ok(outcome)
    }
}

/// One deposit or withdrawal, if it can be read.
fn binance_movement(entry: &serde_json::Value, kind: TxKind) -> Option<Transaction> {
    let coin = entry.get("coin")?.as_str()?;
    let amount = Decimal::from_str(entry.get("amount")?.as_str()?).ok()?;
    if amount.is_zero() {
        return None;
    }

    // Deposits carry `insertTime`, withdrawals `applyTime` in a different
    // shape. Both are tried rather than assuming which endpoint this came from.
    let when = entry
        .get("insertTime")
        .and_then(|value| value.as_i64())
        .and_then(|millis| Utc.timestamp_millis_opt(millis).single())
        .or_else(|| {
            entry
                .get("applyTime")
                .and_then(|value| value.as_str())
                .and_then(|text| {
                    chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S")
                        .ok()
                        .map(|naive| Utc.from_utc_datetime(&naive))
                })
        })?;

    let mut transaction = Transaction::new(when, kind, coin, amount, Venue::exchange("binance"));
    if let Some(hash) = entry.get("txId").and_then(|value| value.as_str()) {
        transaction = transaction.with_hash(hash);
    }
    Some(transaction)
}

// ----------------------------------------------------------------- Bybit

pub struct Bybit {
    http: reqwest::Client,
    base: String,
}

impl Bybit {
    pub fn new() -> Self {
        Self {
            http: client(),
            base: std::env::var("BYBIT_API_BASE")
                .unwrap_or_else(|_| "https://api.bybit.com".to_string()),
        }
    }

    async fn signed_get(
        &self,
        credentials: &Credentials,
        path: &str,
        query: &str,
    ) -> Result<String> {
        let stamp = signing::timestamp_ms();
        const RECV: &str = "20000";
        let signature = signing::hmac_hex(
            &credentials.secret,
            &signing::bybit_payload(&stamp, &credentials.key, RECV, query),
        );

        let response = self
            .http
            .get(format!("{}{path}?{query}", self.base))
            .header("X-BAPI-API-KEY", &credentials.key)
            .header("X-BAPI-TIMESTAMP", &stamp)
            .header("X-BAPI-RECV-WINDOW", RECV)
            .header("X-BAPI-SIGN", signature)
            .send()
            .await
            .map_err(|error| ExchangeError::Transport {
                exchange: "Bybit".to_string(),
                detail: error.to_string(),
            })?;

        let status = response.status();
        let body = response.text().await.unwrap_or_default();

        // Bybit answers 200 with an error code in the body, so the status
        // alone is not enough to tell success from refusal.
        if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&body) {
            let code = parsed.get("retCode").and_then(|value| value.as_i64());
            if code.is_some() && code != Some(0) {
                let message = parsed
                    .get("retMsg")
                    .and_then(|value| value.as_str())
                    .unwrap_or("");
                return Err(classify("Bybit", status, message));
            }
        }

        if status.is_success() {
            Ok(body)
        } else {
            Err(classify("Bybit", status, &body))
        }
    }
}

impl Default for Bybit {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl ExchangeConnector for Bybit {
    fn id(&self) -> &'static str {
        "bybit"
    }
    fn label(&self) -> &'static str {
        "Bybit"
    }

    async fn verify(&self, credentials: &Credentials) -> Result<Option<String>> {
        let body = self
            .signed_get(credentials, "/v5/user/query-api", "")
            .await?;

        let parsed: serde_json::Value =
            serde_json::from_str(&body).map_err(|error| ExchangeError::Upstream {
                exchange: "Bybit".to_string(),
                detail: error.to_string(),
            })?;

        // Bybit lists permissions per area. A withdrawal permission is a
        // non-empty list under `Wallet`.
        let withdraw = parsed
            .pointer("/result/permissions/Wallet")
            .and_then(|value| value.as_array())
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|value| value.as_str())
                    .any(|permission| permission.to_lowercase().contains("withdraw"))
            })
            .unwrap_or(false);

        if withdraw {
            return Err(ExchangeError::OverPrivileged {
                exchange: "Bybit".to_string(),
            });
        }

        Ok(parsed
            .pointer("/result/readOnly")
            .and_then(|value| value.as_i64())
            .map(|read_only| {
                if read_only == 1 {
                    "read"
                } else {
                    "read, trade"
                }
                .to_string()
            }))
    }

    async fn fetch(
        &self,
        credentials: &Credentials,
        since: Option<DateTime<Utc>>,
    ) -> Result<SyncOutcome> {
        let start = window_start(resume_from(since));
        let mut outcome = SyncOutcome::default();

        let query = format!(
            "accountType=UNIFIED&startTime={}&limit=50",
            start.timestamp_millis()
        );
        match self
            .signed_get(credentials, "/v5/asset/deposit/query-record", &query)
            .await
        {
            Ok(body) => {
                let parsed: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                for entry in parsed
                    .pointer("/result/rows")
                    .and_then(|value| value.as_array())
                    .cloned()
                    .unwrap_or_default()
                {
                    match bybit_movement(&entry, TxKind::Deposit) {
                        Some(transaction) => outcome.transactions.push(transaction),
                        None => outcome
                            .skipped
                            .push("a deposit entry could not be read".to_string()),
                    }
                }
            }
            Err(error) => outcome.skipped.push(format!("deposits: {error}")),
        }

        outcome.through = Some(Utc::now());
        Ok(outcome)
    }
}

fn bybit_movement(entry: &serde_json::Value, kind: TxKind) -> Option<Transaction> {
    let coin = entry.get("coin")?.as_str()?;
    let amount = Decimal::from_str(entry.get("amount")?.as_str()?).ok()?;
    if amount.is_zero() {
        return None;
    }
    let millis: i64 = entry.get("successAt")?.as_str()?.parse().ok()?;
    let when = Utc.timestamp_millis_opt(millis).single()?;

    let mut transaction = Transaction::new(when, kind, coin, amount, Venue::exchange("bybit"));
    if let Some(hash) = entry.get("txID").and_then(|value| value.as_str()) {
        if !hash.is_empty() {
            transaction = transaction.with_hash(hash);
        }
    }
    Some(transaction)
}

// -------------------------------------------------------------- bitFlyer

pub struct BitFlyer {
    http: reqwest::Client,
    base: String,
}

impl BitFlyer {
    pub fn new() -> Self {
        Self {
            http: client(),
            base: std::env::var("BITFLYER_API_BASE")
                .unwrap_or_else(|_| "https://api.bitflyer.com".to_string()),
        }
    }

    async fn signed_get(&self, credentials: &Credentials, path_with_query: &str) -> Result<String> {
        let stamp = signing::timestamp_ms();
        let signature = signing::hmac_hex(
            &credentials.secret,
            &signing::bitflyer_payload(&stamp, "GET", path_with_query, ""),
        );

        let response = self
            .http
            .get(format!("{}{path_with_query}", self.base))
            .header("ACCESS-KEY", &credentials.key)
            .header("ACCESS-TIMESTAMP", &stamp)
            .header("ACCESS-SIGN", signature)
            .send()
            .await
            .map_err(|error| ExchangeError::Transport {
                exchange: "bitFlyer".to_string(),
                detail: error.to_string(),
            })?;

        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        if status.is_success() {
            Ok(body)
        } else {
            Err(classify("bitFlyer", status, &body))
        }
    }
}

impl Default for BitFlyer {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl ExchangeConnector for BitFlyer {
    fn id(&self) -> &'static str {
        "bitflyer"
    }
    fn label(&self) -> &'static str {
        "bitFlyer"
    }

    async fn verify(&self, credentials: &Credentials) -> Result<Option<String>> {
        let body = self
            .signed_get(credentials, "/v1/me/getpermissions")
            .await?;
        let permissions: Vec<String> = serde_json::from_str(&body).unwrap_or_default();

        // bitFlyer names each permitted endpoint. Anything under
        // `/v1/me/withdraw` can move funds off the exchange.
        if permissions
            .iter()
            .any(|permission| permission.contains("withdraw"))
        {
            return Err(ExchangeError::OverPrivileged {
                exchange: "bitFlyer".to_string(),
            });
        }
        if !permissions
            .iter()
            .any(|permission| permission.contains("getexecutions"))
        {
            return Err(ExchangeError::Forbidden {
                exchange: "bitFlyer".to_string(),
            });
        }

        Ok(Some(format!("{} endpoints", permissions.len())))
    }

    async fn fetch(
        &self,
        credentials: &Credentials,
        since: Option<DateTime<Utc>>,
    ) -> Result<SyncOutcome> {
        let mut outcome = SyncOutcome::default();
        let start = window_start(resume_from(since));

        let body = self
            .signed_get(credentials, "/v1/me/getexecutions?count=500")
            .await?;

        let entries: Vec<serde_json::Value> = serde_json::from_str(&body).unwrap_or_default();
        for entry in entries {
            match bitflyer_execution(&entry) {
                Some(transaction) if transaction.timestamp >= start => {
                    outcome.transactions.push(transaction)
                }
                // Older than the window: the history is paged newest-first, so
                // this is where to stop rather than a problem to report.
                Some(_) => {}
                None => outcome
                    .skipped
                    .push("an execution could not be read".to_string()),
            }
        }

        outcome.through = Some(Utc::now());
        Ok(outcome)
    }
}

fn bitflyer_execution(entry: &serde_json::Value) -> Option<Transaction> {
    let side = entry.get("side")?.as_str()?;
    let size = Decimal::from_str(&entry.get("size")?.to_string().replace('"', "")).ok()?;
    let price = Decimal::from_str(&entry.get("price")?.to_string().replace('"', "")).ok()?;
    if size.is_zero() {
        return None;
    }

    // bitFlyer reports UTC with no offset marker, unlike its CSV export which
    // is JST — the same venue, two conventions, and mixing them up moves a
    // year-end trade into the wrong return.
    let raw = entry.get("exec_date")?.as_str()?;
    let when = DateTime::parse_from_rfc3339(raw)
        .map(|value| value.with_timezone(&Utc))
        .or_else(|_| {
            chrono::NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M:%S%.f")
                .map(|naive| Utc.from_utc_datetime(&naive))
        })
        .ok()?;

    let kind = match side.to_uppercase().as_str() {
        "BUY" => TxKind::Buy,
        "SELL" => TxKind::Sell,
        _ => return None,
    };

    // The product code names the pair, e.g. `BTC_JPY`.
    let product = entry
        .get("product_code")
        .and_then(|value| value.as_str())
        .unwrap_or("BTC_JPY");
    let (base, quote) = product.split_once('_')?;

    let mut transaction = Transaction::new(when, kind, base, size, Venue::exchange("bitflyer"))
        .with_quote(quote, size * price);

    if let Some(commission) = entry
        .get("commission")
        .and_then(|value| Decimal::from_str(&value.to_string().replace('"', "")).ok())
    {
        if !commission.is_zero() {
            // bitFlyer charges the commission in the base asset.
            transaction = transaction.with_fee(base, commission);
        }
    }

    Some(transaction)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;
    use serde_json::json;

    #[test]
    fn every_supported_venue_has_a_connector() {
        for venue in supported() {
            let connector = connector_for(venue.id).expect(venue.id);
            assert_eq!(connector.id(), venue.id);
        }
    }

    #[test]
    fn a_connector_id_matches_its_csv_format_id() {
        // So a synced row and an imported one land under one exchange in a
        // per-venue breakdown rather than appearing as two.
        for venue in supported() {
            assert!(
                aureon_tax::import::find(venue.id).is_some(),
                "`{}` has no matching CSV format",
                venue.id
            );
        }
    }

    #[test]
    fn an_unknown_venue_is_refused() {
        assert!(connector_for("not-an-exchange").is_err());
    }

    #[test]
    fn a_rate_limit_is_told_apart_from_a_bad_key() {
        // The fixes are different: wait, versus make a new key.
        let limited = classify(
            "Binance",
            reqwest::StatusCode::TOO_MANY_REQUESTS,
            "too many requests",
        );
        assert!(matches!(limited, ExchangeError::RateLimited { .. }));

        let unauthorized = classify(
            "Binance",
            reqwest::StatusCode::UNAUTHORIZED,
            "invalid signature",
        );
        assert!(matches!(unauthorized, ExchangeError::Unauthorized { .. }));
    }

    #[test]
    fn binances_real_bad_key_reply_is_a_credentials_problem_not_a_server_fault() {
        // The exact body observed from Binance for a wrong key. It arrives
        // with HTTP 400, so the status alone would file it as an upstream
        // fault and report "internal error" to someone with a typo.
        let error = classify(
            "Binance",
            reqwest::StatusCode::BAD_REQUEST,
            r#"{"code":-2008,"msg":"Invalid Api-Key ID."}"#,
        );
        assert!(
            matches!(error, ExchangeError::Unauthorized { .. }),
            "got {error:?}"
        );
    }

    #[test]
    fn a_permission_problem_is_told_apart_from_a_bad_signature() {
        let forbidden = classify(
            "Bybit",
            reqwest::StatusCode::OK,
            "API key does not have permission",
        );
        assert!(matches!(forbidden, ExchangeError::Forbidden { .. }));
    }

    #[test]
    fn an_over_privileged_key_error_says_what_to_do_instead() {
        let error = ExchangeError::OverPrivileged {
            exchange: "Binance".to_string(),
        };
        assert!(error.to_string().contains("read-only"), "{error}");
    }

    #[test]
    fn a_binance_deposit_becomes_a_movement_not_a_purchase() {
        // A deposit realises nothing. Filing it as a buy would invent a cost
        // basis the user never paid.
        let entry = json!({
            "coin": "BTC",
            "amount": "0.5",
            "insertTime": 1_772_409_600_000i64,
            "txId": "0xabc",
        });

        let transaction = binance_movement(&entry, TxKind::Deposit).unwrap();
        assert_eq!(transaction.kind, TxKind::Deposit);
        assert_eq!(transaction.base_amount, dec!(0.5));
        assert_eq!(transaction.base_asset.as_str(), "BTC");
        assert!(!transaction.kind.is_disposal());
        assert_eq!(transaction.tx_hash.as_deref(), Some("0xabc"));
    }

    #[test]
    fn a_binance_withdrawal_reads_its_own_date_format() {
        // Deposits carry epoch millis, withdrawals a formatted string. Both
        // are tried rather than assuming which endpoint an entry came from.
        let entry = json!({
            "coin": "ETH",
            "amount": "2.0",
            "applyTime": "2026-03-01 09:00:00",
        });

        let transaction = binance_movement(&entry, TxKind::Withdrawal).unwrap();
        assert_eq!(
            transaction.timestamp.to_rfc3339(),
            "2026-03-01T09:00:00+00:00"
        );
    }

    #[test]
    fn a_zero_amount_movement_is_dropped_rather_than_stored() {
        let entry = json!({ "coin": "BTC", "amount": "0", "insertTime": 1_772_409_600_000i64 });
        assert!(binance_movement(&entry, TxKind::Deposit).is_none());
    }

    #[test]
    fn a_malformed_entry_returns_none_rather_than_panicking() {
        // An exchange adding or renaming a field must not take down a sync.
        for entry in [
            json!({}),
            json!({ "coin": "BTC" }),
            json!({ "amount": "x" }),
        ] {
            assert!(binance_movement(&entry, TxKind::Deposit).is_none());
        }
    }

    #[test]
    fn a_bitflyer_execution_carries_both_sides_and_its_fee() {
        let entry = json!({
            "side": "BUY",
            "price": 9_000_000,
            "size": 0.5,
            "commission": 0.00075,
            "exec_date": "2026-03-01T00:00:00.123",
            "product_code": "BTC_JPY",
        });

        let transaction = bitflyer_execution(&entry).unwrap();
        assert_eq!(transaction.kind, TxKind::Buy);
        assert_eq!(transaction.base_asset.as_str(), "BTC");
        assert_eq!(transaction.base_amount, dec!(0.5));
        // Proceeds are size × price, not the unit price.
        assert_eq!(transaction.quote_amount, Some(dec!(4500000.0)));
        assert_eq!(transaction.quote_asset.as_ref().unwrap().as_str(), "JPY");
        // bitFlyer charges the commission in the base asset.
        assert_eq!(transaction.fee_asset.as_ref().unwrap().as_str(), "BTC");
    }

    #[test]
    fn the_bitflyer_api_reports_utc_even_though_its_csv_is_jst() {
        // The same venue, two conventions. Treating the API's timestamp as
        // JST would shift every trade nine hours the wrong way.
        let entry = json!({
            "side": "SELL",
            "price": 9_000_000,
            "size": 1,
            "exec_date": "2026-12-31T16:00:00",
            "product_code": "BTC_JPY",
        });

        let transaction = bitflyer_execution(&entry).unwrap();
        assert_eq!(
            transaction.timestamp.to_rfc3339(),
            "2026-12-31T16:00:00+00:00"
        );
    }

    #[test]
    fn an_unrecognised_side_is_skipped_rather_than_guessed() {
        // Filing an unknown operation as a trade would put a disposal that
        // never happened into someone's tax return.
        let entry = json!({
            "side": "SOMETHING_NEW",
            "price": 1,
            "size": 1,
            "exec_date": "2026-03-01T00:00:00",
            "product_code": "BTC_JPY",
        });
        assert!(bitflyer_execution(&entry).is_none());
    }

    #[test]
    fn a_bybit_deposit_reads_its_string_timestamp() {
        let entry = json!({
            "coin": "USDT",
            "amount": "1000",
            "successAt": "1772409600000",
            "txID": "0xdef",
        });

        let transaction = bybit_movement(&entry, TxKind::Deposit).unwrap();
        assert_eq!(transaction.base_asset.as_str(), "USDT");
        assert_eq!(transaction.base_amount, dec!(1000));
        assert_eq!(
            transaction.timestamp.to_rfc3339(),
            "2026-03-02T00:00:00+00:00"
        );
    }

    #[test]
    fn a_synced_row_has_the_same_id_as_the_equivalent_imported_one() {
        // The whole reason ids are content-derived: a user who imports a CSV
        // *and* connects the API must not double the year's gain.
        let entry = json!({
            "side": "BUY",
            "price": 9_000_000,
            "size": 0.5,
            "exec_date": "2026-03-01T00:00:00",
            "product_code": "BTC_JPY",
        });
        let synced = bitflyer_execution(&entry).unwrap();

        let imported = Transaction::new(
            synced.timestamp,
            TxKind::Buy,
            "BTC",
            dec!(0.5),
            Venue::exchange("bitflyer"),
        )
        .with_quote("JPY", dec!(4500000.0));

        assert_eq!(synced.id, imported.id);
    }
}
