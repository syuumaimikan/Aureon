//! Sentiment analysis for news content

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Sentiment {
    VeryNegative,
    Negative,
    Neutral,
    Positive,
    VeryPositive,
}

impl Sentiment {
    pub fn score(&self) -> f64 {
        match self {
            Self::VeryNegative => -1.0,
            Self::Negative => -0.5,
            Self::Neutral => 0.0,
            Self::Positive => 0.5,
            Self::VeryPositive => 1.0,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::VeryNegative => "very_negative",
            Self::Negative => "negative",
            Self::Neutral => "neutral",
            Self::Positive => "positive",
            Self::VeryPositive => "very_positive",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SentimentScore {
    pub sentiment: Sentiment,
    pub confidence: f64,
    pub polarity: f64, // -1.0 to 1.0
    pub subjectivity: f64, // 0.0 to 1.0
}

pub struct SentimentAnalyzer;

impl SentimentAnalyzer {
    /// Analyze sentiment of text
    pub fn analyze(title: &str, content: &str) -> SentimentScore {
        let text = format!("{} {}", title, content).to_lowercase();
        
        let polarity = Self::calculate_polarity(&text);
        let subjectivity = Self::calculate_subjectivity(&text);
        let sentiment = Self::sentiment_from_polarity(polarity);
        let confidence = Self::calculate_confidence(polarity, subjectivity);

        SentimentScore {
            sentiment,
            confidence,
            polarity,
            subjectivity,
        }
    }

    fn calculate_polarity(text: &str) -> f64 {
        let positive_words = [
            "surge", "soar", "jump", "rise", "gain", "increase", "boost",
            "strong", "growth", "profit", "success", "opportunity", "bullish",
            "outperform", "upgrade", "beat", "rally", "recovery", "rebound",
            "positive", "good", "great", "excellent", "outstanding", "fantastic",
        ];
        let negative_words = [
            "plunge", "crash", "drop", "fall", "decline", "decrease", "loss",
            "weak", "recession", "bearish", "downgrade", "miss", "selloff",
            "concern", "risk", "uncertainty", "volatility", "crisis", "emergency",
            "negative", "bad", "poor", "worse", "worst", "disaster", "collapse",
        ];

        let positive_count = positive_words.iter().filter(|w| text.contains(w)).count() as f64;
        let negative_count = negative_words.iter().filter(|w| text.contains(w)).count() as f64;
        let total = positive_count + negative_count;

        if total == 0.0 {
            0.0
        } else {
            ((positive_count - negative_count) / total).clamp(-1.0, 1.0)
        }
    }

    fn calculate_subjectivity(text: &str) -> f64 {
        let subjective_words = [
            "believe", "think", "feel", "opinion", "likely", "probably",
            "might", "could", "expect", "forecast", "predict", "outlook",
            "bullish", "bearish", "sentiment", "concern", "risk",
        ];
        let objective_words = [
            "data", "report", "announce", "release", "q1", "q2", "q3", "q4",
            "actually", "confirmed", "according", "stated", "said",
            "result", "outcome", "fact", "evidence",
        ];

        let subjective_count = subjective_words.iter().filter(|w| text.contains(w)).count() as f64;
        let objective_count = objective_words.iter().filter(|w| text.contains(w)).count() as f64;
        let total = subjective_count + objective_count;

        if total == 0.0 {
            0.5 // Neutral if no indicators
        } else {
            (subjective_count / total).clamp(0.0, 1.0)
        }
    }

    fn sentiment_from_polarity(polarity: f64) -> Sentiment {
        match polarity {
            p if p >= 0.6 => Sentiment::VeryPositive,
            p if p >= 0.2 => Sentiment::Positive,
            p if p >= -0.2 => Sentiment::Neutral,
            p if p >= -0.6 => Sentiment::Negative,
            _ => Sentiment::VeryNegative,
        }
    }

    fn calculate_confidence(polarity: f64, subjectivity: f64) -> f64 {
        let polarity_confidence = polarity.abs();
        let objectivity_confidence = 1.0 - subjectivity;
        ((polarity_confidence + objectivity_confidence) / 2.0).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyzes_positive_sentiment() {
        let score = SentimentAnalyzer::analyze(
            "Market Surge",
            "Stock prices soar on strong economic data and positive outlook",
        );
        assert!(score.polarity > 0.3);
        assert!(matches!(
            score.sentiment,
            Sentiment::Positive | Sentiment::VeryPositive
        ));
    }

    #[test]
    fn analyzes_negative_sentiment() {
        let score = SentimentAnalyzer::analyze(
            "Market Crash",
            "Stock prices plunge amid recession concerns and negative data",
        );
        assert!(score.polarity < -0.3);
        assert!(matches!(
            score.sentiment,
            Sentiment::Negative | Sentiment::VeryNegative
        ));
    }

    #[test]
    fn distinguishes_subjective_objective() {
        let subjective = SentimentAnalyzer::analyze(
            "Market Outlook",
            "We believe the market could rise based on our bullish sentiment",
        );
        let objective = SentimentAnalyzer::analyze(
            "Market Data",
            "GDP increased by 2.5% according to official statistics",
        );
        assert!(subjective.subjectivity > objective.subjectivity);
    }
}
