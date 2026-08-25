use super::asset::InstrumentId;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SignalDirection {
    StrongBuy,
    Buy,
    Neutral,
    Sell,
    StrongSell,
    NoTrade,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PredictionInterval {
    /// **A return fraction, not a price.** `-0.027` is −2.7%.
    ///
    /// Stated because the field name does not say so and the values look
    /// plausible either way — a reader who assumes prices divides by the
    /// spot and gets a spread a hundredth of its real size, which renders as
    /// near-certainty rather than as an error.
    pub lower_bound: Decimal,
    /// A return fraction, on the same basis as [`Self::lower_bound`].
    pub upper_bound: Decimal,
    pub confidence_level: f64, // e.g., 0.95 for 95%
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DirectionalProbabilities {
    pub bullish: f64,
    pub neutral: f64,
    pub bearish: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiPrediction {
    pub id: uuid::Uuid,
    pub instrument: InstrumentId,
    pub generated_at: DateTime<Utc>,
    pub horizon_minutes: u32,
    pub signal: SignalDirection,
    pub probabilities: DirectionalProbabilities,
    pub expected_return: Decimal,
    pub confidence_score: f64,    // 0.0 to 1.0
    pub uncertainty_entropy: f64, // Entropy-based uncertainty
    pub interval: PredictionInterval,
    pub model_version: String,
    pub is_tradeable: bool,
}
