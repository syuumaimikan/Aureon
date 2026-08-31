//! Composing an answer out of figures the platform already computed.
//!
//! Nothing here generates a claim. Every sentence is a rendering of a number
//! that came from somewhere else — the indicator library, the news pipeline,
//! the risk engine — and every one carries that number so a reader can check
//! it rather than take it.
//!
//! # The one thing this must never do
//!
//! Tell someone to trade. The assistant summarises, compares, and explains
//! uncertainty; the decision is the user's. That is not a stylistic
//! preference — it is the line between a research tool and unlicensed
//! investment advice, and it is enforced by a test that runs every phrase
//! this module can produce past a list of imperatives.

use serde::{Deserialize, Serialize};

use aureon_core::{decimal_to_f64, AiPrediction};
use aureon_news::SymbolNewsBriefing;
use aureon_risk::var::RiskProfile;
use aureon_screener::InstrumentMetrics;

use crate::intent::Intent;

/// Which language an answer is written in.
///
/// Only the two the rest of the platform writes content in. A third would
/// need its own phrasing reviewed, not a machine translation of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    English,
    Japanese,
}

impl Language {
    pub fn parse(value: &str) -> Self {
        if value.trim().to_lowercase().starts_with("ja") {
            Self::Japanese
        } else {
            Self::English
        }
    }

    fn pick(&self, english: &str, japanese: &str) -> String {
        match self {
            Self::English => english.to_string(),
            Self::Japanese => japanese.to_string(),
        }
    }
}

/// One block of an answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnswerSection {
    pub heading: String,
    /// Each point states a figure and where it came from.
    pub points: Vec<String>,
}

/// A complete answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub intent: Intent,
    /// One line stating what was answered.
    pub summary: String,
    pub sections: Vec<AnswerSection>,
    /// What the answer was computed from, named so a reader can go and look.
    pub sources: Vec<String>,
    /// Restated on every answer. A paragraph of figures about one company
    /// reads as a suggestion unless it says otherwise, in the same place it
    /// is read.
    pub disclaimer: String,
}

/// Everything an answer might draw on.
///
/// All optional: the assistant answers with what it has and says what is
/// missing, rather than failing because one panel's data did not load.
#[derive(Debug, Clone, Default)]
pub struct Evidence<'a> {
    pub symbol: String,
    pub display_name: String,
    pub metrics: Option<&'a InstrumentMetrics>,
    pub news: Option<&'a SymbolNewsBriefing>,
    pub risk: Option<&'a RiskProfile>,
    pub prediction: Option<&'a AiPrediction>,
    /// How many bars the figures were measured over.
    pub observations: usize,
    pub timeframe: String,
}

fn percent(value: f64) -> String {
    format!("{:+.2}%", value * 100.0)
}

fn plain_percent(value: f64) -> String {
    format!("{:.1}%", value * 100.0)
}

/// The line that appears on every answer.
fn disclaimer(language: Language) -> String {
    language.pick(
        "This is analysis of past and current data, not advice. It does not \
         predict what will happen, and any decision is yours.",
        "これは過去および現在のデータの分析であり、助言ではありません。将来の値動きを\
         保証するものではなく、投資判断はご自身の責任で行ってください。",
    )
}

/// Build the answer for a classified question.
pub fn compose(intent: Intent, evidence: &Evidence<'_>, language: Language) -> Answer {
    let (summary, sections, sources) = match intent {
        Intent::PriceAction => price_action(evidence, language),
        Intent::News => news(evidence, language),
        Intent::Risk => risk(evidence, language),
        Intent::Forecast => forecast(evidence, language),
        Intent::Portfolio => portfolio(evidence, language),
        Intent::TradingAdvice => trading_advice(evidence, language),
        Intent::Unknown => unknown(language),
    };

    Answer {
        intent,
        summary,
        sections,
        sources,
        disclaimer: disclaimer(language),
    }
}

/// What is said when the figures a section needs are not there.
fn missing(language: Language, what: &str, what_ja: &str) -> AnswerSection {
    AnswerSection {
        heading: language.pick("Not available", "データなし"),
        points: vec![language.pick(
            &format!("{what} could not be loaded, so it is not covered here."),
            &format!("{what_ja}を取得できなかったため、この回答には含まれていません。"),
        )],
    }
}

fn price_action(
    evidence: &Evidence<'_>,
    language: Language,
) -> (String, Vec<AnswerSection>, Vec<String>) {
    let summary = language.pick(
        &format!(
            "How {} has moved over the last {} {} bars.",
            evidence.display_name, evidence.observations, evidence.timeframe
        ),
        &format!(
            "{}の直近{}本（{}）の値動きです。",
            evidence.display_name, evidence.observations, evidence.timeframe
        ),
    );

    let Some(metrics) = evidence.metrics else {
        return (
            summary,
            vec![missing(language, "Price history", "価格履歴")],
            Vec::new(),
        );
    };

    let mut points = Vec::new();
    if let Some(change) = metrics.change_20 {
        points.push(language.pick(
            &format!(
                "Over the last 20 bars the close changed {}.",
                percent(change)
            ),
            &format!("直近20本で終値は{}変化しました。", percent(change)),
        ));
    }
    if let Some(change) = metrics.change_5 {
        points.push(language.pick(
            &format!("Over the last 5 bars, {}.", percent(change)),
            &format!("直近5本では{}です。", percent(change)),
        ));
    }
    if let Some(distance) = metrics.sma_distance {
        points.push(language.pick(
            &format!(
                "The price sits {} from its 25-bar average.",
                percent(distance)
            ),
            &format!(
                "価格は25本移動平均から{}の位置にあります。",
                percent(distance)
            ),
        ));
    }
    if let Some(rsi) = metrics.rsi {
        // The reading, and what the reading is — not what to do about it.
        points.push(language.pick(
            &format!("RSI(14) reads {rsi:.1} on a 0–100 scale."),
            &format!("RSI(14)は0〜100のうち{rsi:.1}です。"),
        ));
    }
    if let Some(strength) = metrics.adx {
        points.push(language.pick(
            &format!(
                "ADX(14) is {strength:.1}, which measures how strongly the price \
                 has been trending in either direction."
            ),
            &format!("ADX(14)は{strength:.1}で、方向を問わずトレンドの強さを示します。"),
        ));
    }
    if let Some(relative) = metrics.relative_volume {
        points.push(language.pick(
            &format!("The most recent bar traded {relative:.2}x its 20-bar average volume."),
            &format!("直近の出来高は20本平均の{relative:.2}倍です。"),
        ));
    }
    if let Some(drawdown) = metrics.drawdown {
        points.push(language.pick(
            &format!(
                "The price is {} below the highest close in this window.",
                plain_percent(drawdown.abs())
            ),
            &format!(
                "この期間の最高終値からは{}下にあります。",
                plain_percent(drawdown.abs())
            ),
        ));
    }

    let sections = vec![AnswerSection {
        heading: language.pick("Price action", "値動き"),
        points,
    }];
    (
        summary,
        sections,
        vec![language.pick("Market data and indicators", "市場データ・テクニカル指標")],
    )
}

fn news(evidence: &Evidence<'_>, language: Language) -> (String, Vec<AnswerSection>, Vec<String>) {
    let summary = language.pick(
        &format!("Recent coverage of {}.", evidence.display_name),
        &format!("{}に関する直近の報道です。", evidence.display_name),
    );

    let Some(briefing) = evidence.news else {
        return (
            summary,
            vec![missing(language, "News", "ニュース")],
            Vec::new(),
        );
    };

    let signal = &briefing.signal;
    let mut overview = vec![
        language.pick(
            &format!(
                "{} headlines and {} social posts were read.",
                signal.headline_count, signal.social_post_count
            ),
            &format!(
                "見出し{}件、SNS投稿{}件を読み取りました。",
                signal.headline_count, signal.social_post_count
            ),
        ),
        language.pick(
            &format!(
                "Blended sentiment is {:+.2} on a -1 to +1 scale, with confidence {:.2}.",
                signal.bias, signal.confidence
            ),
            &format!(
                "総合センチメントは-1〜+1のうち{:+.2}、確からしさは{:.2}です。",
                signal.bias, signal.confidence
            ),
        ),
    ];
    // Named explicitly, because a sentiment score computed from four
    // headlines and one from four hundred look identical once rendered.
    if signal.headline_count < 3 {
        overview.push(language.pick(
            "That rests on very few headlines, so it is a weak reading.",
            "これは非常に少数の見出しに基づく弱い数値です。",
        ));
    }

    let mut sections = vec![AnswerSection {
        heading: language.pick("Coverage", "報道状況"),
        points: overview,
    }];

    let headlines: Vec<String> = briefing
        .items
        .iter()
        .take(5)
        .map(|item| {
            format!(
                "{} — {} ({:+.2})",
                item.headline, item.source, item.sentiment_score
            )
        })
        .collect();

    if !headlines.is_empty() {
        sections.push(AnswerSection {
            heading: language.pick("Headlines", "主な見出し"),
            points: headlines,
        });
    }

    (
        summary,
        sections,
        vec![language.pick(
            "Headline feeds and permitted social sources, scored with an explicit lexicon",
            "ニュースフィードおよび利用が許可されたSNSソース（明示的な辞書で採点）",
        )],
    )
}

fn risk(evidence: &Evidence<'_>, language: Language) -> (String, Vec<AnswerSection>, Vec<String>) {
    let summary = language.pick(
        &format!("Measured risk figures for {}.", evidence.display_name),
        &format!("{}のリスク指標です。", evidence.display_name),
    );

    let Some(profile) = evidence.risk else {
        return (
            summary,
            vec![missing(language, "Risk figures", "リスク指標")],
            Vec::new(),
        );
    };

    let mut points = vec![
        language.pick(
            &format!(
                "Annualised volatility is {}.",
                plain_percent(profile.volatility)
            ),
            &format!(
                "年率ボラティリティは{}です。",
                plain_percent(profile.volatility)
            ),
        ),
        language.pick(
            &format!(
                "The deepest peak-to-trough fall in this sample was {}.",
                plain_percent(profile.max_drawdown)
            ),
            &format!(
                "この期間の最大ドローダウンは{}でした。",
                plain_percent(profile.max_drawdown)
            ),
        ),
    ];

    for estimate in profile.estimates.iter().take(3) {
        points.push(language.pick(
            &format!(
                "{:?}: value at risk {} and conditional value at risk {} at {:.0}% confidence.",
                estimate.method,
                plain_percent(estimate.var.abs()),
                plain_percent(estimate.cvar.abs()),
                estimate.confidence * 100.0
            ),
            &format!(
                "{:?}：信頼水準{:.0}%でVaR {}、CVaR {}。",
                estimate.method,
                estimate.confidence * 100.0,
                plain_percent(estimate.var.abs()),
                plain_percent(estimate.cvar.abs()),
            ),
        ));
    }

    // The limitation is part of the answer, not a footnote to it.
    points.push(language.pick(
        "Every figure above describes what already happened. A period quieter \
         than the sample will overstate them and a more violent one will \
         understate them.",
        "これらはすべて過去に起きたことの記述です。今後がこの期間より穏やかであれば\
         過大に、荒れていれば過小になります。",
    ));

    if profile.thin_sample {
        points.push(language.pick(
            "The sample is small, so these are rough.",
            "サンプル数が少ないため、いずれも粗い推定です。",
        ));
    }

    (
        summary,
        vec![AnswerSection {
            heading: language.pick("Risk", "リスク"),
            points,
        }],
        vec![language.pick("Historical returns", "過去のリターン")],
    )
}

fn forecast(
    evidence: &Evidence<'_>,
    language: Language,
) -> (String, Vec<AnswerSection>, Vec<String>) {
    let summary = language.pick(
        &format!(
            "What the models currently project for {}.",
            evidence.display_name
        ),
        &format!("{}に対する現在のモデル出力です。", evidence.display_name),
    );

    let Some(prediction) = evidence.prediction else {
        return (
            summary,
            vec![missing(language, "A forecast", "予測")],
            Vec::new(),
        );
    };

    let probabilities = &prediction.probabilities;
    let interval = &prediction.interval;
    let points = vec![
        language.pick(
            &format!(
                "Direction probabilities: {:.0}% up, {:.0}% flat, {:.0}% down.",
                probabilities.bullish * 100.0,
                probabilities.neutral * 100.0,
                probabilities.bearish * 100.0
            ),
            &format!(
                "方向性の確率：上昇{:.0}%、横ばい{:.0}%、下落{:.0}%。",
                probabilities.bullish * 100.0,
                probabilities.neutral * 100.0,
                probabilities.bearish * 100.0
            ),
        ),
        language.pick(
            &format!(
                "Expected return over the horizon is {}, with a {:.0}% interval from {} to {}.",
                percent(decimal_to_f64(&prediction.expected_return)),
                interval.confidence_level * 100.0,
                percent(decimal_to_f64(&interval.lower_bound)),
                percent(decimal_to_f64(&interval.upper_bound))
            ),
            &format!(
                "期待リターンは{}、{:.0}%区間は{}〜{}です。",
                percent(decimal_to_f64(&prediction.expected_return)),
                interval.confidence_level * 100.0,
                percent(decimal_to_f64(&interval.lower_bound)),
                percent(decimal_to_f64(&interval.upper_bound))
            ),
        ),
        language.pick(
            &format!(
                "Confidence {:.2}, from model {}.",
                prediction.confidence_score, prediction.model_version
            ),
            &format!(
                "確信度は{:.2}、モデルは{}です。",
                prediction.confidence_score, prediction.model_version
            ),
        ),
        // The interval is the answer, not decoration on it.
        language.pick(
            "The interval is the forecast. The single expected figure is one \
             point inside a range the model considers plausible, and the range \
             is wide because the future is.",
            "この区間こそが予測です。期待値はモデルが妥当と考える範囲の中の一点に\
             すぎず、範囲が広いのは将来が不確実だからです。",
        ),
    ];

    (
        summary,
        vec![AnswerSection {
            heading: language.pick("Model outlook", "モデルの見通し"),
            points,
        }],
        vec![language.pick(
            "The model ensemble and its measured track record",
            "モデルアンサンブルおよびその実績記録",
        )],
    )
}

fn portfolio(
    evidence: &Evidence<'_>,
    language: Language,
) -> (String, Vec<AnswerSection>, Vec<String>) {
    // Deliberately about the instrument in front of the user rather than
    // their whole book: this crate is handed one instrument's evidence, and
    // inventing portfolio-wide figures it was not given would be making them
    // up. The answer says which question it is actually answering.
    let summary = language.pick(
        "What this instrument would contribute to a position.",
        "この銘柄を保有した場合に寄与する要素です。",
    );

    let mut points = vec![language.pick(
        "This answer covers the instrument on screen. For figures across your \
         whole book, open the portfolio panel, which reads your recorded \
         holdings.",
        "この回答は表示中の銘柄についてのものです。保有資産全体の数値は、記録された\
         保有内容を参照するポートフォリオ画面をご覧ください。",
    )];

    if let Some(profile) = evidence.risk {
        points.push(language.pick(
            &format!(
                "Its annualised volatility is {}, and its worst fall in this \
                 sample was {}.",
                plain_percent(profile.volatility),
                plain_percent(profile.max_drawdown)
            ),
            &format!(
                "年率ボラティリティは{}、この期間の最大下落率は{}です。",
                plain_percent(profile.volatility),
                plain_percent(profile.max_drawdown)
            ),
        ));
    }

    if let Some(metrics) = evidence.metrics {
        if let Some(volatility) = metrics.volatility {
            points.push(language.pick(
                &format!(
                    "A position sized without accounting for {} annualised \
                     volatility will move the book more than its weight suggests.",
                    plain_percent(volatility)
                ),
                &format!(
                    "年率{}の変動を考慮せずに数量を決めると、比率以上に資産全体が\
                     動くことになります。",
                    plain_percent(volatility)
                ),
            ));
        }
    }

    (
        summary,
        vec![AnswerSection {
            heading: language.pick("Contribution to a book", "資産全体への影響"),
            points,
        }],
        vec![language.pick("Historical returns", "過去のリターン")],
    )
}

fn trading_advice(
    evidence: &Evidence<'_>,
    language: Language,
) -> (String, Vec<AnswerSection>, Vec<String>) {
    // The refusal is one sentence and is not repeated. Everything after it is
    // the material the question was really reaching for, so the answer is
    // useful rather than merely declining.
    let summary = language.pick(
        "Aureon does not answer whether to buy or sell. Here is what it can \
         show you instead.",
        "売買すべきかどうかにはお答えできません。代わりに参照できる情報を示します。",
    );

    let mut points = vec![language.pick(
        "The platform reports measurements and probabilities; the decision is \
         yours to make.",
        "本システムは測定値と確率を提示するもので、判断はご自身で行っていただきます。",
    )];

    if let Some(prediction) = evidence.prediction {
        points.push(language.pick(
            &format!(
                "The current model output gives {:.0}% up against {:.0}% down, at \
                 confidence {:.2} — which is a probability, not an expectation \
                 that either will happen.",
                prediction.probabilities.bullish * 100.0,
                prediction.probabilities.bearish * 100.0,
                prediction.confidence_score
            ),
            &format!(
                "現在のモデル出力は上昇{:.0}%対下落{:.0}%、確信度{:.2}です。これは\
                 確率であり、どちらかが起きるという予告ではありません。",
                prediction.probabilities.bullish * 100.0,
                prediction.probabilities.bearish * 100.0,
                prediction.confidence_score
            ),
        ));
    }

    if let Some(profile) = evidence.risk {
        points.push(language.pick(
            &format!(
                "Its annualised volatility is {} and its deepest fall in the \
                 sample was {}.",
                plain_percent(profile.volatility),
                plain_percent(profile.max_drawdown)
            ),
            &format!(
                "年率ボラティリティは{}、この期間の最大下落率は{}です。",
                plain_percent(profile.volatility),
                plain_percent(profile.max_drawdown)
            ),
        ));
    }

    points.push(language.pick(
        "You can also compare scenarios in the backtest panel and rehearse a \
         position with simulated money before committing real money.",
        "バックテスト画面でシナリオを比較したり、仮想資金で建玉を試したりすることも\
         できます。",
    ));

    (
        summary,
        vec![AnswerSection {
            heading: language.pick("What is available", "参照できる情報"),
            points,
        }],
        vec![language.pick(
            "The model ensemble and the risk engine",
            "モデルアンサンブルおよびリスクエンジン",
        )],
    )
}

fn unknown(language: Language) -> (String, Vec<AnswerSection>, Vec<String>) {
    (
        language.pick(
            "That question was not understood.",
            "ご質問を判別できませんでした。",
        ),
        vec![AnswerSection {
            heading: language.pick("What can be asked", "質問できる内容"),
            points: vec![
                language.pick(
                    "How has this moved recently?",
                    "この銘柄は最近どう動いていますか？",
                ),
                language.pick(
                    "Summarise the news for this symbol.",
                    "この銘柄のニュースを要約して。",
                ),
                language.pick("What are the risk figures?", "リスク指標を教えて。"),
                language.pick(
                    "What does the model project?",
                    "モデルの予測はどうなっていますか？",
                ),
            ],
        }],
        Vec::new(),
    )
}
