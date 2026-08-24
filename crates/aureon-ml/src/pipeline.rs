//! End-to-end flow: fetch real candles, build a dataset, train, save.
//!
//! Shared by every binary in this crate so the training path, the dataset
//! export, and the evaluation all see byte-identical data. If the exporter
//! fetched candles differently from the trainer, a CSV a user inspected would
//! not be the data the model actually learned from.

use std::sync::Arc;

use aureon_core::{AssetClass, Candle, InstrumentId, Timeframe};
use aureon_market::{HistoricalBarsRequest, MarketDataService, YahooFinanceMarketDataProvider};
use chrono::{Duration, Utc};

use crate::{
    build_dataset, build_samples,
    error::{MlError, Result},
    features::FEATURE_DIM,
    model::ForecastNetConfig,
    train::{train, ModelManifest, TrainingConfig, TrainingReport},
    Dataset, ForecastNet, TrainingBackend,
};

/// How much extra calendar span to request per bar.
///
/// Asking for exactly `bars * bar_duration` of history returns far fewer bars
/// than requested for anything but crypto, because exchanges are shut on
/// weekends and holidays.
fn span_multiplier(asset_class: AssetClass) -> f64 {
    match asset_class {
        AssetClass::Crypto => 1.2,
        // Roughly 250 trading days in 365 calendar days, plus headroom.
        _ => 1.8,
    }
}

/// A market data service backed by the live provider.
pub fn live_market_service() -> MarketDataService {
    MarketDataService::new(Arc::new(YahooFinanceMarketDataProvider::default()))
}

/// Fetch `bars` of history for an instrument.
pub async fn fetch_candles(
    market: &MarketDataService,
    instrument: &InstrumentId,
    timeframe: Timeframe,
    bars: usize,
) -> Result<Vec<Candle>> {
    let end = Utc::now();
    let span_seconds = (timeframe.bar_duration().num_seconds() as f64
        * bars as f64
        * span_multiplier(instrument.asset_class)) as i64;
    let start = end - Duration::seconds(span_seconds);

    let response = market
        .fetch_historical_bars(HistoricalBarsRequest {
            instrument: instrument.clone(),
            timeframe,
            start,
            end,
            limit: Some(bars),
        })
        .await
        .map_err(|error| MlError::InsufficientData(error.to_string()))?;

    Ok(response.candles)
}

/// Candles turned into a chronologically split, train-only-scaled dataset.
pub fn prepare_dataset(
    candles: &[Candle],
    horizon: usize,
    validation_fraction: f64,
) -> Result<Dataset> {
    let samples = build_samples(candles, horizon);
    if samples.is_empty() {
        return Err(MlError::InsufficientData(format!(
            "{} candles produced no samples; need at least {} for a horizon of {horizon}",
            candles.len(),
            crate::features::MIN_HISTORY + horizon + 2
        )));
    }

    build_dataset(samples, validation_fraction, horizon).ok_or_else(|| {
        MlError::InsufficientData(
            "not enough samples for a train/validation split".to_string(),
        )
    })
}

/// Everything a completed training run produced.
pub struct TrainedArtifacts {
    pub model: ForecastNet<crate::InferenceBackend>,
    pub manifest: ModelManifest,
    pub report: TrainingReport,
    pub candles_used: usize,
}

/// Fetch, build, train, and package one instrument.
///
/// Returns the inference-backend model, ready to save — the autodiff wrapper
/// is stripped here so callers never accidentally persist gradient state.
pub async fn train_instrument(
    market: &MarketDataService,
    instrument: &InstrumentId,
    timeframe: Timeframe,
    bars: usize,
    horizon: usize,
    validation_fraction: f64,
    config: &TrainingConfig,
) -> Result<TrainedArtifacts> {
    use burn::module::AutodiffModule;

    let candles = fetch_candles(market, instrument, timeframe, bars).await?;
    let candles_used = candles.len();
    let dataset = prepare_dataset(&candles, horizon, validation_fraction)?;

    let device = Default::default();
    let (model, report) = train::<TrainingBackend>(&dataset, config, &device)?;

    let network_config = ForecastNetConfig::for_features()
        .with_hidden_dim(config.hidden_dim)
        .with_second_hidden_dim((config.hidden_dim / 2).max(8))
        .with_dropout(config.dropout);

    let manifest = ModelManifest {
        model_version: format!(
            "aureon-net-{}-{}-h{horizon}",
            instrument.symbol.to_ascii_lowercase(),
            timeframe
        ),
        symbol: instrument.symbol.clone(),
        asset_class: instrument.asset_class.to_string(),
        timeframe: timeframe.to_string(),
        horizon,
        input_dim: FEATURE_DIM,
        hidden_dim: network_config.hidden_dim,
        second_hidden_dim: network_config.second_hidden_dim,
        dropout: network_config.dropout,
        scaler: dataset.scaler.clone(),
        report: report.clone(),
        trained_at: Utc::now(),
        candles_used,
    };

    Ok(TrainedArtifacts {
        model: model.valid(),
        manifest,
        report,
        candles_used,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as ChronoDuration;
    use rust_decimal::Decimal;

    fn candles(count: i64) -> Vec<Candle> {
        let now = Utc::now();
        (0..count)
            .map(|index| {
                let price = 100.0 * 1.002f64.powi(index as i32);
                let decimal = Decimal::from_str_exact(&format!("{price:.6}")).unwrap();
                Candle {
                    timestamp: now + ChronoDuration::days(index),
                    open: decimal,
                    high: decimal,
                    low: decimal,
                    close: decimal,
                    volume: Decimal::new(1_000, 0),
                }
            })
            .collect()
    }

    #[test]
    fn prepares_a_dataset_from_enough_candles() {
        let dataset = prepare_dataset(&candles(400), 5, 0.2).expect("should build");
        assert!(dataset.train_len() > 0);
        assert!(dataset.validation_len() > 0);
    }

    #[test]
    fn refuses_a_series_too_short_to_learn_from() {
        let error = prepare_dataset(&candles(40), 5, 0.2).expect_err("should refuse");
        assert!(matches!(error, MlError::InsufficientData(_)));
    }

    #[test]
    fn equities_request_more_calendar_span_than_crypto() {
        // Exchanges are shut on weekends, so a stock needs a wider window to
        // return the same number of bars.
        assert!(span_multiplier(AssetClass::Stock) > span_multiplier(AssetClass::Crypto));
    }
}
