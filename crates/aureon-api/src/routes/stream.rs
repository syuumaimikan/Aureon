use std::{sync::Arc, time::Duration};

use aureon_core::AssetClass;
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Query, State,
    },
    response::IntoResponse,
};
use serde::Deserialize;
use tokio::time::interval;

use crate::{
    error::ApiError,
    services::{build_instrument, load_quote},
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct StreamQuery {
    pub symbol: Option<String>,
    pub asset_class: Option<String>,
    pub exchange: Option<String>,
}

pub async fn quotes_ws(
    ws: WebSocketUpgrade,
    State(state): State<Arc<AppState>>,
    Query(query): Query<StreamQuery>,
) -> Result<impl IntoResponse, ApiError> {
    Ok(ws.on_upgrade(move |socket| handle_quotes_socket(socket, state, query)))
}

async fn handle_quotes_socket(mut socket: WebSocket, state: Arc<AppState>, query: StreamQuery) {
    let symbol = query
        .symbol
        .unwrap_or_else(|| "AAPL".to_string())
        .to_uppercase();
    let asset_class = query
        .asset_class
        .as_deref()
        .unwrap_or("stock")
        .parse::<AssetClass>()
        .unwrap_or(AssetClass::Stock);
    let instrument = match build_instrument(&symbol, asset_class, query.exchange.as_deref()) {
        Ok(instrument) => instrument,
        Err(_) => {
            let _ = socket
                .send(Message::Text(
                    r#"{"error":"invalid instrument"}"#.to_string(),
                ))
                .await;
            return;
        }
    };

    let mut ticker = interval(Duration::from_secs(5));
    loop {
        ticker.tick().await;
        match load_quote(&state, instrument.clone()).await {
            Ok((source, quote)) => {
                let payload = serde_json::json!({
                    "source": source,
                    "symbol": instrument.symbol,
                    "asset_class": instrument.asset_class,
                    "exchange": instrument.exchange,
                    "quote": quote,
                });
                if socket
                    .send(Message::Text(payload.to_string()))
                    .await
                    .is_err()
                {
                    break;
                }
            }
            Err(error) => {
                let payload = serde_json::json!({ "error": format!("{error:?}") });
                if socket
                    .send(Message::Text(payload.to_string()))
                    .await
                    .is_err()
                {
                    break;
                }
            }
        }
    }
}
