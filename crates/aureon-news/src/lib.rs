//! News ingestion, event extraction, sentiment and asset-impact analysis.

pub mod event;
pub mod sentiment;
pub mod impact;
pub mod provider;

pub use event::{NewsEvent, EventCategory, EventSeverity};
pub use sentiment::{SentimentAnalyzer, SentimentScore};
pub use impact::{AssetImpact, ImpactAssessment};
pub use provider::{NewsProvider, NewsItem};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewsIntelligence {
    pub event: NewsEvent,
    pub sentiment: SentimentScore,
    pub impact: ImpactAssessment,
    pub generated_at: DateTime<Utc>,
}

impl NewsIntelligence {
    /// Create news intelligence from a raw news item
    pub fn from_item(item: NewsItem) -> Self {
        let event = NewsEvent::extract_from_text(&item.title, &item.content);
        let sentiment = SentimentAnalyzer::analyze(&item.title, &item.content);
        let impact = ImpactAssessment::assess(&event, &sentiment);

        Self {
            event,
            sentiment,
            impact,
            generated_at: Utc::now(),
        }
    }
}

pub fn news_subsystem_ready() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_intelligence_from_news_item() {
        let item = NewsItem {
            id: "test-1".to_string(),
            title: "Fed Raises Interest Rates by 25 Basis Points".to_string(),
            content: "The Federal Reserve announced a 0.25% rate hike today, citing concerns about inflation.".to_string(),
            source: "Reuters".to_string(),
            published_at: Utc::now(),
            url: "https://example.com/news".to_string(),
        };

        let intel = NewsIntelligence::from_item(item);
        assert!(intel.event.severity != EventSeverity::Negligible);
        assert!(intel.impact.affected_assets.len() > 0);
    }
}
