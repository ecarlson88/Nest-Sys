//! Browsing, as state: the menu, its lists and what a click on a row does.
//! No network and no screen: a turn or a click says what the app should ask
//! the server for (`Need`) or play (`Clicked::Play`), and the answers come
//! back in through `page`, `grouped`, `letters` and `failed`. Every level
//! starts with a Back row, so going back is turned to and clicked, never a
//! hold (a hold leaves the app).

use crate::api::{Item, Kind};
use crate::net::List;
use crate::worker::PAGE;

/// The next page is asked for when the cursor is this close to the end.
pub const NEAR_END: usize = 10;

/// What a level shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Menu,
    Favorites,
    Library,
    List(List),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Back,
    Open {
        node: Node,
        label: String,
    },
    Play {
        media: String,
        start_item: Option<String>,
        shuffle: bool,
        label: String,
    },
    Search,
    /// A search result's kind; never the cursor's.
    Heading(String),
    /// After a page failed to load.
    Retry,
    /// A list that loaded with nothing in it.
    Empty,
}

impl Row {
    pub fn label(&self) -> String {
        match self {
            Row::Back => "‹ Back".into(),
            Row::Open { label, .. } | Row::Play { label, .. } | Row::Heading(label) => label.clone(),
            Row::Search => "Search…".into(),
            Row::Retry => "Try again".into(),
            Row::Empty => "Nothing here".into(),
        }
    }
}

/// What the app should ask the server for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Need {
    Page { list: List, offset: usize },
    Letters(List),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Clicked {
    Nothing,
    Need(Need),
    /// Back from the menu: to the playing screen.
    Back,
    /// Search… was clicked: the app shows the keyboard.
    Search,
    Play {
        media: String,
        start_item: Option<String>,
        shuffle: bool,
    },
}

#[derive(Clone, Debug)]
pub struct Level {
    pub node: Node,
    /// Rows before the items: Back, and Play and Shuffle where they belong.
    head: Vec<Row>,
    items: Vec<Row>,
    /// The cursor's row.
    pub at: usize,
    /// More pages after the last loaded.
    pub more: bool,
    /// The id of the page request it waits for.
    pub waiting: Option<u64>,
    waiting_offset: usize,
    /// The server's offset of the first item loaded.
    pub base: usize,
    pub letters: Vec<(char, usize)>,
    letters_asked: bool,
    failed: bool,
    loaded: bool,
}

fn menu_rows() -> Vec<Row> {
    let list = |kind, label: &str| Row::Open {
        node: Node::List(List::Library { kind, favorite: false }),
        label: label.into(),
    };
    vec![
        Row::Back,
        Row::Open { node: Node::Favorites, label: "Favorites".into() },
        list(Kind::Playlist, "Playlists"),
        list(Kind::Radio, "Radio"),
        Row::Open { node: Node::Library, label: "Library".into() },
        Row::Open { node: Node::List(List::Recent), label: "Recent".into() },
        Row::Search,
    ]
}

fn kinds_rows(kinds: &[Kind], favorite: bool) -> Vec<Row> {
    let mut rows = vec![Row::Back];
    rows.extend(
        kinds
            .iter()
            .map(|&kind| Row::Open { node: Node::List(List::Library { kind, favorite }), label: kind.plural().into() }),
    );
    rows
}

/// A row for an item; tracks in an album or playlist play it from that track.
fn row_for(item: &Item, container: Option<&Item>) -> Row {
    let open = |list: List| Row::Open { node: Node::List(list), label: item.name.clone() };
    match item.kind {
        Kind::Artist => open(List::ArtistAlbums(item.clone())),
        Kind::Album => open(List::AlbumTracks(item.clone())),
        Kind::Playlist => open(List::PlaylistTracks(item.clone())),
        Kind::Track => match container {
            Some(c) => Row::Play {
                media: c.uri.clone(),
                start_item: Some(item.uri.clone()),
                shuffle: false,
                label: item.name.clone(),
            },
            None => Row::Play { media: item.uri.clone(), start_item: None, shuffle: false, label: item.name.clone() },
        },
        Kind::Radio => {
            Row::Play { media: item.uri.clone(), start_item: None, shuffle: false, label: item.name.clone() }
        }
    }
}

impl Level {
    fn new(node: Node) -> Level {
        let play = |item: &Item, shuffle: bool, label: &str| Row::Play {
            media: item.uri.clone(),
            start_item: None,
            shuffle,
            label: label.into(),
        };
        let head = match &node {
            Node::Menu => menu_rows(),
            Node::Favorites => kinds_rows(&[Kind::Artist, Kind::Album, Kind::Track, Kind::Playlist, Kind::Radio], true),
            Node::Library => kinds_rows(&[Kind::Artist, Kind::Album, Kind::Track], false),
            Node::List(List::AlbumTracks(c) | List::PlaylistTracks(c)) => {
                vec![Row::Back, play(c, false, "▶ Play"), play(c, true, "Shuffle")]
            }
            Node::List(List::ArtistAlbums(a)) => vec![Row::Back, play(a, false, "▶ Play")],
            Node::List(_) => vec![Row::Back],
        };
        let is_list = matches!(node, Node::List(_));
        // A list's cursor starts on its first item, so Back is one turn up;
        // the menus' on their first entry.
        let at = if is_list { head.len() } else { 1 };
        Level {
            node,
            head,
            items: Vec::new(),
            at,
            more: is_list,
            waiting: None,
            waiting_offset: 0,
            base: 0,
            letters: Vec::new(),
            letters_asked: false,
            failed: false,
            loaded: !is_list,
        }
    }

    fn list(&self) -> Option<&List> {
        match &self.node {
            Node::List(l) => Some(l),
            _ => None,
        }
    }

    fn container(&self) -> Option<&Item> {
        match self.list()? {
            List::AlbumTracks(c) | List::PlaylistTracks(c) => Some(c),
            _ => None,
        }
    }

    /// Lists the server pages: the rest come whole.
    fn pageable(&self) -> bool {
        matches!(self.list(), Some(List::Library { .. } | List::PlaylistTracks(_)))
    }

    /// Lists a fast turn moves through by letter.
    fn lettered(&self) -> Option<List> {
        match self.list()? {
            l @ List::Library { kind: Kind::Artist | Kind::Album | Kind::Track, .. } => Some(l.clone()),
            _ => None,
        }
    }

    /// Every row, as drawn.
    pub fn rows(&self) -> Vec<Row> {
        let mut rows = self.head.clone();
        if self.failed {
            rows.push(Row::Retry);
        } else if self.loaded && self.items.is_empty() && self.list().is_some() {
            rows.push(Row::Empty);
        } else {
            rows.extend(self.items.iter().cloned());
        }
        rows
    }

    /// Waiting for its first page.
    pub fn loading(&self) -> bool {
        self.waiting.is_some() && self.items.is_empty() && !self.failed
    }

    /// The first row at or after `from` that is not a heading.
    fn selectable_from(&self, from: usize) -> usize {
        let rows = self.rows();
        (from..rows.len())
            .find(|&i| !matches!(rows[i], Row::Heading(_)))
            .unwrap_or(from.min(rows.len().saturating_sub(1)))
    }
}

pub struct Browse {
    stack: Vec<Level>,
    /// The offset of the last page asked for, for `sent`.
    pending: usize,
    jumped: Option<char>,
}

impl Default for Browse {
    fn default() -> Browse {
        Browse::new()
    }
}

impl Browse {
    /// The menu.
    pub fn new() -> Browse {
        Browse { stack: vec![Level::new(Node::Menu)], pending: 0, jumped: None }
    }

    pub fn top(&self) -> &Level {
        self.stack.last().expect("the menu is never popped")
    }

    fn top_mut(&mut self) -> &mut Level {
        self.stack.last_mut().expect("the menu is never popped")
    }

    /// Back to the menu, as when the app shows it from the playing screen.
    pub fn to_menu(&mut self) {
        self.stack.truncate(1);
    }

    /// The letter of the last fast turn's jump, until a slow turn.
    pub fn jumped(&self) -> Option<char> {
        self.jumped
    }

    fn need_page(&mut self, offset: usize) -> Option<Need> {
        let list = self.top().list()?.clone();
        self.pending = offset;
        Some(Need::Page { list, offset })
    }

    /// The page request for the top level was sent with this id.
    pub fn sent(&mut self, id: u64) {
        let offset = self.pending;
        let top = self.top_mut();
        top.waiting = Some(id);
        top.waiting_offset = offset;
    }

    /// Moves the cursor; `fast` moves a lettered list by letter.
    pub fn turn(&mut self, detents: i32, fast: bool) -> Option<Need> {
        if fast && detents != 0 {
            if let Some(list) = self.top().lettered() {
                if !self.top().letters.is_empty() {
                    return self.jump(detents.signum(), list);
                }
                if !self.top().letters_asked {
                    self.top_mut().letters_asked = true;
                    self.step(detents);
                    return Some(Need::Letters(list));
                }
            }
        }
        self.jumped = None;
        let top = self.top();
        let idle = top.list().is_some() && top.waiting.is_none() && !top.failed && top.loaded;
        // Above the first item loaded after a jump: the page before comes
        // first, and the cursor waits on its row.
        if idle && detents < 0 && top.base > 0 && top.at == top.head.len() {
            let offset = top.base.saturating_sub(PAGE);
            return self.need_page(offset);
        }
        self.step(detents);
        let top = self.top();
        if idle && top.more && top.at + NEAR_END >= top.rows().len().saturating_sub(1) {
            let offset = top.base + top.items.len();
            return self.need_page(offset);
        }
        None
    }

    fn step(&mut self, detents: i32) {
        let top = self.top_mut();
        let rows = top.rows();
        let last = rows.len().saturating_sub(1) as i64;
        let mut at = (top.at.min(last as usize) as i64 + detents as i64).clamp(0, last);
        let dir = if detents < 0 { -1 } else { 1 };
        while matches!(rows.get(at as usize), Some(Row::Heading(_))) {
            let next = at + dir;
            if next < 0 || next > last {
                // A heading at an end: the nearest row the other way.
                at = top.at.min(last as usize) as i64;
                break;
            }
            at = next;
        }
        top.at = at as usize;
    }

    fn jump(&mut self, dir: i32, list: List) -> Option<Need> {
        let top = self.top();
        let head = top.head.len();
        let cur = top.base + top.at.saturating_sub(head);
        let letters = &top.letters;
        let i = letters.iter().rposition(|&(_, o)| o <= cur).unwrap_or(0);
        let target = if dir > 0 {
            letters.get(i + 1)
        } else if cur > letters[i].1 {
            letters.get(i)
        } else {
            i.checked_sub(1).and_then(|j| letters.get(j))
        };
        let &(letter, offset) = target?;
        self.jumped = Some(letter);
        let top = self.top_mut();
        if offset >= top.base && offset < top.base + top.items.len() {
            top.at = head + (offset - top.base);
            return None;
        }
        top.items.clear();
        top.base = offset;
        top.loaded = false;
        top.more = true;
        top.waiting = None;
        top.at = head;
        self.pending = offset;
        Some(Need::Page { list, offset })
    }

    /// Clicks the row at the cursor.
    pub fn click(&mut self) -> Clicked {
        let top = self.top();
        let rows = top.rows();
        let Some(row) = rows.get(top.at.min(rows.len().saturating_sub(1))).cloned() else { return Clicked::Nothing };
        match row {
            Row::Back if self.stack.len() > 1 => {
                self.stack.pop();
                self.jumped = None;
                Clicked::Nothing
            }
            Row::Back => Clicked::Back,
            Row::Open { node, .. } => {
                let list = match &node {
                    Node::List(l) => Some(l.clone()),
                    _ => None,
                };
                self.stack.push(Level::new(node));
                self.jumped = None;
                match list {
                    Some(list) => {
                        self.pending = 0;
                        Clicked::Need(Need::Page { list, offset: 0 })
                    }
                    None => Clicked::Nothing,
                }
            }
            Row::Play { media, start_item, shuffle, .. } => Clicked::Play { media, start_item, shuffle },
            Row::Search => Clicked::Search,
            Row::Retry => {
                let top = self.top_mut();
                top.failed = false;
                let offset = top.waiting_offset;
                self.need_page(offset).map_or(Clicked::Nothing, Clicked::Need)
            }
            Row::Heading(_) | Row::Empty => Clicked::Nothing,
        }
    }

    /// Opens the results of a search for `text`.
    pub fn search(&mut self, text: &str) -> Need {
        let list = List::Search(text.trim().to_string());
        self.stack.push(Level::new(Node::List(list.clone())));
        self.pending = 0;
        Need::Page { list, offset: 0 }
    }

    fn waiting_for(&mut self, id: u64) -> Option<&mut Level> {
        self.stack.iter_mut().rev().find(|l| l.waiting == Some(id))
    }

    /// A page arrived. One for a level no longer shown is dropped.
    pub fn page(&mut self, id: u64, items: Vec<Item>) {
        let Some(level) = self.waiting_for(id) else { return };
        level.waiting = None;
        level.failed = false;
        let more = level.pageable() && items.len() >= PAGE;
        let rows: Vec<Row> = items.iter().map(|i| row_for(i, level.container())).collect();
        let offset = level.waiting_offset;
        if level.loaded && offset < level.base {
            // The page before: only what is not loaded already.
            let take = (level.base - offset).min(rows.len());
            level.items.splice(0..0, rows.into_iter().take(take));
            level.base -= take;
            level.at += take;
            return;
        }
        let first = !level.loaded;
        level.items.extend(rows);
        level.more = more;
        level.loaded = true;
        if first {
            level.base = offset;
            if level.at >= level.head.len() {
                level.at = level.head.len();
            }
        }
    }

    /// A search's answer arrived.
    pub fn grouped(&mut self, id: u64, groups: Vec<(Kind, Vec<Item>)>) {
        let Some(level) = self.waiting_for(id) else { return };
        level.waiting = None;
        level.failed = false;
        for (kind, items) in groups {
            level.items.push(Row::Heading(kind.plural().into()));
            level.items.extend(items.iter().map(|i| row_for(i, None)));
        }
        level.more = false;
        level.loaded = true;
        let start = level.head.len();
        level.at = level.selectable_from(start);
    }

    /// Where each letter starts, for a lettered list.
    pub fn letters(&mut self, list: &List, letters: Vec<(char, usize)>) {
        if let Some(level) = self.stack.iter_mut().rev().find(|l| l.list() == Some(list)) {
            level.letters = letters;
        }
    }

    /// A page could not be had: the level offers Try again.
    pub fn failed(&mut self, id: u64) {
        let Some(level) = self.waiting_for(id) else { return };
        level.waiting = None;
        level.failed = true;
        level.at = level.head.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Item;

    fn it(kind: Kind, name: &str) -> Item {
        let k = format!("{kind:?}").to_lowercase();
        Item {
            kind,
            name: name.into(),
            detail: String::new(),
            uri: format!("lib://{k}/{name}"),
            item_id: name.into(),
            provider: "library".into(),
        }
    }

    fn labels(b: &Browse) -> Vec<String> {
        b.top().rows().iter().map(Row::label).collect()
    }

    /// Turns until the row labelled `label` is at the top's cursor, then clicks.
    fn open(b: &mut Browse, label: &str) -> Clicked {
        let i = labels(b).iter().position(|l| l == label).unwrap_or_else(|| panic!("no {label} in {:?}", labels(b)));
        let at = b.top().at as i32;
        b.turn(i as i32 - at, false);
        assert_eq!(b.top().at, i);
        b.click()
    }

    fn need_page(c: Clicked) -> (List, usize) {
        match c {
            Clicked::Need(Need::Page { list, offset }) => (list, offset),
            other => panic!("wanted a page, got {other:?}"),
        }
    }

    fn album_open(b: &mut Browse) {
        let _ = open(b, "Library");
        let (list, _) = need_page(open(b, "Albums"));
        assert_eq!(list, List::Library { kind: Kind::Album, favorite: false });
        b.sent(1);
        b.page(1, vec![it(Kind::Album, "Abbey Road")]);
        let (list, offset) = need_page(open(b, "Abbey Road"));
        assert_eq!((list, offset), (List::AlbumTracks(it(Kind::Album, "Abbey Road")), 0));
        b.sent(2);
        b.page(2, (1..=5).map(|i| it(Kind::Track, &format!("Track {i}"))).collect());
    }

    #[test]
    fn the_menu_opens_on_favorites_with_back_above() {
        let b = Browse::new();
        assert_eq!(labels(&b), ["‹ Back", "Favorites", "Playlists", "Radio", "Library", "Recent", "Search…"]);
        assert_eq!(b.top().at, 1);
    }

    #[test]
    fn opening_an_album_offers_play_shuffle_then_tracks() {
        let mut b = Browse::new();
        album_open(&mut b);
        assert_eq!(&labels(&b)[..4], ["‹ Back", "▶ Play", "Shuffle", "Track 1"]);
        assert_eq!(b.top().at, 3);
    }

    #[test]
    fn a_track_in_an_album_plays_the_album_from_it() {
        let mut b = Browse::new();
        album_open(&mut b);
        let album = it(Kind::Album, "Abbey Road").uri;
        assert_eq!(
            open(&mut b, "Track 3"),
            Clicked::Play { media: album.clone(), start_item: Some(it(Kind::Track, "Track 3").uri), shuffle: false }
        );
        assert_eq!(open(&mut b, "Shuffle"), Clicked::Play { media: album, start_item: None, shuffle: true });
    }

    #[test]
    fn an_artist_offers_play_then_albums() {
        let mut b = Browse::new();
        let _ = open(&mut b, "Library");
        let _ = need_page(open(&mut b, "Artists"));
        b.sent(1);
        b.page(1, vec![it(Kind::Artist, "Joni")]);
        let (list, _) = need_page(open(&mut b, "Joni"));
        assert_eq!(list, List::ArtistAlbums(it(Kind::Artist, "Joni")));
        b.sent(2);
        b.page(2, vec![it(Kind::Album, "Blue")]);
        assert_eq!(labels(&b), ["‹ Back", "▶ Play", "Blue"]);
        assert_eq!(
            open(&mut b, "▶ Play"),
            Clicked::Play { media: it(Kind::Artist, "Joni").uri, start_item: None, shuffle: false }
        );
    }

    #[test]
    fn a_station_plays_itself() {
        let mut b = Browse::new();
        let (list, _) = need_page(open(&mut b, "Radio"));
        assert_eq!(list, List::Library { kind: Kind::Radio, favorite: false });
        b.sent(1);
        b.page(1, vec![it(Kind::Radio, "Jazz FM")]);
        let uri = it(Kind::Radio, "Jazz FM").uri;
        assert_eq!(open(&mut b, "Jazz FM"), Clicked::Play { media: uri, start_item: None, shuffle: false });
    }

    #[test]
    fn favorites_lists_are_favorite_only() {
        let mut b = Browse::new();
        assert_eq!(open(&mut b, "Favorites"), Clicked::Nothing);
        assert_eq!(labels(&b), ["‹ Back", "Artists", "Albums", "Tracks", "Playlists", "Radio"]);
        let (list, _) = need_page(open(&mut b, "Tracks"));
        assert_eq!(list, List::Library { kind: Kind::Track, favorite: true });
    }

    #[test]
    fn back_pops_a_level_and_from_the_menu_goes_to_playing() {
        let mut b = Browse::new();
        let _ = open(&mut b, "Library");
        assert_eq!(open(&mut b, "‹ Back"), Clicked::Nothing);
        assert_eq!(labels(&b)[1], "Favorites");
        assert_eq!(open(&mut b, "‹ Back"), Clicked::Back);
    }

    fn artists(b: &mut Browse, from: usize, n: usize) -> Vec<Item> {
        let _ = b;
        (from..from + n).map(|i| it(Kind::Artist, &format!("Artist {i:03}"))).collect()
    }

    fn artists_open(b: &mut Browse) {
        let _ = open(b, "Library");
        let _ = need_page(open(b, "Artists"));
        b.sent(1);
        let first = artists(b, 0, 50);
        b.page(1, first);
    }

    #[test]
    fn nearing_the_end_asks_for_the_next_page() {
        let mut b = Browse::new();
        artists_open(&mut b);
        assert_eq!(b.turn(29, false), None, "row 30 is far from the end");
        let need = b.turn(11, false);
        assert_eq!(need, Some(Need::Page { list: List::Library { kind: Kind::Artist, favorite: false }, offset: 50 }));
        b.sent(2);
        assert_eq!(b.turn(1, false), None, "one page at a time");
        let more = artists(&mut b, 50, 20);
        b.page(2, more);
        assert_eq!(b.top().rows().len(), 71);
        assert!(!b.top().more, "a short page is the last");
    }

    #[test]
    fn a_fast_turn_jumps_by_letter() {
        let mut b = Browse::new();
        artists_open(&mut b);
        let list = List::Library { kind: Kind::Artist, favorite: false };
        b.turn(4, false);
        assert_eq!(b.turn(1, true), Some(Need::Letters(list.clone())), "letters asked for the first time");
        b.letters(&list, vec![('A', 0), ('B', 40), ('C', 80)]);
        assert_eq!(b.turn(1, true), None);
        assert_eq!(b.top().rows()[b.top().at].label(), "Artist 040");
        assert_eq!(b.jumped(), Some('B'));
        // C is past what is loaded: the list starts again from there.
        assert_eq!(b.turn(1, true), Some(Need::Page { list: list.clone(), offset: 80 }));
        b.sent(3);
        let c = artists(&mut b, 80, 40);
        b.page(3, c);
        assert_eq!(b.top().rows()[b.top().at].label(), "Artist 080");
        // Back to B, which is no longer loaded either.
        assert_eq!(b.turn(-1, true), Some(Need::Page { list, offset: 40 }));
    }

    #[test]
    fn a_page_for_a_list_left_is_ignored() {
        let mut b = Browse::new();
        let _ = open(&mut b, "Library");
        let _ = need_page(open(&mut b, "Artists"));
        b.sent(4);
        let _ = open(&mut b, "‹ Back");
        let _ = open(&mut b, "‹ Back");
        let before = labels(&b);
        let late = artists(&mut b, 0, 50);
        b.page(4, late);
        assert_eq!(labels(&b), before);
    }

    #[test]
    fn a_failed_page_offers_try_again() {
        let mut b = Browse::new();
        let (list, _) = need_page(open(&mut b, "Radio"));
        b.sent(5);
        b.failed(5);
        assert_eq!(labels(&b), ["‹ Back", "Try again"]);
        assert_eq!(open(&mut b, "Try again"), Clicked::Need(Need::Page { list, offset: 0 }));
    }

    #[test]
    fn an_empty_list_says_nothing_here() {
        let mut b = Browse::new();
        let _ = need_page(open(&mut b, "Recent"));
        b.sent(6);
        assert!(b.top().loading());
        b.page(6, Vec::new());
        assert!(!b.top().loading());
        assert_eq!(labels(&b), ["‹ Back", "Nothing here"]);
        assert_eq!(b.click(), Clicked::Nothing);
    }

    #[test]
    fn search_results_have_headings_and_back() {
        let mut b = Browse::new();
        assert_eq!(open(&mut b, "Search…"), Clicked::Search);
        let need = b.search("blue");
        assert_eq!(need, Need::Page { list: List::Search("blue".into()), offset: 0 });
        b.sent(7);
        b.grouped(
            7,
            vec![(Kind::Track, vec![it(Kind::Track, "Blue")]), (Kind::Radio, vec![it(Kind::Radio, "Blue FM")])],
        );
        assert_eq!(labels(&b), ["‹ Back", "Tracks", "Blue", "Radio", "Blue FM"]);
        assert_eq!(b.top().at, 2, "the cursor starts on the first result, not a heading");
        b.turn(1, false);
        assert_eq!(b.top().at, 4, "headings are skipped");
        b.turn(-1, false);
        assert_eq!(b.top().at, 2);
    }

    #[test]
    fn turning_up_from_a_jump_loads_the_page_before() {
        let mut b = Browse::new();
        artists_open(&mut b);
        let list = List::Library { kind: Kind::Artist, favorite: false };
        b.letters(&list, vec![('A', 0), ('B', 40), ('C', 80)]);
        b.turn(41, false);
        let _ = b.turn(1, true);
        b.sent(3);
        let c = artists(&mut b, 80, 40);
        b.page(3, c);
        assert_eq!(b.turn(-1, false), Some(Need::Page { list, offset: 30 }));
        b.sent(4);
        let before = artists(&mut b, 30, 50);
        b.page(4, before);
        assert_eq!(b.top().base, 30);
        assert_eq!(b.top().rows()[b.top().at].label(), "Artist 080", "the cursor stays on its row");
        assert_eq!(b.top().rows()[1].label(), "Artist 030");
    }
}
