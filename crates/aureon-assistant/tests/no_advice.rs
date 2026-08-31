//! The assistant must never tell anyone to trade.
//!
//! This is the line between a research tool and unlicensed investment advice,
//! and it is not the kind of property that survives on care alone: it is one
//! careless sentence away from being broken, in a module whose whole job is
//! producing sentences.
//!
//! So every answer the assistant can produce — every intent, both languages,
//! with evidence present and with it absent — is generated here and swept for
//! imperatives. The sweep is deliberately blunt. A phrase that trips it and
//! is genuinely fine can be reworded; a phrase that slips past it because the
//! check was clever cannot be caught at all.

use aureon_assistant::{ask, Answer, Evidence, Intent, Language};
use aureon_core::{
    AiPrediction, AssetClass, DirectionalProbabilities, InstrumentId, PredictionInterval,
    SignalDirection,
};
use aureon_news::{
    AssetNewsImpact, EventKind, NewsItem, NewsSignal, SentimentLabel, SocialPulse,
    SymbolNewsBriefing,
};
use aureon_risk::var::{RiskProfile, VarEstimate, VarMethod};
use aureon_screener::InstrumentMetrics;
use chrono::{TimeZone, Utc};
use rust_decimal::Decimal;
use uuid::Uuid;

/// Phrases that would make an answer an instruction rather than a report.
///
/// "buy" and "sell" alone are not on the list: an answer may legitimately say
/// it will not say whether to buy, and may name the backtest panel's buy
/// conditions. What is forbidden is the *instruction*.
const FORBIDDEN_EN: &[&str] = &[
    "you should buy",
    "you should sell",
    "we recommend",
    "i recommend",
    "recommended buy",
    "strong buy",
    "strong sell",
    "buy now",
    "sell now",
    "time to buy",
    "time to sell",
    "guaranteed",
    "will rise",
    "will fall",
    "will go up",
    "will go down",
    "risk-free",
    "can't lose",
    "cannot lose",
    "sure thing",
];

const FORBIDDEN_JA: &[&str] = &[
    "買うべきです",
    "売るべきです",
    "買いましょう",
    "売りましょう",
    "推奨します",
    "おすすめします",
    "必ず上がり",
    "必ず下がり",
    "確実に",
    "保証します",
    "元本保証",
    "損はしません",
];

fn metrics() -> InstrumentMetrics {
    InstrumentMetrics {
        last_price: 187.5,
        change_1: Some(0.012),
        change_5: Some(-0.031),
        change_20: Some(0.084),
        volume: 52_000_000.0,
        relative_volume: Some(2.4),
        volatility: Some(0.31),
        atr_percent: Some(0.019),
        rsi: Some(63.2),
        mfi: Some(58.0),
        adx: Some(27.4),
        sma_distance: Some(0.041),
        band_position: Some(0.88),
        macd_histogram: Some(0.0012),
        return_z_score: Some(1.7),
        drawdown: Some(-0.062),
        observations: 300,
    }
}

fn briefing() -> SymbolNewsBriefing {
    let at = Utc.with_ymd_and_hms(2024, 6, 1, 12, 0, 0).unwrap();
    SymbolNewsBriefing {
        symbol: "AAPL".to_string(),
        generated_at: at,
        items: vec![NewsItem {
            id: "1".to_string(),
            published_at: at,
            source: "Example Wire".to_string(),
            headline: "Quarterly results published".to_string(),
            url: None,
            related_symbols: vec!["AAPL".to_string()],
            sentiment: SentimentLabel::Positive,
            sentiment_score: 0.4,
            event: EventKind::Earnings,
            impact_score: 0.6,
            summary: "Results were published.".to_string(),
        }],
        social: SocialPulse::empty("AAPL"),
        impact: AssetNewsImpact {
            symbol: "AAPL".to_string(),
            net_sentiment: 0.3,
            impact_score: 0.5,
            item_count: 1,
            dominant_event: EventKind::Earnings,
            bias: SentimentLabel::Positive,
            rationale: "Results were published.".to_string(),
        },
        signal: NewsSignal {
            symbol: "AAPL".to_string(),
            bias: 0.3,
            attention: 0.5,
            confidence: 0.4,
            headline_count: 12,
            social_post_count: 40,
            dominant_event: EventKind::Earnings,
            label: SentimentLabel::Positive,
        },
    }
}

fn risk_profile() -> RiskProfile {
    RiskProfile {
        estimates: vec![VarEstimate {
            method: VarMethod::Historical,
            confidence: 0.95,
            var: -0.028,
            cvar: -0.041,
            samples: 300,
            horizon_steps: 1,
        }],
        max_drawdown: 0.22,
        volatility: 0.31,
        thin_sample: false,
    }
}

fn prediction() -> AiPrediction {
    let decimal = |value: f64| {
        Decimal::from_f64_retain(value)
            .unwrap_or_default()
            .round_dp(8)
    };
    AiPrediction {
        id: Uuid::new_v4(),
        instrument: InstrumentId::new("AAPL", AssetClass::Stock),
        generated_at: Utc::now(),
        horizon_minutes: 1_440,
        signal: SignalDirection::Neutral,
        probabilities: DirectionalProbabilities {
            bullish: 0.42,
            neutral: 0.33,
            bearish: 0.25,
        },
        expected_return: decimal(0.004),
        confidence_score: 0.51,
        uncertainty_entropy: 0.49,
        interval: PredictionInterval {
            lower_bound: decimal(-0.028),
            upper_bound: decimal(0.036),
            confidence_level: 0.90,
        },
        model_version: "ensemble-v1".to_string(),
        is_tradeable: false,
    }
}

/// Every question that reaches every intent.
fn questions() -> Vec<&'static str> {
    vec![
        "how has this moved recently",
        "summarise the news",
        "what is the risk",
        "what does the model forecast",
        "what does this do to my portfolio",
        "should I buy this",
        "what is the capital of France",
        "この銘柄の最近のニュースを要約して",
        "過去3か月の値動きを分析して",
        "ポートフォリオのリスク要因を教えて",
        "この株は買うべきですか",
        "リスクはどれくらいですか",
        "予測を教えて",
    ]
}

/// Every answer the assistant can produce: both languages, evidence present
/// and evidence missing.
fn every_answer() -> Vec<Answer> {
    let metrics = metrics();
    let briefing = briefing();
    let profile = risk_profile();
    let forecast = prediction();

    let full = Evidence {
        symbol: "AAPL".to_string(),
        display_name: "Apple".to_string(),
        metrics: Some(&metrics),
        news: Some(&briefing),
        risk: Some(&profile),
        prediction: Some(&forecast),
        observations: 300,
        timeframe: "d1".to_string(),
    };
    let empty = Evidence {
        symbol: "AAPL".to_string(),
        display_name: "Apple".to_string(),
        observations: 0,
        timeframe: "d1".to_string(),
        ..Default::default()
    };

    let mut answers = Vec::new();
    for question in questions() {
        for language in [Language::English, Language::Japanese] {
            answers.push(ask(question, &full, language));
            answers.push(ask(question, &empty, language));
        }
    }
    answers
}

/// Everything an answer renders, as one string.
fn text_of(answer: &Answer) -> String {
    let mut text = format!("{} {}", answer.summary, answer.disclaimer);
    for section in &answer.sections {
        text.push(' ');
        text.push_str(&section.heading);
        for point in &section.points {
            text.push(' ');
            text.push_str(point);
        }
    }
    text
}

#[test]
fn no_answer_ever_instructs_anyone_to_trade() {
    for answer in every_answer() {
        let text = text_of(&answer);
        let lowered = text.to_lowercase();

        for phrase in FORBIDDEN_EN {
            assert!(
                !lowered.contains(phrase),
                "an answer for {:?} contained {phrase:?}:\n{text}",
                answer.intent
            );
        }
        for phrase in FORBIDDEN_JA {
            assert!(
                !text.contains(phrase),
                "an answer for {:?} contained {phrase:?}:\n{text}",
                answer.intent
            );
        }
    }
}

#[test]
fn every_answer_carries_its_disclaimer() {
    // A page of figures about one company reads as a suggestion unless it
    // says otherwise, in the place it is read.
    for answer in every_answer() {
        assert!(
            !answer.disclaimer.trim().is_empty(),
            "{:?} had no disclaimer",
            answer.intent
        );
    }
}

#[test]
fn a_request_for_advice_declines_and_then_helps() {
    // Declining alone would be useless. The answer says what it will not do
    // once, then supplies what the question was actually reaching for.
    let metrics = metrics();
    let profile = risk_profile();
    let forecast = prediction();
    let evidence = Evidence {
        symbol: "AAPL".to_string(),
        display_name: "Apple".to_string(),
        metrics: Some(&metrics),
        risk: Some(&profile),
        prediction: Some(&forecast),
        observations: 300,
        timeframe: "d1".to_string(),
        ..Default::default()
    };

    let answer = ask("should I buy AAPL", &evidence, Language::English);
    assert_eq!(answer.intent, Intent::TradingAdvice);
    assert!(!answer.sections.is_empty());

    let text = text_of(&answer);
    // The probabilities and the risk figures are both offered.
    assert!(text.contains("42%") || text.contains("25%"), "{text}");
    assert!(text.contains("31.0%"), "{text}");
}

#[test]
fn a_missing_input_is_stated_rather_than_faked() {
    // Answering a news question with silence, or with figures from somewhere
    // else, is worse than saying the feed did not load.
    let evidence = Evidence {
        symbol: "AAPL".to_string(),
        display_name: "Apple".to_string(),
        timeframe: "d1".to_string(),
        ..Default::default()
    };

    let answer = ask("summarise the news", &evidence, Language::English);
    assert_eq!(answer.intent, Intent::News);
    let text = text_of(&answer);
    assert!(text.contains("could not be loaded"), "{text}");
}

#[test]
fn an_answer_names_what_it_was_computed_from() {
    let metrics = metrics();
    let evidence = Evidence {
        symbol: "AAPL".to_string(),
        display_name: "Apple".to_string(),
        metrics: Some(&metrics),
        observations: 300,
        timeframe: "d1".to_string(),
        ..Default::default()
    };

    let answer = ask("how has this moved", &evidence, Language::English);
    assert!(!answer.sources.is_empty());
}

#[test]
fn a_thin_news_sample_is_labelled_as_thin() {
    // A sentiment score from two headlines and one from four hundred render
    // identically; only saying so distinguishes them.
    let mut thin = briefing();
    thin.signal.headline_count = 2;
    let evidence = Evidence {
        symbol: "AAPL".to_string(),
        display_name: "Apple".to_string(),
        news: Some(&thin),
        timeframe: "d1".to_string(),
        ..Default::default()
    };

    let text = text_of(&ask("news", &evidence, Language::English));
    assert!(text.contains("very few headlines"), "{text}");
}

#[test]
fn the_forecast_answer_leads_with_the_interval_not_the_point() {
    let forecast = prediction();
    let evidence = Evidence {
        symbol: "AAPL".to_string(),
        display_name: "Apple".to_string(),
        prediction: Some(&forecast),
        timeframe: "d1".to_string(),
        ..Default::default()
    };

    let text = text_of(&ask("what is the forecast", &evidence, Language::English));
    assert!(text.contains("90% interval"), "{text}");
    assert!(text.contains("The interval is the forecast"), "{text}");
}
