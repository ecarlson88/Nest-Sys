//! The rules of signing in from a phone: PKCE, the `state` that carries the
//! unit's address through Spotify and the relay page, the one-time key on the
//! QR code's URL, and one sign-in attempt at a time. No network, no clock and
//! no randomness of its own: all three are passed in.

use std::net::{Ipv4Addr, SocketAddrV4};

use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine;
use sha2::{Digest, Sha256};

pub const PORT: u16 = 8480;
pub const REDIRECT_URI: &str = "https://ecarlson88.github.io/Nest-Sys/spotify/callback/";
pub const SCOPES: &str = "user-read-playback-state user-modify-playback-state";
/// How long the phone has to come back from Spotify.
pub const ATTEMPT_MS: u64 = 600_000;

/// Fresh random bytes: the real one reads /dev/urandom, tests give fixed ones.
pub type Random = dyn FnMut(&mut [u8]);

/// Random bytes from the system. A sign-in cannot be made safe without them, so
/// when they cannot be had this stops the thread, which the caller checks for
/// first with `system_random_works`.
pub fn system_random(bytes: &mut [u8]) {
    use std::io::Read;
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(bytes)).expect("the system's random bytes");
}

/// Whether `system_random` can be had here.
pub fn system_random_works() -> bool {
    use std::io::Read;
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut [0u8; 1])).is_ok()
}

/// The most a `state` may be (the relay's `STATE_MAX`).
const STATE_MAX: usize = 128;
/// The most a code from Spotify may be.
const CODE_MAX: usize = 2048;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Comparing without stopping at the first difference.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// Everything but the unreserved characters, as `%XX`.
pub fn pct_encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The Client ID as Spotify writes it: 32 hexadecimal digits, trimmed and in lower case.
pub fn client_id_ok(input: &str) -> Option<String> {
    let id = input.trim().to_ascii_lowercase();
    (id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())).then_some(id)
}

/// The state Spotify hands back: base64url, without padding, of `<nonce hex>.<ip>:<port>`.
pub fn state_for(nonce: &[u8; 16], address: Ipv4Addr) -> String {
    B64.encode(format!("{}.{}:{}", hex(nonce), address, PORT))
}

fn octet(s: &str) -> Option<u8> {
    let plain =
        !s.is_empty() && s.len() <= 3 && s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0'));
    plain.then(|| s.parse().ok()).flatten()
}

fn is_private(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 10 || (a == 172 && (16..=31).contains(&b)) || (a == 192 && b == 168)
}

/// The unit's address in a state, by the rules of the relay page (relay.js) and
/// the table they share (cases.json): the one spelling `state_for` writes, and a
/// private IPv4 address only.
pub fn address_in(state: &str) -> Option<SocketAddrV4> {
    if state.is_empty() || state.len() > STATE_MAX {
        return None;
    }
    let bytes = B64.decode(state).ok()?;
    // Only the one spelling the app writes: no stray bits at the end.
    if B64.encode(&bytes) != state {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    let (nonce, rest) = text.split_once('.')?;
    if nonce.len() != 32 || !nonce.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let (ip, port) = rest.split_once(':')?;
    let parts: Vec<&str> = ip.split('.').collect();
    let [a, b, c, d] = parts[..] else { return None };
    let ip = Ipv4Addr::new(octet(a)?, octet(b)?, octet(c)?, octet(d)?);
    let plain_port =
        !port.is_empty() && port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit()) && !port.starts_with('0');
    let port: u16 = if plain_port { port.parse().ok()? } else { return None };
    is_private(ip).then(|| SocketAddrV4::new(ip, port))
}

/// `base64url(sha256(verifier))`, without padding.
pub fn pkce_challenge(verifier: &str) -> String {
    B64.encode(Sha256::digest(verifier.as_bytes()))
}

/// Spotify's authorize page for this attempt.
pub fn authorize_url(accounts: &str, client_id: &str, challenge: &str, state: &str) -> String {
    format!(
        "{accounts}/authorize?client_id={}&response_type=code&redirect_uri={}&scope={}\
         &code_challenge_method=S256&code_challenge={}&state={}",
        pct_encode(client_id),
        pct_encode(REDIRECT_URI),
        pct_encode(SCOPES),
        pct_encode(challenge),
        pct_encode(state),
    )
}

struct Attempt {
    state: String,
    verifier: String,
    client_id: String,
    started_ms: u64,
    /// Answered once (granted or declined); nothing more is taken from it.
    spent: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    BadKey,
    BadClientId,
    NoAttempt,
    WrongState,
    Used,
    Expired,
    Declined,
}

/// What the sign-in earned: to be traded for tokens.
pub struct Granted {
    pub client_id: String,
    pub code: String,
    pub verifier: String,
}

// By hand, so that no log or panic text can carry the code or the verifier.
impl std::fmt::Debug for Granted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Granted").field("client_id", &self.client_id).finish_non_exhaustive()
    }
}

pub struct SignIn {
    key: String,
    address: Ipv4Addr,
    attempt: Option<Attempt>,
}

impl SignIn {
    pub fn new(address: Ipv4Addr, random: &mut Random) -> SignIn {
        let mut key = [0u8; 12];
        random(&mut key);
        SignIn { key: hex(&key), address, attempt: None }
    }

    /// The page the QR code opens.
    pub fn setup_url(&self) -> String {
        format!("http://{}:{PORT}/setup?k={}", self.address, self.key)
    }

    /// The one-time key in the setup URL.
    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn key_ok(&self, k: &str) -> bool {
        same(&self.key, k)
    }

    /// The form was sent: starts an attempt (replacing any other) and gives Spotify's authorize URL.
    pub fn start(
        &mut self,
        k: &str,
        client_id: &str,
        accounts: &str,
        now_ms: u64,
        random: &mut Random,
    ) -> Result<String, Refusal> {
        if !self.key_ok(k) {
            return Err(Refusal::BadKey);
        }
        let client_id = client_id_ok(client_id).ok_or(Refusal::BadClientId)?;
        let mut nonce = [0u8; 16];
        let mut secret = [0u8; 32];
        random(&mut nonce);
        random(&mut secret);
        let state = state_for(&nonce, self.address);
        let verifier = B64.encode(secret);
        let url = authorize_url(accounts, &client_id, &pkce_challenge(&verifier), &state);
        self.attempt = Some(Attempt { state, verifier, client_id, started_ms: now_ms, spent: false });
        Ok(url)
    }

    /// Spotify's answer came back through the relay: exactly one of `code` and `error`.
    pub fn callback(
        &mut self,
        code: Option<&str>,
        error: Option<&str>,
        state: &str,
        now_ms: u64,
    ) -> Result<Granted, Refusal> {
        let attempt = self.attempt.as_mut().ok_or(Refusal::NoAttempt)?;
        let shaped = match (code, error) {
            (Some(c), None) => {
                !c.is_empty()
                    && c.len() <= CODE_MAX
                    && c.bytes().all(|b| b.is_ascii_alphanumeric() || b"._~-".contains(&b))
            }
            (None, Some(e)) => !e.is_empty() && e.len() <= 64 && e.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'),
            _ => false,
        };
        if !shaped || !same(&attempt.state, state) {
            return Err(Refusal::WrongState);
        }
        if attempt.spent {
            return Err(Refusal::Used);
        }
        if now_ms.saturating_sub(attempt.started_ms) >= ATTEMPT_MS {
            return Err(Refusal::Expired);
        }
        attempt.spent = true;
        match code {
            Some(code) => Ok(Granted {
                client_id: attempt.client_id.clone(),
                code: code.to_string(),
                verifier: std::mem::take(&mut attempt.verifier),
            }),
            None => Err(Refusal::Declined),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
    use base64::Engine;

    const ACCOUNTS: &str = "https://accounts.spotify.com";
    const ID: &str = "0123456789abcdef0123456789abcdef";
    const HOME: Ipv4Addr = Ipv4Addr::new(192, 168, 0, 3);

    /// Bytes 0, 1, 2, ... then on from where it left off.
    fn counting() -> impl FnMut(&mut [u8]) {
        let mut n = 0u8;
        move |bytes: &mut [u8]| {
            for b in bytes {
                *b = n;
                n = n.wrapping_add(1);
            }
        }
    }

    fn b64(text: &str) -> String {
        B64.encode(text)
    }

    fn cases() -> serde_json::Value {
        serde_json::from_str(include_str!("../../../docs/spotify/callback/cases.json")).unwrap()
    }

    fn param<'a>(url: &'a str, name: &str) -> &'a str {
        let query = url.split_once('?').unwrap().1;
        query.split('&').find_map(|p| p.strip_prefix(&format!("{name}="))).unwrap()
    }

    /// A sign-in with an attempt started at `now_ms`: the sign-in, the URL and the state.
    fn started(now_ms: u64) -> (SignIn, String, String) {
        let mut random = counting();
        let mut s = SignIn::new(HOME, &mut random);
        let k = s.setup_url().rsplit('=').next().unwrap().to_string();
        let url = s.start(&k, ID, ACCOUNTS, now_ms, &mut random).unwrap();
        let state = param(&url, "state").to_string();
        (s, url, state)
    }

    #[test]
    fn the_key_is_readable_and_the_system_random_is_random() {
        let mut random = counting();
        let s = SignIn::new(HOME, &mut random);
        assert_eq!(s.key(), "000102030405060708090a0b");
        let (mut a, mut b) = ([0u8; 16], [0u8; 16]);
        system_random(&mut a);
        system_random(&mut b);
        assert_ne!(a, b);
        assert_ne!(a, [0u8; 16]);
    }

    #[test]
    fn pkce_matches_rfc_7636() {
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn states_agree_with_the_relays_cases() {
        let c = cases();
        let nonce = c["nonce"].as_str().unwrap();
        for pair in c["accepted"].as_array().unwrap() {
            let (address, expect) = (pair[0].as_str().unwrap(), pair[1].as_str().unwrap());
            let got = address_in(&b64(&format!("{nonce}.{address}"))).map(|a| a.to_string());
            assert_eq!(got.as_deref(), Some(expect), "{address}");
        }
        for address in c["refused_addresses"].as_array().unwrap() {
            let address = address.as_str().unwrap();
            assert_eq!(address_in(&b64(&format!("{nonce}.{address}"))), None, "{address}");
        }
        for text in c["refused_texts"].as_array().unwrap() {
            let text = text.as_str().unwrap();
            assert_eq!(address_in(&b64(text)), None, "{text:?}");
        }
        for raw in c["refused_states"].as_array().unwrap() {
            let raw = raw.as_str().unwrap();
            assert_eq!(address_in(raw), None, "{raw:?}");
        }
        let long = format!("{}A", b64(&format!("{nonce}.192.168.0.3:8480")).repeat(4));
        assert_eq!(address_in(&long), None, "longer than 128");
    }

    #[test]
    fn a_state_the_app_makes_is_one_it_accepts() {
        let state = state_for(&[7u8; 16], HOME);
        assert_eq!(address_in(&state), Some(SocketAddrV4::new(HOME, PORT)));
        assert_eq!(B64.decode(&state).unwrap(), format!("{}.192.168.0.3:8480", "07".repeat(16)).into_bytes());
        // A public address is not one the relay would forward to, so none is made for it.
        assert_eq!(address_in(&state_for(&[7u8; 16], Ipv4Addr::new(8, 8, 8, 8))), None);
    }

    #[test]
    fn a_state_is_the_one_spelling_the_app_writes() {
        let good = state_for(&[1u8; 16], HOME);
        assert_eq!(address_in(&format!("{good}=")), None, "padding");
        assert_eq!(address_in(&good.to_uppercase()), None);
        let upper = b64(&format!("{}.192.168.0.3:8480", "AB".repeat(16)));
        assert_eq!(address_in(&upper), None, "upper-case nonce");
        assert_eq!(address_in(&"A".repeat(129)), None);
    }

    #[test]
    fn client_ids() {
        assert_eq!(
            client_id_ok(" 0123456789ABCDEF0123456789abcdef ").as_deref(),
            Some("0123456789abcdef0123456789abcdef")
        );
        for bad in ["", &ID[..31], &format!("{ID}0"), "g123456789abcdef0123456789abcdef", "\"><script>"] {
            assert_eq!(client_id_ok(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_setup_url_carries_a_24_digit_key() {
        let mut random = counting();
        let s = SignIn::new(HOME, &mut random);
        assert_eq!(s.setup_url(), "http://192.168.0.3:8480/setup?k=000102030405060708090a0b");
        assert!(s.key_ok("000102030405060708090a0b"));
        for wrong in ["", "000102030405060708090a0c", "000102030405060708090a0", "000102030405060708090a0b0"] {
            assert!(!s.key_ok(wrong), "{wrong:?}");
        }
    }

    #[test]
    fn a_form_starts_an_attempt() {
        let (_, url, state) = started(0);
        assert!(url.starts_with("https://accounts.spotify.com/authorize?"), "{url}");
        let names: Vec<&str> =
            url.split_once('?').unwrap().1.split('&').map(|p| p.split('=').next().unwrap()).collect();
        assert_eq!(
            names,
            ["client_id", "response_type", "redirect_uri", "scope", "code_challenge_method", "code_challenge", "state"]
        );
        assert_eq!(param(&url, "client_id"), ID);
        assert_eq!(param(&url, "response_type"), "code");
        assert_eq!(
            param(&url, "redirect_uri"),
            "https%3A%2F%2Fecarlson88.github.io%2FNest-Sys%2Fspotify%2Fcallback%2F"
        );
        assert_eq!(param(&url, "scope"), "user-read-playback-state%20user-modify-playback-state");
        assert_eq!(param(&url, "code_challenge_method"), "S256");
        assert_eq!(address_in(&state), Some(SocketAddrV4::new(HOME, PORT)));
    }

    #[test]
    fn a_form_is_refused_without_the_key_or_with_a_bad_id() {
        let mut random = counting();
        let mut s = SignIn::new(HOME, &mut random);
        let k = s.setup_url().rsplit('=').next().unwrap().to_string();
        assert_eq!(s.start("nope", ID, ACCOUNTS, 0, &mut random).unwrap_err(), Refusal::BadKey);
        assert_eq!(s.start(&k, "", ACCOUNTS, 0, &mut random).unwrap_err(), Refusal::BadClientId);
        assert_eq!(s.start(&k, "\"><script>", ACCOUNTS, 0, &mut random).unwrap_err(), Refusal::BadClientId);
        let state = state_for(&[0u8; 16], HOME);
        assert_eq!(s.callback(Some("C"), None, &state, 1).unwrap_err(), Refusal::NoAttempt);
    }

    #[test]
    fn the_callback_gives_back_what_the_attempt_made() {
        let (mut s, url, state) = started(0);
        let granted = s.callback(Some("CODE"), None, &state, 1_000).unwrap();
        assert_eq!((granted.client_id.as_str(), granted.code.as_str()), (ID, "CODE"));
        assert_eq!(pkce_challenge(&granted.verifier), param(&url, "code_challenge"));
        assert_eq!(granted.verifier.len(), 43);
    }

    #[test]
    fn the_callback_is_refused_when_wrong() {
        let (mut s, _, state) = started(1_000);
        let other = state_for(&[9u8; 16], HOME);
        assert_eq!(s.callback(Some("C"), None, &other, 2_000).unwrap_err(), Refusal::WrongState);
        assert_eq!(s.callback(Some("C"), Some("access_denied"), &state, 2_000).unwrap_err(), Refusal::WrongState);
        assert_eq!(s.callback(None, None, &state, 2_000).unwrap_err(), Refusal::WrongState);
        assert_eq!(s.callback(Some(&"a".repeat(2049)), None, &state, 2_000).unwrap_err(), Refusal::WrongState);
        assert_eq!(s.callback(Some("a b"), None, &state, 2_000).unwrap_err(), Refusal::WrongState);
        // None of that spent the attempt.
        assert!(s.callback(Some("CODE"), None, &state, 1_000 + ATTEMPT_MS - 1).is_ok());
        assert_eq!(s.callback(Some("CODE"), None, &state, 1_000 + ATTEMPT_MS).unwrap_err(), Refusal::Used);
    }

    #[test]
    fn an_attempt_expires() {
        let (mut s, _, state) = started(1_000);
        assert_eq!(s.callback(Some("C"), None, &state, 1_000 + ATTEMPT_MS).unwrap_err(), Refusal::Expired);
    }

    #[test]
    fn a_declined_sign_in_is_declined_and_spent() {
        let (mut s, _, state) = started(0);
        assert_eq!(s.callback(None, Some("access_denied"), &state, 5).unwrap_err(), Refusal::Declined);
        assert_eq!(s.callback(Some("CODE"), None, &state, 6).unwrap_err(), Refusal::Used);
    }

    #[test]
    fn a_second_start_replaces_the_first() {
        let mut random = counting();
        let mut s = SignIn::new(HOME, &mut random);
        let k = s.setup_url().rsplit('=').next().unwrap().to_string();
        let first = param(&s.start(&k, ID, ACCOUNTS, 0, &mut random).unwrap(), "state").to_string();
        let second = param(&s.start(&k, ID, ACCOUNTS, 1, &mut random).unwrap(), "state").to_string();
        assert_ne!(first, second);
        assert_eq!(s.callback(Some("C"), None, &first, 2).unwrap_err(), Refusal::WrongState);
        assert!(s.callback(Some("C"), None, &second, 2).is_ok());
    }
}
