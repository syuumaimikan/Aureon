//! News event extraction and classification

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventCategory {
    Monetary,           // Central bank decisions
    Economic,           // Economic data releases
    Earnings,           // Company earnings reports
    Geopolitical,       // Political/conflict events
    Regulatory,         // Regulation changes
    MajorAnnouncement,  // Mergers, partnerships, etc.
    DisruptiveEvent,    // Market-moving shocks
    Sector,             // Sector-wide news
    Other,
}

impl EventCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Monetary => "monetary",
            Self::Economic => "economic",
            Self::Earnings => "earnings",
            Self::Geopolitical => "geopolitical",
            Self::Regulatory => "regulatory",
            Self::MajorAnnouncement => "major_announcement",
            Self::DisruptiveEvent => "disruptive",
            Self::Sector => "sector",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EventSeverity {
    Negligible,    // 0
    Low,           // 1
    Moderate,      // 2
    High,          // 3
    Critical,      // 4
}

impl EventSeverity {
    pub fn score(&self) -> i32 {
        match self {
            Self::Negligible => 0,
            Self::Low => 1,
            Self::Moderate => 2,
            Self::High => 3,
            Self::Critical => 4,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Negligible => "negligible",
            Self::Low => "low",
            Self::Moderate => "moderate",
            Self::High => "high",
            Self::Critical => "critical",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewsEvent {
    pub category: EventCategory,
    pub severity: EventSeverity,
    pub keywords: Vec<String>,
    pub entities: Vec<String>,
    pub description: String,
}

impl NewsEvent {
    /// Extract event from news title and content
    pub fn extract_from_text(title: &str, content: &str) -> Self {
        let text = format!("{} {}", title.to_lowercase(), content.to_lowercase());
        
        let category = Self::detect_category(&text);
        let severity = Self::assess_severity(&text, category);
        let keywords = Self::extract_keywords(&text);
        let entities = Self::extract_entities(&text);
        let description = title.to_string();

        Self {
            category,
            severity,
            keywords,
            entities,
            description,
        }
    }

    fn detect_category(text: &str) -> EventCategory {
        let monetary_keywords = [
            "fed", "rate", "interest", "reserve", "central bank",
            "policy", "qe", "quantitative", "taper", "hike", "cut",
            "monetary", "ecb", "boe", "boj",
        ];
        let economic_keywords = [
            "gdp", "inflation", "unemployment", "jobs", "employment",
            "inflation", "cpi", "ppi", "pce", "retail", "manufacturing",
            "ism", "nfp", "payroll", "data", "release",
        ];
        let earnings_keywords = [
            "earnings", "revenue", "profit", "eps", "q1", "q2", "q3", "q4",
            "quarterly", "annual", "fiscal", "results", "beat", "miss", "guidance",
        ];
        let geopolitical_keywords = [
            "war", "conflict", "sanctions", "trade", "tariff", "ukraine",
            "china", "russia", "tensions", "diplomatic", "agreement",
            "treaty", "dispute", "crisis",
        ];
        let regulatory_keywords = [
            "regulation", "sec", "cftc", "compliance", "fca", "ban",
            "license", "investigation", "fine", "lawsuit", "ruling",
            "approval", "denial", "approval", "esg",
        ];
        let major_keywords = [
            "merger", "acquisition", "acquisition", "partnership", "joint venture",
            "ipo", "ipo", "spinoff", "buyback", "dividend", "split",
            "announce", "unveil", "launch", "product",
        ];
        let disruptive_keywords = [
            "crash", "collapse", "bankruptcy", "default", "insolvency",
            "scandal", "fraud", "breach", "hack", "cyberattack",
            "disaster", "recall", "failure", "down",
        ];

        let score_category = |keywords: &[&str]| {
            keywords.iter().filter(|k| text.contains(k)).count()
        };

        let mut best_score = 0;
        let mut best_category = EventCategory::Other;

        let categories = [
            (EventCategory::Monetary, monetary_keywords),
            (EventCategory::Economic, economic_keywords),
            (EventCategory::Earnings, earnings_keywords),
            (EventCategory::Geopolitical, geopolitical_keywords),
            (EventCategory::Regulatory, regulatory_keywords),
            (EventCategory::MajorAnnouncement, major_keywords),
            (EventCategory::DisruptiveEvent, disruptive_keywords),
        ];

        for (category, keywords) in &categories {
            let score = score_category(keywords);
            if score > best_score {
                best_score = score;
                best_category = *category;
            }
        }

        best_category
    }

    fn assess_severity(text: &str, category: EventCategory) -> EventSeverity {
        let critical_keywords = [
            "crash", "collapse", "bankruptcy", "emergency", "crisis",
            "unprecedented", "historic", "maximum", "critical",
        ];
        let high_keywords = [
            "soar", "plunge", "surge", "slump", "major", "significant",
            "unexpected", "shock", "dramatic", "record",
        ];
        let moderate_keywords = [
            "increase", "decrease", "rise", "fall", "change", "announce",
            "report", "data", "news",
        ];

        let critical_count = critical_keywords.iter().filter(|k| text.contains(k)).count();
        let high_count = high_keywords.iter().filter(|k| text.contains(k)).count();
        let moderate_count = moderate_keywords.iter().filter(|k| text.contains(k)).count();

        match category {
            EventCategory::Monetary | EventCategory::Geopolitical | EventCategory::Earnings => {
                if critical_count > 0 {
                    EventSeverity::Critical
                } else if high_count > 1 {
                    EventSeverity::High
                } else if high_count > 0 {
                    EventSeverity::Moderate
                } else if moderate_count > 0 {
                    EventSeverity::Low
                } else {
                    EventSeverity::Negligible
                }
            }
            EventCategory::DisruptiveEvent => {
                if critical_count > 0 {
                    EventSeverity::Critical
                } else if high_count > 0 {
                    EventSeverity::High
                } else {
                    EventSeverity::Moderate
                }
            }
            EventCategory::Regulatory | EventCategory::MajorAnnouncement => {
                if high_count > 0 {
                    EventSeverity::High
                } else if moderate_count > 0 {
                    EventSeverity::Moderate
                } else {
                    EventSeverity::Low
                }
            }
            _ => {
                if moderate_count > 2 {
                    EventSeverity::Moderate
                } else if moderate_count > 0 {
                    EventSeverity::Low
                } else {
                    EventSeverity::Negligible
                }
            }
        }
    }

    fn extract_keywords(text: &str) -> Vec<String> {
        let stop_words: HashSet<&str> = [
            "the", "a", "an", "and", "or", "but", "in", "on", "at", "to", "for",
            "of", "with", "by", "from", "is", "are", "was", "were", "be", "been",
            "have", "has", "had", "do", "does", "did", "will", "would", "could",
            "should", "may", "might", "must", "can", "this", "that", "these", "those",
        ]
        .iter()
        .cloned()
        .collect();

        text.split_whitespace()
            .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
            .filter(|w| !w.is_empty() && !stop_words.contains(w) && w.len() > 3)
            .map(|w| w.to_lowercase())
            .collect::<HashSet<_>>()
            .into_iter()
            .take(10)
            .collect()
    }

    fn extract_entities(text: &str) -> Vec<String> {
        // Simple entity extraction: look for capital letter sequences
        let mut entities = Vec::new();
        let words: Vec<&str> = text.split_whitespace().collect();

        for i in 0..words.len() {
            let word = words[i];
            if word.chars().next().map(|c| c.is_uppercase()).unwrap_or(false)
                && word.len() > 2
                && !word.contains(|c: char| !c.is_alphabetic())
            {
                // Check for multi-word entities
                let mut entity = word.to_string();
                let mut j = i + 1;
                while j < words.len()
                    && words[j]
                        .chars()
                        .next()
                        .map(|c| c.is_uppercase())
                        .unwrap_or(false)
                    && words[j].len() > 2
                {
                    entity.push(' ');
                    entity.push_str(words[j]);
                    j += 1;
                }
                if !entities.contains(&entity) {
                    entities.push(entity);
                }
            }
        }

        entities.into_iter().take(5).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_monetary_event() {
        let event =
            NewsEvent::extract_from_text("Fed Raises Rates", "The Federal Reserve raised interest rates by 25 basis points");
        assert_eq!(event.category, EventCategory::Monetary);
        assert!(event.severity != EventSeverity::Negligible);
    }

    #[test]
    fn detects_disruptive_event() {
        let event = NewsEvent::extract_from_text(
            "Bank Collapse",
            "Major banking institution faces bankruptcy after liquidity crisis",
        );
        assert_eq!(event.category, EventCategory::DisruptiveEvent);
        assert!(event.severity >= EventSeverity::High);
    }

    #[test]
    fn extracts_keywords_correctly() {
        let event = NewsEvent::extract_from_text(
            "Fed Raises Interest Rates",
            "The Federal Reserve announced an increase to interest rates",
        );
        assert!(!event.keywords.is_empty());
        assert!(event
            .keywords
            .iter()
            .any(|k| k.contains("federal") || k.contains("reserve")));
    }
}
