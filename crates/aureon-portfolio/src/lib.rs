pub mod holdings;
pub mod optimise;
pub mod projection;
pub mod store;

pub use projection::{
    Holding, PeriodicContribution, ProjectionPoint, ProjectionRequest, ProjectionResult, Projector,
};

use aureon_core::{AiPrediction, Candle, SignalDirection};
use aureon_prediction::{
    prediction_for_model_from_comparison, weighting::SkillTable, MultiModelPredictor,
    PredictionComparison, PredictionInput, PredictionModelKey,
};
use aureon_regime::{RegimeAssessment, RegimeDetector, RegimeLabel};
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
pub struct DecisionExplanation {
    pub summary: String,
    pub why: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalDecision {
    pub regime: RegimeAssessment,
    pub prediction: AiPrediction,
    pub risk: RiskReport,
    pub allocation: AllocationPlan,
    pub explanation: DecisionExplanation,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnsembleDecision {
    pub decision: SignalDecision,
    pub comparison: PredictionComparison,
}

pub struct PortfolioEngine;

/// What to do when risk has permitted a trade.
///
/// Permitted is not the same as worth doing. Position sizing clamps at zero,
/// and calling a position of zero an entry told every caller a trade had
/// happened -- a backtest counted it in the win-rate denominator and in
/// profit factor, so a run that moved no money still reported trades.
///
/// Seen on live data: mean reversion on BTCUSD daily reported one trade and
/// exactly 0.00% return across ten months.
fn permitted_action(max_position_fraction: f64) -> SuggestedAction {
    if max_position_fraction > 0.0 {
        SuggestedAction::EnterLong
    } else {
        SuggestedAction::NoTrade
    }
}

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
        Self::build_decision_for_model_with_skills(input, model_key, &SkillTable::default())
    }

    /// A decision whose ensemble weights are adjusted by each model's own
    /// measured record.
    ///
    /// Separate from [`Self::build_decision_for_model`] rather than replacing
    /// it, because a backtest must not use it. Scoring a model against
    /// weights derived from its own past scores would let a track record leak
    /// into the measurement of that track record — the result would improve
    /// with every run and mean nothing.
    pub fn build_decision_for_model_with_skills(
        input: PredictionInput,
        model_key: PredictionModelKey,
        skills: &SkillTable,
    ) -> EnsembleDecision {
        let regime = input.regime.clone();
        let candles = input.candles.clone();
        let comparison = MultiModelPredictor::compare_with_skills(input, skills);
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
                suggested_action: permitted_action(risk.max_position_fraction),
                rationale: format!(
                    "{} regime with confidence {:.2} and expected return {}",
                    regime_name(regime.label),
                    prediction.confidence_score,
                    prediction.expected_return
                ),
            }
        };

        let explanation = explain(&regime, &prediction, &risk, &allocation, &comparison);

        let decision = SignalDecision {
            regime,
            prediction,
            risk,
            allocation,
            explanation,
        };

        EnsembleDecision {
            decision,
            comparison,
        }
    }

    /// Build a decision around a prediction that was produced elsewhere.
    ///
    /// Aureon's custom trained networks live outside this crate, but they must
    /// still pass the same risk gate and sizing rules as the built-in models —
    /// a model the user trained themselves gets no special exemption from the
    /// risk engine.
    pub fn decide_with_prediction(
        prediction: AiPrediction,
        candles: &[Candle],
        comparison: PredictionComparison,
    ) -> EnsembleDecision {
        let regime = RegimeDetector::detect(candles);
        let risk = RiskEngine::evaluate(candles, &prediction);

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
                suggested_action: permitted_action(risk.max_position_fraction),
                rationale: format!(
                    "{} regime with confidence {:.2} and expected return {}",
                    regime_name(regime.label),
                    prediction.confidence_score,
                    prediction.expected_return
                ),
            }
        };

        let explanation = explain(&regime, &prediction, &risk, &allocation, &comparison);

        EnsembleDecision {
            decision: SignalDecision {
                regime,
                prediction,
                risk,
                allocation,
                explanation,
            },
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
        Self::analyze_with_model_and_skills(
            instrument,
            candles,
            horizon_minutes,
            model_key,
            &SkillTable::default(),
        )
    }

    /// As [`Self::analyze_with_model`], with the ensemble weights adjusted by
    /// each model's measured record.
    pub fn analyze_with_model_and_skills(
        instrument: aureon_core::InstrumentId,
        candles: Vec<Candle>,
        horizon_minutes: u32,
        model_key: PredictionModelKey,
        skills: &SkillTable,
    ) -> EnsembleDecision {
        let regime = RegimeDetector::detect(&candles);
        Self::build_decision_for_model_with_skills(
            PredictionInput {
                instrument,
                candles,
                horizon_minutes,
                regime,
            },
            model_key,
            skills,
        )
    }
}

pub fn portfolio_subsystem_ready() -> bool {
    true
}

fn regime_name(label: RegimeLabel) -> &'static str {
    match label {
        RegimeLabel::Bull => "bull",
        RegimeLabel::Bear => "bear",
        RegimeLabel::Range => "range",
        RegimeLabel::HighVolatility => "high_volatility",
        RegimeLabel::Panic => "panic",
    }
}

fn explain(
    regime: &RegimeAssessment,
    prediction: &AiPrediction,
    risk: &RiskReport,
    allocation: &AllocationPlan,
    comparison: &PredictionComparison,
) -> DecisionExplanation {
    let mut why = vec![
        format!(
            "Market regime is {} (confidence {:.0}%).",
            regime_name(regime.label),
            regime.confidence * 100.0
        ),
        format!(
            "Ensemble expected return is {} with {:.0}% model confidence.",
            prediction.expected_return,
            prediction.confidence_score * 100.0
        ),
        format!(
            "Direction mix: bullish {:.0}% / neutral {:.0}% / bearish {:.0}%.",
            prediction.probabilities.bullish * 100.0,
            prediction.probabilities.neutral * 100.0,
            prediction.probabilities.bearish * 100.0
        ),
        format!(
            "Model agreement is {:.0}%; disagreement {:.0}%.",
            comparison.consensus.agreement_score * 100.0,
            comparison.consensus.disagreement_score * 100.0
        ),
        format!(
            "Risk gate: {} (VaR95 {:.2}%, CVaR95 {:.2}%, Sharpe {:.2}).",
            risk.reason,
            risk.var_95 * 100.0,
            risk.cvar_95 * 100.0,
            risk.sharpe_ratio
        ),
    ];

    if !risk.allow_trade {
        why.push(format!(
            "No trade: allocation stays in cash because {}",
            allocation.rationale
        ));
    } else {
        why.push(format!(
            "Position cap is {:.1}% of equity after risk sizing.",
            allocation.target_position_fraction * 100.0
        ));
    }

    let summary = format!(
        "{} in a {} market with {:.0}% confidence. {}",
        match prediction.signal {
            SignalDirection::StrongBuy => "Strongly bullish",
            SignalDirection::Buy => "Bullish",
            SignalDirection::Neutral => "Neutral",
            SignalDirection::Sell => "Bearish",
            SignalDirection::StrongSell => "Strongly bearish",
            SignalDirection::NoTrade => "No prediction",
        },
        regime_name(regime.label),
        prediction.confidence_score * 100.0,
        if risk.allow_trade {
            "Risk engine allows a sized long."
        } else {
            "Risk engine blocks a new position."
        }
    );

    DecisionExplanation { summary, why }
}

#[cfg(test)]
mod allocation_tests {
    use super::*;

    #[test]
    fn a_position_of_zero_is_not_an_entry() {
        // Risk can permit a trade and still size it at zero. Calling that an
        // entry made every caller believe a trade had happened.
        assert_eq!(permitted_action(0.0), SuggestedAction::NoTrade);
        assert_eq!(permitted_action(0.2), SuggestedAction::EnterLong);
    }
}
