//! The network thread against a local mock server.

mod mock;

use mock::{dead_base, Mock, Recorded, Response};
use spotify::client::{Client, Endpoints};
use spotify::credentials::{self, Credentials};
use spotify::net::{Outcome, Problem, Reply, Request, Sent};
use spotify::worker::Worker;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const ART: &[u8] = include_bytes!("data/art.jpg");
const SECRET: &str = "SECRET-REFRESH-TOKEN";
const PLAYER: &str = r#"{"device":{"supports_volume":true,"volume_percent":40},"is_playing":true,
    "progress_ms":1,"item":{"id":"i","name":"Time","artists":[{"name":"A"}],"duration_ms":9,
    "album":{"images":[]}}}"#;

fn endpoints(base: &str) -> Endpoints {
    Endpoints { api: base.into(), accounts: base.into(), require_https: false }
}

fn creds() -> Credentials {
    Credentials { client_id: "client-1".into(), refresh_token: SECRET.into() }
}

fn token_json(expires: u64, rotated: Option<&str>) -> String {
    match rotated {
        Some(r) => format!(r#"{{"access_token":"NEW","expires_in":{expires},"refresh_token":"{r}"}}"#),
        None => format!(r#"{{"access_token":"NEW","expires_in":{expires}}}"#),
    }
}

/// A Spotify that works: tokens, the player, commands and art.
fn spotify(expires: u64, rotated: Option<&'static str>) -> Mock {
    Mock::serve(move |r: &Recorded| match (r.method.as_str(), r.path.as_str()) {
        ("POST", "/api/token") => Response::json(200, &token_json(expires, rotated)),
        ("GET", p) if p.starts_with("/v1/me/player") => Response::json(200, PLAYER),
        ("GET", "/img/a.jpg") => Response::bytes(200, ART.to_vec()),
        _ => Response::status(204),
    })
}

fn worker(mock_base: &str, dir: &std::path::Path) -> Worker {
    Worker::spawn(Client::new(endpoints(mock_base)), creds(), dir.to_path_buf())
}

fn sent(id: u64, request: Request) -> Sent {
    Sent { id, request }
}

/// `n` replies, waiting up to 5 s.
fn replies(worker: &Worker, n: usize) -> Vec<Reply> {
    let end = Instant::now() + Duration::from_secs(5);
    let mut got = Vec::new();
    while got.len() < n && Instant::now() < end {
        got.extend(worker.replies());
        std::thread::sleep(Duration::from_millis(5));
    }
    got
}

fn tokens(mock: &Mock) -> Vec<Recorded> {
    mock.requests().into_iter().filter(|r| r.path == "/api/token").collect()
}

#[test]
fn every_request_gets_one_reply_in_order() {
    let mock = spotify(3600, None);
    let dir = tempfile::tempdir().unwrap();
    let w = worker(&mock.base, dir.path());
    let art = format!("{}/img/a.jpg", mock.base);
    let list = [Request::Poll, Request::Pause, Request::Volume(10), Request::Poll, Request::Art(art), Request::Poll];
    for (i, r) in list.iter().enumerate() {
        w.send(sent(i as u64 + 1, r.clone()));
    }
    let got = replies(&w, 6);
    assert_eq!(got.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 2, 3, 4, 5, 6]);
    assert!(matches!(got[0].outcome, Outcome::Player(Some(_))));
    assert_eq!(got[1].outcome, Outcome::Done);
    assert_eq!(got[2].outcome, Outcome::Done);
    assert!(matches!(got[4].outcome, Outcome::Art(Some(_))));
    std::thread::sleep(Duration::from_millis(100));
    assert!(w.replies().is_empty(), "no reply twice");
}

#[test]
fn the_first_request_refreshes_first() {
    let mock = spotify(3600, None);
    let dir = tempfile::tempdir().unwrap();
    let w = worker(&mock.base, dir.path());
    w.send(sent(1, Request::Poll));
    w.send(sent(2, Request::Pause));
    replies(&w, 2);
    let seen = mock.requests();
    assert_eq!(seen[0].path, "/api/token");
    assert_eq!(seen[1].header("authorization"), Some("Bearer NEW"));
    assert_eq!(tokens(&mock).len(), 1, "a token with an hour left is kept");
}

#[test]
fn a_token_near_expiry_is_refreshed_before_use() {
    let mock = spotify(30, None);
    let dir = tempfile::tempdir().unwrap();
    let w = worker(&mock.base, dir.path());
    w.send(sent(1, Request::Poll));
    w.send(sent(2, Request::Poll));
    replies(&w, 2);
    assert_eq!(tokens(&mock).len(), 2);
}

#[test]
fn art_needs_no_token() {
    let mock = spotify(3600, None);
    let dir = tempfile::tempdir().unwrap();
    let w = worker(&mock.base, dir.path());
    w.send(sent(1, Request::Art(format!("{}/img/a.jpg", mock.base))));
    assert!(matches!(replies(&w, 1)[0].outcome, Outcome::Art(Some(_))));
    assert!(tokens(&mock).is_empty());
}

#[test]
fn a_401_refreshes_and_retries_once() {
    let polls = Arc::new(AtomicUsize::new(0));
    let seen = polls.clone();
    let mock = Mock::serve(move |r| match r.path.as_str() {
        "/api/token" => Response::json(200, &token_json(3600, None)),
        _ if seen.fetch_add(1, Ordering::SeqCst) == 0 => Response::status(401),
        _ => Response::json(200, PLAYER),
    });
    let dir = tempfile::tempdir().unwrap();
    let w = worker(&mock.base, dir.path());
    w.send(sent(1, Request::Poll));
    let got = replies(&w, 1);
    assert!(matches!(got[0].outcome, Outcome::Player(Some(_))));
    assert_eq!(polls.load(Ordering::SeqCst), 2);
    assert_eq!(tokens(&mock).len(), 2);
}

#[test]
fn a_second_401_is_a_server_problem() {
    let mock = Mock::serve(|r| match r.path.as_str() {
        "/api/token" => Response::json(200, &token_json(3600, None)),
        _ => Response::status(401),
    });
    let dir = tempfile::tempdir().unwrap();
    let w = worker(&mock.base, dir.path());
    w.send(sent(1, Request::Poll));
    assert_eq!(replies(&w, 1)[0].outcome, Outcome::Failed(Problem::Server));
    assert_eq!(tokens(&mock).len(), 2);
    assert_eq!(mock.count("GET", "/v1/me/player"), 2);
}

#[test]
fn a_rotated_refresh_token_is_saved_and_used_next() {
    let mock = spotify(30, Some("ROTATED"));
    let dir = tempfile::tempdir().unwrap();
    let w = worker(&mock.base, dir.path());
    w.send(sent(1, Request::Poll));
    w.send(sent(2, Request::Poll));
    replies(&w, 2);
    let saved = credentials::load(dir.path()).unwrap();
    assert_eq!((saved.client_id.as_str(), saved.refresh_token.as_str()), ("client-1", "ROTATED"));
    let second = String::from_utf8(tokens(&mock)[1].body.clone()).unwrap();
    assert!(second.contains("refresh_token=ROTATED"), "{second}");
}

#[test]
fn a_failed_save_does_not_stop_the_app() {
    let mock = spotify(30, Some("ROTATED"));
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(format!("{}.tmp", credentials::FILE))).unwrap();
    let w = worker(&mock.base, dir.path());
    w.send(sent(1, Request::Poll));
    w.send(sent(2, Request::Poll));
    let got = replies(&w, 2);
    assert!(got.iter().all(|r| matches!(r.outcome, Outcome::Player(Some(_)))));
    let second = String::from_utf8(tokens(&mock)[1].body.clone()).unwrap();
    assert!(second.contains("refresh_token=ROTATED"), "the new token is kept in memory: {second}");
}

#[test]
fn sign_in_expired_stops_calling_out() {
    let mock = Mock::always(400, r#"{"error":"invalid_grant"}"#);
    let dir = tempfile::tempdir().unwrap();
    let w = worker(&mock.base, dir.path());
    for id in 1..=4 {
        w.send(sent(id, Request::Poll));
    }
    let got = replies(&w, 4);
    assert!(got.iter().all(|r| r.outcome == Outcome::SignInExpired), "{got:?}");
    assert_eq!(mock.requests().len(), 1);
}

#[test]
fn a_rate_limit_is_passed_on() {
    let mock = Mock::serve(|r| match r.path.as_str() {
        "/api/token" => Response::json(200, &token_json(3600, None)),
        _ => Response::status(429).header("Retry-After", "7"),
    });
    let dir = tempfile::tempdir().unwrap();
    let w = worker(&mock.base, dir.path());
    w.send(sent(1, Request::Next));
    assert_eq!(replies(&w, 1)[0].outcome, Outcome::RateLimited { retry_after_ms: 7_000 });
}

#[test]
fn no_network_is_offline_for_every_request() {
    let dir = tempfile::tempdir().unwrap();
    let w = worker(&dead_base(), dir.path());
    for id in 1..=3 {
        w.send(sent(id, Request::Poll));
    }
    let got = replies(&w, 3);
    assert_eq!(got.len(), 3);
    assert!(got.iter().all(|r| r.outcome == Outcome::Failed(Problem::Offline)), "{got:?}");
}

#[test]
fn the_refresh_token_is_in_no_reply() {
    let mock = spotify(30, None);
    let dir = tempfile::tempdir().unwrap();
    let w = worker(&mock.base, dir.path());
    let art = format!("{}/img/a.jpg", mock.base);
    for (i, r) in [Request::Poll, Request::Pause, Request::Art(art)].into_iter().enumerate() {
        w.send(sent(i as u64 + 1, r));
    }
    for reply in replies(&w, 3) {
        assert!(!format!("{reply:?}").contains(SECRET));
    }
    let bad = Mock::always(400, &format!(r#"{{"error":"{SECRET}"}}"#));
    let w = worker(&bad.base, dir.path());
    w.send(sent(1, Request::Poll));
    for reply in replies(&w, 1) {
        assert!(!format!("{reply:?}").contains(SECRET));
    }
}

#[test]
fn closing_the_worker_ends_the_thread() {
    let dir = tempfile::tempdir().unwrap();
    let mock = spotify(3600, None);
    let start = Instant::now();
    worker(&mock.base, dir.path()).close().join().unwrap();
    assert!(start.elapsed() < Duration::from_secs(1));
    // A request in flight ends at the client's limit.
    let stall = Mock::serve(|_| Response::stall());
    let limit = Duration::from_millis(300);
    let w = Worker::spawn(Client::with_timeout(endpoints(&stall.base), limit), creds(), dir.path().to_path_buf());
    w.send(sent(1, Request::Poll));
    std::thread::sleep(Duration::from_millis(50));
    let start = Instant::now();
    w.close().join().unwrap();
    assert!(start.elapsed() < limit * 3, "{:?}", start.elapsed());
}

#[test]
fn volume_queued_behind_a_slow_request_is_sent_once() {
    // The poll stalls until the client's limit; the volumes pile up behind it.
    let mock = Mock::serve(|r| match (r.method.as_str(), r.path.as_str()) {
        ("POST", "/api/token") => Response::json(200, &token_json(3600, None)),
        ("GET", _) => Response::stall(),
        _ => Response::status(204),
    });
    let dir = tempfile::tempdir().unwrap();
    let w = Worker::spawn(
        Client::with_timeout(endpoints(&mock.base), Duration::from_millis(300)),
        creds(),
        dir.path().to_path_buf(),
    );
    w.send(sent(1, Request::Poll));
    for (id, percent) in [(2, 10), (3, 20), (4, 30)] {
        w.send(sent(id, Request::Volume(percent)));
    }
    w.send(sent(5, Request::Pause));
    w.send(sent(6, Request::Volume(40)));
    let got = replies(&w, 6);
    assert_eq!(got.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 2, 3, 4, 5, 6], "every id, in order");
    assert!(got[1..].iter().all(|r| r.outcome == Outcome::Done), "{got:?}");
    let volumes: Vec<String> =
        mock.requests().into_iter().filter(|r| r.path.starts_with("/v1/me/player/volume")).map(|r| r.path).collect();
    // 30 is superseded by nothing before the Pause, so it goes; 10 and 20 do not; 40 is last.
    assert_eq!(volumes, ["/v1/me/player/volume?volume_percent=30", "/v1/me/player/volume?volume_percent=40"]);
}

#[test]
fn an_absurd_expiry_does_not_panic_the_thread() {
    let mock = spotify(u64::MAX, None);
    let dir = tempfile::tempdir().unwrap();
    let w = worker(&mock.base, dir.path());
    w.send(sent(1, Request::Poll));
    w.send(sent(2, Request::Poll));
    let got = replies(&w, 2);
    assert!(got.iter().all(|r| matches!(r.outcome, Outcome::Player(Some(_)))), "{got:?}");
    assert_eq!(tokens(&mock).len(), 1, "the token is kept");
}
