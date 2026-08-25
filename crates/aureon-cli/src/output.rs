//! Turning API replies into something a terminal can show.
//!
//! Two rules run through all of it.
//!
//! **Figures go to stdout, everything about them goes to stderr.** So
//! `aureon export 2026 > realised.csv` produces a clean file and still tells
//! the user what happened.
//!
//! **A warning is never dropped for brevity.** The server marks a figure as
//! incomplete, provisional, or valued from a market price rather than a
//! receipt; a terminal that trimmed those to fit would turn a caveated number
//! into a bare one.

use serde_json::Value;

pub const HELP: &str = "\
Aureon — trading workspace and crypto tax, from a terminal.

USAGE
  aureon <command> [options]

ACCOUNT
  login <email>            Sign in. The password is read without echo.
  logout                   Forget the token on this machine.
  whoami                   Who the stored token belongs to.

CRYPTO HISTORY
  import <file.csv>        Read an exchange export.
      --format <id>        Which venue wrote it. Detected when omitted.
      --label <name>       Names this account, e.g. 'Binance (main)'.
      --dry-run            Read and report without storing anything.
  formats                  Exchanges this build can read.
  transactions             The stored history.  (alias: tx)
      --year <yyyy>        One tax year, in the account's own calendar.
      --venue <id>         One exchange.
      --limit <n>          Rows to show. Default 50.

FIGURES
  report [year]            The year's figures. Defaults to the latest.
      --language <en|ja>   Language for the summary line.
  portfolio                What is held, what it cost, what it is worth.
  export <year>            The working behind a year, as CSV, to stdout.
      --kind <realized|income>
  simulate <ASSET>         What selling would do to this year. Places nothing.
      --quantity <n>       How much. Omit for the whole position.
      --proceeds <n>       Or: how much fiat to raise.
  gain-cap <ASSET> --cap <n>
                           How much could be sold while staying under a cap.

OPTIONS
  --server <url>           Default http://127.0.0.1:8080, or $AUREON_SERVER.
  --help                   This.

The figures come from the server, not from this program: a second
implementation of a cost-basis calculation would eventually disagree with the
one that produces the filed number.
";

/// A string field, or a placeholder.
fn text<'a>(value: &'a Value, pointer: &str) -> &'a str {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .unwrap_or("—")
}

/// A number field as text, however it arrived.
///
/// Amounts cross the wire as decimal strings so a satoshi quantity or a
/// nine-figure yen total survives; a few fields are plain numbers. Both are
/// printed as given rather than parsed, because parsing is where precision
/// goes missing.
fn number(value: &Value, pointer: &str) -> String {
    match value.pointer(pointer) {
        Some(Value::String(text)) => group(text),
        Some(Value::Number(number)) => group(&number.to_string()),
        _ => "—".to_string(),
    }
}

/// Thousands separators, keeping any sign and decimal part intact.
fn group(raw: &str) -> String {
    let (sign, rest) = match raw.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", raw),
    };
    let (whole, fraction) = match rest.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (rest, None),
    };

    let grouped = whole
        .as_bytes()
        .rchunks(3)
        .rev()
        .map(|chunk| std::str::from_utf8(chunk).unwrap_or_default())
        .collect::<Vec<_>>()
        .join(",");

    match fraction {
        // Trailing zeros trimmed: `0.50000000` is noise, `0.5` is the number.
        Some(fraction) => {
            let trimmed = fraction.trim_end_matches('0');
            if trimmed.is_empty() {
                format!("{sign}{grouped}")
            } else {
                format!("{sign}{grouped}.{trimmed}")
            }
        }
        None => format!("{sign}{grouped}"),
    }
}

fn rule() {
    println!("{}", "-".repeat(64));
}

pub fn formats(body: &Value) {
    println!("{:<12} {:<16} EXCHANGE", "ID", "TIME ZONE");
    rule();
    for entry in body["formats"].as_array().unwrap_or(&vec![]) {
        println!(
            "{:<12} {:<16} {}",
            text(entry, "/id"),
            text(entry, "/timezone"),
            text(entry, "/label"),
        );
    }
    // The zone is the detail most likely to be wrong and least likely to be
    // noticed, so it gets a line rather than only a column.
    eprintln!();
    eprintln!("Time zone matters: a JST export read as UTC moves a year-end");
    eprintln!("trade into the wrong tax year.");
}

pub fn import(body: &Value, dry_run: bool) {
    let imported = body["imported"].as_u64().unwrap_or(0);
    let stored = body["stored"].as_u64().unwrap_or(0);

    println!(
        "{} · timestamps read as {}",
        text(body, "/format_label"),
        text(body, "/timezone"),
    );
    println!("{imported} rows read, {stored} stored.");

    let unknown = body["unknown_kinds"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if !unknown.is_empty() {
        println!();
        println!("Transaction types this build does not know:");
        for kind in &unknown {
            println!("  {}", kind.as_str().unwrap_or("?"));
        }
    }

    let skipped = body["skipped"].as_array().cloned().unwrap_or_default();
    if !skipped.is_empty() {
        println!();
        println!("{} rows could not be read:", skipped.len());
        // Line numbers count the header, so they match a spreadsheet.
        for row in skipped.iter().take(10) {
            println!(
                "  line {}: {}",
                row["line"].as_u64().unwrap_or(0),
                text(row, "/reason")
            );
        }
        if skipped.len() > 10 {
            println!("  … and {} more", skipped.len() - 10);
        }
    }

    if dry_run {
        eprintln!();
        eprintln!("Nothing was stored — this was a dry run.");
        eprintln!("Run it again without --dry-run to keep these rows.");
    }
}

pub fn transactions(body: &Value) {
    let rows = body["transactions"].as_array().cloned().unwrap_or_default();
    println!(
        "{:<17} {:<11} {:>16} {:<7} WHERE",
        "WHEN", "TYPE", "AMOUNT", "ASSET"
    );
    rule();

    for row in &rows {
        let when = text(row, "/timestamp");
        println!(
            "{:<17} {:<11} {:>16} {:<7} {}",
            when.get(0..16).unwrap_or(when).replace('T', " "),
            text(row, "/kind"),
            number(row, "/base_amount"),
            text(row, "/base_asset"),
            text(row, "/venue/label"),
        );

        // A row valued from a market price rather than a receipt says so
        // here, where the number it affects is still on screen.
        for warning in row["warnings"].as_array().unwrap_or(&vec![]) {
            eprintln!("    ! {}", warning.as_str().unwrap_or(""));
        }
    }

    println!();
    println!(
        "{} shown of {} held.",
        rows.len(),
        body["total"].as_u64().unwrap_or(0)
    );
}

pub fn report(body: &Value) {
    let report = &body["report"];
    let currency = text(report, "/base_currency");

    println!("{}", text(body, "/headline"));
    println!();
    println!(
        "{:<22} {:>18} {}",
        "Realised gain",
        number(report, "/realized_gain"),
        currency
    );
    println!(
        "{:<22} {:>18} {}",
        "Income",
        number(report, "/income"),
        currency
    );
    println!(
        "{:<22} {:>18} {}",
        "Taxable total",
        number(report, "/taxable_total"),
        currency
    );
    println!(
        "{:<22} {:>18}",
        "Disposals",
        report["disposals"].as_u64().unwrap_or(0)
    );

    let by_asset = report["by_asset"].as_array().cloned().unwrap_or_default();
    if !by_asset.is_empty() {
        println!();
        println!("BY ASSET");
        for row in &by_asset {
            println!(
                "  {:<8} {:>18} {}",
                text(row, "/asset"),
                number(row, "/gain"),
                currency
            );
        }
    }

    let by_venue = report["by_venue"].as_array().cloned().unwrap_or_default();
    if !by_venue.is_empty() {
        println!();
        println!("BY EXCHANGE");
        for row in &by_venue {
            println!(
                "  {:<20} {:>18} {}",
                text(row, "/venue"),
                number(row, "/gain"),
                currency
            );
        }
    }

    // What was carried in. A year computed without it is overstated by
    // everything unrealised at the start, so it is shown rather than implied.
    if let Some(opening) = report["opening_holdings"].as_object() {
        if !opening.is_empty() {
            println!();
            println!("CARRIED IN FROM LAST YEAR");
            for (asset, holding) in opening {
                println!(
                    "  {:<8} {:>16}  cost {} {}",
                    asset,
                    number(holding, "/quantity"),
                    number(holding, "/cost"),
                    currency,
                );
            }
        }
    }

    // Everything below is a caveat, and caveats go to stderr so a redirected
    // figure is never separated from the reason it might be wrong.
    let unresolved = report["unresolved"].as_array().cloned().unwrap_or_default();
    if !unresolved.is_empty() {
        eprintln!();
        eprintln!(
            "These figures are incomplete — {} transactions could not",
            unresolved.len()
        );
        eprintln!("be computed:");
        for line in unresolved.iter().take(8) {
            eprintln!("  {}", line.as_str().unwrap_or(""));
        }
    }

    for warning in report["warnings"].as_array().unwrap_or(&vec![]) {
        eprintln!();
        eprintln!("{}", warning.as_str().unwrap_or(""));
    }

    eprintln!();
    eprintln!("Computed figures, not tax advice. Crypto activity only — no");
    eprintln!("account is taken of other income, deductions, or elections.");
}

pub fn portfolio(body: &Value) {
    let currency = text(body, "/base_currency");
    println!(
        "{:<8} {:>16} {:>16} {:>16}",
        "ASSET", "QUANTITY", "UNIT COST", "VALUE"
    );
    rule();

    for position in body["positions"].as_array().unwrap_or(&vec![]) {
        let value = match position.get("value") {
            Some(Value::Null) | None => "no price".to_string(),
            _ => number(position, "/value"),
        };
        println!(
            "{:<8} {:>16} {:>16} {:>16}",
            text(position, "/asset"),
            number(position, "/quantity"),
            number(position, "/unit_cost"),
            value,
        );
    }

    rule();
    println!(
        "{:<8} {:>16} {:>16} {:>16}",
        "TOTAL",
        "",
        number(body, "/total_cost"),
        number(body, "/total_value"),
    );
    println!(
        "Unrealised: {} {}",
        number(body, "/total_unrealized"),
        currency
    );

    // Never let an incomplete total pass as a complete one.
    let unpriced = body["unpriced"].as_array().cloned().unwrap_or_default();
    if !unpriced.is_empty() {
        eprintln!();
        eprintln!(
            "Not included in the total — no price available for: {}",
            unpriced
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
}

pub fn simulation(body: &Value) {
    println!(
        "Selling {} {}  at {}",
        number(body, "/quantity"),
        text(body, "/asset"),
        number(body, "/price"),
    );
    println!();
    println!("{:<22} {:>18}", "Proceeds", number(body, "/proceeds"));
    println!("{:<22} {:>18}", "Cost basis", number(body, "/cost"));
    println!("{:<22} {:>18}", "Realised gain", number(body, "/gain"));
    println!();
    println!(
        "Year's taxable total: {} → {}",
        number(body, "/taxable_before"),
        number(body, "/taxable_after"),
    );
    println!(
        "Would leave: {} {}",
        number(body, "/remaining_quantity"),
        text(body, "/asset"),
    );

    // The figure looks exact and is not. Always said, never trimmed.
    eprintln!();
    for caveat in body["caveats"].as_array().unwrap_or(&vec![]) {
        eprintln!("{}", caveat.as_str().unwrap_or(""));
    }
    eprintln!();
    eprintln!("Nothing was placed. This is a calculation.");
}

pub fn gain_cap(body: &Value) {
    let asset = text(body, "/asset");

    // `null` means the cap is already exceeded, which is not the same as zero
    // — and showing zero would read as "sell nothing and you are fine".
    if body["already_exceeded"].as_bool().unwrap_or(false) {
        println!(
            "The year's taxable total already exceeds {}.",
            number(body, "/cap")
        );
        println!("Selling any {asset} would add to it.");
        return;
    }

    println!(
        "{} {} could be sold while staying under {}.",
        number(body, "/quantity"),
        asset,
        number(body, "/cap"),
    );
    eprintln!();
    eprintln!("Based on the last available price. An actual fill differs.");
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn thousands_are_grouped() {
        assert_eq!(group("1234567"), "1,234,567");
        assert_eq!(group("123"), "123");
        assert_eq!(group("-1234567"), "-1,234,567");
    }

    #[test]
    fn a_decimal_part_survives_grouping() {
        // Grouping the whole string would put commas inside the fraction.
        assert_eq!(group("1234567.89"), "1,234,567.89");
        assert_eq!(group("0.00000001"), "0.00000001");
    }

    #[test]
    fn trailing_zeros_are_trimmed_but_the_number_is_not() {
        assert_eq!(group("0.50000000"), "0.5");
        assert_eq!(group("2500000.0"), "2,500,000");
        // Not a rounding: significant digits stay.
        assert_eq!(group("0.123456789"), "0.123456789");
    }

    #[test]
    fn a_decimal_string_is_printed_as_given_rather_than_parsed() {
        // Parsing is where precision goes missing, and this is the one place
        // in the program where that would change a filed figure.
        let body = json!({ "amount": "0.000000010000" });
        assert_eq!(number(&body, "/amount"), "0.00000001");
    }

    #[test]
    fn a_plain_number_is_handled_too() {
        // A few fields arrive as JSON numbers rather than strings.
        let body = json!({ "count": 12 });
        assert_eq!(number(&body, "/count"), "12");
    }

    #[test]
    fn a_missing_field_is_a_dash_rather_than_a_zero() {
        // Zero would read as a real figure of nothing, which is a different
        // claim from "the server did not send this".
        let body = json!({});
        assert_eq!(number(&body, "/nothing"), "—");
        assert_eq!(text(&body, "/nothing"), "—");
    }

    #[test]
    fn the_help_names_every_command_the_parser_accepts() {
        // A command that works but is undocumented may as well not exist.
        for command in [
            "login",
            "logout",
            "whoami",
            "import",
            "formats",
            "transactions",
            "report",
            "portfolio",
            "export",
            "simulate",
            "gain-cap",
        ] {
            assert!(HELP.contains(command), "help does not mention `{command}`");
        }
    }

    #[test]
    fn the_help_says_where_the_figures_come_from() {
        // The one thing a user should know before trusting a printout.
        assert!(HELP.contains("from the server"));
    }
}
