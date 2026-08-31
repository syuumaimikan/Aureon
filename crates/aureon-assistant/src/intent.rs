//! Working out what a question is asking for.
//!
//! Keyword routing, in English and Japanese, rather than a language model.
//! Two reasons, and the second is the important one.
//!
//! The first is that there is no model to call: the rest of Aureon scores
//! sentiment with an explicit lexicon precisely so every number traces back to
//! the words that produced it, and an assistant that quietly needed an API key
//! would be a different product.
//!
//! The second is that the assistant's job is to *fetch and arrange* the
//! platform's own figures, not to generate prose about markets. Classifying
//! "what has the news been" as a news question is the whole of the language
//! problem here. Everything after it is data the system already computed, and
//! a wrong answer is a wrong number rather than a plausible sentence.

use serde::{Deserialize, Serialize};

/// What kind of answer a question is asking for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Intent {
    /// How the price has behaved.
    PriceAction,
    /// What the headlines and social feeds have been saying.
    News,
    /// Volatility, drawdown, VaR.
    Risk,
    /// What the models currently project.
    Forecast,
    /// Position sizing, exposure, what the book looks like.
    Portfolio,
    /// A direct request for a trading instruction.
    ///
    /// Routed as its own intent rather than being lumped in with `Unknown`,
    /// because it needs a specific answer: what the platform can show instead,
    /// and why it will not answer the question as asked.
    TradingAdvice,
    /// Nothing recognisable. Answered with what *can* be asked.
    Unknown,
}

impl Intent {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::PriceAction => "price_action",
            Self::News => "news",
            Self::Risk => "risk",
            Self::Forecast => "forecast",
            Self::Portfolio => "portfolio",
            Self::TradingAdvice => "trading_advice",
            Self::Unknown => "unknown",
        }
    }
}

/// Words that route to each intent, English and Japanese together.
///
/// Japanese is not tokenised — the phrases are matched as substrings, which is
/// what works without a morphological analyser and is entirely adequate for
/// routing. "リスク" appears in a question about risk and essentially nowhere
/// else.
const ADVICE_WORDS: &[&str] = &[
    "should i buy",
    "should i sell",
    "should i short",
    "worth buying",
    "worth selling",
    "good buy",
    "buy or sell",
    "tell me what to buy",
    "what should i trade",
    "買うべき",
    "売るべき",
    "買った方がいい",
    "売った方がいい",
    "買いですか",
    "売りですか",
    "儲かりますか",
    "おすすめ銘柄",
];

const NEWS_WORDS: &[&str] = &[
    "news",
    "headline",
    "article",
    "announcement",
    "sentiment",
    "social",
    "reddit",
    "press",
    "ニュース",
    "報道",
    "記事",
    "見出し",
    "話題",
    "センチメント",
];

const RISK_WORDS: &[&str] = &[
    "risk",
    "volatility",
    "drawdown",
    "var",
    "value at risk",
    "downside",
    "how safe",
    "exposure",
    "リスク",
    "ボラティリティ",
    "変動",
    "下落",
    "ドローダウン",
    "危険",
];

const FORECAST_WORDS: &[&str] = &[
    "forecast",
    "predict",
    "prediction",
    "outlook",
    "projection",
    "expect",
    "scenario",
    "model",
    "予測",
    "見通し",
    "予想",
    "シナリオ",
    "モデル",
];

const PRICE_WORDS: &[&str] = &[
    "price",
    "move",
    "moved",
    "performance",
    "trend",
    "chart",
    "return",
    "gain",
    "loss",
    "rally",
    "fall",
    "fell",
    "rose",
    "momentum",
    "last three months",
    "recent",
    "値動き",
    "株価",
    "騰落",
    "パフォーマンス",
    "トレンド",
    "推移",
    "直近",
];

const PORTFOLIO_WORDS: &[&str] = &[
    "portfolio",
    "position",
    "holding",
    "my book",
    "allocation",
    "exposure to",
    "ポートフォリオ",
    "保有",
    "建玉",
    "資産配分",
];

/// Route a question to an intent.
///
/// Order matters. A request for advice is checked first, because "should I
/// buy this given the news" contains news words and must not be answered as
/// a news question — the part that needs handling is the "should I buy".
pub fn classify(question: &str) -> Intent {
    let text = question.trim().to_lowercase();
    if text.is_empty() {
        return Intent::Unknown;
    }

    let contains_any = |words: &[&str]| words.iter().any(|word| text.contains(word));

    if contains_any(ADVICE_WORDS) {
        return Intent::TradingAdvice;
    }
    // Portfolio before risk: "what are my portfolio's risk factors" is a
    // question about the book, and answering it with an instrument's
    // volatility would answer a question nobody asked.
    if contains_any(PORTFOLIO_WORDS) {
        return Intent::Portfolio;
    }
    if contains_any(RISK_WORDS) {
        return Intent::Risk;
    }
    if contains_any(NEWS_WORDS) {
        return Intent::News;
    }
    if contains_any(FORECAST_WORDS) {
        return Intent::Forecast;
    }
    if contains_any(PRICE_WORDS) {
        return Intent::PriceAction;
    }

    Intent::Unknown
}

#[cfg(test)]
mod tests {
    use super::{classify, Intent};

    #[test]
    fn the_examples_from_the_specification_route_correctly() {
        assert_eq!(
            classify("summarise the recent news for this stock"),
            Intent::News
        );
        assert_eq!(
            classify("analyse the price action over the past three months"),
            Intent::PriceAction
        );
        assert_eq!(
            classify("what are my portfolio's risk factors"),
            Intent::Portfolio
        );
    }

    #[test]
    fn japanese_questions_route_the_same_way() {
        assert_eq!(classify("この銘柄の最近のニュースを要約して"), Intent::News);
        assert_eq!(classify("過去3か月の値動きを分析して"), Intent::PriceAction);
        assert_eq!(
            classify("ポートフォリオのリスク要因を教えて"),
            Intent::Portfolio
        );
        assert_eq!(classify("この銘柄のリスクは？"), Intent::Risk);
    }

    #[test]
    fn a_request_for_an_instruction_is_recognised_as_one() {
        // It gets its own intent so it can be answered specifically, rather
        // than being answered as whatever else the sentence happens to
        // mention.
        for question in [
            "should I buy AAPL",
            "is this a good buy",
            "should I sell my position",
            "この株は買うべきですか",
            "今売った方がいいですか",
        ] {
            assert_eq!(classify(question), Intent::TradingAdvice, "{question}");
        }
    }

    #[test]
    fn advice_wins_over_the_topic_it_is_wrapped_in() {
        // "Should I buy given the news" contains news words. Answering it as
        // a news question would silently drop the part that needs handling.
        assert_eq!(
            classify("given the news, should I buy this?"),
            Intent::TradingAdvice
        );
        assert_eq!(
            classify("should I buy based on the risk and the forecast?"),
            Intent::TradingAdvice
        );
    }

    #[test]
    fn a_portfolio_risk_question_is_about_the_portfolio() {
        // Both words are present; answering with one instrument's volatility
        // would answer a question nobody asked.
        assert_eq!(
            classify("what is the risk in my portfolio"),
            Intent::Portfolio
        );
    }

    #[test]
    fn an_unrecognised_question_says_so_rather_than_guessing() {
        // Guessing produces a confident answer to the wrong question, which
        // is worse than admitting the routing failed.
        assert_eq!(classify("what is the capital of France"), Intent::Unknown);
        assert_eq!(classify(""), Intent::Unknown);
        assert_eq!(classify("   "), Intent::Unknown);
    }

    #[test]
    fn classification_ignores_case_and_surrounding_whitespace() {
        assert_eq!(classify("  NEWS  "), Intent::News);
        assert_eq!(classify("Volatility?"), Intent::Risk);
    }

    #[test]
    fn every_intent_has_a_stable_wire_name() {
        for intent in [
            Intent::PriceAction,
            Intent::News,
            Intent::Risk,
            Intent::Forecast,
            Intent::Portfolio,
            Intent::TradingAdvice,
            Intent::Unknown,
        ] {
            assert!(!intent.as_str().is_empty());
        }
    }
}
