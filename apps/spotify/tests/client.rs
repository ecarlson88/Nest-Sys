//! The HTTPS client against a local mock server (plain HTTP, base URLs
//! injected), so no test touches Spotify.

mod mock;

use mock::{dead_base, Mock, Response};
use nest_ui::canvas::Image;
use spotify::client::{Client, Endpoints, Token, Unauthorized};
use spotify::net::{Outcome, Problem, Request};
use std::time::{Duration, Instant};

const ART: &[u8] = include_bytes!("data/art.jpg");
const PLAYER: &str = r#"{"device":{"supports_volume":true,"volume_percent":40},"is_playing":true,
    "progress_ms":1,"item":{"id":"i","name":"Time","artists":[{"name":"A"}],"duration_ms":9,
    "album":{"images":[{"url":"u","width":300}]}}}"#;

fn endpoints(base: &str) -> Endpoints {
    Endpoints { api: base.into(), accounts: base.into(), require_https: false }
}

fn client(mock: &Mock) -> Client {
    Client::new(endpoints(&mock.base))
}

fn send(client: &Client, request: Request) -> Outcome {
    client.send("abc", &request).unwrap_or_else(|Unauthorized| panic!("unauthorized"))
}

fn art_of(outcome: Outcome) -> Option<Image> {
    match outcome {
        Outcome::Art(img) => img,
        other => panic!("not art: {other:?}"),
    }
}

#[test]
fn poll_sends_the_bearer_token_and_reads_the_player() {
    let mock = Mock::always(200, PLAYER);
    let outcome = send(&client(&mock), Request::Poll);
    let r = &mock.requests()[0];
    assert_eq!((r.method.as_str(), r.path.as_str()), ("GET", "/v1/me/player?additional_types=episode"));
    assert_eq!(r.header("authorization"), Some("Bearer abc"));
    match outcome {
        Outcome::Player(Some(p)) => assert_eq!(p.track.unwrap().name, "Time"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn each_command_is_its_own_request() {
    let mock = Mock::always(204, "");
    let c = client(&mock);
    for (request, method, path) in [
        (Request::Play, "PUT", "/v1/me/player/play"),
        (Request::Pause, "PUT", "/v1/me/player/pause"),
        (Request::Next, "POST", "/v1/me/player/next"),
        (Request::Previous, "POST", "/v1/me/player/previous"),
        (Request::Volume(35), "PUT", "/v1/me/player/volume?volume_percent=35"),
    ] {
        assert_eq!(send(&c, request), Outcome::Done);
        let r = mock.requests().pop().unwrap();
        assert_eq!((r.method.as_str(), r.path.as_str()), (method, path));
        assert_eq!(r.header("authorization"), Some("Bearer abc"));
    }
    assert_eq!(mock.requests().len(), 5);
}

#[test]
fn a_204_poll_is_nothing_playing() {
    let mock = Mock::always(204, "");
    assert_eq!(send(&client(&mock), Request::Poll), Outcome::Player(None));
}

#[test]
fn status_codes_map_through_the_table() {
    let c = |mock: &Mock| client(mock);
    let m = Mock::serve(|_| Response::status(429).header("Retry-After", "12"));
    assert_eq!(send(&c(&m), Request::Poll), Outcome::RateLimited { retry_after_ms: 12_000 });
    assert_eq!(send(&c(&m), Request::Next), Outcome::RateLimited { retry_after_ms: 12_000 });
    let m = Mock::always(403, r#"{"error":{"status":403,"reason":"PREMIUM_REQUIRED"}}"#);
    assert_eq!(send(&c(&m), Request::Pause), Outcome::Failed(Problem::Premium));
    let m = Mock::always(500, "");
    assert_eq!(send(&c(&m), Request::Poll), Outcome::Failed(Problem::Server));
    let m = Mock::always(404, r#"{"error":{"reason":"NO_ACTIVE_DEVICE"}}"#);
    assert_eq!(send(&c(&m), Request::Play), Outcome::Done);
}

#[test]
fn a_redirect_is_not_followed() {
    let m = Mock::serve(|_| Response::status(302).header("Location", "/elsewhere"));
    assert_eq!(send(&client(&m), Request::Poll), Outcome::Failed(Problem::Server));
    assert_eq!(m.requests().len(), 1);
}

#[test]
fn a_401_is_unauthorized() {
    let mock = Mock::always(401, r#"{"error":{"status":401,"message":"The access token expired"}}"#);
    assert!(matches!(client(&mock).send("abc", &Request::Poll), Err(Unauthorized)));
    assert!(matches!(client(&mock).send("abc", &Request::Pause), Err(Unauthorized)));
}

#[test]
fn a_refresh_sends_client_id_and_no_secret() {
    let mock = Mock::always(200, r#"{"access_token":"NEW","expires_in":3600,"refresh_token":"ROT"}"#);
    let token = client(&mock).refresh("cid & 1", "re=fresh").unwrap();
    let Token { access, expires_in_s, refresh } = token;
    assert_eq!((access.as_str(), expires_in_s, refresh.as_deref()), ("NEW", 3600, Some("ROT")));
    let r = &mock.requests()[0];
    assert_eq!((r.method.as_str(), r.path.as_str()), ("POST", "/api/token"));
    assert_eq!(r.header("authorization"), None);
    assert!(r.header("content-type").unwrap().starts_with("application/x-www-form-urlencoded"));
    let body = String::from_utf8(r.body.clone()).unwrap();
    assert!(body.contains("grant_type=refresh_token"), "{body}");
    assert!(body.contains("refresh_token=re%3Dfresh"), "{body}");
    assert!(body.contains("client_id=cid%20%26%201") || body.contains("client_id=cid+%26+1"), "{body}");
    assert!(!body.contains("client_secret"));
}

#[test]
fn invalid_grant_is_sign_in_expired() {
    let mock = Mock::always(400, r#"{"error":"invalid_grant","error_description":"Refresh token revoked"}"#);
    assert_eq!(client(&mock).refresh("c", "r").unwrap_err(), Outcome::SignInExpired);
}

#[test]
fn a_refresh_with_no_network_is_offline() {
    let c = Client::new(endpoints(&dead_base()));
    assert_eq!(c.refresh("c", "r").unwrap_err(), Outcome::Failed(Problem::Offline));
}

#[test]
fn a_dead_port_is_offline() {
    let c = Client::new(endpoints(&dead_base()));
    assert_eq!(send(&c, Request::Poll), Outcome::Failed(Problem::Offline));
    assert_eq!(send(&c, Request::Volume(3)), Outcome::Failed(Problem::Offline));
}

#[test]
fn a_stalled_server_times_out_as_offline() {
    let mock = Mock::serve(|_| Response::stall());
    let limit = Duration::from_millis(300);
    let c = Client::with_timeout(endpoints(&mock.base), limit);
    let start = Instant::now();
    assert_eq!(send(&c, Request::Poll), Outcome::Failed(Problem::Offline));
    assert!(start.elapsed() < limit * 2, "{:?}", start.elapsed());
}

#[test]
fn a_json_body_over_the_limit_is_a_server_problem() {
    let big = format!(r#"{{"x":"{}"}}"#, "a".repeat(1 << 20));
    let mock = Mock::always(200, &big);
    assert_eq!(send(&client(&mock), Request::Poll), Outcome::Failed(Problem::Server));
    let mock = Mock::serve(|_| Response::endless(200));
    assert_eq!(send(&client(&mock), Request::Poll), Outcome::Failed(Problem::Server));
    std::thread::sleep(Duration::from_millis(200));
    assert!(mock.endless_bytes() < 1 << 20, "{} bytes", mock.endless_bytes());
}

#[test]
fn art_is_downloaded_and_decoded() {
    let mock = Mock::serve(|_| Response::bytes(200, ART.to_vec()));
    let img = art_of(send(&client(&mock), Request::Art(format!("{}/img/a.jpg", mock.base)))).unwrap();
    assert_eq!((img.width(), img.height()), (spotify::art::ART_PX, spotify::art::ART_PX));
    let r = &mock.requests()[0];
    assert_eq!(r.path, "/img/a.jpg");
    assert_eq!(r.header("authorization"), None, "the token is not sent to the image host");
}

#[test]
fn bad_art_is_no_art() {
    let png = b"\x89PNG\r\n\x1a\n not really".to_vec();
    let cut = ART[..ART.len() / 2].to_vec();
    let cases = vec![
        Mock::serve(move |_| Response::bytes(200, png.clone())),
        Mock::serve(move |_| Response::bytes(200, cut.clone())),
        Mock::serve(|_| Response::endless(200)),
        Mock::always(404, ""),
        Mock::serve(|_| Response::status(302).header("Location", "/other")),
        Mock::serve(|_| Response::bytes(200, vec![0u8; 600 * 1024])),
    ];
    for mock in &cases {
        let start = Instant::now();
        let out = send(&client(mock), Request::Art(format!("{}/a.jpg", mock.base)));
        assert!(art_of(out).is_none());
        assert!(start.elapsed() < Duration::from_secs(5));
    }
    assert_eq!(cases[4].requests().len(), 1, "the redirect was not followed");
    assert!(cases[2].endless_bytes() < 1 << 20);
}

#[test]
fn art_over_http_is_refused_when_https_is_required() {
    let mock = Mock::serve(|_| Response::bytes(200, ART.to_vec()));
    let c = Client::new(Endpoints { require_https: true, ..endpoints(&mock.base) });
    assert!(art_of(send(&c, Request::Art(format!("{}/a.jpg", mock.base)))).is_none());
    assert!(mock.requests().is_empty());
}

#[test]
fn a_429_on_art_is_a_429() {
    let mock = Mock::serve(|_| Response::status(429).header("Retry-After", "30"));
    let out = send(&client(&mock), Request::Art(format!("{}/a.jpg", mock.base)));
    assert_eq!(out, Outcome::RateLimited { retry_after_ms: 30_000 });
}

#[test]
fn a_code_is_traded_with_the_verifier_and_no_secret() {
    let mock = Mock::always(200, r#"{"access_token":"A","expires_in":3600,"refresh_token":"R"}"#);
    let token = client(&mock).exchange_code("cid", "CODE", "VERIFIER").unwrap();
    assert_eq!((token.access.as_str(), token.refresh.as_deref()), ("A", Some("R")));
    let r = &mock.requests()[0];
    assert_eq!((r.method.as_str(), r.path.as_str()), ("POST", "/api/token"));
    assert_eq!(r.header("authorization"), None);
    let body = String::from_utf8(r.body.clone()).unwrap();
    for part in [
        "grant_type=authorization_code",
        "code=CODE",
        "redirect_uri=https%3A%2F%2Fecarlson88.github.io%2FNest-Sys%2Fspotify%2Fcallback%2F",
        "client_id=cid",
        "code_verifier=VERIFIER",
    ] {
        assert!(body.contains(part), "{part} in {body}");
    }
    assert!(!body.contains("client_secret"));
}

#[test]
fn a_trade_without_a_refresh_token_is_a_server_problem() {
    let mock = Mock::always(200, r#"{"access_token":"A","expires_in":3600}"#);
    assert_eq!(client(&mock).exchange_code("c", "x", "v").unwrap_err(), Outcome::Failed(Problem::Server));
}

#[test]
fn a_refused_code_is_sign_in_expired() {
    let mock = Mock::always(400, r#"{"error":"invalid_grant","error_description":"Invalid authorization code"}"#);
    assert_eq!(client(&mock).exchange_code("c", "x", "v").unwrap_err(), Outcome::SignInExpired);
}

#[test]
fn a_trade_with_no_network_is_offline() {
    let c = Client::new(endpoints(&dead_base()));
    assert_eq!(c.exchange_code("c", "x", "v").unwrap_err(), Outcome::Failed(Problem::Offline));
}

#[test]
fn the_accounts_base_is_readable() {
    let mock = Mock::always(200, "");
    assert_eq!(client(&mock).accounts(), mock.base);
}
