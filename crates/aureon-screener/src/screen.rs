//! Filtering a universe by explicit criteria.

use serde::{Deserialize, Serialize};

use crate::metrics::{InstrumentMetrics, MetricField};

/// How a criterion compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Comparison {
    GreaterThan,
    GreaterOrEqual,
    LessThan,
    LessOrEqual,
}

impl Comparison {
    fn holds(&self, value: f64, threshold: f64) -> bool {
        match self {
            Self::GreaterThan => value > threshold,
            Self::GreaterOrEqual => value >= threshold,
            Self::LessThan => value < threshold,
            Self::LessOrEqual => value <= threshold,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::GreaterThan => ">",
            Self::GreaterOrEqual => ">=",
            Self::LessThan => "<",
            Self::LessOrEqual => "<=",
        }
    }
}

impl std::str::FromStr for Comparison {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim() {
            ">" | "gt" => Ok(Self::GreaterThan),
            ">=" | "gte" => Ok(Self::GreaterOrEqual),
            "<" | "lt" => Ok(Self::LessThan),
            "<=" | "lte" => Ok(Self::LessOrEqual),
            other => Err(format!("'{other}' is not a comparison")),
        }
    }
}

/// One condition an instrument has to satisfy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Criterion {
    pub field: MetricField,
    pub comparison: Comparison,
    pub value: f64,
}

impl Criterion {
    /// Whether this criterion holds.
    ///
    /// A metric the instrument does not have fails the criterion rather than
    /// passing it. "RSI below 30" cannot be true of something whose RSI is
    /// unknown, and treating a missing value as passing would fill an
    /// oversold screen with instruments that have no RSI at all.
    pub fn holds(&self, metrics: &InstrumentMetrics) -> bool {
        match self.field.of(metrics) {
            Some(value) if value.is_finite() => self.comparison.holds(value, self.value),
            _ => false,
        }
    }

    /// A readable rendering: `rsi < 30`.
    pub fn describe(&self) -> String {
        format!(
            "{} {} {}",
            self.field.as_str(),
            self.comparison.as_str(),
            self.value
        )
    }
}

/// A whole screen.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScreenRequest {
    /// Every criterion has to hold. There is no OR: a screener whose results
    /// might satisfy any one of five conditions is not a filter, and the user
    /// can run two screens.
    pub criteria: Vec<Criterion>,
    /// Sort the survivors by this field, descending unless `ascending`.
    pub sort_by: Option<MetricField>,
    #[serde(default)]
    pub ascending: bool,
    /// Reject anything with less history than this, so a thin listing cannot
    /// win a screen on the strength of not having enough data to disqualify
    /// it.
    #[serde(default)]
    pub minimum_observations: usize,
}

/// Whether an instrument passes every criterion.
pub fn matches(request: &ScreenRequest, metrics: &InstrumentMetrics) -> bool {
    if metrics.observations < request.minimum_observations {
        return false;
    }
    request
        .criteria
        .iter()
        .all(|criterion| criterion.holds(metrics))
}

/// Sort matched rows, putting instruments missing the sort field last.
///
/// Last rather than first, and stably: a screen sorted by relative volume
/// should not open with a column of blanks, and two instruments that tie
/// should stay in the order the universe supplied them.
pub fn sort_rows<T>(
    request: &ScreenRequest,
    rows: &mut [T],
    metrics_of: impl Fn(&T) -> &InstrumentMetrics,
) {
    let Some(field) = request.sort_by else {
        return;
    };

    rows.sort_by(|left, right| {
        let left_value = field.of(metrics_of(left)).filter(|value| value.is_finite());
        let right_value = field
            .of(metrics_of(right))
            .filter(|value| value.is_finite());

        match (left_value, right_value) {
            (Some(left_value), Some(right_value)) => {
                let ordering = left_value
                    .partial_cmp(&right_value)
                    .unwrap_or(std::cmp::Ordering::Equal);
                if request.ascending {
                    ordering
                } else {
                    ordering.reverse()
                }
            }
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{matches, sort_rows, Comparison, Criterion, ScreenRequest};
    use crate::metrics::{compute_metrics, InstrumentMetrics, MetricField};
    use crate::test_support::ramp;

    fn metrics_for(bars: usize, step: f64) -> InstrumentMetrics {
        compute_metrics(&ramp(bars, 100.0, step), 252.0).unwrap()
    }

    #[test]
    fn a_criterion_holds_only_when_the_comparison_does() {
        let metrics = metrics_for(120, 1.0);
        let above = Criterion {
            field: MetricField::Rsi,
            comparison: Comparison::GreaterThan,
            value: 50.0,
        };
        let below = Criterion {
            field: MetricField::Rsi,
            comparison: Comparison::LessThan,
            value: 50.0,
        };
        assert!(above.holds(&metrics));
        assert!(!below.holds(&metrics));
    }

    #[test]
    fn a_missing_metric_fails_every_criterion_including_a_less_than() {
        // The trap: "RSI below 30" must not be satisfied by an instrument
        // whose RSI is unknown, or an oversold screen fills with new listings.
        let thin = metrics_for(10, 1.0);
        assert_eq!(thin.rsi, None);

        for comparison in [
            Comparison::LessThan,
            Comparison::LessOrEqual,
            Comparison::GreaterThan,
            Comparison::GreaterOrEqual,
        ] {
            let criterion = Criterion {
                field: MetricField::Rsi,
                comparison,
                value: 30.0,
            };
            assert!(
                !criterion.holds(&thin),
                "{comparison:?} passed on a missing metric"
            );
        }
    }

    #[test]
    fn every_criterion_has_to_hold() {
        let metrics = metrics_for(120, 1.0);
        let request = ScreenRequest {
            criteria: vec![
                Criterion {
                    field: MetricField::Rsi,
                    comparison: Comparison::GreaterThan,
                    value: 50.0,
                },
                // False: the series rises throughout.
                Criterion {
                    field: MetricField::Change20,
                    comparison: Comparison::LessThan,
                    value: 0.0,
                },
            ],
            ..Default::default()
        };
        assert!(!matches(&request, &metrics));
    }

    #[test]
    fn an_empty_screen_matches_everything_with_enough_history() {
        let request = ScreenRequest::default();
        assert!(matches(&request, &metrics_for(120, 1.0)));
    }

    #[test]
    fn a_thin_history_is_excluded_by_the_observation_floor() {
        let request = ScreenRequest {
            minimum_observations: 60,
            ..Default::default()
        };
        assert!(!matches(&request, &metrics_for(30, 1.0)));
        assert!(matches(&request, &metrics_for(120, 1.0)));
    }

    #[test]
    fn sorting_descends_by_default_and_ascends_on_request() {
        let mut rows = vec![metrics_for(120, 0.2), metrics_for(120, 2.0)];
        let mut request = ScreenRequest {
            sort_by: Some(MetricField::Change20),
            ..Default::default()
        };

        sort_rows(&request, &mut rows, |row| row);
        assert!(rows[0].change_20.unwrap() > rows[1].change_20.unwrap());

        request.ascending = true;
        sort_rows(&request, &mut rows, |row| row);
        assert!(rows[0].change_20.unwrap() < rows[1].change_20.unwrap());
    }

    #[test]
    fn rows_missing_the_sort_field_go_last_in_both_directions() {
        // A screen sorted by relative volume should not open with blanks.
        let mut rows = vec![metrics_for(10, 1.0), metrics_for(120, 1.0)];
        for ascending in [false, true] {
            let request = ScreenRequest {
                sort_by: Some(MetricField::Change20),
                ascending,
                ..Default::default()
            };
            sort_rows(&request, &mut rows, |row| row);
            assert!(
                rows[0].change_20.is_some(),
                "blanks first when ascending={ascending}"
            );
            assert!(rows[1].change_20.is_none());
        }
    }

    #[test]
    fn comparisons_round_trip_through_the_symbols_a_client_sends() {
        for comparison in [
            Comparison::GreaterThan,
            Comparison::GreaterOrEqual,
            Comparison::LessThan,
            Comparison::LessOrEqual,
        ] {
            assert_eq!(comparison.as_str().parse::<Comparison>(), Ok(comparison));
        }
        assert_eq!(">=".parse::<Comparison>(), Ok(Comparison::GreaterOrEqual));
        assert_eq!("lt".parse::<Comparison>(), Ok(Comparison::LessThan));
        assert!("~".parse::<Comparison>().is_err());
    }

    #[test]
    fn a_criterion_describes_itself_readably() {
        let criterion = Criterion {
            field: MetricField::Rsi,
            comparison: Comparison::LessThan,
            value: 30.0,
        };
        assert_eq!(criterion.describe(), "rsi < 30");
    }
}
