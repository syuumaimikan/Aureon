//! Asset impact assessment from news events

use crate::event::{EventCategory, EventSeverity};
use crate::sentiment::SentimentScore;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetImpact {
    pub asset_class: String, // "stocks", "bonds", "forex", "crypto", "commodities"
    pub direction: f64,       // -1.0 (negative) to 1.0 (positive)
    pub magnitude: f64,       // 0.0 to 1.0 (expected move magnitude)
    pub confidence: f64,      // 0.0 to 1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImpactAssessment {
    pub affected_assets: Vec<AssetImpact>,
    pub overall_market_direction: f64, // -1.0 to 1.0
    pub volatility_expectation: f64,   // 0.0 to 1.0
    pub risk_level: f64,               // 0.0 to 1.0
}

pub struct ImpactAssessment_ {
    //
}

impl ImpactAssessment_ {
    /// Assess impact of news event on various asset classes
    pub fn assess(event: &crate::event::NewsEvent, sentiment: &SentimentScore) -> ImpactAssessment {
        let affected_assets = Self::identify_affected_assets(event);
        let overall_market_direction = sentiment.polarity * (event.severity.score() as f64 / 4.0);
        let volatility_expectation = Self::calculate_volatility(event);
        let risk_level = Self::calculate_risk(event, sentiment);

        ImpactAssessment {
            affected_assets,
            overall_market_direction,
            volatility_expectation,
            risk_level,
        }
    }

    fn identify_affected_assets(event: &crate::event::NewsEvent) -> Vec<AssetImpact> {
        let mut impacts = Vec::new();

        match event.category {
            EventCategory::Monetary => {
                // Monetary events affect forex, bonds, and equities
                impacts.push(AssetImpact {
                    asset_class: "forex".to_string(),
                    direction: -1.0, // Rate hike = stronger currency (often)
                    magnitude: 0.8,
                    confidence: 0.85,
                });
                impacts.push(AssetImpact {
                    asset_class: "bonds".to_string(),
                    direction: -0.8, // Rate hike = lower bond prices
                    magnitude: 0.75,
                    confidence: 0.90,
                });
                impacts.push(AssetImpact {
                    asset_class: "stocks".to_string(),
                    direction: -0.5, // Rate hike = potential stock headwind
                    magnitude: 0.6,
                    confidence: 0.70,
                });
            }
            EventCategory::Economic => {
                // Economic data affects equities and bonds
                impacts.push(AssetImpact {
                    asset_class: "stocks".to_string(),
                    direction: 0.6,
                    magnitude: 0.7,
                    confidence: 0.75,
                });
                impacts.push(AssetImpact {
                    asset_class: "bonds".to_string(),
                    direction: 0.4,
                    magnitude: 0.5,
                    confidence: 0.70,
                });
            }
            EventCategory::Earnings => {
                // Earnings affect the specific stock most
                impacts.push(AssetImpact {
                    asset_class: "stocks".to_string(),
                    direction: 0.7,
                    magnitude: 0.9,
                    confidence: 0.80,
                });
            }
            EventCategory::Geopolitical => {
                // Geopolitical events increase volatility across all assets
                impacts.push(AssetImpact {
                    asset_class: "forex".to_string(),
                    direction: 0.0,
                    magnitude: 0.7,
                    confidence: 0.65,
                });
                impacts.push(AssetImpact {
                    asset_class: "stocks".to_string(),
                    direction: -0.5,
                    magnitude: 0.8,
                    confidence: 0.70,
                });
                impacts.push(AssetImpact {
                    asset_class: "commodities".to_string(),
                    direction: 0.3,
                    magnitude: 0.8,
                    confidence: 0.75,
                });
            }
            EventCategory::Regulatory => {
                // Regulatory events mostly affect equities
                impacts.push(AssetImpact {
                    asset_class: "stocks".to_string(),
                    direction: 0.4,
                    magnitude: 0.6,
                    confidence: 0.70,
                });
            }
            EventCategory::MajorAnnouncement => {
                // Major announcements affect stocks
                impacts.push(AssetImpact {
                    asset_class: "stocks".to_string(),
                    direction: 0.7,
                    magnitude: 0.7,
                    confidence: 0.75,
                });
            }
            EventCategory::DisruptiveEvent => {
                // Disruptive events affect all markets
                impacts.push(AssetImpact {
                    asset_class: "stocks".to_string(),
                    direction: -0.8,
                    magnitude: 0.9,
                    confidence: 0.85,
                });
                impacts.push(AssetImpact {
                    asset_class: "forex".to_string(),
                    direction: -0.5,
                    magnitude: 0.8,
                    confidence: 0.80,
                });
                impacts.push(AssetImpact {
                    asset_class: "bonds".to_string(),
                    direction: 0.6,
                    magnitude: 0.7,
                    confidence: 0.80,
                });
                impacts.push(AssetImpact {
                    asset_class: "commodities".to_string(),
                    direction: 0.4,
                    magnitude: 0.8,
                    confidence: 0.75,
                });
                impacts.push(AssetImpact {
                    asset_class: "crypto".to_string(),
                    direction: -0.7,
                    magnitude: 0.9,
                    confidence: 0.75,
                });
            }
            _ => {
                // Generic impact
                impacts.push(AssetImpact {
                    asset_class: "stocks".to_string(),
                    direction: 0.3,
                    magnitude: 0.4,
                    confidence: 0.50,
                });
            }
        }

        // Adjust direction based on sentiment
        for impact in &mut impacts {
            impact.direction *= sentiment.polarity.signum().max(0.0).max(-1.0);
            impact.magnitude *= (sentiment.confidence + 0.5).min(1.0);
        }

        impacts
    }

    fn calculate_volatility(event: &crate::event::NewsEvent) -> f64 {
        let base_volatility = match event.severity {
            EventSeverity::Negligible => 0.1,
            EventSeverity::Low => 0.25,
            EventSeverity::Moderate => 0.5,
            EventSeverity::High => 0.75,
            EventSeverity::Critical => 0.95,
        };

        let category_multiplier = match event.category {
            EventCategory::Geopolitical | EventCategory::DisruptiveEvent => 1.2,
            EventCategory::Monetary | EventCategory::Economic => 1.0,
            _ => 0.8,
        };

        (base_volatility * category_multiplier).clamp(0.0, 1.0)
    }

    fn calculate_risk(event: &crate::event::NewsEvent, sentiment: &SentimentScore) -> f64 {
        let severity_risk = event.severity.score() as f64 / 4.0;
        let category_risk = match event.category {
            EventCategory::DisruptiveEvent => 0.95,
            EventCategory::Geopolitical => 0.85,
            EventCategory::Monetary => 0.70,
            EventCategory::Economic => 0.60,
            EventCategory::Regulatory => 0.65,
            EventCategory::Earnings => 0.55,
            EventCategory::MajorAnnouncement => 0.60,
            EventCategory::Sector => 0.50,
            EventCategory::Other => 0.40,
        };
        let sentiment_risk = (1.0 - sentiment.confidence) * 0.3;

        ((severity_risk + category_risk + sentiment_risk) / 3.0).clamp(0.0, 1.0)
    }
}

// Re-export the assessment method
impl ImpactAssessment {
    pub fn assess(event: &crate::event::NewsEvent, sentiment: &SentimentScore) -> ImpactAssessment {
        ImpactAssessment_::assess(event, sentiment)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::EventSeverity;
    use crate::sentiment::Sentiment;

    #[test]
    fn assesses_monetary_impact() {
        let event = crate::event::NewsEvent {
            category: EventCategory::Monetary,
            severity: EventSeverity::High,
            keywords: vec![],
            entities: vec![],
            description: "Fed raises rates".to_string(),
        };
        let sentiment = SentimentScore {
            sentiment: Sentiment::Negative,
            confidence: 0.8,
            polarity: -0.6,
            subjectivity: 0.3,
        };

        let impact = ImpactAssessment::assess(&event, &sentiment);
        assert!(impact.affected_assets.len() > 0);
        assert!(impact.volatility_expectation > 0.5);
        assert!(impact.risk_level > 0.5);
    }

    #[test]
    fn assesses_disruptive_event_impact() {
        let event = crate::event::NewsEvent {
            category: EventCategory::DisruptiveEvent,
            severity: EventSeverity::Critical,
            keywords: vec![],
            entities: vec![],
            description: "Market crash".to_string(),
        };
        let sentiment = SentimentScore {
            sentiment: Sentiment::VeryNegative,
            confidence: 0.95,
            polarity: -1.0,
            subjectivity: 0.2,
        };

        let impact = ImpactAssessment::assess(&event, &sentiment);
        assert_eq!(impact.affected_assets.len(), 5); // All asset classes
        assert!(impact.volatility_expectation > 0.8);
        assert!(impact.risk_level > 0.8);
    }
}
