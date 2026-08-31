//! A research assistant that answers from the platform's own figures.
//!
//! It routes a question to an intent, gathers whatever evidence the caller
//! could fetch, and renders that evidence as an answer. It does not generate
//! claims about markets, and it does not tell anyone to trade — see
//! [`answer`] for why the second of those is enforced by a test rather than
//! left to care.

pub mod answer;
pub mod intent;

pub use answer::{compose, Answer, AnswerSection, Evidence, Language};
pub use intent::{classify, Intent};

/// Classify a question and answer it in one call.
pub fn ask(question: &str, evidence: &Evidence<'_>, language: Language) -> Answer {
    compose(classify(question), evidence, language)
}
