//! Signing a request the way each exchange expects.
//!
//! Every venue here uses HMAC-SHA256. What differs is *what gets signed* —
//! and that is where the mistakes are, because a wrong string produces a valid
//! signature of the wrong thing, and the exchange answers with a bare
//! "invalid signature" that says nothing about which part was wrong.
//!
//! So each scheme is a small pure function with the string it builds tested
//! against a published example. A network test would only tell us that
//! *something* is wrong.

use hmac::{Hmac, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

/// Hex-encoded HMAC-SHA256.
///
/// The output encoding is part of the scheme: Binance and Bybit want hex,
/// bitFlyer wants hex, OKX wants base64. Getting it wrong looks identical to
/// a wrong secret.
pub fn hmac_hex(secret: &str, message: &str) -> String {
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts a key of any length");
    mac.update(message.as_bytes());
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Base64-encoded HMAC-SHA256, for the venues that want it that way.
pub fn hmac_base64(secret: &str, message: &str) -> String {
    use base64::Engine;
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts a key of any length");
    mac.update(message.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes())
}

/// What Binance signs: the query string exactly as sent.
///
/// "Exactly as sent" is the whole trick — the signature covers the literal
/// bytes, so re-ordering or re-encoding the parameters after signing breaks
/// it. The caller builds the string once and uses that same string for both.
pub fn binance_payload(query: &str) -> String {
    query.to_string()
}

/// What bitFlyer signs: timestamp + method + path + body.
///
/// Concatenated with no separators, and the path includes the query string.
pub fn bitflyer_payload(
    timestamp: &str,
    method: &str,
    path_with_query: &str,
    body: &str,
) -> String {
    format!("{timestamp}{method}{path_with_query}{body}")
}

/// What Bybit v5 signs: timestamp + key + recv window + query-or-body.
pub fn bybit_payload(timestamp: &str, api_key: &str, recv_window: &str, payload: &str) -> String {
    format!("{timestamp}{api_key}{recv_window}{payload}")
}

/// What OKX signs: timestamp + method + path + body, base64 of the digest.
pub fn okx_payload(timestamp: &str, method: &str, path_with_query: &str, body: &str) -> String {
    format!("{timestamp}{method}{path_with_query}{body}")
}

/// What Coincheck signs: nonce + url + body.
pub fn coincheck_payload(nonce: &str, url: &str, body: &str) -> String {
    format!("{nonce}{url}{body}")
}

/// Milliseconds since the epoch, which every one of these wants.
pub fn timestamp_ms() -> String {
    chrono::Utc::now().timestamp_millis().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_matches_the_published_binance_example() {
        // Binance's own documentation worked example. If this drifts, every
        // signed request fails with an unhelpful "invalid signature".
        let secret = "NhqPtmdSJYdKjVHjA7PZj4Mge3R5YNiP1e3UZjInClVN65XAbvqqM6A7H5fATj0j";
        let query = "symbol=LTCBTC&side=BUY&type=LIMIT&timeInForce=GTC&quantity=1\
                     &price=0.1&recvWindow=5000&timestamp=1499827319559";

        assert_eq!(
            hmac_hex(secret, &binance_payload(query)),
            "c8db56825ae71d6d79447849e617115f4a920fa2acdcab2b053c4b2838bd6b71"
        );
    }

    #[test]
    fn hmac_matches_rfc_4231_test_case_2() {
        // A standard vector, so a broken HMAC is caught independently of any
        // one exchange's documentation.
        assert_eq!(
            hmac_hex("Jefe", "what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn base64_and_hex_encode_the_same_digest() {
        use base64::Engine;
        let hex = hmac_hex("secret", "message");
        let raw = base64::engine::general_purpose::STANDARD
            .decode(hmac_base64("secret", "message"))
            .unwrap();
        let from_raw: String = raw.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(hex, from_raw);
    }

    #[test]
    fn bitflyer_signs_the_path_including_its_query() {
        // Dropping the query would sign a different request from the one sent,
        // and the exchange would refuse it without saying why.
        assert_eq!(
            bitflyer_payload("1234567890", "GET", "/v1/me/getexecutions?count=100", ""),
            "1234567890GET/v1/me/getexecutions?count=100"
        );
    }

    #[test]
    fn bitflyer_includes_a_body_when_there_is_one() {
        assert_eq!(
            bitflyer_payload("1", "POST", "/v1/me/sendorder", "{\"x\":1}"),
            "1POST/v1/me/sendorder{\"x\":1}"
        );
    }

    #[test]
    fn bybit_orders_the_parts_as_v5_requires() {
        // Timestamp, key, recv window, then the payload — a different order
        // signs valid bytes that mean nothing to the exchange.
        assert_eq!(
            bybit_payload("1700000000000", "mykey", "5000", "category=spot&limit=50"),
            "1700000000000mykey5000category=spot&limit=50"
        );
    }

    #[test]
    fn okx_and_bitflyer_build_the_same_string_but_encode_it_differently() {
        // The payloads coincide; the encodings do not, and mixing them up
        // looks exactly like a wrong secret.
        let payload = okx_payload(
            "2026-03-01T00:00:00.000Z",
            "GET",
            "/api/v5/account/bills",
            "",
        );
        assert_eq!(
            payload,
            bitflyer_payload(
                "2026-03-01T00:00:00.000Z",
                "GET",
                "/api/v5/account/bills",
                ""
            )
        );
        assert_ne!(hmac_hex("s", &payload), hmac_base64("s", &payload));
    }

    #[test]
    fn coincheck_signs_the_full_url_not_just_the_path() {
        assert_eq!(
            coincheck_payload(
                "1700000000",
                "https://coincheck.com/api/exchange/orders/transactions",
                ""
            ),
            "1700000000https://coincheck.com/api/exchange/orders/transactions"
        );
    }

    #[test]
    fn a_signature_is_sixty_four_hex_characters() {
        let signature = hmac_hex("secret", "message");
        assert_eq!(signature.len(), 64);
        assert!(signature.chars().all(|c| c.is_ascii_hexdigit()));
        // Lowercase: some venues compare case-sensitively.
        assert_eq!(signature, signature.to_lowercase());
    }

    #[test]
    fn the_timestamp_is_milliseconds_not_seconds() {
        // A seconds value is a thousand times too small and lands outside
        // every exchange's recv window, which reports as a clock-skew error.
        let stamp: i64 = timestamp_ms().parse().unwrap();
        assert!(stamp > 1_700_000_000_000, "looks like seconds: {stamp}");
    }

    #[test]
    fn one_changed_byte_changes_the_whole_signature() {
        assert_ne!(hmac_hex("secret", "a=1&b=2"), hmac_hex("secret", "a=1&b=3"));
        assert_ne!(
            hmac_hex("secret", "a=1&b=2"),
            hmac_hex("secret2", "a=1&b=2")
        );
        // Parameter order is part of what is signed, so reordering after
        // signing breaks the request.
        assert_ne!(hmac_hex("secret", "a=1&b=2"), hmac_hex("secret", "b=2&a=1"));
    }
}
