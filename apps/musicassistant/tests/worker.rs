//! The network thread against the made-up server: every request answered,
//! each command sent as Music Assistant expects it.

use musicassistant::api::{Kind, PlayState};
use musicassistant::fake::{self, Server};
use musicassistant::net::{Command, List, Outcome, Problem, Reply, Request, Sent};
use musicassistant::worker::{Config, Worker};
use std::sync::Arc;
use std::time::{Duration, Instant};

const TOKEN: &str = "good-token";

fn start() -> (Arc<Server>, Worker) {
    let server = Server::start(TOKEN).unwrap();
    let worker = Worker::spawn(Config { port: server.addr().port(), sweep: false, token: TOKEN.into() });
    found(&worker, &server);
    (server, worker)
}

/// Sends requests and waits for all their replies.
fn ask_all(worker: &Worker, requests: Vec<Request>) -> Vec<Reply> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let n = requests.len();
    for request in requests {
        worker.send(Sent { id: NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst), request });
    }
    let mut got = Vec::new();
    let until = Instant::now() + Duration::from_secs(15);
    while got.len() < n && Instant::now() < until {
        got.extend(worker.replies());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(got.len(), n, "every request is answered");
    got
}

fn ask(worker: &Worker, request: Request) -> Outcome {
    ask_all(worker, vec![request]).remove(0).outcome
}

fn found(worker: &Worker, server: &Server) {
    let addr = server.addr().to_string();
    assert_eq!(ask(worker, Request::Find(Some(addr.clone()))), Outcome::Found(addr));
}

#[test]
fn find_takes_the_saved_address_first() {
    // `start` already found the server by its saved address.
    let _ = start();
}

#[test]
fn players_are_listed_without_hidden_or_synced() {
    let (_s, w) = start();
    let Outcome::Players(ps) = ask(&w, Request::Players) else { panic!("players") };
    let names: Vec<&str> = ps.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Kitchen", "Office", "Living room"]);
    assert_eq!(ps[2].group, 1);
}

#[test]
fn play_sends_play_media_with_replace() {
    let (s, w) = start();
    let album = fake::album_uri(0);
    let track = fake::track_uri(0, 2);
    let command = Command::Play { media: album.clone(), start_item: Some(track.clone()), shuffle: false };
    assert_eq!(ask(&w, Request::Command { player: fake::OFFICE.into(), command }), Outcome::Done);
    assert_eq!(s.calls().last().map(String::as_str), Some("player_queues/play_media"));
    let Outcome::Player(Some(p)) = ask(&w, Request::Poll(fake::OFFICE.into())) else { panic!("poll") };
    assert_eq!(p.state, PlayState::Playing);
    assert_eq!(p.media.unwrap().title, fake::track_title(0, 2));
}

#[test]
fn a_group_volume_goes_to_group_volume() {
    let (s, w) = start();
    let command = Command::Volume { percent: 30, group: true };
    assert_eq!(ask(&w, Request::Command { player: fake::LIVING.into(), command }), Outcome::Done);
    assert_eq!(s.calls().last().map(String::as_str), Some("players/cmd/group_volume"));
}

#[test]
fn a_volume_behind_a_volume_is_dropped() {
    let (s, w) = start();
    s.set_slow(Duration::from_millis(300));
    let vol =
        |percent| Request::Command { player: fake::KITCHEN.into(), command: Command::Volume { percent, group: false } };
    let replies = ask_all(&w, vec![vol(10), vol(20), vol(30)]);
    assert!(replies.iter().all(|r| r.outcome == Outcome::Done));
    s.set_slow(Duration::ZERO);
    let sets = s.calls().iter().filter(|c| *c == "players/cmd/volume_set").count();
    assert!(sets <= 2, "{sets} volume calls");
    let Outcome::Player(Some(p)) = ask(&w, Request::Poll(fake::KITCHEN.into())) else { panic!("poll") };
    assert_eq!(p.volume, Some(30));
}

#[test]
fn pages_come_fifty_at_a_time() {
    let (_s, w) = start();
    let list = List::Library { kind: Kind::Artist, favorite: false };
    let Outcome::Page(first) = ask(&w, Request::Page { list: list.clone(), offset: 0 }) else { panic!("page") };
    assert_eq!(first.len(), 50);
    assert_eq!(first[0].name, "Artist 000");
    let Outcome::Page(last) = ask(&w, Request::Page { list: list.clone(), offset: 100 }) else { panic!("page") };
    assert_eq!(last.len(), 20);
    let Outcome::Letters(letters) = ask(&w, Request::Letters(list)) else { panic!("letters") };
    assert_eq!(letters, [('A', 0), ('B', 40), ('C', 80)]);
}

#[test]
fn search_is_grouped() {
    let (_s, w) = start();
    let Outcome::Grouped(groups) = ask(&w, Request::Page { list: List::Search("blue".into()), offset: 0 }) else {
        panic!("grouped")
    };
    let kinds: Vec<Kind> = groups.iter().map(|g| g.0).collect();
    assert_eq!(kinds, [Kind::Track, Kind::Radio]);
}

#[test]
fn a_wrong_token_is_signed_out() {
    let (_s, w) = start();
    w.set_token("nope".into());
    assert_eq!(ask(&w, Request::Players), Outcome::Failed(Problem::SignedOut));
}

#[test]
fn a_slow_server_is_gone_within_the_limit() {
    let (s, w) = start();
    s.set_slow(Duration::from_secs(5));
    let t = Instant::now();
    assert_eq!(ask(&w, Request::Poll(fake::KITCHEN.into())), Outcome::Failed(Problem::Gone));
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
}

#[test]
fn art_is_decoded() {
    let (s, w) = start();
    let url = format!("http://{}/imageproxy/x?size=200", s.addr());
    assert!(matches!(ask(&w, Request::Art(url)), Outcome::Art(Some(_))));
}

#[test]
fn nothing_to_find_is_not_found() {
    let w = Worker::spawn(Config { port: 1, sweep: false, token: TOKEN.into() });
    assert_eq!(ask(&w, Request::Find(Some("127.0.0.1:1".into()))), Outcome::Failed(Problem::NotFound));
    assert_eq!(ask(&w, Request::Players), Outcome::Failed(Problem::Gone));
}

#[test]
fn a_player_in_another_group_or_hidden_polls_as_gone() {
    let (s, w) = start();
    assert_eq!(ask(&w, Request::Poll(fake::DINING.into())), Outcome::Player(None));
    assert_eq!(ask(&w, Request::Poll(fake::BATH.into())), Outcome::Player(None));
    assert_eq!(ask(&w, Request::Poll("nobody".into())), Outcome::Player(None));
    s.players().iter_mut().find(|p| p.id == fake::KITCHEN).unwrap().synced_to = Some(fake::LIVING.into());
    assert_eq!(ask(&w, Request::Poll(fake::KITCHEN.into())), Outcome::Player(None));
}
