//! Export a training dataset to CSV.
//!
//! ```text
//! cargo run -p aureon-ml --bin aureon-dataset -- \
//!     --symbol 7203 --asset-class stock --exchange TSE \
//!     --timeframe d1 --bars 700 --horizon 5
//! ```
//!
//! Writes `ai/datasets/<symbol>-<timeframe>-h<horizon>.csv` plus a `.meta.json`
//! describing exactly how it was produced. The CSV holds the *unscaled*
//! features, because scaling is fitted on the training split alone and applying
//! it before the split is the leak this project works hardest to avoid.

use std::path::PathBuf;

use aureon_core::{decimal_to_f64, AssetClass, InstrumentId, Timeframe};
use aureon_ml::{
    build_samples, feature_names,
    pipeline::{fetch_candles, live_market_service},
    FEATURE_DIM,
};
use chrono::Utc;
use serde::Serialize;

struct Args {
    symbol: String,
    asset_class: String,
    exchange: Option<String>,
    timeframe: String,
    bars: usize,
    horizon: usize,
    output_dir: PathBuf,
}

impl Args {
    fn parse() -> Result<Self, String> {
        let mut args = Self {
            symbol: "AAPL".to_string(),
            asset_class: "stock".to_string(),
            exchange: None,
            timeframe: "d1".to_string(),
            bars: 700,
            horizon: 5,
            output_dir: PathBuf::from("ai/datasets"),
        };

        let mut arguments = std::env::args().skip(1);
        while let Some(flag) = arguments.next() {
            let mut value = || {
                arguments
                    .next()
                    .ok_or_else(|| format!("{flag} needs a value"))
            };

            match flag.as_str() {
                "--symbol" => args.symbol = value()?,
                "--asset-class" => args.asset_class = value()?,
                "--exchange" => args.exchange = Some(value()?),
                "--timeframe" => args.timeframe = value()?,
                "--bars" => {
                    args.bars = value()?
                        .parse()
                        .map_err(|_| "--bars must be a number".to_string())?
                }
                "--horizon" => {
                    args.horizon = value()?
                        .parse()
                        .map_err(|_| "--horizon must be a number".to_string())?
                }
                "--output" => args.output_dir = PathBuf::from(value()?),
                "--help" | "-h" => {
                    print_usage();
                    std::process::exit(0);
                }
                other => return Err(format!("unknown argument: {other}")),
            }
        }

        args.bars = args.bars.clamp(120, 5_000);
        args.horizon = args.horizon.clamp(1, 60);
        Ok(args)
    }
}

fn print_usage() {
    println!(
        "Export an Aureon training dataset to CSV.\n\n\
         Options:\n  \
         --symbol <TICKER>        Symbol to export (default AAPL)\n  \
         --asset-class <CLASS>    stock | crypto | etf | forex | commodity | index\n  \
         --exchange <CODE>        Exchange code, e.g. TSE or NASDAQ\n  \
         --timeframe <TF>         m1 | m5 | m15 | h1 | h4 | d1 | w1 (default d1)\n  \
         --bars <N>               Historical bars to fetch (default 700)\n  \
         --horizon <N>            Bars ahead the target looks (default 5)\n  \
         --output <DIR>           Output directory (default ai/datasets)"
    );
}

/// Provenance written next to every CSV.
#[derive(Debug, Serialize)]
struct DatasetMeta {
    symbol: String,
    asset_class: String,
    exchange: Option<String>,
    timeframe: String,
    horizon_bars: usize,
    candles_fetched: usize,
    sample_count: usize,
    feature_dim: usize,
    feature_names: Vec<String>,
    first_bar: Option<chrono::DateTime<Utc>>,
    last_bar: Option<chrono::DateTime<Utc>>,
    exported_at: chrono::DateTime<Utc>,
    source: &'static str,
    /// Stated explicitly so nobody standardizes this file and then wonders why
    /// their validation score looks impossible.
    scaling: &'static str,
    target: &'static str,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = match Args::parse() {
        Ok(args) => args,
        Err(message) => {
            eprintln!("error: {message}\n");
            print_usage();
            std::process::exit(2);
        }
    };

    let asset_class = args.asset_class.parse::<AssetClass>()?;
    let timeframe = args.timeframe.parse::<Timeframe>()?;

    let mut instrument = InstrumentId::new(&args.symbol, asset_class);
    if let Some(exchange) = args.exchange.as_deref() {
        instrument = instrument.with_exchange(exchange);
    }

    println!(
        "Fetching {} bars of {} for {} ...",
        args.bars, timeframe, instrument.symbol
    );
    let market = live_market_service();
    let candles = fetch_candles(&market, &instrument, timeframe, args.bars).await?;
    println!("Fetched {} candles.", candles.len());

    let samples = build_samples(&candles, args.horizon);
    if samples.is_empty() {
        eprintln!(
            "error: {} candles produced no samples for a horizon of {}.",
            candles.len(),
            args.horizon
        );
        std::process::exit(1);
    }
    println!("Built {} samples.", samples.len());

    let names = feature_names();
    let mut csv = String::with_capacity(samples.len() * FEATURE_DIM * 12);
    csv.push_str("bar_index,timestamp,close,target_log_return,");
    csv.push_str(&names.join(","));
    csv.push('\n');

    for sample in &samples {
        let candle = &candles[sample.index];
        csv.push_str(&format!(
            "{},{},{:.8},{:.10}",
            sample.index,
            candle.timestamp.to_rfc3339(),
            decimal_to_f64(&candle.close),
            sample.target
        ));
        for value in &sample.features {
            csv.push_str(&format!(",{value:.10}"));
        }
        csv.push('\n');
    }

    std::fs::create_dir_all(&args.output_dir)?;
    let stem = format!(
        "{}-{}-h{}",
        instrument.symbol.to_ascii_lowercase(),
        timeframe,
        args.horizon
    );
    let csv_path = args.output_dir.join(format!("{stem}.csv"));
    let meta_path = args.output_dir.join(format!("{stem}.meta.json"));

    std::fs::write(&csv_path, csv)?;

    let meta = DatasetMeta {
        symbol: instrument.symbol.clone(),
        asset_class: instrument.asset_class.to_string(),
        exchange: instrument.exchange.clone(),
        timeframe: timeframe.to_string(),
        horizon_bars: args.horizon,
        candles_fetched: candles.len(),
        sample_count: samples.len(),
        feature_dim: FEATURE_DIM,
        feature_names: names,
        first_bar: candles.first().map(|candle| candle.timestamp),
        last_bar: candles.last().map(|candle| candle.timestamp),
        exported_at: Utc::now(),
        source: "yahoo-finance",
        scaling: "none — fit a scaler on the training split only",
        target: "log return from bar_index to bar_index + horizon_bars",
    };
    std::fs::write(&meta_path, serde_json::to_string_pretty(&meta)?)?;

    println!("\nWrote {}", csv_path.display());
    println!("Wrote {}", meta_path.display());

    Ok(())
}
