//! Realtime quote streaming.
//!
//! One socket carries a whole watchlist. The client subscribes to a set of
//! instruments — at connect time via the query string, or at any point after
//! by sending a `subscribe` message — and the server pushes a quote batch on
//! every tick. Quotes come from the same cached loader the REST routes use, so
//! a busy watchlist does not multiply upstream requests.

use std::{collections::HashMap, sync::Arc, time::Duration};

use aureon_core::{decimal_to_f64, AssetClass, InstrumentId};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Query, State,
    },
    response::IntoResponse,
};
use chrono::{DateTime, Utc};
use futures_util::{sink::SinkExt, stream::StreamExt};
use serde::{Deserialize, Serialize};
use tokio::time::interval;

/// How often a crypto quote is pushed.
///
/// Crypto never closes and moves within a second, so it gets its own cadence
/// rather than sharing the interval set for instruments whose tape is slower
/// -- or whose exchange is shut.
const CRYPTO_TICK_SECONDS: i64 = 1;

/// How early a tick may be and still count as due.
///
/// `now` is read at the top of each pass, so consecutive readings sit one tick
/// apart give or take scheduling jitter. Demanding a full second when the tick
/// lands at 999.9ms defers the symbol to the *next* pass -- a whole extra
/// second -- and crypto then updates every two seconds while claiming one.
/// Observed exactly that way: the price on screen alternated change, no
/// change, change, no change.
///
/// Half a tick, because the loop can only act on second boundaries anyway;
/// anything finer cannot change which pass a symbol is sent on.
const TICK_TOLERANCE_MS: i64 = 500;

use crate::{
    error::ApiError,
    services::{build_instrument, load_quote},
    state::AppState,
};

/// Cap on how many instruments one socket may follow, so a single client
/// cannot fan out into hundreds of upstream requests per tick.
const MAX_SUBSCRIPTIONS: usize = 30;

#[derive(Debug, Deserialize)]
pub struct StreamQuery {
    /// Comma-separated `SYMBOL:asset_class[:exchange]` triples, e.g.
    /// `AAPL:stock:NASDAQ,BTCUSD:crypto,7203:stock:TSE`.
    pub symbols: Option<String>,
    /// Single-symbol form, kept for existing clients.
    pub symbol: Option<String>,
    pub asset_class: Option<String>,
    pub exchange: Option<String>,
}

/// A message from the client.
#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum ClientMessage {
    /// Replace the current subscription set.
    Subscribe { symbols: Vec<SubscriptionSpec> },
    /// Drop specific symbols.
    Unsubscribe { symbols: Vec<String> },
    /// Liveness check.
    Ping,
}

#[derive(Debug, Clone, Deserialize)]
struct SubscriptionSpec {
    symbol: String,
    #[serde(default)]
    asset_class: Option<String>,
    #[serde(default)]
    exchange: Option<String>,
}

#[derive(Debug, Serialize)]
struct QuoteTick {
    symbol: String,
    asset_class: String,
    exchange: Option<String>,
    source: String,
    price: f64,
    bid: f64,
    ask: f64,
    timestamp: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ServerMessage {
    /// Confirms the active subscription set after any change.
    Subscribed {
        symbols: Vec<String>,
        interval_seconds: u64,
    },
    /// A batch of fresh quotes.
    Quotes {
        quotes: Vec<QuoteTick>,
    },
    Pong,
    Error {
        message: String,
    },
}

pub async fn quotes_ws(
    ws: WebSocketUpgrade,
    State(state): State<Arc<AppState>>,
    Query(query): Query<StreamQuery>,
) -> Result<impl IntoResponse, ApiError> {
    Ok(ws.on_upgrade(move |socket| handle_socket(socket, state, query)))
}

async fn handle_socket(socket: WebSocket, state: Arc<AppState>, query: StreamQuery) {
    let (mut sender, mut receiver) = socket.split();
    let mut subscriptions = initial_subscriptions(&query);

    let _ = sender
        .send(Message::Text(encode(&ServerMessage::Subscribed {
            symbols: subscriptions
                .iter()
                .map(|instrument| instrument.symbol.clone())
                .collect(),
            interval_seconds: state.stream_interval_seconds,
        })))
        .await;

    // The loop ticks every second and each symbol is polled on its own
    // cadence, rather than every symbol sharing one slow interval. Crypto
    // moves visibly within a second and a five-second tick makes a live chart
    // look frozen; an equity on a closed venue gains nothing from being
    // refetched that often and costs an upstream request each time.
    let mut ticker = interval(Duration::from_secs(1));
    let slow = state.stream_interval_seconds.max(1) as i64;
    let mut last_sent: HashMap<String, DateTime<Utc>> = HashMap::new();

    loop {
        tokio::select! {
            _ = ticker.tick() => {
                if subscriptions.is_empty() {
                    continue;
                }

                let now = Utc::now();
                let mut quotes = Vec::with_capacity(subscriptions.len());

                for instrument in &subscriptions {
                    let cadence = if matches!(instrument.asset_class, AssetClass::Crypto) {
                        CRYPTO_TICK_SECONDS
                    } else {
                        slow
                    };

                    let due = last_sent
                        .get(&instrument.symbol)
                        .map(|sent| (now - *sent).num_milliseconds() >= cadence * 1_000 - TICK_TOLERANCE_MS)
                        .unwrap_or(true);
                    if !due {
                        continue;
                    }

                    // A single failing symbol must not stall the whole batch.
                    if let Ok((source, quote)) = load_quote(&state, instrument.clone()).await {
                        last_sent.insert(instrument.symbol.clone(), now);
                        quotes.push(QuoteTick {
                            symbol: instrument.symbol.clone(),
                            asset_class: instrument.asset_class.to_string(),
                            exchange: instrument.exchange.clone(),
                            source,
                            price: decimal_to_f64(&quote.last_price),
                            bid: decimal_to_f64(&quote.bid),
                            ask: decimal_to_f64(&quote.ask),
                            timestamp: quote.timestamp,
                        });
                    }
                }

                // Nothing was due this second. Sending an empty batch would
                // make every client re-render for no reason.
                if quotes.is_empty() {
                    continue;
                }

                if sender
                    .send(Message::Text(encode(&ServerMessage::Quotes { quotes })))
                    .await
                    .is_err()
                {
                    break;
                }
            }
            incoming = receiver.next() => {
                let Some(Ok(message)) = incoming else {
                    break;
                };

                match message {
                    Message::Close(_) => break,
                    Message::Text(text) => {
                        let response = apply_client_message(
                            &text,
                            &mut subscriptions,
                            state.stream_interval_seconds,
                        );
                        if sender.send(Message::Text(encode(&response))).await.is_err() {
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Apply one client message to the subscription set and produce the reply.
fn apply_client_message(
    text: &str,
    subscriptions: &mut Vec<InstrumentId>,
    interval_seconds: u64,
) -> ServerMessage {
    match serde_json::from_str::<ClientMessage>(text) {
        Ok(ClientMessage::Ping) => ServerMessage::Pong,
        Ok(ClientMessage::Subscribe { symbols }) => {
            *subscriptions = symbols
                .into_iter()
                .filter_map(|spec| instrument_from_spec(&spec))
                .take(MAX_SUBSCRIPTIONS)
                .collect();
            ServerMessage::Subscribed {
                symbols: subscriptions
                    .iter()
                    .map(|instrument| instrument.symbol.clone())
                    .collect(),
                interval_seconds,
            }
        }
        Ok(ClientMessage::Unsubscribe { symbols }) => {
            subscriptions.retain(|instrument| {
                !symbols
                    .iter()
                    .any(|symbol| symbol.eq_ignore_ascii_case(&instrument.symbol))
            });
            ServerMessage::Subscribed {
                symbols: subscriptions
                    .iter()
                    .map(|instrument| instrument.symbol.clone())
                    .collect(),
                interval_seconds,
            }
        }
        Err(error) => ServerMessage::Error {
            message: format!("could not parse message: {error}"),
        },
    }
}

/// Build the starting subscription set from the query string.
fn initial_subscriptions(query: &StreamQuery) -> Vec<InstrumentId> {
    if let Some(list) = query
        .symbols
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        return list
            .split(',')
            .filter_map(|entry| parse_symbol_triple(entry.trim()))
            .take(MAX_SUBSCRIPTIONS)
            .collect();
    }

    query
        .symbol
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .and_then(|symbol| {
            instrument_from_spec(&SubscriptionSpec {
                symbol: symbol.to_string(),
                asset_class: query.asset_class.clone(),
                exchange: query.exchange.clone(),
            })
        })
        .into_iter()
        .collect()
}

/// Parse `SYMBOL:asset_class[:exchange]`.
fn parse_symbol_triple(entry: &str) -> Option<InstrumentId> {
    if entry.is_empty() {
        return None;
    }

    let mut parts = entry.split(':');
    let symbol = parts.next()?.trim().to_string();
    let asset_class = parts.next().map(|value| value.trim().to_string());
    let exchange = parts
        .next()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());

    instrument_from_spec(&SubscriptionSpec {
        symbol,
        asset_class,
        exchange,
    })
}

fn instrument_from_spec(spec: &SubscriptionSpec) -> Option<InstrumentId> {
    let asset_class = spec
        .asset_class
        .as_deref()
        .unwrap_or("stock")
        .parse::<AssetClass>()
        .unwrap_or(AssetClass::Stock);

    build_instrument(&spec.symbol, asset_class, spec.exchange.as_deref()).ok()
}

fn encode(message: &ServerMessage) -> String {
    serde_json::to_string(message)
        .unwrap_or_else(|_| r#"{"type":"error","message":"failed to encode message"}"#.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_symbol_triples() {
        let instrument = parse_symbol_triple("7203:stock:TSE").expect("should parse");
        assert_eq!(instrument.symbol, "7203");
        assert_eq!(instrument.asset_class, AssetClass::Stock);
        assert_eq!(instrument.exchange.as_deref(), Some("TSE"));
    }

    #[test]
    fn parses_symbol_without_exchange() {
        let instrument = parse_symbol_triple("BTCUSD:crypto").expect("should parse");
        assert_eq!(instrument.asset_class, AssetClass::Crypto);
        assert!(instrument.exchange.is_none());
    }

    #[test]
    fn defaults_missing_asset_class_to_stock() {
        let instrument = parse_symbol_triple("AAPL").expect("should parse");
        assert_eq!(instrument.asset_class, AssetClass::Stock);
    }

    #[test]
    fn query_list_builds_multiple_subscriptions() {
        let subscriptions = initial_subscriptions(&StreamQuery {
            symbols: Some("AAPL:stock:NASDAQ,BTCUSD:crypto,7203:stock:TSE".to_string()),
            symbol: None,
            asset_class: None,
            exchange: None,
        });

        assert_eq!(subscriptions.len(), 3);
        assert_eq!(subscriptions[2].symbol, "7203");
    }

    #[test]
    fn subscription_count_is_capped() {
        let list = (0..60)
            .map(|index| format!("SYM{index}:stock"))
            .collect::<Vec<_>>()
            .join(",");
        let subscriptions = initial_subscriptions(&StreamQuery {
            symbols: Some(list),
            symbol: None,
            asset_class: None,
            exchange: None,
        });

        assert_eq!(subscriptions.len(), MAX_SUBSCRIPTIONS);
    }

    #[test]
    fn subscribe_message_replaces_the_set() {
        let mut subscriptions = vec![build_instrument("AAPL", AssetClass::Stock, None).unwrap()];
        let response = apply_client_message(
            r#"{"action":"subscribe","symbols":[{"symbol":"MSFT","asset_class":"stock"}]}"#,
            &mut subscriptions,
            5,
        );

        assert!(matches!(response, ServerMessage::Subscribed { .. }));
        assert_eq!(subscriptions.len(), 1);
        assert_eq!(subscriptions[0].symbol, "MSFT");
    }

    #[test]
    fn unsubscribe_removes_only_named_symbols() {
        let mut subscriptions = vec![
            build_instrument("AAPL", AssetClass::Stock, None).unwrap(),
            build_instrument("MSFT", AssetClass::Stock, None).unwrap(),
        ];
        apply_client_message(
            r#"{"action":"unsubscribe","symbols":["aapl"]}"#,
            &mut subscriptions,
            5,
        );

        assert_eq!(subscriptions.len(), 1);
        assert_eq!(subscriptions[0].symbol, "MSFT");
    }

    #[test]
    fn malformed_messages_produce_an_error_reply() {
        let mut subscriptions = Vec::new();
        let response = apply_client_message("not json", &mut subscriptions, 5);
        assert!(matches!(response, ServerMessage::Error { .. }));
    }
}
