//! Aureon from a terminal.
//!
//! A client, not a second implementation. Every figure it prints comes from a
//! running Aureon server, because a cost-basis calculation done here would
//! eventually disagree with the one that produces the filed number — and the
//! disagreement would be invisible until someone compared two printouts.
//!
//! ```text
//! aureon login you@example.com
//! aureon import bitflyer-2026.csv
//! aureon report 2026
//! aureon portfolio
//! aureon simulate BTC --quantity 0.5
//! aureon export 2026 > realised.csv
//! ```
//!
//! # Where the token lives
//!
//! In `~/.aureon/token`, readable only by the owner where the platform
//! supports it. It is a bearer token for a live account: anything that can
//! read it can read the account's history and place demo trades.

use std::io::{IsTerminal, Write};
use std::path::PathBuf;

use serde::Deserialize;

mod output;

const DEFAULT_SERVER: &str = "http://127.0.0.1:8080";

fn main() {
    let code = match run() {
        Ok(()) => 0,
        Err(error) => {
            // To stderr, so `aureon export … > file.csv` never writes an error
            // message into the file it was meant to fill.
            eprintln!("aureon: {error}");
            1
        }
    };
    std::process::exit(code);
}

#[derive(Debug)]
struct Cli {
    server: String,
    command: Command,
}

#[derive(Debug)]
enum Command {
    Login {
        email: String,
    },
    Logout,
    Whoami,
    Import {
        path: PathBuf,
        format: Option<String>,
        label: Option<String>,
        dry_run: bool,
    },
    Transactions {
        year: Option<i32>,
        venue: Option<String>,
        limit: usize,
    },
    Report {
        year: Option<i32>,
        language: String,
    },
    Portfolio,
    Simulate {
        asset: String,
        quantity: Option<String>,
        proceeds: Option<String>,
    },
    GainCap {
        asset: String,
        cap: String,
    },
    Export {
        year: i32,
        kind: String,
    },
    Formats,
    Help,
}

fn run() -> Result<(), String> {
    let cli = parse(std::env::args().skip(1).collect())?;

    // A blocking runtime built here rather than `#[tokio::main]`, so `--help`
    // and argument errors never pay for spinning one up.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;

    runtime.block_on(dispatch(cli))
}

fn parse(args: Vec<String>) -> Result<Cli, String> {
    let mut server = std::env::var("AUREON_SERVER").unwrap_or_else(|_| DEFAULT_SERVER.to_string());
    let mut positional: Vec<String> = Vec::new();
    let mut flags: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut switches: Vec<String> = Vec::new();

    let mut iter = args.into_iter().peekable();
    while let Some(argument) = iter.next() {
        if let Some(name) = argument.strip_prefix("--") {
            // `--flag value` and `--flag=value` both work, because both are
            // what people type.
            if let Some((key, value)) = name.split_once('=') {
                flags.insert(key.to_string(), value.to_string());
            } else if matches!(name, "dry-run" | "help" | "version") {
                switches.push(name.to_string());
            } else {
                let value = iter
                    .next()
                    .ok_or_else(|| format!("--{name} needs a value"))?;
                flags.insert(name.to_string(), value);
            }
        } else {
            positional.push(argument);
        }
    }

    if let Some(value) = flags.remove("server") {
        server = value;
    }
    let server = server.trim_end_matches('/').to_string();

    if switches.iter().any(|switch| switch == "help") || positional.is_empty() {
        return Ok(Cli {
            server,
            command: Command::Help,
        });
    }

    let verb = positional.remove(0);
    let command = match verb.as_str() {
        "login" => Command::Login {
            email: positional
                .first()
                .cloned()
                .ok_or("usage: aureon login <email>")?,
        },
        "logout" => Command::Logout,
        "whoami" => Command::Whoami,
        "import" => Command::Import {
            path: PathBuf::from(
                positional
                    .first()
                    .ok_or("usage: aureon import <file.csv>")?,
            ),
            format: flags.remove("format"),
            label: flags.remove("label"),
            dry_run: switches.iter().any(|switch| switch == "dry-run"),
        },
        "transactions" | "tx" => Command::Transactions {
            year: flags
                .remove("year")
                .map(|value| value.parse().map_err(|_| "--year needs a number"))
                .transpose()?,
            venue: flags.remove("venue"),
            limit: flags
                .remove("limit")
                .map(|value| value.parse().map_err(|_| "--limit needs a number"))
                .transpose()?
                .unwrap_or(50),
        },
        "report" => Command::Report {
            year: positional
                .first()
                .map(|value| value.parse().map_err(|_| "the year must be a number"))
                .transpose()?,
            language: flags.remove("language").unwrap_or_else(|| "en".to_string()),
        },
        "portfolio" => Command::Portfolio,
        "simulate" => Command::Simulate {
            asset: positional
                .first()
                .cloned()
                .ok_or("usage: aureon simulate <ASSET> [--quantity N | --proceeds N]")?,
            quantity: flags.remove("quantity"),
            proceeds: flags.remove("proceeds"),
        },
        "gain-cap" => Command::GainCap {
            asset: positional
                .first()
                .cloned()
                .ok_or("usage: aureon gain-cap <ASSET> --cap N")?,
            cap: flags.remove("cap").ok_or("gain-cap needs --cap")?,
        },
        "export" => Command::Export {
            year: positional
                .first()
                .ok_or("usage: aureon export <year>")?
                .parse()
                .map_err(|_| "the year must be a number")?,
            kind: flags
                .remove("kind")
                .unwrap_or_else(|| "realized".to_string()),
        },
        "formats" => Command::Formats,
        other => return Err(format!("unknown command '{other}' — try `aureon --help`")),
    };

    Ok(Cli { server, command })
}

async fn dispatch(cli: Cli) -> Result<(), String> {
    let client = Client::new(cli.server);

    match cli.command {
        Command::Help => {
            print!("{}", output::HELP);
            Ok(())
        }
        Command::Formats => client.formats().await,
        Command::Login { email } => client.login(&email).await,
        Command::Logout => logout(),
        Command::Whoami => client.whoami().await,
        Command::Import {
            path,
            format,
            label,
            dry_run,
        } => client.import(&path, format, label, dry_run).await,
        Command::Transactions { year, venue, limit } => {
            client.transactions(year, venue, limit).await
        }
        Command::Report { year, language } => client.report(year, &language).await,
        Command::Portfolio => client.portfolio().await,
        Command::Simulate {
            asset,
            quantity,
            proceeds,
        } => client.simulate(&asset, quantity, proceeds).await,
        Command::GainCap { asset, cap } => client.gain_cap(&asset, &cap).await,
        Command::Export { year, kind } => client.export(year, &kind).await,
    }
}

// -------------------------------------------------------------------- token

fn token_path() -> Result<PathBuf, String> {
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .map_err(|_| "could not find a home directory to store the token in")?;
    Ok(PathBuf::from(home).join(".aureon").join("token"))
}

fn stored_token() -> Option<String> {
    // The environment wins, so a CI job can supply one without writing a file.
    if let Ok(token) = std::env::var("AUREON_TOKEN") {
        let token = token.trim().to_string();
        if !token.is_empty() {
            return Some(token);
        }
    }
    let path = token_path().ok()?;
    let token = std::fs::read_to_string(path).ok()?;
    let token = token.trim().to_string();
    (!token.is_empty()).then_some(token)
}

fn store_token(token: &str) -> Result<(), String> {
    let path = token_path()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    std::fs::write(&path, token).map_err(|error| error.to_string())?;

    // Owner-only where the platform has POSIX permissions. On Windows the
    // user profile directory is already access-controlled, so there is
    // nothing equivalent to tighten.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }

    Ok(())
}

fn logout() -> Result<(), String> {
    let path = token_path()?;
    match std::fs::remove_file(&path) {
        Ok(()) => {
            println!("Signed out. The session is still valid on the server until it expires;");
            println!("revoke it from Settings if this machine is not yours.");
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            println!("Not signed in.");
            Ok(())
        }
        Err(error) => Err(error.to_string()),
    }
}

// ------------------------------------------------------------------- client

struct Client {
    server: String,
    http: reqwest::Client,
}

#[derive(Deserialize)]
struct ApiError {
    #[serde(default)]
    message: String,
}

impl Client {
    fn new(server: String) -> Self {
        Self {
            server,
            http: reqwest::Client::builder()
                // Long enough for a multi-year ledger over a slow price feed,
                // short enough that a wedged server does not hang a script.
                .timeout(std::time::Duration::from_secs(120))
                .build()
                .expect("the http client should build"),
        }
    }

    fn authed(&self, builder: reqwest::RequestBuilder) -> Result<reqwest::RequestBuilder, String> {
        let token = stored_token().ok_or("not signed in — run `aureon login <email>` first")?;
        Ok(builder.bearer_auth(token))
    }

    async fn json<T: serde::de::DeserializeOwned>(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<T, String> {
        let response = request.send().await.map_err(|error| {
            format!(
                "could not reach {} — is the server running? ({error})",
                self.server
            )
        })?;

        let status = response.status();
        let body = response.text().await.unwrap_or_default();

        if !status.is_success() {
            // The server's own message is the useful one; the status alone
            // rarely says what to change.
            let detail = serde_json::from_str::<ApiError>(&body)
                .map(|error| error.message)
                .unwrap_or_default();
            return Err(if detail.is_empty() {
                format!("the server returned {status}")
            } else {
                detail
            });
        }

        serde_json::from_str(&body)
            .map_err(|error| format!("could not read the server's reply: {error}"))
    }

    async fn formats(&self) -> Result<(), String> {
        let body: serde_json::Value = self
            .json(
                self.http
                    .get(format!("{}/api/v1/crypto/formats", self.server)),
            )
            .await?;
        output::formats(&body);
        Ok(())
    }

    async fn login(&self, email: &str) -> Result<(), String> {
        // Read without echo where possible: a password in shell history or on
        // a shared terminal is a password that has leaked.
        let password = prompt_password()?;

        let body: serde_json::Value = self
            .json(
                self.http
                    .post(format!("{}/api/v1/auth/login", self.server))
                    .json(&serde_json::json!({
                        "email": email,
                        "password": password,
                    })),
            )
            .await?;

        let token = body
            .get("token")
            .and_then(|value| value.as_str())
            .ok_or("the server did not return a session token")?;

        store_token(token)?;
        println!("Signed in as {email}.");
        Ok(())
    }

    async fn whoami(&self) -> Result<(), String> {
        let body: serde_json::Value = self
            .json(self.authed(self.http.get(format!("{}/api/v1/auth/me", self.server)))?)
            .await?;
        println!(
            "{} <{}>",
            body.get("display_name")
                .and_then(|v| v.as_str())
                .unwrap_or("?"),
            body.get("email").and_then(|v| v.as_str()).unwrap_or("?")
        );
        Ok(())
    }

    async fn import(
        &self,
        path: &PathBuf,
        format: Option<String>,
        label: Option<String>,
        dry_run: bool,
    ) -> Result<(), String> {
        let csv = std::fs::read_to_string(path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;

        let body: serde_json::Value = self
            .json(
                self.authed(
                    self.http
                        .post(format!("{}/api/v1/crypto/import", self.server)),
                )?
                .json(&serde_json::json!({
                    "csv": csv,
                    "format": format,
                    "label": label,
                    "dry_run": dry_run,
                })),
            )
            .await?;

        output::import(&body, dry_run);
        Ok(())
    }

    async fn transactions(
        &self,
        year: Option<i32>,
        venue: Option<String>,
        limit: usize,
    ) -> Result<(), String> {
        let mut url = format!("{}/api/v1/crypto/transactions?limit={limit}", self.server);
        if let Some(year) = year {
            url.push_str(&format!("&year={year}"));
        }
        if let Some(venue) = venue {
            url.push_str(&format!("&venue={venue}"));
        }

        let body: serde_json::Value = self.json(self.authed(self.http.get(url))?).await?;
        output::transactions(&body);
        Ok(())
    }

    async fn report(&self, year: Option<i32>, language: &str) -> Result<(), String> {
        // No year given: whichever is most recent, which is what a script run
        // in January almost always wants.
        let year = match year {
            Some(year) => year,
            None => {
                let ledger: serde_json::Value = self
                    .json(
                        self.authed(
                            self.http
                                .get(format!("{}/api/v1/crypto/ledger", self.server)),
                        )?,
                    )
                    .await?;
                ledger
                    .pointer("/result/years")
                    .and_then(|years| years.as_array())
                    .and_then(|years| years.last())
                    .and_then(|entry| entry.pointer("/report/year"))
                    .and_then(|value| value.as_i64())
                    .ok_or("no transactions yet — import a history first")? as i32
            }
        };

        let body: serde_json::Value = self
            .json(self.authed(self.http.get(format!(
                "{}/api/v1/crypto/report/{year}?language={language}",
                self.server
            )))?)
            .await?;

        output::report(&body);
        Ok(())
    }

    async fn portfolio(&self) -> Result<(), String> {
        let body: serde_json::Value = self
            .json(
                self.authed(
                    self.http
                        .get(format!("{}/api/v1/crypto/portfolio", self.server)),
                )?,
            )
            .await?;
        output::portfolio(&body);
        Ok(())
    }

    async fn simulate(
        &self,
        asset: &str,
        quantity: Option<String>,
        proceeds: Option<String>,
    ) -> Result<(), String> {
        let body: serde_json::Value = self
            .json(
                self.authed(
                    self.http
                        .post(format!("{}/api/v1/crypto/simulate", self.server)),
                )?
                .json(&serde_json::json!({
                    "asset": asset,
                    "quantity": quantity,
                    "proceeds": proceeds,
                })),
            )
            .await?;
        output::simulation(&body);
        Ok(())
    }

    async fn gain_cap(&self, asset: &str, cap: &str) -> Result<(), String> {
        let body: serde_json::Value = self
            .json(
                self.authed(
                    self.http
                        .post(format!("{}/api/v1/crypto/gain-cap", self.server)),
                )?
                .json(&serde_json::json!({ "asset": asset, "cap": cap })),
            )
            .await?;
        output::gain_cap(&body);
        Ok(())
    }

    async fn export(&self, year: i32, kind: &str) -> Result<(), String> {
        let response = self
            .authed(self.http.get(format!(
                "{}/api/v1/crypto/report/{year}/export?kind={kind}",
                self.server
            )))?
            .send()
            .await
            .map_err(|error| error.to_string())?;

        if !response.status().is_success() {
            return Err(format!("the server returned {}", response.status()));
        }

        let csv = response.text().await.map_err(|error| error.to_string())?;
        // Straight to stdout so it can be redirected into a file. Everything
        // this command says about itself goes to stderr for the same reason.
        print!("{csv}");
        std::io::stdout().flush().ok();
        Ok(())
    }
}

/// Read a password without echoing it.
///
/// Falls back to a plain read when stdin is not a terminal — a piped password
/// is already being handled by whatever piped it, and refusing would break the
/// scripted case this CLI exists for.
///
/// The prompt goes to stderr so `aureon export … > file.csv` never writes it
/// into the file.
fn prompt_password() -> Result<String, String> {
    if !std::io::stdin().is_terminal() {
        let mut line = String::new();
        std::io::stdin()
            .read_line(&mut line)
            .map_err(|error| error.to_string())?;
        return Ok(line.trim_end().to_string());
    }

    // Turning terminal echo off needs platform APIs on both Unix and Windows.
    // Doing it by hand would be a second, worse implementation of a small
    // well-tested crate — and getting it wrong means a password on screen.
    rpassword::prompt_password("Password: ").map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn no_arguments_shows_help_rather_than_an_error() {
        // A bare `aureon` from someone finding their way should explain
        // itself, not scold them.
        let cli = parse(Vec::new()).unwrap();
        assert!(matches!(cli.command, Command::Help));
    }

    #[test]
    fn both_flag_spellings_are_accepted() {
        // People type both, and rejecting one is a papercut with no upside.
        for line in [
            "import a.csv --format bitflyer",
            "import a.csv --format=bitflyer",
        ] {
            let cli = parse(args(line)).unwrap();
            match cli.command {
                Command::Import { format, .. } => {
                    assert_eq!(format.as_deref(), Some("bitflyer"), "{line}")
                }
                other => panic!("expected an import, got {other:?}"),
            }
        }
    }

    #[test]
    fn a_flag_with_no_value_is_refused_rather_than_swallowing_the_next_word() {
        // `--format import` would otherwise silently eat the subcommand.
        assert!(parse(args("import a.csv --format")).is_err());
    }

    #[test]
    fn dry_run_is_a_switch_not_a_flag() {
        let cli = parse(args("import a.csv --dry-run")).unwrap();
        match cli.command {
            Command::Import { dry_run, path, .. } => {
                assert!(dry_run);
                assert_eq!(path, PathBuf::from("a.csv"));
            }
            other => panic!("expected an import, got {other:?}"),
        }
    }

    #[test]
    fn the_server_can_be_pointed_elsewhere_and_loses_a_trailing_slash() {
        // A trailing slash would produce `//api/v1/...`, which some proxies
        // treat as a different path.
        let cli = parse(args("portfolio --server http://box.local:9000/")).unwrap();
        assert_eq!(cli.server, "http://box.local:9000");
    }

    #[test]
    fn report_without_a_year_means_the_latest() {
        let cli = parse(args("report")).unwrap();
        match cli.command {
            Command::Report { year, .. } => assert_eq!(year, None),
            other => panic!("expected a report, got {other:?}"),
        }
    }

    #[test]
    fn a_year_that_is_not_a_number_is_refused_with_a_reason() {
        let error = parse(args("report last-year")).unwrap_err();
        assert!(error.contains("number"), "{error}");
    }

    #[test]
    fn tx_is_accepted_as_a_short_form() {
        assert!(matches!(
            parse(args("tx")).unwrap().command,
            Command::Transactions { .. }
        ));
    }

    #[test]
    fn a_command_that_needs_an_argument_says_how_to_use_it() {
        // "usage:" rather than "missing argument", because the former can be
        // acted on without reading anything else.
        for line in ["login", "simulate", "export"] {
            let error = parse(args(line)).unwrap_err();
            assert!(error.contains("usage:"), "{line}: {error}");
        }
    }

    #[test]
    fn an_unknown_command_points_at_the_help() {
        let error = parse(args("frobnicate")).unwrap_err();
        assert!(error.contains("--help"), "{error}");
    }

    #[test]
    fn gain_cap_requires_its_cap() {
        assert!(parse(args("gain-cap BTC")).is_err());
        assert!(parse(args("gain-cap BTC --cap 3500000")).is_ok());
    }
}
