//! `tollway` command-line tool for operators and auditors.
//!
//! Subcommands: `verify receipt`, `verify log`, `decode header`, `policy check`,
//! `policy simulate`. Exit codes: 0 ok, 1 failure, 2 usage.
//!
//! Reads from files or stdin (`-`). Never makes network calls unless
//! `--key-set-url` is given.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use serde_json::{json, Value};

use tollway_sdk::keyset::KeySet;
use tollway_sdk::policy::{Policy, PolicyHistoryEntry, PolicyIntent};
use tollway_sdk::receipt::{
    decode_receipt_header, parse_signed_receipt, verify_receipt_log, verify_signed_receipt,
};
use tollway_sdk::x402::{
    decode_payment_required, PAYMENT_REQUIRED_HEADER, PAYMENT_SIGNATURE_HEADER,
    TOLLWAY_RECEIPT_HEADER,
};

const EXIT_OK: u8 = 0;
const EXIT_FAILURE: u8 = 1;
const EXIT_USAGE: u8 = 2;

#[derive(Parser)]
#[command(
    name = "tollway",
    about = "Verify receipts, decode 402 headers and check policies offline",
    disable_help_subcommand = true
)]
struct Cli {
    /// Machine-readable output
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Verify a signed receipt or a whole receipt log against a key set
    Verify {
        #[command(subcommand)]
        target: VerifyTarget,
    },
    /// Decode a Tollway or x402 header value
    Decode {
        #[command(subcommand)]
        target: DecodeTarget,
    },
    /// Validate a policy file or simulate a policy decision
    Policy {
        #[command(subcommand)]
        target: PolicyTarget,
    },
}

#[derive(Subcommand)]
enum VerifyTarget {
    /// Verify one signed receipt (JSON file or TOLLWAY-RECEIPT value)
    Receipt {
        /// File path, header value, or `-` for stdin
        input: String,
        /// Key-set document or key-id map file
        #[arg(long)]
        keys: Option<PathBuf>,
        /// URL of a published key set (the only network call this tool makes)
        #[arg(long)]
        key_set_url: Option<String>,
    },
    /// Verify a JSON array of signed receipts
    Log {
        /// File path or `-` for stdin
        input: String,
        #[arg(long)]
        keys: Option<PathBuf>,
        #[arg(long)]
        key_set_url: Option<String>,
    },
}

#[derive(Subcommand)]
enum DecodeTarget {
    /// Decode a PAYMENT-REQUIRED, PAYMENT-SIGNATURE or TOLLWAY-RECEIPT value
    Header {
        /// File path, header value, or `-` for stdin
        input: String,
    },
}

#[derive(Subcommand)]
enum PolicyTarget {
    /// Validate a policy file
    Check {
        /// Policy file path or `-` for stdin
        policy: String,
    },
    /// Simulate a policy decision for one intent
    Simulate {
        /// Policy file path or `-` for stdin
        policy: String,
        /// Intent JSON file path or inline JSON
        intent: String,
        /// History JSON file path (array of history entries)
        #[arg(long)]
        history: Option<PathBuf>,
        /// Evaluation time, ISO-8601 (default 1970-01-01T00:00:00Z)
        #[arg(long)]
        now: Option<String>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => ExitCode::from(code),
        Err(code) => ExitCode::from(code),
    }
}

fn run(cli: Cli) -> Result<u8, u8> {
    match cli.command {
        Command::Verify { target } => match target {
            VerifyTarget::Receipt {
                input,
                keys,
                key_set_url,
            } => verify_receipt_cmd(cli.json, &input, keys.as_deref(), key_set_url.as_deref()),
            VerifyTarget::Log {
                input,
                keys,
                key_set_url,
            } => verify_log_cmd(cli.json, &input, keys.as_deref(), key_set_url.as_deref()),
        },
        Command::Decode { target } => match target {
            DecodeTarget::Header { input } => decode_header_cmd(cli.json, &input),
        },
        Command::Policy { target } => match target {
            PolicyTarget::Check { policy } => policy_check_cmd(cli.json, &policy),
            PolicyTarget::Simulate {
                policy,
                intent,
                history,
                now,
            } => policy_simulate_cmd(
                cli.json,
                &policy,
                &intent,
                history.as_deref(),
                now.as_deref(),
            ),
        },
    }
}

fn read_input(input: &str) -> Result<String, u8> {
    if input == "-" {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|e| fail_usage(&format!("stdin: {e}")))?;
        return Ok(text);
    }
    // A bare header value is not a path that exists; prefer file when it does.
    if std::path::Path::new(input).is_file() {
        return std::fs::read_to_string(input).map_err(|e| fail_usage(&format!("{input}: {e}")));
    }
    Ok(input.to_string())
}

fn read_file(path: &Path) -> Result<String, u8> {
    std::fs::read_to_string(path).map_err(|e| fail_usage(&format!("{}: {e}", path.display())))
}

fn fail_usage(message: &str) -> u8 {
    eprintln!("tollway: {message}");
    eprintln!("Exit code 2 is a usage error; 1 is a decode, validation or verification failure.");
    EXIT_USAGE
}

fn fail(message: &str) -> u8 {
    eprintln!("tollway: {message}");
    EXIT_FAILURE
}

fn print(json_mode: bool, data: &Value, lines: &[String]) -> u8 {
    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(data).unwrap_or_else(|_| data.to_string())
        );
    } else {
        for line in lines {
            println!("{line}");
        }
    }
    EXIT_OK
}

fn load_keys(keys: Option<&Path>, key_set_url: Option<&str>) -> Result<KeySet, u8> {
    match (keys, key_set_url) {
        (Some(_), Some(_)) => Err(fail_usage(
            "pass exactly one of --keys <file> and --key-set-url <url>",
        )),
        (None, None) => Err(fail_usage(
            "pass exactly one of --keys <file> and --key-set-url <url>",
        )),
        (Some(path), None) => {
            let text = read_file(path)?;
            KeySet::parse_str(&text).map_err(|e| fail(&e.to_string()))
        }
        (None, Some(url)) => {
            let text = fetch_key_set(url)?;
            KeySet::parse_str(&text).map_err(|e| fail(&e.to_string()))
        }
    }
}

/// Refuses anything but an `https://` URL.
fn require_https(url: &str) -> Result<(), u8> {
    if url.starts_with("https://") {
        Ok(())
    } else {
        Err(fail_usage("--key-set-url must be an https URL"))
    }
}

/// The most bytes of a key set the tool will read.
#[cfg(feature = "cli-http")]
const MAX_KEY_SET_BYTES: usize = 1024 * 1024;

/// The only network call in the tool.
///
/// The key set decides which receipts are trusted, so it is fetched only over
/// https: with plain http anyone on the path could swap in their own keys and
/// make forged receipts verify.
fn fetch_key_set(url: &str) -> Result<String, u8> {
    require_https(url)?;
    #[cfg(feature = "cli-http")]
    {
        use std::time::Duration;
        // A redirect may only lead to another https URL, and only a few times.
        let redirects = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.url().scheme() != "https" {
                attempt.error("a redirect to a non-https URL")
            } else if attempt.previous().len() >= 3 {
                attempt.error("too many redirects")
            } else {
                attempt.follow()
            }
        });
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect(redirects)
            .build()
            .map_err(|e| fail(&format!("key-set-url: {e}")))?;
        let bytes = client
            .get(url)
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.bytes())
            .map_err(|e| fail(&format!("key-set-url: {e}")))?;
        if bytes.len() > MAX_KEY_SET_BYTES {
            return Err(fail(&format!(
                "key-set-url: the document is over {MAX_KEY_SET_BYTES} bytes"
            )));
        }
        String::from_utf8(bytes.to_vec()).map_err(|_| fail("key-set-url: not UTF-8 text"))
    }
    #[cfg(not(feature = "cli-http"))]
    {
        Err(fail(
            "--key-set-url needs the cli-http feature; pass --keys <file> instead",
        ))
    }
}

fn verify_receipt_cmd(
    json_mode: bool,
    input: &str,
    keys: Option<&Path>,
    key_set_url: Option<&str>,
) -> Result<u8, u8> {
    let text = read_input(input)?;
    let keys = load_keys(keys, key_set_url)?;
    let receipt = if text.trim_start().starts_with('{') {
        parse_signed_receipt(&text)
    } else {
        decode_receipt_header(&text)
    }
    .map_err(|e| fail(&e.to_string()))?;

    match verify_signed_receipt(&receipt, &keys) {
        Ok(()) => {
            let key_id = receipt.signature.key_id.clone();
            let data = json!({"valid": true, "keyId": key_id, "receipt": receipt.receipt});
            print(
                json_mode,
                &data,
                &[
                    format!("valid receipt (key {key_id})"),
                    serde_json::to_string_pretty(&receipt.receipt)
                        .unwrap_or_else(|_| String::from("receipt")),
                ],
            );
            Ok(EXIT_OK)
        }
        Err(failure) => {
            let data = json!({
                "valid": false,
                "keyId": failure.key_id,
                "reason": failure.reason,
            });
            if json_mode {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&data).unwrap_or_default()
                );
            } else {
                eprintln!("tollway: {}", failure.reason);
            }
            Ok(EXIT_FAILURE)
        }
    }
}

fn verify_log_cmd(
    json_mode: bool,
    input: &str,
    keys: Option<&Path>,
    key_set_url: Option<&str>,
) -> Result<u8, u8> {
    let text = read_input(input)?;
    let keys = load_keys(keys, key_set_url)?;
    let results = verify_receipt_log(&text, &keys).map_err(|e| fail(&e.to_string()))?;
    let failed = results.iter().filter(|r| r.is_err()).count();
    let data = json!({
        "valid": failed == 0,
        "total": results.len(),
        "failed": failed,
    });
    let lines = vec![format!("{} receipts, {} failed", results.len(), failed)];
    let code = if failed == 0 { EXIT_OK } else { EXIT_FAILURE };
    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(&data).unwrap_or_default()
        );
    } else {
        for line in lines {
            println!("{line}");
        }
        for (i, result) in results.iter().enumerate() {
            if let Err(failure) = result {
                eprintln!("  [{i}] {}", failure.reason);
            }
        }
    }
    Ok(code)
}

fn decode_header_cmd(json_mode: bool, input: &str) -> Result<u8, u8> {
    let text = read_input(input)?;
    let trimmed = text.trim();
    // Accept a raw value or `Name: value`.
    let (_name, value) = if let Some((name, value)) = trimmed.split_once(':') {
        let name = name.trim();
        if name.eq_ignore_ascii_case(PAYMENT_REQUIRED_HEADER)
            || name.eq_ignore_ascii_case(PAYMENT_SIGNATURE_HEADER)
            || name.eq_ignore_ascii_case(TOLLWAY_RECEIPT_HEADER)
        {
            (name.to_string(), value.trim().to_string())
        } else {
            (String::new(), trimmed.to_string())
        }
    } else {
        (String::new(), trimmed.to_string())
    };

    if let Ok(required) = decode_payment_required(&value) {
        let data = json!({
            "shape": "PAYMENT-REQUIRED",
            "value": required,
        });
        return Ok(print(
            json_mode,
            &data,
            &[
                String::from("PAYMENT-REQUIRED"),
                serde_json::to_string_pretty(&required).unwrap_or_default(),
            ],
        ));
    }
    if let Ok(receipt) = decode_receipt_header(&value) {
        let data = json!({
            "shape": "TOLLWAY-RECEIPT",
            "value": receipt,
        });
        return Ok(print(
            json_mode,
            &data,
            &[
                String::from("TOLLWAY-RECEIPT"),
                serde_json::to_string_pretty(&receipt).unwrap_or_default(),
            ],
        ));
    }
    // PAYMENT-SIGNATURE is a base64 JSON PaymentPayload; decode without a
    // typed model so unknown payloads still print.
    if let Ok(bytes) = base64_decode(&value) {
        if let Ok(payload) = serde_json::from_slice::<Value>(&bytes) {
            let data = json!({
                "shape": "PAYMENT-SIGNATURE",
                "value": payload,
            });
            return Ok(print(
                json_mode,
                &data,
                &[
                    String::from("PAYMENT-SIGNATURE"),
                    serde_json::to_string_pretty(&payload).unwrap_or_default(),
                ],
            ));
        }
    }
    Err(fail(
        "value is not a PAYMENT-REQUIRED, PAYMENT-SIGNATURE or TOLLWAY-RECEIPT header",
    ))
}

fn base64_decode(value: &str) -> Result<Vec<u8>, ()> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD
        .decode(value.trim().trim_end_matches('='))
        .or_else(|_| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(value.trim().trim_end_matches('='))
        })
        .map_err(|_| ())
}

fn policy_check_cmd(json_mode: bool, input: &str) -> Result<u8, u8> {
    let text = read_input(input)?;
    match Policy::load_str(&text) {
        Ok(policy) => {
            let data = json!({
                "valid": true,
                "policyVersion": policy.policy_version,
                "budgets": policy.budgets,
            });
            Ok(print(
                json_mode,
                &data,
                &[
                    String::from("valid policy"),
                    format!("  version {}", policy.policy_version),
                    format!(
                        "  budgets {}",
                        serde_json::to_string(&policy.budgets).unwrap_or_default()
                    ),
                ],
            ))
        }
        Err(e) => {
            if json_mode {
                println!("{}", json!({"valid": false, "reason": e.to_string()}));
            } else {
                eprintln!("tollway: {e}");
            }
            Ok(EXIT_FAILURE)
        }
    }
}

fn policy_simulate_cmd(
    json_mode: bool,
    policy_input: &str,
    intent_input: &str,
    history: Option<&Path>,
    now: Option<&str>,
) -> Result<u8, u8> {
    let policy_text = read_input(policy_input)?;
    let policy = Policy::load_str(&policy_text).map_err(|e| fail(&e.to_string()))?;
    let intent_text = read_input(intent_input)?;
    let intent: PolicyIntent =
        serde_json::from_str(&intent_text).map_err(|e| fail(&format!("intent: {e}")))?;
    let history: Vec<PolicyHistoryEntry> = match history {
        Some(path) => {
            let text = read_file(path)?;
            serde_json::from_str(&text).map_err(|e| fail(&format!("history: {e}")))?
        }
        None => Vec::new(),
    };
    let now = now.unwrap_or("1970-01-01T00:00:00Z");
    let decision = policy.evaluate(&history, &intent, now);
    let data = policy.simulate(&history, &intent, now);
    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(&data).unwrap_or_default()
        );
    } else if decision.allowed {
        println!("allowed");
    } else {
        println!(
            "refused by {}: {}",
            decision.rule.unwrap_or_else(|| "policy".into()),
            decision.detail.unwrap_or_default()
        );
    }
    Ok(if decision.allowed {
        EXIT_OK
    } else {
        EXIT_FAILURE
    })
}

#[cfg(test)]
mod tests {
    use super::require_https;

    #[test]
    fn only_an_https_url_is_accepted_for_a_key_set() {
        assert!(require_https("https://keys.example/keys.json").is_ok());
        for refused in [
            "keys.json",
            "ftp://x/y",
            "file:///etc/passwd",
            "//keys.example/k",
        ] {
            assert!(require_https(refused).is_err(), "{refused} must be refused");
        }
        // The scheme is compared as a whole, so a look-alike does not pass.
        assert!(require_https("https:/keys.example").is_err());
        assert!(require_https(" https://keys.example").is_err());
    }
}
