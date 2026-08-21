use aureon_core::{AiPrediction, Candle, SignalDirection};
use aureon_prediction::{
    prediction_for_model_from_comparison, MultiModelPredictor, PredictionComparison,
    PredictionInput, PredictionModelKey,
};
use aureon_regime::{RegimeAssessment, RegimeDetector};
use aureon_risk::{RiskEngine, RiskReport};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SuggestedAction {
    EnterLong,
    Hold,
    Exit,
    NoTrade,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AllocationPlan {
    pub target_cash_fraction: f64,
    pub target_position_fraction: f64,
    pub suggested_action: SuggestedAction,
    pub rationale: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalDecision {
    pub regime: RegimeAssessment,
    pub prediction: AiPrediction,
    pub risk: RiskReport,
    pub allocation: AllocationPlan,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnsembleDecision {
    pub decision: SignalDecision,
    pub comparison: PredictionComparison,
}

pub struct PortfolioEngine;

impl PortfolioEngine {
    pub fn build_decision(input: PredictionInput) -> SignalDecision {
        Self::build_ensemble_decision(input).decision
    }

    pub fn build_ensemble_decision(input: PredictionInput) -> EnsembleDecision {
        Self::build_decision_for_model(input, PredictionModelKey::Ensemble)
    }

    pub fn build_decision_for_model(
        input: PredictionInput,
        model_key: PredictionModelKey,
    ) -> EnsembleDecision {
        let regime = input.regime.clone();
        let candles = input.candles.clone();
        let comparison = MultiModelPredictor::compare(input);
        let prediction = prediction_for_model_from_comparison(&comparison, model_key);
        let risk = RiskEngine::evaluate(&candles, &prediction);

        let allocation = if !risk.allow_trade {
            AllocationPlan {
                target_cash_fraction: 1.0,
                target_position_fraction: 0.0,
                suggested_action: if matches!(
                    prediction.signal,
                    SignalDirection::Sell | SignalDirection::StrongSell
                ) {
                    SuggestedAction::Exit
                } else {
                    SuggestedAction::NoTrade
                },
                rationale: risk.reason.clone(),
            }
        } else {
            AllocationPlan {
                target_cash_fraction: 1.0 - risk.max_position_fraction,
                target_position_fraction: risk.max_position_fraction,
                suggested_action: SuggestedAction::EnterLong,
                rationale: format!(
                    "{} regime with confidence {:.2} and expected return {}",
                    match regime.label {
                        aureon_regime::RegimeLabel::Bull => "bull",
                        aureon_regime::RegimeLabel::Bear => "bear",
                        aureon_regime::RegimeLabel::Range => "range",
                        aureon_regime::RegimeLabel::HighVolatility => "high_volatility",
                        aureon_regime::RegimeLabel::Panic => "panic",
                    },
                    prediction.confidence_score,
                    prediction.expected_return
                ),
            }
        };

        let decision = SignalDecision {
            regime,
            prediction,
            risk,
            allocation,
        };

        EnsembleDecision {
            decision,
            comparison,
        }
    }

    pub fn analyze(
        instrument: aureon_core::InstrumentId,
        candles: Vec<Candle>,
        horizon_minutes: u32,
    ) -> SignalDecision {
        let regime = RegimeDetector::detect(&candles);
        Self::build_decision(PredictionInput {
            instrument,
            candles,
            horizon_minutes,
            regime,
        })
    }

    pub fn analyze_with_comparison(
        instrument: aureon_core::InstrumentId,
        candles: Vec<Candle>,
        horizon_minutes: u32,
    ) -> EnsembleDecision {
        let regime = RegimeDetector::detect(&candles);
        Self::build_ensemble_decision(PredictionInput {
            instrument,
            candles,
            horizon_minutes,
            regime,
        })
    }

    pub fn analyze_with_model(
        instrument: aureon_core::InstrumentId,
        candles: Vec<Candle>,
        horizon_minutes: u32,
        model_key: PredictionModelKey,
    ) -> EnsembleDecision {
        let regime = RegimeDetector::detect(&candles);
        Self::build_decision_for_model(
            PredictionInput {
                instrument,
                candles,
                horizon_minutes,
                regime,
            },
            model_key,
        )
    }
}

pub fn portfolio_subsystem_ready() -> bool {
    true
}
