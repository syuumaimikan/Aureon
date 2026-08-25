//! The cost-basis engine, against worked examples.
//!
//! These are arithmetic tests with hand-computed expected values rather than
//! golden files, because the point is to pin down *the method* — if a future
//! change alters what 総平均法 means, a golden file would just be regenerated
//! and the change would go unnoticed.
//!
//! The scenarios are the ones that actually go wrong in crypto tax reports:
//! transfers between your own wallets, crypto-to-crypto swaps, fees paid in
//! crypto, staking income, and a year opened with a position carried over.

use std::collections::BTreeMap;

use aureon_tax::{
    Asset, Engine, Holding, Method, PriceSource, PriceTable, Transaction, TxKind, Venue,
};
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use rust_decimal_macros::dec;

fn at(text: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(text)
        .unwrap()
        .with_timezone(&Utc)
}

fn jpy() -> Asset {
    Asset::new("JPY")
}

/// A price table with the figures the scenarios below need.
fn prices() -> PriceTable {
    let mut table = PriceTable::new("test");
    let btc = Asset::new("BTC");
    let eth = Asset::new("ETH");
    let yen = jpy();

    // BTC in JPY across the year.
    table.insert(&btc, &yen, at("2026-01-15T00:00:00Z"), dec!(8000000));
    table.insert(&btc, &yen, at("2026-03-01T00:00:00Z"), dec!(9000000));
    table.insert(&btc, &yen, at("2026-06-01T00:00:00Z"), dec!(11000000));
    table.insert(&btc, &yen, at("2026-09-01T00:00:00Z"), dec!(12000000));
    table.insert(&btc, &yen, at("2026-12-01T00:00:00Z"), dec!(10000000));

    // ETH in JPY.
    table.insert(&eth, &yen, at("2026-03-01T00:00:00Z"), dec!(400000));
    table.insert(&eth, &yen, at("2026-06-01T00:00:00Z"), dec!(500000));
    table.insert(&eth, &yen, at("2026-09-01T00:00:00Z"), dec!(600000));

    table
}

fn buy(when: &str, asset: &str, amount: Decimal, cost: Decimal) -> Transaction {
    Transaction::new(
        at(when),
        TxKind::Buy,
        asset,
        amount,
        Venue::exchange("bitflyer"),
    )
    .with_quote("JPY", cost)
}

fn sell(when: &str, asset: &str, amount: Decimal, proceeds: Decimal) -> Transaction {
    Transaction::new(
        at(when),
        TxKind::Sell,
        asset,
        amount,
        Venue::exchange("bitflyer"),
    )
    .with_quote("JPY", proceeds)
}

fn run(method: Method, transactions: &[Transaction]) -> aureon_tax::Calculation {
    let table = prices();
    let engine = Engine::new(method, jpy(), &table);
    engine.run(transactions, &BTreeMap::new()).unwrap()
}

// -------------------------------------------------------------- the basics

#[test]
fn buying_alone_realises_nothing() {
    // An acquisition is not a taxable event. A report that showed a gain here
    // would be taxing someone for spending their own money.
    let result = run(
        Method::TotalAverage,
        &[buy("2026-03-01T00:00:00Z", "BTC", dec!(1), dec!(9000000))],
    );

    assert!(result.realized.is_empty());
    assert_eq!(result.total_gain(), Decimal::ZERO);
    assert_eq!(result.holdings["BTC"].quantity, dec!(1));
    assert_eq!(result.holdings["BTC"].cost, dec!(9000000));
}

#[test]
fn a_simple_buy_then_sell_realises_the_difference() {
    let result = run(
        Method::TotalAverage,
        &[
            buy("2026-03-01T00:00:00Z", "BTC", dec!(1), dec!(9000000)),
            sell("2026-06-01T00:00:00Z", "BTC", dec!(1), dec!(11000000)),
        ],
    );

    assert_eq!(result.total_gain(), dec!(2000000));
    assert_eq!(result.holdings["BTC"].quantity, Decimal::ZERO);
}

#[test]
fn selling_part_of_a_holding_realises_only_that_part() {
    let result = run(
        Method::TotalAverage,
        &[
            buy("2026-03-01T00:00:00Z", "BTC", dec!(1), dec!(9000000)),
            sell("2026-06-01T00:00:00Z", "BTC", dec!(0.25), dec!(2750000)),
        ],
    );

    // A quarter of a coin that cost 9,000,000/BTC sold for 2,750,000.
    assert_eq!(result.total_gain(), dec!(500000));
    assert_eq!(result.holdings["BTC"].quantity, dec!(0.75));
    assert_eq!(result.holdings["BTC"].cost, dec!(6750000));
}

#[test]
fn a_loss_is_reported_as_a_negative_gain() {
    let result = run(
        Method::TotalAverage,
        &[
            buy("2026-09-01T00:00:00Z", "BTC", dec!(1), dec!(12000000)),
            sell("2026-12-01T00:00:00Z", "BTC", dec!(1), dec!(10000000)),
        ],
    );
    assert_eq!(result.total_gain(), dec!(-2000000));
}

// ------------------------------------------------- the two Japanese methods

#[test]
fn total_average_pools_the_whole_year_before_any_disposal() {
    // 総平均法: two purchases at 8,000,000 and 12,000,000 pool to an average of
    // 10,000,000 — and the June sale uses that figure even though the second
    // purchase had not happened yet.
    let result = run(
        Method::TotalAverage,
        &[
            buy("2026-01-15T00:00:00Z", "BTC", dec!(1), dec!(8000000)),
            sell("2026-06-01T00:00:00Z", "BTC", dec!(1), dec!(11000000)),
            buy("2026-09-01T00:00:00Z", "BTC", dec!(1), dec!(12000000)),
        ],
    );

    assert_eq!(result.realized.len(), 1);
    assert_eq!(result.realized[0].unit_cost, dec!(10000000));
    assert_eq!(result.total_gain(), dec!(1000000));
}

#[test]
fn moving_average_uses_the_average_as_it_stood_at_the_disposal() {
    // 移動平均法: the same trades, but the June sale sees only the January
    // purchase, so its cost is 8,000,000 and the gain is larger.
    let result = run(
        Method::MovingAverage,
        &[
            buy("2026-01-15T00:00:00Z", "BTC", dec!(1), dec!(8000000)),
            sell("2026-06-01T00:00:00Z", "BTC", dec!(1), dec!(11000000)),
            buy("2026-09-01T00:00:00Z", "BTC", dec!(1), dec!(12000000)),
        ],
    );

    assert_eq!(result.realized[0].unit_cost, dec!(8000000));
    assert_eq!(result.total_gain(), dec!(3000000));
}

#[test]
fn the_two_methods_disagree_and_both_say_which_they_are() {
    // The difference is expected, not a bug — which is why every calculation
    // names its method. A figure without one cannot be checked.
    let transactions = [
        buy("2026-01-15T00:00:00Z", "BTC", dec!(1), dec!(8000000)),
        sell("2026-06-01T00:00:00Z", "BTC", dec!(1), dec!(11000000)),
        buy("2026-09-01T00:00:00Z", "BTC", dec!(1), dec!(12000000)),
    ];

    let pooled = run(Method::TotalAverage, &transactions);
    let running = run(Method::MovingAverage, &transactions);

    assert_ne!(pooled.total_gain(), running.total_gain());
    assert_eq!(pooled.method.japanese_name(), "総平均法");
    assert_eq!(running.method.japanese_name(), "移動平均法");
}

#[test]
fn moving_average_blends_two_purchases_before_a_later_sale() {
    let result = run(
        Method::MovingAverage,
        &[
            buy("2026-01-15T00:00:00Z", "BTC", dec!(1), dec!(8000000)),
            buy("2026-03-01T00:00:00Z", "BTC", dec!(1), dec!(9000000)),
            sell("2026-06-01T00:00:00Z", "BTC", dec!(1), dec!(11000000)),
        ],
    );

    // Two coins costing 17,000,000 average 8,500,000 each.
    assert_eq!(result.realized[0].unit_cost, dec!(8500000));
    assert_eq!(result.total_gain(), dec!(2500000));
    assert_eq!(result.holdings["BTC"].quantity, dec!(1));
    assert_eq!(result.holdings["BTC"].cost, dec!(8500000));
}

// ----------------------------------------------------- the classic mistakes

#[test]
fn moving_between_your_own_wallets_realises_nothing() {
    // This is the single most common way a crypto tax report invents an
    // enormous phantom gain: treating a withdrawal as a sale and the matching
    // deposit as a purchase.
    let result = run(
        Method::TotalAverage,
        &[
            buy("2026-03-01T00:00:00Z", "BTC", dec!(1), dec!(9000000)),
            Transaction::new(
                at("2026-06-01T00:00:00Z"),
                TxKind::Withdrawal,
                "BTC",
                dec!(1),
                Venue::exchange("bitflyer"),
            ),
            Transaction::new(
                at("2026-06-01T00:10:00Z"),
                TxKind::Deposit,
                "BTC",
                dec!(1),
                Venue::wallet("bitcoin", "bc1qexample"),
            ),
        ],
    );

    assert!(
        result.realized.is_empty(),
        "a transfer between your own wallets is not a disposal"
    );
    // The coin and its cost are still on the books.
    assert_eq!(result.holdings["BTC"].quantity, dec!(1));
    assert_eq!(result.holdings["BTC"].cost, dec!(9000000));
}

#[test]
fn a_crypto_to_crypto_swap_realises_the_gain_on_what_was_given_up() {
    // No fiat moved, but the BTC was disposed of. This is the event people are
    // most often surprised to owe tax on.
    let swap = Transaction::new(
        at("2026-06-01T00:00:00Z"),
        TxKind::Trade,
        "ETH", // received
        dec!(22),
        Venue::exchange("binance"),
    )
    .with_quote("BTC", dec!(1)); // given up

    let result = run(
        Method::TotalAverage,
        &[
            buy("2026-03-01T00:00:00Z", "BTC", dec!(1), dec!(9000000)),
            swap,
        ],
    );

    // One BTC worth 11,000,000 in June, costing 9,000,000.
    assert_eq!(result.realized.len(), 1);
    assert_eq!(result.realized[0].asset, Asset::new("BTC"));
    assert_eq!(result.total_gain(), dec!(2000000));

    // The ETH is acquired at the value of what was given up, not at its own
    // quoted price — otherwise a thin market's spread would invent a gain.
    assert_eq!(result.holdings["ETH"].quantity, dec!(22));
    assert_eq!(result.holdings["ETH"].cost, dec!(11000000));
    assert_eq!(result.holdings["BTC"].quantity, Decimal::ZERO);
}

#[test]
fn a_swap_then_a_sale_measures_against_the_swap_value() {
    let swap = Transaction::new(
        at("2026-06-01T00:00:00Z"),
        TxKind::Trade,
        "ETH",
        dec!(22),
        Venue::exchange("binance"),
    )
    .with_quote("BTC", dec!(1));

    let result = run(
        Method::MovingAverage,
        &[
            buy("2026-03-01T00:00:00Z", "BTC", dec!(1), dec!(9000000)),
            swap,
            sell("2026-09-01T00:00:00Z", "ETH", dec!(22), dec!(13200000)),
        ],
    );

    // BTC leg: 11,000,000 − 9,000,000 = 2,000,000.
    // ETH leg: 13,200,000 − 11,000,000 = 2,200,000.
    assert_eq!(result.total_gain(), dec!(4200000));
}

#[test]
fn a_fee_paid_in_crypto_is_itself_a_disposal() {
    // Spending crypto is spending crypto, whoever it goes to.
    let result = run(
        Method::MovingAverage,
        &[
            buy("2026-03-01T00:00:00Z", "ETH", dec!(10), dec!(4000000)),
            Transaction::new(
                at("2026-06-01T00:00:00Z"),
                TxKind::GasFee,
                "ETH",
                dec!(0.01),
                Venue::wallet("ethereum", "0xabc"),
            ),
        ],
    );

    assert_eq!(result.realized.len(), 1);
    // Nothing was received, so the whole basis of the gas is a loss.
    assert_eq!(result.realized[0].proceeds, Decimal::ZERO);
    assert_eq!(result.realized[0].gain, dec!(-4000));
    assert_eq!(result.holdings["ETH"].quantity, dec!(9.99));
}

#[test]
fn a_trading_fee_reduces_the_proceeds_rather_than_being_ignored() {
    let with_fee = Transaction::new(
        at("2026-06-01T00:00:00Z"),
        TxKind::Sell,
        "BTC",
        dec!(1),
        Venue::exchange("bitflyer"),
    )
    .with_quote("JPY", dec!(11000000))
    .with_fee("JPY", dec!(16500));

    let result = run(
        Method::MovingAverage,
        &[
            buy("2026-03-01T00:00:00Z", "BTC", dec!(1), dec!(9000000)),
            with_fee,
        ],
    );

    assert_eq!(result.realized[0].proceeds, dec!(10983500));
    assert_eq!(result.total_gain(), dec!(1983500));
}

// ------------------------------------------------------------------ income

#[test]
fn staking_income_is_recognised_at_its_value_on_receipt() {
    let reward = Transaction::new(
        at("2026-06-01T00:00:00Z"),
        TxKind::Staking,
        "ETH",
        dec!(0.5),
        Venue::exchange("kraken"),
    );

    let result = run(Method::MovingAverage, &[reward]);

    assert_eq!(result.income.len(), 1);
    assert_eq!(result.income[0].value, dec!(250000)); // 0.5 × 500,000
    assert_eq!(result.total_income(), dec!(250000));
    assert!(result.realized.is_empty(), "receiving is not disposing");
}

#[test]
fn income_is_not_taxed_a_second_time_when_it_is_sold() {
    // The value recognised on receipt becomes the cost basis, so selling at
    // the same price realises nothing.
    let reward = Transaction::new(
        at("2026-06-01T00:00:00Z"),
        TxKind::Staking,
        "ETH",
        dec!(1),
        Venue::exchange("kraken"),
    );

    let result = run(
        Method::MovingAverage,
        &[
            reward,
            sell("2026-06-01T00:00:00Z", "ETH", dec!(1), dec!(500000)),
        ],
    );

    assert_eq!(result.total_income(), dec!(500000));
    assert_eq!(result.total_gain(), Decimal::ZERO);
    // What a Japanese return calls 雑所得 is the two together.
    assert_eq!(result.taxable_total(), dec!(500000));
}

#[test]
fn income_that_appreciates_is_taxed_twice_in_the_right_way() {
    // Once as income at receipt, then on the gain since. Both are correct;
    // conflating them would either double-count or miss the appreciation.
    let reward = Transaction::new(
        at("2026-06-01T00:00:00Z"),
        TxKind::Staking,
        "ETH",
        dec!(1),
        Venue::exchange("kraken"),
    );

    let result = run(
        Method::MovingAverage,
        &[
            reward,
            sell("2026-09-01T00:00:00Z", "ETH", dec!(1), dec!(600000)),
        ],
    );

    assert_eq!(result.total_income(), dec!(500000));
    assert_eq!(result.total_gain(), dec!(100000));
    assert_eq!(result.taxable_total(), dec!(600000));
}

// -------------------------------------------------------- carrying a year over

#[test]
fn a_year_opened_without_its_carried_position_would_be_wrong() {
    // The largest single error this engine exists to avoid: a year computed
    // from its own transactions alone reports a gain overstated by the entire
    // unrealised gain of everything held at the start.
    let mut opening = BTreeMap::new();
    opening.insert(
        "BTC".to_string(),
        Holding {
            asset: Asset::new("BTC"),
            quantity: dec!(1),
            cost: dec!(5000000), // bought in a previous year
        },
    );

    let table = prices();
    let engine = Engine::new(Method::MovingAverage, jpy(), &table);
    let sale = [sell("2026-06-01T00:00:00Z", "BTC", dec!(1), dec!(11000000))];

    let carried = engine.run(&sale, &opening).unwrap();
    assert_eq!(carried.total_gain(), dec!(6000000));

    let ignored = engine.run(&sale, &BTreeMap::new()).unwrap();
    assert_eq!(
        ignored.total_gain(),
        dec!(11000000),
        "without the opening cost the whole proceeds look like gain"
    );
}

#[test]
fn total_average_pools_the_opening_position_with_the_years_purchases() {
    let mut opening = BTreeMap::new();
    opening.insert(
        "BTC".to_string(),
        Holding {
            asset: Asset::new("BTC"),
            quantity: dec!(1),
            cost: dec!(6000000),
        },
    );

    let table = prices();
    let engine = Engine::new(Method::TotalAverage, jpy(), &table);
    let result = engine
        .run(
            &[
                buy("2026-03-01T00:00:00Z", "BTC", dec!(1), dec!(9000000)),
                sell("2026-06-01T00:00:00Z", "BTC", dec!(1), dec!(11000000)),
            ],
            &opening,
        )
        .unwrap();

    // Two coins costing 15,000,000 in total average 7,500,000.
    assert_eq!(result.realized[0].unit_cost, dec!(7500000));
    assert_eq!(result.total_gain(), dec!(3500000));
}

#[test]
fn the_closing_position_is_ready_to_open_the_next_year() {
    let result = run(
        Method::MovingAverage,
        &[
            buy("2026-01-15T00:00:00Z", "BTC", dec!(2), dec!(16000000)),
            sell("2026-06-01T00:00:00Z", "BTC", dec!(1), dec!(11000000)),
        ],
    );

    let closing = &result.holdings["BTC"];
    assert_eq!(closing.quantity, dec!(1));
    assert_eq!(closing.cost, dec!(8000000));
    assert_eq!(closing.average_cost(), dec!(8000000));
}

// ---------------------------------------------------------------- reporting

#[test]
fn gains_are_broken_down_by_asset_and_by_venue() {
    let result = run(
        Method::MovingAverage,
        &[
            buy("2026-03-01T00:00:00Z", "BTC", dec!(1), dec!(9000000)),
            buy("2026-03-01T00:00:00Z", "ETH", dec!(10), dec!(4000000)),
            sell("2026-06-01T00:00:00Z", "BTC", dec!(1), dec!(11000000)),
            sell("2026-06-01T00:00:00Z", "ETH", dec!(10), dec!(5000000)),
        ],
    );

    let by_asset = result.gain_by_asset();
    assert_eq!(by_asset["BTC"], dec!(2000000));
    assert_eq!(by_asset["ETH"], dec!(1000000));

    let by_venue = result.gain_by_venue();
    assert_eq!(by_venue["bitflyer"], dec!(3000000));
}

#[test]
fn an_unpriceable_transaction_is_named_rather_than_silently_dropped() {
    // A total that quietly excluded something would be wrong in a way nobody
    // could see. Naming it lets the user go and supply a price.
    let table = prices();
    let engine = Engine::new(Method::MovingAverage, jpy(), &table);

    let mystery = Transaction::new(
        at("2026-06-01T00:00:00Z"),
        TxKind::Staking,
        "SOMETOKEN",
        dec!(100),
        Venue::exchange("binance"),
    );

    let result = engine.run(&[mystery], &BTreeMap::new()).unwrap();
    assert!(result.income.is_empty());
    assert_eq!(result.unresolved.len(), 1);
    assert!(
        result.unresolved[0].contains("SOMETOKEN"),
        "{:?}",
        result.unresolved
    );
}

#[test]
fn one_unpriceable_transaction_does_not_abandon_the_rest_of_the_year() {
    let table = prices();
    let engine = Engine::new(Method::MovingAverage, jpy(), &table);

    let result = engine
        .run(
            &[
                buy("2026-03-01T00:00:00Z", "BTC", dec!(1), dec!(9000000)),
                Transaction::new(
                    at("2026-06-01T00:00:00Z"),
                    TxKind::Staking,
                    "SOMETOKEN",
                    dec!(100),
                    Venue::exchange("binance"),
                ),
                sell("2026-06-01T00:00:00Z", "BTC", dec!(1), dec!(11000000)),
            ],
            &BTreeMap::new(),
        )
        .unwrap();

    assert_eq!(result.total_gain(), dec!(2000000));
    assert_eq!(result.unresolved.len(), 1);
}

#[test]
fn transactions_are_processed_in_time_order_however_they_arrive() {
    // Imports arrive per exchange, so the combined list is rarely sorted. A
    // moving average computed in file order would be wrong.
    let table = prices();
    let engine = Engine::new(Method::MovingAverage, jpy(), &table);

    let shuffled = [
        sell("2026-06-01T00:00:00Z", "BTC", dec!(1), dec!(11000000)),
        buy("2026-01-15T00:00:00Z", "BTC", dec!(1), dec!(8000000)),
    ];

    let result = engine.run(&shuffled, &BTreeMap::new()).unwrap();
    assert_eq!(result.realized[0].unit_cost, dec!(8000000));
    assert_eq!(result.total_gain(), dec!(3000000));
}

#[test]
fn the_result_is_the_same_on_every_run_of_identical_data() {
    // Two transactions in the same second must order the same way each time,
    // or a moving-average figure would drift between runs.
    let transactions = [
        buy("2026-03-01T00:00:00Z", "BTC", dec!(1), dec!(9000000)),
        buy("2026-03-01T00:00:00Z", "BTC", dec!(2), dec!(18000000)),
        sell("2026-06-01T00:00:00Z", "BTC", dec!(1), dec!(11000000)),
    ];

    let first = run(Method::MovingAverage, &transactions);
    let second = run(Method::MovingAverage, &transactions);
    assert_eq!(first.total_gain(), second.total_gain());
    assert_eq!(first.realized, second.realized);
}

#[test]
fn selling_everything_leaves_no_residual_cost_behind() {
    // Rounding across many disposals can otherwise leave a sliver of cost with
    // no units behind it, which would then be applied to a future purchase.
    let result = run(
        Method::MovingAverage,
        &[
            buy("2026-01-15T00:00:00Z", "BTC", dec!(0.3), dec!(2400000)),
            buy("2026-03-01T00:00:00Z", "BTC", dec!(0.7), dec!(6300000)),
            sell(
                "2026-06-01T00:00:00Z",
                "BTC",
                dec!(0.3333333),
                dec!(3666666),
            ),
            sell(
                "2026-06-01T00:01:00Z",
                "BTC",
                dec!(0.3333333),
                dec!(3666666),
            ),
            sell(
                "2026-06-01T00:02:00Z",
                "BTC",
                dec!(0.3333334),
                dec!(3666667),
            ),
        ],
    );

    assert_eq!(result.holdings["BTC"].quantity, Decimal::ZERO);
    assert_eq!(
        result.holdings["BTC"].cost,
        Decimal::ZERO,
        "cost with no units behind it would contaminate the next purchase"
    );
}

#[test]
fn fiat_is_a_unit_of_measure_rather_than_a_holding() {
    // Otherwise buying BTC with yen would show a "JPY holding" going negative
    // and a disposal of yen alongside every purchase.
    let result = run(
        Method::MovingAverage,
        &[buy("2026-03-01T00:00:00Z", "BTC", dec!(1), dec!(9000000))],
    );

    assert!(!result.holdings.contains_key("JPY"));
    assert!(result.realized.is_empty());
}

#[test]
fn the_price_source_is_not_consulted_for_fiat() {
    // A table with no JPY/JPY entry must still value a yen amount, or every
    // fiat purchase would be unresolvable.
    let empty = PriceTable::new("empty");
    assert_eq!(
        empty
            .price_at(&jpy(), &jpy(), at("2026-03-01T00:00:00Z"))
            .unwrap(),
        Decimal::ONE
    );

    let engine = Engine::new(Method::MovingAverage, jpy(), &empty);
    let result = engine
        .run(
            &[
                buy("2026-03-01T00:00:00Z", "BTC", dec!(1), dec!(9000000)),
                sell("2026-06-01T00:00:00Z", "BTC", dec!(1), dec!(11000000)),
            ],
            &BTreeMap::new(),
        )
        .unwrap();

    assert!(result.unresolved.is_empty(), "{:?}", result.unresolved);
    assert_eq!(result.total_gain(), dec!(2000000));
}

#[test]
fn an_acquisition_is_applied_before_a_disposal_in_the_same_second() {
    // Exchanges timestamp to the second. A reward credited and immediately
    // sold shares a second with its own sale, and processing the sale first
    // would dispose of something not yet acquired — reporting the entire
    // proceeds as gain against a zero cost basis.
    let reward = Transaction::new(
        at("2026-06-01T00:00:00Z"),
        TxKind::Staking,
        "ETH",
        dec!(1),
        Venue::exchange("kraken"),
    );
    let immediate_sale = sell("2026-06-01T00:00:00Z", "ETH", dec!(1), dec!(500000));

    // Both orderings of the input must give the same answer.
    for input in [
        vec![reward.clone(), immediate_sale.clone()],
        vec![immediate_sale, reward],
    ] {
        let result = run(Method::MovingAverage, &input);
        assert_eq!(result.total_income(), dec!(500000));
        assert_eq!(
            result.total_gain(),
            Decimal::ZERO,
            "the reward's own value is its cost basis"
        );
    }
}

#[test]
fn a_buy_and_a_sell_in_the_same_second_do_not_double_count() {
    let result = run(
        Method::MovingAverage,
        &[
            sell("2026-06-01T00:00:00Z", "BTC", dec!(1), dec!(11000000)),
            buy("2026-06-01T00:00:00Z", "BTC", dec!(1), dec!(10900000)),
        ],
    );

    assert_eq!(result.total_gain(), dec!(100000));
    assert_eq!(result.holdings["BTC"].quantity, Decimal::ZERO);
}
