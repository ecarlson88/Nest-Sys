//! The HTTPS calls to Spotify, one request at a time and each with limits:
//! a time for the whole call, a size for what is read back, and no redirects.
//! The base URLs are injected so that tests can use a local server.

use crate::net::{Outcome, Problem, Request};
use crate::{api, art};
use std::io::Read;
use std::time::Duration;

/// The whole of one call: connecting, sending and reading the answer.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// The most a JSON answer may be.
pub const JSON_MAX_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug)]
pub struct Endpoints {
    /// Where `/v1/me/player` is, without a trailing slash.
    pub api: String,
    /// Where `/api/token` is, without a trailing slash.
    pub accounts: String,
    /// Refuse any URL that is not `https://`.
    pub require_https: bool,
}

impl Endpoints {
    pub fn spotify() -> Endpoints {
        Endpoints {
            api: "https://api.spotify.com".into(),
            accounts: "https://accounts.spotify.com".into(),
            require_https: true,
        }
    }
}

/// What a token request gave.
#[derive(Clone, PartialEq)]
pub struct Token {
    pub access: String,
    pub expires_in_s: u64,
    /// Spotify sends a new refresh token now and then.
    pub refresh: Option<String>,
}

// By hand, so that no log or panic text can carry a token.
impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Token").field("expires_in_s", &self.expires_in_s).finish_non_exhaustive()
    }
}

/// The access token was refused (401): refresh it and ask again.
#[derive(Debug)]
pub struct Unauthorized;

pub struct Client {
    agent: ureq::Agent,
    endpoints: Endpoints,
}

/// Why a body could not be had.
enum BodyError {
    TooBig,
    Io,
}

impl Client {
    pub fn new(endpoints: Endpoints) -> Client {
        Client::with_timeout(endpoints, TIMEOUT)
    }

    pub fn with_timeout(endpoints: Endpoints, timeout: Duration) -> Client {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .https_only(endpoints.require_https)
            .build();
        Client { agent: ureq::Agent::new_with_config(config), endpoints }
    }

    /// Where Spotify's account pages are, without a trailing slash.
    pub fn accounts(&self) -> &str {
        &self.endpoints.accounts
    }

    /// `POST <accounts>/api/token`: the refresh grant with the Client ID (PKCE needs no secret).
    pub fn refresh(&self, client_id: &str, refresh_token: &str) -> Result<Token, Outcome> {
        self.token_request(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", client_id),
        ])
    }

    /// `POST <accounts>/api/token`: the code from a sign-in, with its PKCE verifier. Spotify
    /// must send a refresh token with it: without one there is nothing to keep.
    pub fn exchange_code(&self, client_id: &str, code: &str, verifier: &str) -> Result<Token, Outcome> {
        let token = self.token_request(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", crate::signin::REDIRECT_URI),
            ("client_id", client_id),
            ("code_verifier", verifier),
        ])?;
        if token.refresh.is_none() {
            return Err(Outcome::Failed(Problem::Server));
        }
        Ok(token)
    }

    fn token_request(&self, form: &[(&str, &str)]) -> Result<Token, Outcome> {
        let url = format!("{}/api/token", self.endpoints.accounts);
        let mut response =
            self.agent.post(&url).send_form(form.iter().copied()).map_err(|_| Outcome::Failed(Problem::Offline))?;
        let status = response.status().as_u16();
        let retry_after = retry_after(&response);
        let body = read_limited(response.body_mut(), JSON_MAX_BYTES).map_err(|e| failed(&e))?;
        if status != 200 {
            return Err(api::refresh_failure(status, retry_after, &body));
        }
        let (access, expires_in_s, refresh) = api::parse_token(&body).map_err(|_| Outcome::Failed(Problem::Server))?;
        Ok(Token { access, expires_in_s, refresh })
    }

    /// A poll, a command or an art download. A 401 is `Err(Unauthorized)` so that the
    /// caller can refresh; everything else is an outcome.
    pub fn send(&self, access_token: &str, request: &Request) -> Result<Outcome, Unauthorized> {
        let bearer = format!("Bearer {access_token}");
        let api = &self.endpoints.api;
        let response = match request {
            Request::Art(url) => return Ok(self.art(url)),
            Request::Poll => self
                .agent
                .get(&format!("{api}/v1/me/player?additional_types=episode"))
                .header("Authorization", &bearer)
                .call(),
            Request::Play => {
                self.agent.put(&format!("{api}/v1/me/player/play")).header("Authorization", &bearer).send_empty()
            }
            Request::Pause => {
                self.agent.put(&format!("{api}/v1/me/player/pause")).header("Authorization", &bearer).send_empty()
            }
            Request::Next => {
                self.agent.post(&format!("{api}/v1/me/player/next")).header("Authorization", &bearer).send_empty()
            }
            Request::Previous => {
                self.agent.post(&format!("{api}/v1/me/player/previous")).header("Authorization", &bearer).send_empty()
            }
            Request::Volume(percent) => self
                .agent
                .put(&format!("{api}/v1/me/player/volume?volume_percent={}", (*percent).min(100)))
                .header("Authorization", &bearer)
                .send_empty(),
        };
        let mut response = match response {
            Ok(r) => r,
            Err(_) => return Ok(Outcome::Failed(Problem::Offline)),
        };
        let status = response.status().as_u16();
        if status == 401 {
            return Err(Unauthorized);
        }
        let retry = retry_after(&response);
        let is_poll = matches!(request, Request::Poll);
        if is_poll && status == 200 {
            return Ok(match read_limited(response.body_mut(), JSON_MAX_BYTES) {
                Ok(body) => api::parse_player(&body)
                    .map(|p| Outcome::Player(Some(p)))
                    .unwrap_or(Outcome::Failed(Problem::Server)),
                Err(e) => failed(&e),
            });
        }
        if is_poll {
            return Ok(api::poll_outcome(status, retry));
        }
        // Only a 403's body matters: it says whether Premium is the reason.
        let reason = if status == 403 {
            read_limited(response.body_mut(), JSON_MAX_BYTES).ok().and_then(|b| api::error_reason(&b))
        } else {
            None
        };
        Ok(api::command_outcome(status, retry, reason.as_deref()))
    }

    /// The image at `url`, decoded; no token goes to the image host.
    fn art(&self, url: &str) -> Outcome {
        let Ok(mut response) = self.agent.get(url).call() else { return Outcome::Art(None) };
        let status = response.status().as_u16();
        if status == 429 {
            return Outcome::RateLimited { retry_after_ms: retry_after(&response) };
        }
        if status != 200 {
            return Outcome::Art(None);
        }
        let image = read_limited(response.body_mut(), art::ART_MAX_BYTES).ok().and_then(|b| art::decode(&b).ok());
        Outcome::Art(image)
    }
}

fn failed(e: &BodyError) -> Outcome {
    Outcome::Failed(match e {
        BodyError::TooBig => Problem::Server,
        BodyError::Io => Problem::Offline,
    })
}

fn retry_after(response: &ureq::http::Response<ureq::Body>) -> u64 {
    api::retry_after_ms(response.headers().get("retry-after").and_then(|v| v.to_str().ok()))
}

/// Reads at most `max` bytes; stops after one byte too many, never reading on.
fn read_limited(body: &mut ureq::Body, max: usize) -> Result<Vec<u8>, BodyError> {
    let mut bytes = Vec::new();
    body.as_reader().take(max as u64 + 1).read_to_end(&mut bytes).map_err(|_| BodyError::Io)?;
    if bytes.len() > max {
        return Err(BodyError::TooBig);
    }
    Ok(bytes)
}
