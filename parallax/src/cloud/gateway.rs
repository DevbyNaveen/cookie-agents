//! The door Enkeon's gateway uses (2026-11-29): hosted computers for people
//! signed in with Enkeon.
//!
//! The gateway has already checked who the person is and what their plan
//! allows. It says so here in four headers, signed with a secret only it and
//! this host hold (`PARALLAX_GATEWAY_SECRET`):
//!
//! - `x-px-owner`: whose computers these are (`enk-` and 24 hex: a hash of the
//!   project and the person, so a host never holds their ids);
//! - `x-px-hours`: the computer-hours their plan allows this month;
//! - `x-px-ts`: when the gateway signed it (epoch seconds);
//! - `x-px-sig`: HMAC-SHA256 over `v1`, the time, the owner, the hours, the
//!   method, the path and the SHA-256 of the body, one per line, in hex.
//!
//! A request older than five minutes, or one already seen, is refused, so a
//! captured request can't be sent again. The owner is a namespace: it sees
//! its own worlds and vaults and nothing else, exactly as an account does.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use ring::hmac;
use sha2::{Digest, Sha256};

pub const OWNER: &str = "x-px-owner";
pub const HOURS: &str = "x-px-hours";
pub const TS: &str = "x-px-ts";
pub const SIG: &str = "x-px-sig";
/// How far a signature's time may be from ours.
pub const WINDOW_SECS: u64 = 300;

#[derive(Debug, Clone, PartialEq)]
pub struct Caller {
    pub owner: String,
    /// Computer-hours this month the plan allows.
    pub hours: u64,
}

/// `enk-` and 24 lowercase hex: what the gateway sends, and nothing that could
/// name another owner's folder.
pub fn valid_owner(o: &str) -> bool {
    o.strip_prefix("enk-").is_some_and(|h| h.len() == 24 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The text the signature covers.
pub fn canonical(ts: u64, owner: &str, hours: u64, method: &str, path: &str, body: &[u8]) -> String {
    format!("v1\n{ts}\n{owner}\n{hours}\n{}\n{path}\n{}", method.to_ascii_uppercase(), hex(&Sha256::digest(body)))
}

pub fn sign(secret: &str, ts: u64, owner: &str, hours: u64, method: &str, path: &str, body: &[u8]) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    hex(hmac::sign(&key, canonical(ts, owner, hours, method, path, body).as_bytes()).as_ref())
}

/// Signatures seen inside the window: each is good once.
fn seen() -> &'static Mutex<HashMap<String, u64>> {
    static S: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// Check a request's four headers. `None` when it carries none of them (it is
/// not the gateway's), `Some(Err)` when it carries them and they are wrong.
pub fn verify(secret: Option<&str>, header: impl Fn(&str) -> Option<String>, method: &str, path: &str, body: &[u8], now: u64) -> Option<Result<Caller, String>> {
    let sig = header(SIG)?;
    Some((|| {
        let secret = secret.ok_or("This host doesn't take hosted computers.")?;
        let owner = header(OWNER).unwrap_or_default();
        if !valid_owner(&owner) {
            return Err("Not a hosted owner.".to_string());
        }
        let hours: u64 = header(HOURS).and_then(|h| h.parse().ok()).ok_or("No hours.")?;
        let ts: u64 = header(TS).and_then(|t| t.parse().ok()).ok_or("No time.")?;
        if ts.abs_diff(now) > WINDOW_SECS {
            return Err("The request is too old (or the clocks disagree).".into());
        }
        let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
        let raw: Vec<u8> = (0..sig.len() / 2).filter_map(|i| u8::from_str_radix(sig.get(i * 2..i * 2 + 2)?, 16).ok()).collect();
        if raw.len() != 32 || hmac::verify(&key, canonical(ts, &owner, hours, method, path, body).as_bytes(), &raw).is_err() {
            return Err("The signature doesn't match.".into());
        }
        let mut s = seen().lock().unwrap();
        s.retain(|_, t| now.saturating_sub(*t) <= WINDOW_SECS * 2);
        if s.insert(sig.to_ascii_lowercase(), now).is_some() {
            return Err("That request was already used.".into());
        }
        Ok(Caller { owner, hours })
    })())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "test-secret-at-least-32-bytes-long!!";
    const OWNER_ID: &str = "enk-0123456789abcdef01234567";

    fn headers(ts: u64, sig: &str) -> impl Fn(&str) -> Option<String> {
        let sig = sig.to_string();
        move |h: &str| match h {
            OWNER => Some(OWNER_ID.into()),
            HOURS => Some("40".into()),
            TS => Some(ts.to_string()),
            SIG => Some(sig.clone()),
            _ => None,
        }
    }

    /// The gateway signs the same text: this vector is checked on both sides.
    #[test]
    fn the_signature_is_the_shared_vector() {
        assert_eq!(
            sign(SECRET, 1_800_000_000, OWNER_ID, 40, "post", "/mcp", br#"{"jsonrpc":"2.0"}"#),
            "65acbbe84491daf8232a6a1d3a00973a3db06ae225fe1c7627c9f6799acde03c"
        );
    }

    #[test]
    fn a_good_request_passes_once_and_a_bad_one_never() {
        let now = 1_800_000_100;
        let body = br#"{"x":1}"#;
        let sig = sign(SECRET, now, OWNER_ID, 40, "POST", "/mcp", body);
        assert_eq!(verify(Some(SECRET), headers(now, &sig), "POST", "/mcp", body, now), Some(Ok(Caller { owner: OWNER_ID.into(), hours: 40 })));
        assert!(verify(Some(SECRET), headers(now, &sig), "POST", "/mcp", body, now).unwrap().is_err(), "a replay is refused");
        let sig2 = sign(SECRET, now - 1, OWNER_ID, 40, "POST", "/mcp", body);
        assert!(verify(Some(SECRET), headers(now - 1, &sig2), "POST", "/mcp", br#"{"x":2}"#, now).unwrap().is_err(), "another body");
        assert!(verify(Some(SECRET), headers(now - 1, &sig2), "GET", "/mcp", body, now).unwrap().is_err(), "another method");
        assert!(verify(Some("another-secret-of-thirty-two-bytes!!"), headers(now - 1, &sig2), "POST", "/mcp", body, now).unwrap().is_err(), "another secret");
        let old = now - WINDOW_SECS - 1;
        let sig3 = sign(SECRET, old, OWNER_ID, 40, "POST", "/mcp", body);
        assert!(verify(Some(SECRET), headers(old, &sig3), "POST", "/mcp", body, now).unwrap().is_err(), "too old");
        assert!(verify(None, headers(now, &sig), "POST", "/mcp", body, now).unwrap().is_err(), "a host without the secret takes nobody");
        assert_eq!(verify(Some(SECRET), |_| None, "POST", "/mcp", body, now), None, "no headers: not the gateway");
    }

    #[test]
    fn owners_are_hashes_not_paths() {
        assert!(valid_owner(OWNER_ID));
        for bad in ["enk-../../etc", "local", "*", "enk-0123456789ABCDEF01234567", "enk-0123", ""] {
            assert!(!valid_owner(bad), "{bad}");
        }
    }
}
