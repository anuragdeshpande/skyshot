//! The clipboard history window as a picture: the pinned entries, then the last things copied,
//! newest first, with where each came from and how long ago. A click pastes an entry where the
//! user was typing in a text field, and only copies it when they were not (each system's
//! window tells which); a right click only copies it. The window can be pinned (it then stays open
//! above everything), and so can entries. The same on every system, in the look of the Devices
//! window; the window itself is each system's own (src/mac/history.rs, src/win/history.rs).
//! What it shows comes from src/history.rs.

use crate::draw::*;
use crate::glass;
use crate::history::{age, Entry};
use crate::text::{self, Font};
use tiny_skia::{FillRule, LineCap, PathBuilder, Pixmap, PixmapMut, PixmapPaint, Stroke, Transform};

/// The thumbnails already read from disk, by picture, and the order they were last drawn in
/// (the oldest first): past `THUMBS_KEPT`, the one drawn longest ago goes, one at a time. (All
/// of them went at once, and the rows in view were read from disk again.) Their pixels are
/// shared with each frame that draws them, not copied.
#[derive(Default)]
struct Thumbs {
    map: std::collections::HashMap<String, Option<std::rc::Rc<Pixmap>>>,
    order: std::collections::VecDeque<String>,
}

/// How many thumbnails are kept read (a few screens of the list).
const THUMBS_KEPT: usize = 64;

thread_local! {
    static THUMBS: std::cell::RefCell<Thumbs> = std::cell::RefCell::new(Thumbs::default());
}

thread_local! {
    /// The part of the window that does not change while it is open (its shadow, the glass,
    /// the footer strip, the feather, the card), drawn once: what it was drawn for, and the
    /// pixels. Scrolling then only draws the rows over a copy of it.
    static CHROME: std::cell::RefCell<Option<((i32, i32, u32, u8, u64), Vec<u8>)>> = const { std::cell::RefCell::new(None) };
}

/// What the unchanging part depends on: the size, the scaling, the theme and what is behind
/// the window (a quick sum of its blurred picture).
fn chrome_key(lw: i32, lh: i32, s: f32, bd: Option<&Pixmap>) -> (i32, i32, u32, u8, u64) {
    let behind = bd.map(|b| b.data().iter().step_by(61).fold(b.data().len() as u64, |a, &x| a.wrapping_mul(31).wrapping_add(x as u64))).unwrap_or(0);
    (lw, lh, s.to_bits(), theme(), behind)
}

/// What moves in the list: the highlight that follows the mouse (and the arrow keys) from
/// row to row (where it is, how much it shows), and since when the window is open (its rows
/// arrive one after the other).
struct Motion {
    y: crate::ui::anim::Glide,
    on: crate::ui::anim::Glide,
    opened: std::time::Instant,
    /// Where each row in sight was drawn, to glide from when the list changes under it (None
    /// until the first picture).
    places: Option<Places>,
    /// Since when the list shows that it is empty (a search that found nothing, a pill with
    /// nothing of its kind): its picture fades in (`EMPTY_IN`). None while there are rows.
    empty: Option<std::time::Instant>,
}

/// The rows in sight as last drawn: an entry that moves to another place in them (pinned,
/// unpinned, pushed down by a new one) glides there (`MOVE`) rather than jump; one that was not
/// in the list at all rises into its place (`COME`, `COME_RISE`) as the rows do when the window
/// opens. Scrolling, a search or a pill changes the list wholesale: everything is at its place at
/// once then, as with less motion.
struct Places {
    scroll: usize,
    query: String,
    show: (bool, bool),
    /// The rows in sight, top to bottom (`row_key`).
    visible: Vec<u64>,
    /// Every entry of the list as it was at the last change.
    all: std::collections::HashSet<u64>,
    /// Where each row in sight is drawn (design units, its top).
    y: std::collections::HashMap<u64, crate::ui::anim::Glide>,
    /// The rows that are new in the list: since when they come.
    came: std::collections::HashMap<u64, std::time::Instant>,
}

/// How long a row takes to glide to its new place in the list.
const MOVE: f32 = 0.14;
/// How long a new entry takes to rise into its row, and from how far below.
const COME: f32 = 0.2;
const COME_RISE: f32 = 8.0;
/// How long the picture of an empty list takes to fade in.
const EMPTY_IN: f32 = 0.09;

/// A row's identity, cheap enough for every frame: a picture by its name, a text by its length
/// and its two ends (its full name, `Entry::id`, reads all of a text, which can be long).
fn row_key(e: &Entry) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    e.is_image().hash(&mut h);
    if e.is_image() {
        e.image.hash(&mut h);
    } else {
        let b = e.text.as_bytes();
        b.len().hash(&mut h);
        b[..b.len().min(256)].hash(&mut h);
        b[b.len().saturating_sub(256)..].hash(&mut h);
    }
    h.finish()
}

/// How far below its place each row in sight is drawn at this moment (design units, by its
/// place in sight): rising as the window opens, gliding to a new place, rising as a new entry;
/// and of that, how much is its glide to a new place.
/// Keeps `places` up to date with the view. `since`: seconds since the window opened, while its
/// rows still arrive.
fn row_offsets(mo: &mut Motion, v: &View, since: Option<f32>) -> Vec<(f32, f32)> {
    use crate::ui::anim::{ease_out, now, since as ago, Glide};
    let n = v.entries.len().min(v.scroll + ROWS).saturating_sub(v.scroll);
    let keys: Vec<u64> = (0..n).map(|k| row_key(&v.entries[v.scroll + k])).collect();
    let slot = |k: usize| CARD_Y + 4.0 + k as f32 * ROW_H;
    let query = FIELD.with(|f| f.borrow().query.clone());
    let show = (showing(false), showing(true));
    let all = || v.entries.iter().map(row_key).collect::<std::collections::HashSet<u64>>();
    let wholesale = crate::ui::anim::reduced() || mo.places.as_ref().is_none_or(|p| p.scroll != v.scroll || p.query != query || p.show != show);
    if wholesale {
        let y = keys.iter().enumerate().map(|(k, key)| (*key, Glide::at(slot(k)))).collect();
        mo.places = Some(Places { scroll: v.scroll, query, show, visible: keys.clone(), all: all(), y, came: Default::default() });
    } else if let Some(p) = mo.places.as_mut().filter(|p| p.visible != keys) {
        let now_all = all();
        for (k, key) in keys.iter().enumerate() {
            match p.y.get_mut(key) {
                Some(g) => g.go(slot(k), MOVE, true),
                None => {
                    p.y.insert(*key, Glide::at(slot(k)));
                    // (new in the list: it rises into its row; one that was in the list and
                    // only comes into sight, as another left, is simply there)
                    if !p.all.contains(key) {
                        p.came.insert(*key, now());
                    }
                }
            }
        }
        p.y.retain(|key, _| keys.contains(key));
        p.came.retain(|key, _| keys.contains(key));
        (p.visible, p.all) = (keys.clone(), now_all);
    }
    let p = mo.places.as_mut().expect("set above");
    p.came.retain(|_, t| ago(*t).as_secs_f32() < COME);
    keys.iter()
        .enumerate()
        .map(|(k, key)| {
            let open = since.map(|t| (1.0 - ease_out((t - k as f32 * 0.025) / 0.2)) * 8.0).unwrap_or(0.0);
            let moved = p.y.get(key).map(|g| g.val() - slot(k)).unwrap_or(0.0);
            let come = p.came.get(key).map(|t| (1.0 - ease_out(ago(*t).as_secs_f32() / COME)) * COME_RISE).unwrap_or(0.0);
            (open + moved + come, moved)
        })
        .collect()
}

/// Where the lit row's tile is drawn (its top, design units), from where its own glide has it
/// (`glided`, from row to row), its row's place (`slot`) and how far below that its row is drawn
/// (`row_offsets`): with the row as it rises (the window opening, a new entry), never ahead of
/// its words (audit H11). The chosen entry's tile (`chosen`: lit by the arrow keys, not the
/// pointer) is on it while it glides to a new place; the pointer's stays under the pointer.
fn tile_y(glided: f32, slot: f32, (all, moved): (f32, f32), chosen: bool) -> f32 {
    if chosen && moved != 0.0 { slot + all } else { glided + all - moved }
}

/// Whether a row of the list is still on its way to its place (`row_offsets`).
fn rows_moving(mo: &Motion) -> bool {
    mo.places.as_ref().is_some_and(|p| p.y.values().any(|g| g.busy()) || p.came.values().any(|t| crate::ui::anim::since(*t).as_secs_f32() < COME))
        || mo.empty.is_some_and(|t| crate::ui::anim::since(t).as_secs_f32() < EMPTY_IN)
}

/// How strongly the picture of an empty list shows (0 to 1): it fades in over `EMPTY_IN` when the
/// list becomes empty while the window is open; whole when the window opens empty, with less
/// motion, and in a picture drawn with no window (`opened` not called).
fn empty_art(v: &View) -> f32 {
    MOTION.with(|m| match m.borrow_mut().as_mut() {
        Some(mo) if v.entries.is_empty() && !crate::ui::anim::reduced() => {
            let now = crate::ui::anim::now();
            // (the first picture of the window: it arrives with the window)
            let from = if mo.places.is_none() { now.checked_sub(std::time::Duration::from_secs_f32(EMPTY_IN)).unwrap_or(now) } else { now };
            let t = crate::ui::anim::since(*mo.empty.get_or_insert(from)).as_secs_f32();
            crate::ui::anim::ease_out(t / EMPTY_IN)
        }
        Some(mo) => {
            mo.empty = None;
            1.0
        }
        None => 1.0,
    })
}

/// Puts a new list in the view (the history changed, or a pill or a pin moved things): the
/// entry the arrow keys were on stays chosen wherever it went, and while the list is scrolled
/// the entry at its top stays there, so that what is read does not move when something new comes
/// in above it (at the top of the list the new entry is seen arriving). Every system's window
/// reloads with it.
pub fn take_entries(v: &mut View, entries: Vec<Entry>) {
    let chosen = v.entries.get(v.selected).map(row_key);
    let top = (v.scroll > 0).then(|| v.entries.get(v.scroll).map(row_key)).flatten();
    v.entries = entries;
    let at = |key: Option<u64>| key.and_then(|k| v.entries.iter().position(|e| row_key(e) == k));
    v.selected = at(chosen).unwrap_or(0);
    if let Some(row) = at(top) {
        v.scroll = row;
    }
    follow(v);
}

thread_local! {
    static MOTION: std::cell::RefCell<Option<Motion>> = const { std::cell::RefCell::new(None) };
}

/// How long the rows take to arrive, the last of them included.
const ARRIVE: f32 = 0.45;

/// The window was just opened: it calls this, and then draws again for as long as
/// `animating` says so. Without the call nothing in the list moves.
pub fn opened() {
    use crate::ui::anim::Glide;
    MOTION.with(|m| *m.borrow_mut() = Some(Motion { y: Glide::at(0.0), on: Glide::at(0.0), opened: crate::ui::anim::now(), places: None, empty: None }));
}

/// The window was closed.
pub fn closed() {
    MOTION.with(|m| *m.borrow_mut() = None);
    // (the next window starts with an empty search field)
    FIELD.with(|f| *f.borrow_mut() = Field::default());
}

/// True while something in the list is moving: its window draws it again for every frame.
pub fn animating() -> bool {
    !crate::ui::anim::reduced() && (pin_pulse().is_some() || MOTION.with(|m| m.borrow().as_ref().map(|m| m.y.busy() || m.on.busy() || rows_moving(m) || crate::ui::anim::since(m.opened).as_secs_f32() < ARRIVE).unwrap_or(false)))
}

thread_local! {
    /// Since when the window's own pin pulses (it was just pinned or unpinned).
    static PIN_PULSE: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// The window's own pin was just clicked: its tile pulses once (ui/signal.rs), as an entry's
/// row does; the host asks for frames while `animating`. Nothing with less motion (its tile
/// shows the new state either way), nor while a capture is under way (the host asks).
pub fn window_pinned() {
    if !crate::ui::anim::reduced() {
        PIN_PULSE.set(Some(crate::ui::anim::now()));
    }
}

/// (before the screen is taken) The window's pin stops pulsing; true when it did.
pub fn hush_pin() -> bool {
    PIN_PULSE.take().is_some()
}

/// How far into its pulse the window's pin is, in seconds; None when it does not pulse.
fn pin_pulse() -> Option<f32> {
    let t = crate::ui::anim::since(PIN_PULSE.get()?).as_secs_f32();
    if t < crate::ui::signal::PULSE_S {
        Some(t)
    } else {
        PIN_PULSE.set(None);
        None
    }
}

/// A picture entry's thumbnail, ready to draw (read once, then kept: see `Thumbs`).
fn thumb(e: &Entry) -> Option<std::rc::Rc<Pixmap>> {
    thumb_with(e, |e| crate::history::thumb(e).and_then(|(w, h, px)| Pixmap::from_vec(px, tiny_skia::IntSize::from_wh(w, h)?)))
}

/// See `thumb`: `load` reads one from disk.
fn thumb_with(e: &Entry, load: impl FnOnce(&Entry) -> Option<Pixmap>) -> Option<std::rc::Rc<Pixmap>> {
    THUMBS.with(|t| {
        let t = &mut *t.borrow_mut();
        if let Some(kept) = t.map.get(&e.image) {
            // (drawn now: the last to go)
            if let Some(i) = t.order.iter().position(|k| *k == e.image) {
                if let Some(k) = t.order.remove(i) {
                    t.order.push_back(k);
                }
            }
            return kept.clone();
        }
        let got = load(e).map(std::rc::Rc::new);
        while t.order.len() >= THUMBS_KEPT {
            let Some(old) = t.order.pop_front() else { break };
            t.map.remove(&old);
        }
        t.order.push_back(e.image.clone());
        t.map.insert(e.image.clone(), got.clone());
        got
    })
}

// Design units (multiplied by the display scaling).
/// How strong the window's dark tint over its blurred backdrop is (of 255): 196, firmer than
/// the other windows' 132, so that its lines read easily.
pub const TINT: u8 = 196;
pub const W: f32 = 420.0;
pub const H: f32 = 522.0 + FIELD_ROOM;
/// Room around the window for its shadow.
pub const M: f32 = 24.0;
const P: f32 = 20.0;
const CARD_Y: f32 = 128.0 + FIELD_ROOM;
/// The part at the top by which the window is moved (the × excepted).
pub const HEAD: f32 = 84.0;
/// The search field, under the header, as wide as the card; and how much higher the window is
/// for it (where this system's window has none, nothing moves).
const FIELD_Y: f32 = 86.0;
const FIELD_H: f32 = 32.0;
const FIELD_ROOM: f32 = if SEARCH { 40.0 } else { 0.0 };
/// The row of pills that choose what the list shows: Text, Pictures.
const PILLS_Y: f32 = 88.0 + FIELD_ROOM;
const PILL_H: f32 = 28.0;
pub const ROW_H: f32 = 40.0;
/// How many entries show at once; the wheel and the arrow keys move through the rest.
pub const ROWS: usize = 8;
const CARD_H: f32 = ROWS as f32 * ROW_H + 8.0;
const FOOT_H: f32 = 56.0;

/// Whether this system's window can be pinned, pins entries and pastes on a click (both do:
/// src/win/history.rs, src/mac/history.rs).
pub const PINS: bool = true;

/// Whether this system opens a picture of the history in the capture overlay to mark it up
/// again (ui/laid.rs; src/win/overlay.rs `open_picture`, src/mac/overlay.rs
/// `try_open_picture`). Where it does not, the rows have no "Mark up" and a right click on a
/// picture copies it, as on a text.
pub const MARK_UP: bool = cfg!(any(windows, target_os = "macos"));

/// Whether this system's window has the search field, and reads the words on the pictures for
/// it (src/history.rs `read_pictures`; the window's keys: src/win/history.rs,
/// src/mac/history.rs). Where it does not, the window is as it was.
pub const SEARCH: bool = cfg!(any(windows, target_os = "macos"));

/// What the empty search field says it finds. Not "pictures": one too large to read (see
/// src/history.rs `MAX_READ_PIXELS`) has no words, and so has one whose words could not be read.
const PLACEHOLDER: &str = "Find copied text and words read from pictures";

/// What is typed in the search field cannot be longer than this many letters.
pub const MAX_QUERY: usize = 80;

/// The search field of the window on this thread: what is typed in it, whether it has the
/// keyboard, and what the last search found (`Found::shown`): how many texts and pictures
/// match, and how many pictures were not read yet.
#[derive(Clone, Default)]
struct Field {
    query: String,
    focus: bool,
    counts: Option<(usize, usize)>,
    unread: usize,
}

thread_local! {
    static FIELD: std::cell::RefCell<Field> = std::cell::RefCell::new(Field::default());
}

/// What is typed in the search field.
pub fn query() -> String {
    FIELD.with(|f| f.borrow().query.clone())
}

/// Puts words in the search field (a render of made-up entries; the tests).
#[allow(dead_code)]
pub fn set_query(q: &str) {
    FIELD.with(|f| f.borrow_mut().query = q.chars().filter(|c| !c.is_control()).take(MAX_QUERY).collect());
}

/// Whether the list is searched now: the field holds a word.
pub fn searching() -> bool {
    FIELD.with(|f| !f.borrow().query.trim().is_empty())
}

/// A letter was typed: it goes to the end of the field. False when it does not (the field is
/// full, a space before any word, not a letter at all).
pub fn type_char(c: char) -> bool {
    FIELD.with(|f| {
        let q = &mut f.borrow_mut().query;
        if c.is_control() || q.chars().count() >= MAX_QUERY || (c.is_whitespace() && q.is_empty()) {
            return false;
        }
        q.push(if c.is_whitespace() { ' ' } else { c });
        true
    })
}

/// Backspace: the last letter goes, or (`word`: with Ctrl) the last word. False when the
/// field was empty.
pub fn erase(word: bool) -> bool {
    FIELD.with(|f| {
        let q = &mut f.borrow_mut().query;
        if q.pop().is_none() {
            return false;
        }
        if word {
            let kept = q.trim_end().rfind(' ').map(|i| i + 1).unwrap_or(0);
            q.truncate(kept);
        }
        true
    })
}

/// Esc: the field is emptied first (true: the window stays); with an empty field the window
/// closes, as it always did (false).
pub fn escape() -> bool {
    FIELD.with(|f| {
        let q = &mut f.borrow_mut().query;
        let had = !q.is_empty();
        q.clear();
        had
    })
}

/// The field has the keyboard (the window has it), or not: its ring and its caret show it.
/// True when that changed.
pub fn set_focus(on: bool) -> bool {
    FIELD.with(|f| std::mem::replace(&mut f.borrow_mut().focus, on) != on)
}

/// A text as it is searched: small letters without their marks (č, ć, š, ž and đ are c, c, s,
/// z and d; a final ς is σ), so that a search finds a word however it was typed.
pub fn fold(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    for c in t.chars() {
        fold_into(c, &mut out);
    }
    out
}

fn fold_into(c: char, out: &mut String) {
    if c.is_ascii() {
        out.push(c.to_ascii_lowercase());
        return;
    }
    for l in c.to_lowercase() {
        match l {
            // (a mark that stands on the letter before it)
            '\u{300}'..='\u{36f}' => {}
            // (the sigma at the end of a Greek word is the same letter: a capital Σ is σ when
            // it is made small, wherever it stands)
            'ς' => out.push('σ'),
            'ß' => out.push_str("ss"),
            'æ' => out.push_str("ae"),
            'œ' => out.push_str("oe"),
            _ => out.push(plain(l)),
        }
    }
}

/// A small letter without its mark (the Latin letters of the European languages).
fn plain(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' | 'ð' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' | 'ħ' => 'h',
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
        'ĵ' => 'j',
        'ķ' => 'k',
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => 's',
        'ţ' | 'ť' | 'ŧ' | 'ț' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        _ => c,
    }
}

/// As `fold`, and for every byte of what it gives, where the letter it came from begins in `t`.
fn fold_map(t: &str) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(t.len());
    let mut map = Vec::with_capacity(t.len());
    for (i, c) in t.char_indices() {
        fold_into(c, &mut out);
        map.resize(out.len(), i);
    }
    (out, map)
}

/// The words searched for: what was typed, as it is searched (`fold`), word by word.
pub fn terms(query: &str) -> Vec<String> {
    fold(query).split_whitespace().map(str::to_string).collect()
}

/// Whether a text (as it is searched: `fold`) has every one of the words, anywhere in it.
pub fn matches(folded: &str, terms: &[String]) -> bool {
    terms.iter().all(|t| folded.contains(t.as_str()))
}

/// The history as the window holds it while it is open: every entry, and each as it is
/// searched (a text by its text, a picture by the words read on it), made at the first search
/// and kept, so that a letter typed only looks through what is there.
pub struct Found {
    all: Vec<Entry>,
    hay: std::cell::OnceCell<Vec<String>>,
}

impl Found {
    /// The history as it is now, and the list's change count it is at least as new as: the
    /// window shows it, and loads it again when the count moves on. The count is read first,
    /// so that words read on a picture while the list is loaded move it past what was read
    /// (the next look loads them), and are never taken as shown already.
    pub fn snapshot() -> (u64, Found) {
        Found::snapshot_with(crate::history::changes, crate::history::entries)
    }

    /// See `snapshot`: `changes` reads the count, `load` the list.
    fn snapshot_with(changes: impl FnOnce() -> u64, load: impl FnOnce() -> Vec<Entry>) -> (u64, Found) {
        let seen = changes();
        (seen, Found::of(load()))
    }

    pub fn of(all: Vec<Entry>) -> Found {
        Found { all, hay: std::cell::OnceCell::new() }
    }

    /// The entries the list shows: those of the kinds whose pill is on that have every word
    /// of the search field, newest first; all of those kinds while the field is empty. The
    /// field remembers how many texts and pictures matched, for the pills.
    pub fn shown(&self) -> Vec<Entry> {
        let c = crate::config::get();
        let (out, counts) = self.pick(&terms(&query()), c.history_text, c.history_pictures);
        let unread = if counts.is_some() { crate::history::unread() } else { 0 };
        FIELD.with(|f| {
            let mut f = f.borrow_mut();
            (f.counts, f.unread) = (counts, unread);
        });
        out
    }

    /// See `shown`: the entries, and with words to search for, how many texts and pictures
    /// have them (whatever the pills show).
    fn pick(&self, terms: &[String], text: bool, pictures: bool) -> (Vec<Entry>, Option<(usize, usize)>) {
        let kind = |e: &Entry| if e.is_image() { pictures } else { text };
        if terms.is_empty() {
            return (self.all.iter().filter(|e| kind(e)).cloned().collect(), None);
        }
        let hay = self.hay.get_or_init(|| self.all.iter().map(|e| fold(if e.is_image() { e.words.as_deref().unwrap_or("") } else { &e.text })).collect());
        let (mut out, mut counts) = (Vec::new(), (0, 0));
        for (e, h) in self.all.iter().zip(hay) {
            if !matches(h, terms) {
                continue;
            }
            if e.is_image() {
                counts.1 += 1;
            } else {
                counts.0 += 1;
            }
            if kind(e) {
                out.push(e.clone());
            }
        }
        (out, Some(counts))
    }
}

/// How much of an entry is looked through for the line its row shows while the list is
/// searched (the search itself looks through all of it): the row is drawn at every frame.
const LOOK: usize = 16 * 1024;

/// The line of an entry that has one of the words searched for, as its row shows it in `room`
/// units, and the parts of it to mark (from byte, to byte): the line is shown from a little
/// before the word when the word would not be in view otherwise. None when no line has one
/// (within `LOOK`).
fn found_line(t: &str, terms: &[String], room: f32, font: Font, s: f32) -> Option<(String, Vec<(usize, usize)>)> {
    let mut end = t.len().min(LOOK);
    while !t.is_char_boundary(end) {
        end -= 1;
    }
    let wide = |t: &str| text::measure(t, font, s).0 as f32 / s;
    for raw in t[..end].lines() {
        let line = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        let (folded, map) = fold_map(&line);
        let Some((at, len)) = terms.iter().filter_map(|t| folded.find(t.as_str()).map(|p| (p, t.len()))).min() else { continue };
        let (a, b) = (map[at], map_end(&line, &map, at + len));
        // (in view as the line stands: the word ends within what fits)
        let shown = if b <= 400 && wide(&line[..b]) + wide("…") <= room {
            line
        } else {
            // (from the start of a word, up to some twenty letters before the one found)
            let mut from = a;
            for (n, (i, _)) in line[..a].char_indices().rev().enumerate() {
                if n >= 20 {
                    break;
                }
                from = i;
            }
            if from > 0 {
                from = line[from..a].find(' ').map(|i| from + i + 1).unwrap_or(a);
            }
            // (a narrow row, as a picture's is: from the word itself)
            if from < a && wide(&format!("…{}…", &line[from..b])) > room {
                from = a;
            }
            if from > 0 { format!("…{}", &line[from..]) } else { line }
        };
        let shown = crate::ui::panel::fit_end(&shown, room, font, s);
        let marks = marks_in(&shown, terms);
        return Some((shown, marks));
    }
    None
}

/// Where the letter ends in `t` that gave the byte before `end` of what `fold_map` made of it.
fn map_end(t: &str, map: &[usize], end: usize) -> usize {
    let i = map[end - 1];
    i + t[i..].chars().next().map_or(0, char::len_utf8)
}

/// Every place in `shown` where one of the words searched for stands, as (from byte, to byte),
/// in order, those that touch made one.
fn marks_in(shown: &str, terms: &[String]) -> Vec<(usize, usize)> {
    let (folded, map) = fold_map(shown);
    let mut all: Vec<(usize, usize)> = terms.iter().flat_map(|t| folded.match_indices(t.as_str()).map(|(p, m)| (map[p], map_end(shown, &map, p + m.len()))).collect::<Vec<_>>()).collect();
    all.sort();
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (a, b) in all {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// The end of the text that fits in `max` design units, with an ellipsis in front: the search
/// field shows the last of what is typed in it.
fn fit_start(t: &str, max: f32, font: Font, s: f32) -> String {
    let wide = |t: &str| text::measure(t, font, s).0 as f32 / s;
    if wide(t) <= max {
        return t.to_string();
    }
    let starts: Vec<usize> = t.char_indices().map(|(i, _)| i).collect();
    starts.iter().map(|&i| format!("…{}", &t[i..])).find(|c| wide(c) <= max).unwrap_or_default()
}

/// A magnifying glass, in lines as the other icons: the search field's sign.
fn draw_glass(pm: &mut PixmapMut, cx: f32, cy: f32, size: f32, rgb: u32, a: f32) {
    let mut pb = PathBuilder::new();
    let (r, c) = (size * 0.3, size * 0.08);
    pb.push_circle(cx - c, cy - c, r);
    let d = r * std::f32::consts::FRAC_1_SQRT_2;
    pb.move_to(cx - c + d, cy - c + d);
    pb.line_to(cx + size * 0.42, cy + size * 0.42);
    if let Some(p) = pb.finish() {
        let stroke = Stroke { width: (size * 0.1).max(1.0), line_cap: LineCap::Round, ..Default::default() };
        pm.stroke_path(&p, &paint(rgb, (a.clamp(0.0, 1.0) * 255.0) as u8), &stroke, Transform::identity(), None);
    }
}

/// An icon at `a` of its strength (0 to 1): drawn apart and laid on, as icons have no strength
/// of their own.
fn draw_icon_at(pm: &mut PixmapMut, icon: Icon, cx: f32, cy: f32, size: f32, rgb: u32, a: f32) {
    if a >= 1.0 {
        draw_icon(pm, icon, cx, cy, size, rgb);
        return;
    }
    let n = (size * 1.5).ceil() as u32 + 2;
    let (ox, oy) = ((cx - n as f32 / 2.0).floor(), (cy - n as f32 / 2.0).floor());
    let Some(mut tmp) = Pixmap::new(n, n) else { return };
    if a <= 0.0 {
        return;
    }
    draw_icon(&mut tmp.as_mut(), icon, cx - ox, cy - oy, size, rgb);
    let paint = PixmapPaint { opacity: a, ..PixmapPaint::default() };
    pm.draw_pixmap(ox as i32, oy as i32, tmp.as_ref(), &paint, Transform::identity(), None);
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Item {
    /// The search field: what is typed while the window has the keyboard goes into it.
    Search,
    /// The × at the right of the search field, while something is typed in it: empties it.
    Erase,
    /// "Mark up", beside the pin of a picture (by its place in the whole list): opens the
    /// picture in the capture overlay, to draw on it again.
    RowEdit(usize),
    /// The pin at the top right: keeps the window open, above everything.
    Pin,
    /// The pin at the right of an entry (by its place in the whole list): keeps the entry.
    RowPin(usize),
    /// An entry, by its place in the whole list.
    Row(usize),
    /// "Clear all".
    Clear,
    /// The × at the top right.
    Close,
    /// A pill at the top: the list shows copied text (false) or screenshots (true).
    Show(bool),
}

/// The pills at the top, as (picture, label, [x, y, w, h]).
fn pills() -> [(bool, &'static str, [f32; 4]); 2] {
    // (room for the label and its count, up to three digits)
    let (tw, pw) = (100.0, 124.0);
    [(false, "Text", [P, PILLS_Y, tw, PILL_H]), (true, "Pictures", [P + tw + 8.0, PILLS_Y, pw, PILL_H])]
}

/// The pill shows its kind now.
pub fn showing(picture: bool) -> bool {
    let c = crate::config::get();
    if picture { c.history_pictures } else { c.history_text }
}

/// The entries the list shows: those of the kinds whose pill is on, newest first. (A window
/// with the search field asks `Found::shown`.)
#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
pub fn shown() -> Vec<Entry> {
    crate::history::entries().into_iter().filter(|e| showing(e.is_image())).collect()
}

/// A click on a pill: it turns its kind on or off; the last one on stays on (with only one
/// on, the list would otherwise show nothing).
pub fn toggle_show(picture: bool) {
    let other = showing(!picture);
    if showing(picture) && !other {
        return;
    }
    crate::config::update(|c| {
        if picture {
            c.history_pictures = !c.history_pictures;
        } else {
            c.history_text = !c.history_text;
        }
    });
}

/// The pills count the entries the view holds, not the history kept on this computer.
static COUNT_SHOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// For a render of made-up entries (`--selftest-history`): the pills count those rows. They
/// used to read the real history, so a picture of five made-up rows said "Text 0" over them.
/// The window itself never calls this.
#[allow(dead_code)]
pub fn count_shown() {
    COUNT_SHOWN.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// What the window shows at this moment.
#[derive(Clone)]
pub struct View {
    pub entries: Vec<Entry>,
    /// The first entry that shows.
    pub scroll: usize,
    /// The entry the arrow keys are on.
    pub selected: usize,
    pub hover: Option<Item>,
    /// What this computer is called in the list ("This Mac", "This PC").
    pub this: &'static str,
    /// The window is pinned: it stays open, above everything.
    pub pinned: bool,
    /// Something was just done with an entry: which one, how far its sign (ui/signal.rs: a
    /// pulse and a chip) has come (0 to 1 over `signal::CHIP_S`; see `flash_secs`), and what.
    pub flash: Option<(usize, f32, Did)>,
}

/// What was just done with an entry; its row says so for a moment.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Did {
    Copied,
    Pasted,
    Pinned,
    Unpinned,
}

impl Did {
    pub fn word(self) -> &'static str {
        match self {
            Did::Copied => "Copied",
            Did::Pasted => "Pasted",
            Did::Pinned => "Pinned",
            Did::Unpinned => "Unpinned",
        }
    }
}

/// How wide the part of a row is that belongs to its pin (the whole height of the row: a
/// target that is easy to hit).
pub const PIN_W: f32 = 38.0;
/// How wide the part of a picture's row is that belongs to "Mark up", left of its pin: a
/// small pill with a pen and the words (`EDIT_WORD`), on every picture's row, so that it is
/// seen without pointing at the row. (It was a pen alone, and only on the row pointed at.)
pub const EDIT_W: f32 = 78.0;
pub const EDIT_WORD: &str = "Mark up";
/// The pill itself, inside that part: how far in it begins, and how high it is.
const EDIT_IN: f32 = 2.0;
const EDIT_H: f32 = 24.0;

/// How much room a row has for where its entry came from and how long ago, at the right: less
/// on a picture's row, which has "Mark up" there too, so that its size still fits at the left.
fn meta_room(e: &Entry) -> f32 {
    let pin_side = if PINS { 26.0 } else { 0.0 };
    if marks_up(e) { 150.0 - pin_side - 48.0 } else { 150.0 - pin_side }
}

/// How much of a row's right end is its pin's and its "Mark up": the words of the row end
/// before it, a little clear of the pill.
fn row_side(e: &Entry) -> f32 {
    match (PINS, marks_up(e)) {
        (_, true) => (if PINS { PIN_W } else { 4.0 }) + EDIT_W + 4.0,
        (true, false) => 26.0,
        _ => 0.0,
    }
}

/// Whether the entry's row has "Mark up": a picture, where this system can open it.
pub fn marks_up(e: &Entry) -> bool {
    MARK_UP && e.is_image()
}

/// What the header says under the title.
fn hint(pictures: bool) -> &'static str {
    match (PINS, MARK_UP && pictures) {
        (true, true) => "Right-click text to copy it, or a picture to mark it up",
        (true, false) => "A click pastes where you were typing, else copies",
        _ => "What you copied lately; a click copies it again",
    }
}

/// Every clickable part as (item, [x, y, w, h]) in design units.
pub fn items(v: &View) -> Vec<(Item, [f32; 4])> {
    let mut out = vec![(Item::Close, [W - P - 26.0, P - 4.0, 28.0, 28.0])];
    if PINS {
        out.push((Item::Pin, [W - P - 26.0 - 32.0, P - 4.0, 28.0, 28.0]));
    }
    for (picture, _, r) in pills() {
        out.push((Item::Show(picture), r));
    }
    if SEARCH {
        // (the × first: it lies in the field and must win the hit test)
        if !query().is_empty() {
            out.push((Item::Erase, [W - P - 30.0, FIELD_Y + 3.0, 26.0, 26.0]));
        }
        out.push((Item::Search, [P, FIELD_Y, W - 2.0 * P, FIELD_H]));
    }
    // (not while the list is searched: "Clear all" clears the history, not what was found)
    if v.entries.iter().any(|e| !e.pinned) && !searching() {
        out.push((Item::Clear, [W - P - 124.0, H - FOOT_H + 12.0, 124.0, 32.0]));
    }
    for (k, i) in (v.scroll..v.entries.len().min(v.scroll + ROWS)).enumerate() {
        let (x, y, w) = (P + 4.0, CARD_Y + 4.0 + k as f32 * ROW_H, W - 2.0 * P - 8.0);
        // (the pin first: it lies on its row and must win the hit test)
        if PINS {
            out.push((Item::RowPin(i), [x + w - PIN_W, y, PIN_W, ROW_H]));
        }
        if marks_up(&v.entries[i]) {
            out.push((Item::RowEdit(i), [x + w - if PINS { PIN_W } else { 4.0 } - EDIT_W, y, EDIT_W, ROW_H]));
        }
        out.push((Item::Row(i), [x, y, w, ROW_H]));
    }
    out
}

/// The first line of the text, with its runs of spaces made one, and a mark when there is more.
fn first_line(t: &str) -> String {
    let mut lines = t.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty());
    let first = lines.next().unwrap_or_default();
    if lines.next().is_some() {
        first + " …"
    } else {
        first
    }
}

/// The part of the window that does not change while it is open (see `CHROME`).
fn draw_chrome(buf: &mut [u8], lw: i32, lh: i32, s: f32, bd: Option<&Pixmap>) {
    let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
    let o = M * s;
    let u = |x: f32| o + x * s;
        let bottom = u(H).round();
        // (a firmer glass than the other windows: its lines of text are read, owner's choice, 15 Dec 2026)
        glass::panel(&mut pm, bd, o, o, W * s, bottom - o, 14.0 * s, s, TINT);

        // The footer: a darker strip that follows the window's bottom corners.
        let y_foot = H - FOOT_H;
        {
            let (x0, y0, x1, y1, r) = (u(0.0) + 1.0, u(y_foot).round(), u(W) - 1.0, bottom - 1.0, 13.0 * s);
            let k = r * 0.5523;
            let mut pb = PathBuilder::new();
            pb.move_to(x0, y0);
            pb.line_to(x1, y0);
            pb.line_to(x1, y1 - r);
            pb.cubic_to(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1);
            pb.line_to(x0 + r, y1);
            pb.cubic_to(x0 + r - k, y1, x0, y1 - r + k, x0, y1 - r);
            pb.close();
            if let Some(p) = pb.finish() {
                pm.fill_path(&p, &paint(0x000000, la(34)), FillRule::Winding, Transform::identity(), None);
            }
            fill_rect(&mut pm, u(0.0) + 1.0, u(y_foot).round(), W * s - 2.0, 1.0, layer(), la(20));
        }

        // Header: the feather, the title, what it is.
        draw_logo(&mut pm, u(P + 2.0), u(P + 2.0), 44.0 * s);
        // The card with the entries.
        let top = u(CARD_Y).round();
        let height = u(CARD_Y + CARD_H).round() - top;
        fill_rrect(&mut pm, u(P).round(), top, ((W - 2.0 * P) * s).round(), height, 10.0 * s, layer(), la(13));
        stroke_rrect(&mut pm, u(P).round(), top, ((W - 2.0 * P) * s).round(), height, 10.0 * s, 1.0, layer(), la(20));
}

/// Draws the window into a premultiplied BGRA buffer of lw x lh pixels (the window and the
/// room for its shadow). `bd` is the blurred screen behind it.
pub fn draw(buf: &mut [u8], lw: i32, lh: i32, s: f32, v: &View, bd: Option<&Pixmap>) {
    let key = chrome_key(lw, lh, s, bd);
    let cached = CHROME.with(|c| match c.borrow().as_ref() {
        Some((k, px)) if *k == key && px.len() == buf.len() => {
            buf.copy_from_slice(px);
            true
        }
        _ => false,
    });
    if !cached {
        buf.fill(0);
        draw_chrome(buf, lw, lh, s, bd);
        CHROME.with(|c| *c.borrow_mut() = Some((key, buf.to_vec())));
    }
    let mut labels: Vec<(String, f32, f32, Font, u32)> = Vec::new();
    // (the middle of the row that shows what was just done, in units: its chip)
    let field = FIELD.with(|f| f.borrow().clone());
    let words = terms(&field.query);
    let th = |f: Font| text::measure("Ag", f, s).1 as f32 / s;
    let tw = |t: &str, f: Font| text::measure(t, f, s).0 as f32 / s;
    {
        let Some(mut pm) = PixmapMut::from_bytes(buf, lw as u32, lh as u32) else { return };
        let o = M * s;
        let u = |x: f32| o + x * s;
        let what = hint(v.entries.iter().any(|e| e.is_image()));
        labels.push((what.into(), P + 62.0, P + 32.0, Font::Small, muted()));
        // (pointed at: the glowing tile of the rest of Skyshot, red on the close button)
        let hot = v.hover == Some(Item::Close);
        if hot {
            hover_tile(&mut pm, u(W - P - 26.0), u(P - 4.0), 28.0 * s, 28.0 * s, 7.0 * s, 1.0, true, true, s);
        }
        draw_icon(&mut pm, Icon::Close, u(W - P - 12.0), u(P + 10.0), crate::draw::CLOSE_GLYPH * s, crate::draw::close_ink(hot));
        if PINS {
            // The window's pin: coloured while the window is pinned.
            let (x, y) = (W - P - 26.0 - 32.0, P - 4.0);
            let hot = v.hover == Some(Item::Pin);
            if hot {
                hover_tile(&mut pm, u(x), u(y), 28.0 * s, 28.0 * s, 7.0 * s, 1.0, false, true, s);
            } else if v.pinned {
                in_use_tile(&mut pm, u(x), u(y), 28.0 * s, 28.0 * s, 7.0 * s, 1.0);
            }
            if let Some(t) = pin_pulse() {
                crate::ui::signal::draw_pulse(&mut pm, u(x), u(y), 28.0 * s, 28.0 * s, 7.0 * s, s, t);
            }
            draw_icon(&mut pm, Icon::Pin, u(x + 14.0), u(y + 14.0), 15.0 * s, if hot { lit_ink(false) } else if v.pinned { tool_ink() } else { muted() });
        }

        // The search field: a magnifying glass, what is typed (its end, when it is long), the
        // caret and Settings' ring while the window has the keyboard, and a × that empties it.
        if SEARCH {
            let (x, y, w, h) = (P, FIELD_Y, W - 2.0 * P, FIELD_H);
            let hot = v.hover == Some(Item::Search) || v.hover == Some(Item::Erase);
            fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 8.0 * s, layer(), la(if hot || field.focus { 18 } else { 11 }));
            stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 8.0 * s, 1.0, layer(), la(if hot { 36 } else { 24 }));
            if field.focus {
                stroke_rrect(&mut pm, u(x - 2.0), u(y - 2.0), (w + 4.0) * s, (h + 4.0) * s, 10.0 * s, (2.0 * s).max(1.0), ACCENT, 230);
            }
            let typed = !field.query.is_empty();
            draw_glass(&mut pm, u(x + 17.0), u(y + h / 2.0), 15.0 * s, if typed || field.focus { soft() } else { muted() }, 1.0);
            let (tx, ty) = (x + 34.0, y + (h - th(Font::Body)) / 2.0);
            let mut caret = tx;
            if typed {
                let shown = fit_start(&field.query, w - 34.0 - 40.0, Font::Body, s);
                caret = tx + tw(&shown, Font::Body) + 1.0;
                labels.push((shown, tx, ty, Font::Body, ink()));
                let over = v.hover == Some(Item::Erase);
                if over {
                    hover_tile(&mut pm, u(x + w - 30.0), u(y + 3.0), 26.0 * s, 26.0 * s, 7.0 * s, 1.0, false, true, s);
                }
                draw_icon(&mut pm, Icon::Close, u(x + w - 17.0), u(y + h / 2.0), 11.0 * s, if over { lit_ink(false) } else { muted() });
            } else {
                // (the first thing read in the window: at 4.5 to 1 or more on any glass)
                labels.push((PLACEHOLDER.into(), tx, ty, Font::Body, quiet()));
            }
            if field.focus {
                fill_rect(&mut pm, u(caret).round(), u(y + 8.0), (1.5 * s).round().max(1.0), (h - 16.0) * s, ink(), 235);
            }
        }

        // The pills: one that is on has a blue edge and a blue tint.
        // (each pill says how many of its kind the history holds: "Text 22", "Pictures 28")
        let (texts, pictures) = crate::history::counts();
        let mut counts = [texts, pictures];
        // (a render of made-up entries counts those: `count_shown`, or `SKYSHOT_HISTORY_COUNTED`
        // in test mode)
        if COUNT_SHOWN.load(std::sync::atomic::Ordering::Relaxed) || crate::test_env("SKYSHOT_HISTORY_COUNTED").is_some() {
            let p = v.entries.iter().filter(|e| e.is_image()).count();
            counts = [v.entries.len() - p, p];
        }
        // (while the list is searched: how many of each kind have the words)
        if let Some((t, p)) = field.counts.filter(|_| !words.is_empty()) {
            counts = [t, p];
        }
        for (picture, label, [x, y, w, h]) in pills() {
            let on = showing(picture);
            let hot = v.hover == Some(Item::Show(picture));
            let fill = if on { la(1) } else { la(if hot { 22 } else { 10 }) };
            if on {
                fill_rrect(&mut pm, u(x), u(y), w * s, h * s, h / 2.0 * s, ACCENT, if hot { 70 } else { 46 });
                stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, h / 2.0 * s, 1.5 * s, ACCENT, 255);
            } else {
                fill_rrect(&mut pm, u(x), u(y), w * s, h * s, h / 2.0 * s, layer(), fill);
                stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, h / 2.0 * s, 1.0, layer(), la(30));
            }
            let icon = if picture { Icon::Area } else { Icon::Text };
            let count = counts[picture as usize].to_string();
            let (lw_, cw, iw) = (tw(label, Font::Small), tw(&count, Font::Small), 14.0);
            let x0 = x + (w - iw - 6.0 - lw_ - 6.0 - cw) / 2.0;
            draw_icon(&mut pm, icon, u(x0 + iw / 2.0), u(y + h / 2.0), iw * s, if on { ACCENT } else { muted() });
            labels.push((label.into(), x0 + iw + 6.0, y + (h - th(Font::Small)) / 2.0, Font::Small, if on { ink() } else { muted() }));
            labels.push((count, x0 + iw + 6.0 + lw_ + 6.0, y + (h - th(Font::Small)) / 2.0, Font::Small, if on { ink() } else { muted() }));
        }
        // (an empty list's picture fades in as the list becomes empty, the words with it at once:
        // the search keeps up with each key, and the next key that finds something ends it)
        let art = empty_art(v);
        if v.entries.is_empty() && !words.is_empty() {
            // (searched, and nothing has the words)
            let mid = W / 2.0;
            draw_glass(&mut pm, u(mid), u(CARD_Y + CARD_H / 2.0 - 22.0), 22.0 * s, faint(), art);
            let t = "No matches";
            labels.push((t.into(), mid - tw(t, Font::Body) / 2.0, CARD_Y + CARD_H / 2.0, Font::Body, soft()));
            let t = match field.unread {
                0 => "Try fewer or other words".to_string(),
                1 => "The words on 1 picture are still being read".to_string(),
                n => format!("The words on {n} pictures are still being read"),
            };
            labels.push((t.clone(), mid - tw(&t, Font::Small) / 2.0, CARD_Y + CARD_H / 2.0 + 20.0, Font::Small, muted()));
        } else if v.entries.is_empty() {
            let mid = W / 2.0;
            draw_icon_at(&mut pm, Icon::Copy, u(mid), u(CARD_Y + CARD_H / 2.0 - 22.0), 22.0 * s, faint(), art);
            let t = match (showing(false), showing(true)) {
                (true, false) => "No copied text here",
                (false, true) => "No screenshots here",
                _ => "Nothing copied yet",
            };
            labels.push((t.into(), mid - tw(t, Font::Body) / 2.0, CARD_Y + CARD_H / 2.0, Font::Body, soft()));
            let t = "Text and screenshots you copy show here";
            labels.push((t.into(), mid - tw(t, Font::Small) / 2.0, CARD_Y + CARD_H / 2.0 + 20.0, Font::Small, muted()));
        }
        // The row under the mouse (or the one the arrow keys chose): a highlight that glides
        // from row to row. And since when the window is open, while its rows still arrive.
        let rows: Vec<(Item, [f32; 4])> = items(v).into_iter().filter(|(it, _)| matches!(it, Item::Row(_))).collect();
        let lit_row = rows.iter().find(|(it, _)| match it {
            Item::Row(i) => v.hover == Some(*it) || v.hover == Some(Item::RowPin(*i)) || v.hover == Some(Item::RowEdit(*i)) || (v.hover.is_none() && v.selected == *i && !v.pinned),
            _ => false,
        });
        let target = lit_row.map(|(_, r)| r[1]);
        let (lit, dys) = MOTION.with(|m| match m.borrow_mut().as_mut() {
            Some(mo) if !crate::ui::anim::reduced() => {
                match target {
                    Some(y) => {
                        if mo.on.val() <= 0.0 {
                            mo.y = crate::ui::anim::Glide::at(y);
                        }
                        mo.y.go(y, 0.11, true);
                        mo.on.go(1.0, 0.09, true);
                    }
                    None => mo.on.go(0.0, 0.12, true),
                }
                let t = crate::ui::anim::since(mo.opened).as_secs_f32();
                let dys = row_offsets(mo, v, (t < ARRIVE).then_some(t));
                (Some((mo.y.val(), mo.on.val())), dys)
            }
            Some(mo) => {
                // (with less motion everything is in its place: nothing to glide from later)
                mo.places = None;
                (target.map(|y| (y, 1.0)), Vec::new())
            }
            None => (target.map(|y| (y, 1.0)), Vec::new()),
        });
        // (how far below its place a row in sight is drawn, and how much of that is a glide to
        // a new place)
        let dy = |k: usize| dys.get(k).copied().unwrap_or((0.0, 0.0));
        if let (Some((y, on)), Some((_, [x, _, w, h]))) = (lit.filter(|l| l.1 > 0.01), rows.first()) {
            // (the tile goes with its row: it rises with it as the window opens or the entry is
            // new, and follows it to its new place, never ahead of its words)
            let y = match lit_row {
                // (lit by the pointer it stays under the pointer; lit as the entry the arrow keys
                // chose it goes where that entry goes)
                Some((Item::Row(i), [_, ry, _, _])) => tile_y(y, *ry, dy(i - v.scroll), v.hover.is_none()),
                _ => y,
            };
            hover_tile(&mut pm, u(*x), u(y + 2.0), w * s, (h - 4.0) * s, 7.0 * s, on, false, false, s);
        }
        for (item, [x, y, w, h]) in rows.iter().copied() {
            let Item::Row(i) = item else { continue };
            let e = &v.entries[i];
            let k = i - v.scroll;
            // (each row a moment after the one above it, rising into its place; an entry that
            // moved in the list gliding to its new one; a new one rising in)
            let (all, moved) = dy(k);
            // (the line between rows stays with the rows, not with an entry that passes)
            if k > 0 {
                fill_rect(&mut pm, u(P + 12.0), u(y + all - moved).round(), (W - 2.0 * P - 24.0) * s, 1.0, layer(), la(14));
            }
            let y = y + all;
            let on_row = v.hover == Some(item) || v.hover == Some(Item::RowPin(i)) || v.hover == Some(Item::RowEdit(i));
            // Just pasted or copied (pinned, unpinned): the row pulses, and a chip on it says
            // what was done (ui/signal.rs; drawn over the words, below).
            if let Some((_, p, _)) = v.flash.filter(|(row, _, _)| *row == i) {
                crate::ui::signal::draw_pulse(&mut pm, u(x), u(y + 2.0), w * s, (h - 4.0) * s, 7.0 * s, s, flash_secs(p));
            }
            // The entry's pin, at the far right, on every row: coloured on a pinned entry,
            // faint on the others, clearer under the pointer.
            // (a picture keeps room for "Mark up" beside it, so that nothing moves when the
            // row is pointed at and the pen shows)
            let side = row_side(e);
            if marks_up(e) {
                // "Mark up": a pill with the pen and the words, on every picture's row; clearer
                // on the row pointed at, and lit as any button under the pointer itself.
                let ex = x + w - if PINS { PIN_W } else { 4.0 } - EDIT_W + EDIT_IN;
                let (pw_, py) = (EDIT_W - 2.0 * EDIT_IN, y + (h - EDIT_H) / 2.0);
                let hot = v.hover == Some(Item::RowEdit(i));
                if hot {
                    hover_tile(&mut pm, u(ex), u(py), pw_ * s, EDIT_H * s, 7.0 * s, 1.0, false, true, s);
                } else {
                    fill_rrect(&mut pm, u(ex), u(py), pw_ * s, EDIT_H * s, 7.0 * s, layer(), la(if on_row { 26 } else { 14 }));
                    stroke_rrect(&mut pm, u(ex), u(py), pw_ * s, EDIT_H * s, 7.0 * s, 1.0, layer(), la(if on_row { 40 } else { 24 }));
                }
                let rgb = if hot { lit_ink(false) } else if on_row { ink() } else { muted() };
                // (the pen and the words together stand in the pill's middle, on one line)
                let ww = tw(EDIT_WORD, Font::Small);
                let x0 = ex + (pw_ - (13.0 + 4.0 + ww)) / 2.0;
                draw_icon(&mut pm, Icon::Pen, u(x0 + 6.5), u(y + h / 2.0), 13.0 * s, rgb);
                labels.push((EDIT_WORD.into(), x0 + 17.0, y + (h - th(Font::Small)) / 2.0, Font::Small, rgb));
            }
            if PINS {
                let hot = v.hover == Some(Item::RowPin(i));
                if hot {
                    hover_tile(&mut pm, u(x + w - 32.0), u(y + 6.0), 28.0 * s, (h - 12.0) * s, 6.0 * s, 1.0, false, true, s);
                }
                let rgb = if e.pinned { ACCENT } else if hot { ink() } else if on_row { soft() } else { faint() };
                draw_icon(&mut pm, Icon::Pin, u(x + w - 18.0), u(y + h / 2.0), 13.0 * s, rgb);
            }
            // Right: where it came from and how long ago; left: the text, up to them.
            // (a picture in a searched list: the room is for the words found on it)
            let (meta, meta_rgb) = if !words.is_empty() && e.is_image() {
                (String::new(), muted())
            } else {
                // (on the lit row a step clearer: `muted` on its tile read under 4.5 to 1)
                let lit = lit_row.is_some_and(|(it, _)| *it == item);
                (came(if e.from.is_empty() { v.this } else { e.from.as_str() }, &age(e.at), meta_room(e), s), if lit { soft() } else { muted() })
            };
            let meta = crate::ui::panel::fit_end(&meta, meta_room(e), Font::Small, s);
            let mw = tw(&meta, Font::Small);
            let (x, w) = (x, w - side);
            labels.push((meta, x + w - 10.0 - mw, y + (h - th(Font::Small)) / 2.0, Font::Small, meta_rgb));
            let mut left = x + 10.0;
            if e.is_image() {
                // A picture: its thumbnail in a box at the left, then its size.
                let (bw, bh) = (46.0, h - 10.0);
                let (bx, by) = (left, y + 5.0);
                fill_rrect(&mut pm, u(bx), u(by), bw * s, bh * s, 4.0 * s, layer(), la(24));
                if let Some(t) = thumb(e) {
                    let k = (bw * s / t.width() as f32).min(bh * s / t.height() as f32);
                    let (tw_, th_) = (t.width() as f32 * k, t.height() as f32 * k);
                    let (tx, ty) = (u(bx) + (bw * s - tw_) / 2.0, u(by) + (bh * s - th_) / 2.0);
                    let paint = PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..PixmapPaint::default() };
                    pm.draw_pixmap(0, 0, Pixmap::as_ref(&t), &paint, Transform::from_scale(k, k).post_translate(tx, ty), None);
                }
                stroke_rrect(&mut pm, u(bx), u(by), bw * s, bh * s, 4.0 * s, 1.0, layer(), la(30));
                left += bw + 10.0;
            }
            let room = x + w - 10.0 - mw - if mw > 0.0 { 14.0 } else { 0.0 } - left;
            // (a picture's size is said in full where there is room beside "Mark up", else
            // as the two numbers alone: they are never cut short)
            // While the list is searched, the row shows the line that has the words, marked: of
            // a text; and of a picture, in place of its size, the words read on it.
            let found = if words.is_empty() {
                None
            } else {
                found_line(if e.is_image() { e.words.as_deref().unwrap_or("") } else { &e.text }, &words, room, Font::Body, s)
            };
            let (line, marks) = found.unwrap_or_else(|| {
                let what = if e.is_image() {
                    let long = format!("Screenshot {} × {}", e.size.0, e.size.1);
                    if tw(&long, Font::Body) <= room { long } else { format!("{} × {}", e.size.0, e.size.1) }
                } else {
                    first_line(&e.text)
                };
                (crate::ui::panel::fit_end(&what, room, Font::Body, s), Vec::new())
            });
            let ty = y + (h - th(Font::Body)) / 2.0;
            for (a, b) in marks {
                let (x0, x1) = (tw(&line[..a], Font::Body), tw(&line[..b], Font::Body));
                fill_rrect(&mut pm, u(left + x0) - 0.5 * s, u(ty), (x1 - x0 + 1.0) * s, th(Font::Body) * s, 3.0 * s, ACCENT, 104);
            }
            labels.push((line, left, ty, Font::Body, soft()));
        }
        // A thin bar at the right when there is more than fits.
        if v.entries.len() > ROWS {
            let track = CARD_H - 16.0;
            let len = track * ROWS as f32 / v.entries.len() as f32;
            let at = track * v.scroll as f32 / v.entries.len() as f32;
            fill_rrect(&mut pm, u(W - P - 6.0), u(CARD_Y + 8.0 + at), 3.0 * s, len * s, 1.5 * s, layer(), la(60));
        }

        // The footer: how much is kept, and "Clear all".
        let y_foot = H - FOOT_H;
        let pins = v.entries.iter().filter(|e| e.pinned).count();
        let t = if !words.is_empty() {
            // (searched: how many were found, and whether pictures are still being read)
            let found = match v.entries.len() {
                1 => "1 match".to_string(),
                n => format!("{n} matches"),
            };
            match field.unread {
                0 => found,
                1 => format!("{found} · reading 1 picture"),
                n => format!("{found} · reading {n} pictures"),
            }
        } else if pins > 0 {
            format!("{} of {} kept on this computer · {} pinned", v.entries.len() - pins, crate::history::max_items(), pins)
        } else {
            format!("{} of {} kept on this computer", v.entries.len(), crate::history::max_items())
        };
        // (it says what "Clear unpinned" keeps: readable on the light glass too)
        labels.push((t, P + 4.0, y_foot + (FOOT_H - th(Font::Small)) / 2.0, Font::Small, quiet()));
        for (item, [x, y, w, h]) in items(v) {
            if item != Item::Clear {
                continue;
            }
            let hot = v.hover == Some(item);
            // (a plain button: it keeps its fill and edge, and glows when pointed at)
            fill_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, layer(), la(18));
            stroke_rrect(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, 1.0, layer(), la(20));
            if hot {
                hover_tile(&mut pm, u(x), u(y), w * s, h * s, 7.0 * s, 1.0, false, true, s);
            }
            // (the pinned entries stay: the button says so when there are some)
            let t = if pins > 0 { "Clear unpinned" } else { "Clear all" };
            labels.push((t.into(), x + (w - tw(t, Font::Small)) / 2.0, y + (h - th(Font::Small)) / 2.0, Font::Small, if hot { lit_ink(false) } else { ink() }));
        }
    }
    let o = M * s;
    for (t, x, y, font, rgb) in labels {
        text::draw(buf, lw, lh, (o + x * s).round() as i32, (o + y * s).round() as i32, &t, font, rgb, 255, s);
    }
    // (the title is larger than any of the interface's fonts)
    text::draw_px(buf, lw, lh, (o + (P + 62.0) * s).round() as i32, (o + (P + 4.0) * s).round() as i32, "Clipboard history", 22.0 * s, ink());
}

/// The seconds into the sign of what was done with an entry, from how far it has come (the
/// view's `flash`, 0 to 1 over `signal::CHIP_S`).
pub fn flash_secs(p: f32) -> f32 {
    p.clamp(0.0, 1.0) * crate::ui::signal::CHIP_S
}

/// Whether the row's sign at `p` (the view's `flash`) has nothing more to show: its pulse is
/// over (the word is said by the pointer, in a chip of its own window). A host stops asking
/// for frames then, rather than drawing the same picture until the chip would have ended.
pub fn flash_over(p: f32) -> bool {
    flash_secs(p) >= crate::ui::signal::PULSE_S
}

/// The word of the chip after "Clear unpinned" took something away.
pub const CLEARED: &str = "Cleared";

/// How many entries the history holds (texts and pictures).
pub fn total() -> usize {
    let (t, p) = crate::history::counts();
    t + p
}

/// Whether "Clear unpinned" took anything away, from the count before and after: only then is
/// "Cleared" said (with only pinned entries there, nothing was).
pub fn cleared_any(before: usize, after: usize) -> bool {
    after < before
}

/// Whether the row of the entry at `row` (in the view's list) is in sight: a sign on a row
/// scrolled away would be a wait with nothing to see.
pub fn row_in_view(v: &View, row: usize) -> bool {
    row >= v.scroll && row < v.scroll + ROWS && row < v.entries.len()
}

/// Keeps the selected entry in view.
pub fn follow(v: &mut View) {
    if v.selected < v.scroll {
        v.scroll = v.selected;
    } else if v.selected >= v.scroll + ROWS {
        v.scroll = v.selected + 1 - ROWS;
    }
    v.scroll = v.scroll.min(v.entries.len().saturating_sub(ROWS));
}

/// Where an entry came from and how long ago, in `room` units: a long name of a computer is
/// cut short, and how long ago always shows whole.
fn came(from: &str, ago: &str, room: f32, s: f32) -> String {
    let tail = format!(" · {ago}");
    let tail_w = text::measure(&tail, Font::Small, s).0 as f32 / s;
    format!("{}{tail}", crate::ui::panel::fit_end(from, (room - tail_w).max(0.0), Font::Small, s))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window's own pin pulses once when clicked, as long as a pulse lasts, and stops at
    /// once before the screen is taken; a row's sign is over with its pulse; a sign waits only
    /// for a row in sight; "Cleared" only when something went.
    #[test]
    fn the_window_pin_pulses_once_and_signs_end_with_their_pulse() {
        window_pinned();
        assert!(pin_pulse().is_some_and(|t| t < crate::ui::signal::PULSE_S));
        assert!(animating());
        assert!(hush_pin());
        assert!(!hush_pin() && pin_pulse().is_none());
        // (the row's sign: over when its pulse is, well before the chip would have been)
        assert!(!flash_over(0.0) && !flash_over(0.4));
        assert!(flash_over(crate::ui::signal::PULSE_S / crate::ui::signal::CHIP_S + 1e-4));
        let v = View { entries: (0..12).map(|i| Entry { text: format!("e{i}"), ..Default::default() }).collect(), scroll: 2, selected: 2, hover: None, this: "This PC", pinned: false, flash: None };
        assert!(!row_in_view(&v, 1) && row_in_view(&v, 2) && row_in_view(&v, 2 + ROWS - 1) && !row_in_view(&v, 2 + ROWS) && !row_in_view(&v, 40));
        assert!(cleared_any(5, 2) && !cleared_any(2, 2));
    }

    /// The offsets of the rows in sight at this moment, as `draw` works them out.
    fn offsets(v: &View) -> Vec<(f32, f32)> {
        MOTION.with(|m| row_offsets(m.borrow_mut().as_mut().expect("opened"), v, None))
    }

    /// A pinned entry glides from its old row to its new one in 140 ms (H06) rather than jump,
    /// the rows it passes by one row; a new entry rises 8 units into its row over 200 ms while
    /// the others glide down (H08); scrolling and a search put everything in place at once, and
    /// so does less motion.
    #[test]
    fn rows_glide_to_their_new_place_and_a_new_entry_rises_in() {
        use crate::ui::anim::{test_clock, test_reduced};
        test_clock(Some(10_000_000));
        opened();
        let mut v = view(12);
        assert!(offsets(&v).iter().all(|o| *o == (0.0, 0.0)), "the first picture: all in place");
        // entry 3 is pinned: it goes to the top, 0, 1 and 2 one row down
        let e3 = v.entries.remove(3);
        v.entries.insert(0, e3);
        let o = offsets(&v);
        assert_eq!(o[0], (3.0 * ROW_H, 3.0 * ROW_H), "it starts from its old row");
        assert_eq!(o[1].1, -ROW_H);
        assert_eq!(o[4], (0.0, 0.0), "the rows below stay");
        let moving = || MOTION.with(|m| rows_moving(m.borrow().as_ref().expect("opened")));
        assert!(moving());
        test_clock(Some(10_000_000 + 70_000));
        let o = offsets(&v);
        assert!(o[0].1 > 0.0 && o[0].1 < 3.0 * ROW_H * 0.5, "past half way at 70 ms (ease out): {}", o[0].1);
        // (a picture drawn mid-way: the row between its places, the tile on the chosen entry)
        let mut mid = v.clone();
        mid.selected = 0;
        let a = drawn(&mid, 1.5, [P, CARD_Y, W - 2.0 * P, CARD_H]);
        assert!(a.iter().any(|&b| b != 0));
        test_clock(Some(10_000_000 + 150_000));
        assert!(offsets(&v).iter().all(|o| *o == (0.0, 0.0)), "in place at 140 ms");
        assert!(!moving());
        // a new entry comes at the top
        test_clock(Some(11_000_000));
        v.entries.insert(0, Entry { text: "just copied".into(), at: 2000, ..Default::default() });
        let o = offsets(&v);
        assert_eq!(o[0], (COME_RISE, 0.0), "the new one starts 8 units low, it does not glide");
        assert_eq!(o[1], (-ROW_H, -ROW_H), "the others glide down from where they were");
        test_clock(Some(11_000_000 + 100_000));
        assert!(offsets(&v)[0].0 > 0.0 && offsets(&v)[0].0 < COME_RISE * 0.25);
        test_clock(Some(11_000_000 + 210_000));
        assert!(offsets(&v).iter().all(|o| *o == (0.0, 0.0)));
        // scrolling: everything is in its place at once
        v.entries.swap(0, 5);
        v.scroll = 1;
        assert!(offsets(&v).iter().all(|o| *o == (0.0, 0.0)));
        // less motion: the same move is in its place at once
        test_reduced(Some(true));
        v.entries.swap(1, 4);
        assert!(offsets(&v).iter().all(|o| *o == (0.0, 0.0)));
        test_reduced(None);
        closed();
        test_clock(None);
    }

    /// A search puts the rows in place at once; the picture of a list that becomes empty fades
    /// in over 90 ms, and a window that opens empty shows it whole (H10).
    #[test]
    fn a_search_snaps_and_an_empty_list_fades_its_picture_in() {
        use crate::ui::anim::test_clock;
        test_clock(Some(20_000_000));
        opened();
        let mut v = view(6);
        assert_eq!(empty_art(&v), 1.0);
        offsets(&v);
        set_query("entry");
        v.entries.reverse();
        assert!(offsets(&v).iter().all(|o| *o == (0.0, 0.0)), "a search changes the list wholesale");
        v.entries.clear();
        assert!(empty_art(&v) < 0.01, "it starts unseen");
        assert!(MOTION.with(|m| rows_moving(m.borrow().as_ref().expect("opened"))));
        test_clock(Some(20_000_000 + 45_000));
        let a = empty_art(&v);
        assert!(a > 0.5 && a < 1.0, "{a}");
        test_clock(Some(20_000_000 + 95_000));
        assert_eq!(empty_art(&v), 1.0);
        // (still empty after the next key: it does not start again)
        assert_eq!(empty_art(&v), 1.0);
        closed();
        // a window that opens on an empty list shows its picture whole
        opened();
        assert_eq!(empty_art(&View { entries: Vec::new(), ..view(0) }), 1.0);
        closed();
        test_clock(None);
    }

    /// The lit row's tile goes with its row: it rises with it (the window opening, a new entry)
    /// and is on it while it glides to a new place (H11).
    #[test]
    fn the_lit_tile_goes_with_its_row() {
        for chosen in [false, true] {
            assert_eq!(tile_y(100.0, 100.0, (6.0, 0.0), chosen), 106.0, "rising with its row");
            assert_eq!(tile_y(140.0, 100.0, (6.0, 0.0), chosen), 146.0, "while it glides from row to row");
        }
        assert_eq!(tile_y(100.0, 100.0, (80.0, 80.0), true), 180.0, "on the chosen entry that moves to its new place");
        assert_eq!(tile_y(100.0, 100.0, (80.0, 80.0), false), 100.0, "under the pointer, whatever passes there");
    }

    /// A new entry at the top of a scrolled list leaves what is read where it is, and the
    /// chosen entry stays chosen (H08).
    #[test]
    fn a_new_entry_above_a_scrolled_list_leaves_it_where_it_is() {
        let mut v = view(20);
        (v.scroll, v.selected) = (4, 6);
        let (top, chosen) = (v.entries[4].text.clone(), v.entries[6].text.clone());
        let mut more = v.entries.clone();
        more.insert(0, Entry { text: "new".into(), at: 5000, ..Default::default() });
        take_entries(&mut v, more.clone());
        assert_eq!(v.entries[v.scroll].text, top);
        assert_eq!(v.entries[v.selected].text, chosen);
        // at the top of the list the new one is seen coming
        let mut v = view(20);
        take_entries(&mut v, more);
        assert_eq!((v.scroll, v.entries[v.selected].text.as_str()), (0, "entry 0"));
    }

    fn view(n: usize) -> View {
        let entries = (0..n).map(|i| Entry { text: format!("entry {i}"), at: 1000 - i as u64, ..Default::default() }).collect();
        View { entries, scroll: 0, selected: 0, hover: None, this: "This PC", pinned: false, flash: None }
    }

    #[test]
    fn a_long_computer_name_never_hides_how_long_ago() {
        for s in [1.0, 1.5, 2.0] {
            for ago in ["now", "5 min", "23 h", "12 d"] {
                let m = came("Zoran's MacBook Pro of many words", ago, 112.0, s);
                assert!(m.ends_with(&format!(" · {ago}")), "{m}");
                assert!(m.contains('…'), "the name was not cut: {m}");
                assert!(text::measure(&m, Font::Small, s).0 as f32 / s <= 112.0 + 1.0, "{m} is too wide at {s}");
            }
            // (a short name stays whole)
            assert_eq!(came("This PC", "5 min", 112.0, s), "This PC · 5 min");
        }
    }

    fn at(v: &View, x: f32, y: f32) -> Option<Item> {
        items(v).into_iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(i, _)| i)
    }

    #[test]
    fn every_row_has_a_pin_that_wins_over_its_row() {
        let v = view(4);
        for i in 0..4 {
            let (_, r) = items(&v).into_iter().find(|(it, _)| *it == Item::Row(i)).expect("a row");
            // (anywhere in the pin's part of the row, top to bottom)
            for dy in [1.0, r[3] / 2.0, r[3] - 1.0] {
                assert_eq!(at(&v, r[0] + r[2] - 5.0, r[1] + dy), Some(Item::RowPin(i)));
                assert_eq!(at(&v, r[0] + r[2] - PIN_W + 1.0, r[1] + dy), Some(Item::RowPin(i)));
            }
            assert_eq!(at(&v, r[0] + r[2] - PIN_W - 2.0, r[1] + r[3] / 2.0), Some(Item::Row(i)));
            assert_eq!(at(&v, r[0] + 5.0, r[1] + r[3] / 2.0), Some(Item::Row(i)));
        }
    }

    /// A list of a text, a picture, a text, a picture.
    fn mixed() -> View {
        let mut v = view(4);
        for i in [1, 3] {
            v.entries[i].text.clear();
            v.entries[i].image = format!("made-up-{i}");
            v.entries[i].size = (1920, 1080);
        }
        v
    }

    fn rect_of(v: &View, item: Item) -> Option<[f32; 4]> {
        items(v).into_iter().find(|(it, _)| *it == item).map(|(_, r)| r)
    }

    #[test]
    fn a_picture_has_mark_up_beside_its_pin_and_a_text_has_none() {
        let v = mixed();
        for i in 0..4 {
            let edit = rect_of(&v, Item::RowEdit(i));
            assert_eq!(edit.is_some(), MARK_UP && v.entries[i].is_image(), "row {i}");
            let Some(e) = edit else { continue };
            let (row, pin) = (rect_of(&v, Item::Row(i)).unwrap(), rect_of(&v, Item::RowPin(i)).unwrap());
            // (beside the pin, touching it, the whole height of the row, wide enough to hit)
            assert_eq!(e[0] + e[2], pin[0]);
            assert_eq!((e[1], e[3]), (row[1], row[3]));
            assert!(e[2] >= 32.0);
            // (it wins over its row, the pin over neither's part)
            for dy in [1.0, e[3] / 2.0, e[3] - 1.0] {
                assert_eq!(at(&v, e[0] + 1.0, e[1] + dy), Some(Item::RowEdit(i)));
                assert_eq!(at(&v, e[0] + e[2] - 1.0, e[1] + dy), Some(Item::RowEdit(i)));
            }
            assert_eq!(at(&v, e[0] - 2.0, e[1] + 5.0), Some(Item::Row(i)));
            assert_eq!(at(&v, e[0] + e[2] + 1.0, e[1] + 5.0), Some(Item::RowPin(i)));
        }
    }

    /// The window drawn at scale `s`, and the pixels of a part of it (design units).
    fn drawn(v: &View, s: f32, part: [f32; 4]) -> Vec<u8> {
        let (lw, lh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        draw(&mut buf, lw, lh, s, v, None);
        let px = |d: f32| ((M + d) * s).round() as usize;
        let mut out = Vec::new();
        for y in px(part[1])..px(part[1] + part[3]) {
            out.extend_from_slice(&buf[(y * lw as usize + px(part[0])) * 4..(y * lw as usize + px(part[0] + part[2])) * 4]);
        }
        out
    }

    /// "Mark up" is one line in its pill at every scaling, beside the pin, and leaves the
    /// row's own words whole: the picture's size at the left, where from and when at the right.
    #[test]
    fn mark_up_is_a_pill_with_its_words_on_one_line_at_every_scale() {
        if !MARK_UP {
            return;
        }
        let v = mixed();
        let (e, pin, row) = (rect_of(&v, Item::RowEdit(1)).unwrap(), rect_of(&v, Item::RowPin(1)).unwrap(), rect_of(&v, Item::Row(1)).unwrap());
        assert_eq!(e[0] + e[2], pin[0], "beside the pin");
        assert!(!EDIT_WORD.contains('\n') && EDIT_WORD == "Mark up");
        for s in [1.0f32, 1.25, 1.5, 1.75, 2.0, 3.0] {
            let m = |t: &str, f: Font| text::measure(t, f, s).0 as f32 / s;
            // (the pen, a gap, the words, and three units free at each end of the pill)
            let need = 13.0 + 4.0 + m(EDIT_WORD, Font::Small) + 6.0;
            assert!(need <= EDIT_W - 2.0 * EDIT_IN, "at {s}: the pill needs {need} of {}", EDIT_W - 2.0 * EDIT_IN);
            assert!(text::measure(EDIT_WORD, Font::Small, s).1 as f32 / s <= EDIT_H - 4.0);
            // (with the longest it can say at the right, the size's two numbers fit at the left)
            let side = row_side(&v.entries[1]);
            let left = row[0] + 10.0 + 46.0 + 10.0;
            let room = row[0] + row[2] - side - 10.0 - meta_room(&v.entries[1]) - 14.0 - left;
            assert!(m("3840 × 2160", Font::Body) <= room, "at {s}: {} for the size in {room}", m("3840 × 2160", Font::Body));
        }
    }

    #[test]
    fn mark_up_shows_on_every_picture_row_and_lights_under_the_pointer() {
        if !MARK_UP {
            return;
        }
        let mut v = mixed();
        // (a pinned window lights no row of its own accord)
        v.pinned = true;
        let e = rect_of(&v, Item::RowEdit(1)).unwrap();
        // (the pen's own place, clear of the row's highlight's edge)
        let part = [e[0] + 5.0, e[1] + 8.0, e[2] - 10.0, e[3] - 16.0];
        // (other tests change the theme for a moment while this one draws: what it sees is
        // taken again then, a few times)
        let look = |v: &mut View, s: f32| -> Result<(), &'static str> {
            let away = drawn(v, s, part);
            v.hover = Some(Item::Row(3));
            let other = drawn(v, s, part);
            v.hover = Some(Item::Row(1));
            let on_row = drawn(v, s, part);
            v.hover = Some(Item::RowEdit(1));
            let on_pen = drawn(v, s, part);
            v.hover = Some(Item::RowPin(1));
            let on_pin = drawn(v, s, part);
            // (the row's highlight alone, without the pen: a text row pointed at, same place)
            let t = rect_of(v, Item::Row(0)).unwrap();
            v.hover = Some(Item::Row(0));
            let plain = drawn(v, s, [part[0], t[1] + 8.0, part[2], part[3]]);
            v.hover = None;
            if away != other {
                return Err("another row pointed at changed this one");
            }
            // (the pill is there without the row being pointed at: a text row has none there)
            let text_row = drawn(v, s, [part[0], t[1] + 8.0, part[2], part[3]]);
            if away == text_row {
                return Err("no Mark up on a picture's row that is not pointed at");
            }
            if on_row == away {
                return Err("nothing shows on the row pointed at");
            }
            if on_row == plain {
                return Err("no pen on the picture's row");
            }
            if on_pen == on_row {
                return Err("the pen does not light under the pointer");
            }
            if on_pin != on_row {
                return Err("the pen is lit while the pin is pointed at");
            }
            Ok(())
        };
        for s in [1.0, 2.0] {
            let mut last = Ok(());
            for _ in 0..6 {
                let before = theme();
                last = look(&mut v, s);
                if last.is_ok() && theme() == before {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            last.unwrap();
        }
    }

    #[test]
    fn the_header_says_what_a_right_click_does() {
        assert_eq!(hint(false), if PINS { "A click pastes where you were typing, else copies" } else { "What you copied lately; a click copies it again" });
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            let wide = text::measure(hint(false), Font::Small, s).0 as f32 / s;
            assert!(wide <= W - P - 62.0 - P, "the hint is {wide} wide at {s}");
        }
        if MARK_UP {
            // (a mixed history: what a right click does on each kind of row)
            assert_eq!(hint(true), "Right-click text to copy it, or a picture to mark it up");
            for s in [1.0f32, 1.25, 1.5, 2.0] {
                let wide = text::measure(hint(true), Font::Small, s).0 as f32 / s;
                assert!(wide <= W - P - 62.0 - P, "the hint is {wide} wide at {s}");
            }
        }
    }

    #[test]
    fn the_empty_field_does_not_promise_every_picture_and_fits() {
        assert!(!PLACEHOLDER.to_lowercase().contains("search text and pictures"));
        assert!(PLACEHOLDER.contains("words read from pictures"));
        // (in the field, beside its magnifying glass, at every scaling)
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            let wide = text::measure(PLACEHOLDER, Font::Body, s).0 as f32 / s;
            assert!(wide <= W - 2.0 * P - 34.0 - 10.0, "the field's words are {wide} wide at {s}");
        }
    }

    #[test]
    fn a_greek_word_is_found_whatever_its_final_sigma() {
        // (final ς, medial σ and the capital Σ, which is both)
        assert_eq!(fold("ΚΟΣΜΟΣ"), fold("κοσμος"));
        assert_eq!(fold("κοσμος"), fold("κοσμοσ"));
        assert_eq!(fold("κοσμος"), "κοσμοσ");
        let hay = fold("Ο ΚΟΣΜΟΣ ΜΑΣ");
        for q in ["κοσμος", "κοσμοσ", "ΚΟΣΜΟΣ", "Κοσμος", "κοσ", "μας", "ΜΑΣ"] {
            assert!(matches(&hay, &terms(q)), "{q} was not found");
        }
        assert!(matches(&fold("ο κοσμος μας"), &terms("ΚΟΣΜΟΣ ΜΑΣ")));
        // (the list finds it: a text with capitals, searched with the final sigma)
        let f = Found::of(vec![Entry { text: "ΚΟΣΜΟΣ".into(), at: 1, ..Default::default() }]);
        assert_eq!(f.pick(&terms("κοσμος"), true, true).1, Some((1, 0)));
        // (and its row marks the whole word, every letter of it)
        for s in [1.0f32, 2.0] {
            let (line, marks) = found_line("ο ΚΟΣΜΟΣ μας", &terms("κοσμος"), 240.0, Font::Body, s).unwrap();
            assert_eq!(marks.iter().map(|&(a, b)| &line[a..b]).collect::<Vec<_>>(), ["ΚΟΣΜΟΣ"]);
            let (line, marks) = found_line("ΚΟΣΜΟΣ", &terms("κοσμοσ"), 240.0, Font::Body, s).unwrap();
            assert_eq!(&line[marks[0].0..marks[0].1], "ΚΟΣΜΟΣ");
            let (line, marks) = found_line("ο κόσμος", &terms("ΣΜΟΣ"), 240.0, Font::Body, s).unwrap();
            assert_eq!(&line[marks[0].0..marks[0].1], "σμος");
        }
        // (the marks on the Latin letters are still folded away, as before)
        assert_eq!(fold("Račun Straße"), "racun strasse");
    }

    #[test]
    fn the_opening_list_is_never_newer_than_the_count_it_is_shown_with() {
        // (words read on a picture land between the window's two reads, held there by a
        // barrier: the count the window keeps is then older than the list's, and its next
        // look loads the list again, with the new words)
        let count = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(7));
        let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
        let (c, g) = (count.clone(), gate.clone());
        let worker = std::thread::spawn(move || {
            g.wait();
            // (the reader stores its words and moves the count on)
            c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            g.wait();
        });
        let (seen, found) = Found::snapshot_with(
            || count.load(std::sync::atomic::Ordering::SeqCst),
            || {
                let old = vec![Entry { image: "made-up-1".into(), size: (8, 8), at: 1, ..Default::default() }];
                gate.wait();
                gate.wait();
                old
            },
        );
        worker.join().unwrap();
        assert_eq!(seen, 7, "the count was read after the list");
        assert_ne!(seen, count.load(std::sync::atomic::Ordering::SeqCst), "the next look would not load the new words");
        assert_eq!(found.pick(&[], true, true).0.len(), 1);
        // (nothing in between: the count is the list's, and nothing is loaded again)
        let (seen, _) = Found::snapshot_with(|| count.load(std::sync::atomic::Ordering::SeqCst), Vec::new);
        assert_eq!(seen, count.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn thumbnails_go_one_at_a_time_and_are_shared_not_copied() {
        // (on a thread of its own: the cache is the thread's)
        std::thread::spawn(|| {
            let loads = std::cell::Cell::new(0usize);
            let pic = |i: usize| Entry { image: format!("made-up-thumb-{i}"), size: (8, 8), ..Default::default() };
            let get = |i: usize| {
                thumb_with(&pic(i), |_| {
                    loads.set(loads.get() + 1);
                    Pixmap::new(8, 8)
                })
            };
            // (a hit is the same pixels, not a copy of them)
            let a = get(0).unwrap();
            let b = get(0).unwrap();
            assert!(std::rc::Rc::ptr_eq(&a, &b));
            assert_eq!(loads.get(), 1);
            // (a list longer than what is kept, down and back up: only what went is read again)
            let n = THUMBS_KEPT + 16;
            loads.set(0);
            for i in 0..n {
                get(i);
            }
            assert_eq!(loads.get(), n - 1, "down the list");
            loads.set(0);
            for i in (0..n).rev() {
                get(i);
            }
            assert_eq!(loads.get(), n - THUMBS_KEPT, "back up the list");
            assert!(THUMBS.with(|t| t.borrow().map.len()) <= THUMBS_KEPT);
            assert_eq!(THUMBS.with(|t| t.borrow().order.len()), THUMBS.with(|t| t.borrow().map.len()));
            // (the one drawn last is kept; the one drawn longest ago went first)
            loads.set(0);
            get(0);
            assert_eq!(loads.get(), 0);
        })
        .join()
        .unwrap();
    }

    #[test]
    fn the_pin_is_wide_enough_to_hit() {
        assert!(PIN_W >= 32.0);
        assert!(ROW_H >= 32.0);
    }

    #[test]
    fn what_was_done_has_its_word() {
        assert_eq!(Did::Copied.word(), "Copied");
        assert_eq!(Did::Pasted.word(), "Pasted");
        assert_eq!(Did::Pinned.word(), "Pinned");
        assert_eq!(Did::Unpinned.word(), "Unpinned");
    }

    #[test]
    fn a_search_finds_a_word_whatever_its_case_and_its_marks() {
        assert_eq!(fold("Čćšžđ ČĆŠŽĐ"), "ccszd ccszd");
        assert_eq!(fold("Straße ÉCOLE İstanbul Ærø"), "strasse ecole istanbul aero");
        // (a mark that stands on its own after the letter)
        assert_eq!(fold("e\u{301}te\u{301}"), "ete");
        let hay = fold("Račun za šišanje, Đorđe Žižić\nUKUPNO 24,00 EUR");
        for q in ["racun", "RAČUN", "Racun", "sisanje", "ŠIŠANJE", "dorde", "Đorđe", "zizic", "isan", "ukupno", "24,00"] {
            assert!(matches(&hay, &terms(q)), "{q} was not found");
        }
        // (the other way round: marks typed, none in the text)
        assert!(matches(&fold("racun za sisanje"), &terms("Račun ŠIŠANJE")));
        // (several words: every one of them, in any order, anywhere)
        assert!(matches(&hay, &terms("zizic  racun")));
        assert!(matches(&hay, &terms("eur šiš đor")));
        assert!(!matches(&hay, &terms("racun marko")));
        assert!(!matches(&hay, &terms("racunx")));
        // (nothing typed, or only spaces: no words, and everything has them)
        assert!(terms("   ").is_empty());
        assert!(matches(&hay, &terms("")));
    }

    /// Two texts and two pictures; the first of each has "plan" in it.
    fn searched() -> Found {
        Found::of(vec![
            Entry { text: "The PLAN for Thursday".into(), at: 40, ..Default::default() },
            Entry { image: "made-up-1".into(), size: (800, 600), words: Some("Budget plán 2026 Šišanje".into()), at: 30, ..Default::default() },
            Entry { text: "cargo build --release".into(), at: 20, ..Default::default() },
            // (not read yet: found by no word)
            Entry { image: "made-up-3".into(), size: (640, 400), at: 10, ..Default::default() },
        ])
    }

    #[test]
    fn the_search_and_the_pills_work_together() {
        let f = searched();
        let ats = |l: &[Entry]| l.iter().map(|e| e.at).collect::<Vec<_>>();
        // (an empty field: the list as it was, by the pills alone, and nothing counted)
        let (all, counts) = f.pick(&[], true, true);
        assert_eq!((ats(&all), counts), (vec![40, 30, 20, 10], None));
        assert_eq!(ats(&f.pick(&[], true, false).0), vec![40, 20]);
        assert_eq!(ats(&f.pick(&[], false, true).0), vec![30, 10]);
        // (a word: texts by their text, pictures by the words on them; the pills still choose
        // the kinds, and are told how many of each kind have the word)
        let plan = terms("plan");
        assert_eq!((ats(&f.pick(&plan, true, true).0), f.pick(&plan, true, true).1), (vec![40, 30], Some((1, 1))));
        assert_eq!((ats(&f.pick(&plan, true, false).0), f.pick(&plan, true, false).1), (vec![40], Some((1, 1))));
        assert_eq!((ats(&f.pick(&plan, false, true).0), f.pick(&plan, false, true).1), (vec![30], Some((1, 1))));
        // (a word only a picture has; two words; a word nothing has)
        assert_eq!(ats(&f.pick(&terms("sisanje"), true, true).0), vec![30]);
        assert_eq!(ats(&f.pick(&terms("plan thursday"), true, true).0), vec![40]);
        assert_eq!(f.pick(&terms("nowhere"), true, true).1, Some((0, 0)));
        assert!(f.pick(&terms("nowhere"), true, true).0.is_empty());
    }

    #[test]
    fn esc_empties_the_field_first_and_closes_the_window_second() {
        set_query("plan");
        assert!(searching());
        // (the first Esc: the field is emptied and the window stays)
        assert!(escape());
        assert_eq!(query(), "");
        assert!(!searching());
        // (the second: nothing to empty, the window closes as it always did)
        assert!(!escape());
        // (a window that closes leaves nothing in the field for the next)
        set_query("plan");
        set_focus(true);
        closed();
        assert_eq!(query(), "");
        assert!(!FIELD.with(|f| f.borrow().focus));
    }

    #[test]
    fn typing_goes_to_the_end_of_the_field_and_backspace_takes_it_back() {
        closed();
        // (a space before any word, and what is not a letter, are not typed)
        assert!(!type_char(' '));
        assert!(!type_char('\r') && !type_char('\u{1b}') && !type_char('\t'));
        for c in "Šiš plan".chars() {
            assert!(type_char(c));
        }
        assert_eq!(query(), "Šiš plan");
        assert!(erase(false));
        assert_eq!(query(), "Šiš pla");
        // (with Ctrl: the word)
        assert!(erase(true));
        assert_eq!(query(), "Šiš ");
        assert!(erase(true));
        assert_eq!(query(), "");
        assert!(!erase(false) && !erase(true));
        // (no more than fits a search)
        for _ in 0..MAX_QUERY + 10 {
            type_char('a');
        }
        assert_eq!(query().chars().count(), MAX_QUERY);
        closed();
    }

    #[test]
    fn the_row_shows_the_line_that_has_the_word_and_marks_it() {
        for s in [1.0f32, 2.0] {
            // (in the first line: the line as it is, the word marked with its own letters)
            let (line, marks) = found_line("Račun za Šišanje i brijanje", &terms("sis"), 240.0, Font::Body, s).unwrap();
            assert_eq!(line, "Račun za Šišanje i brijanje");
            assert_eq!(marks.iter().map(|&(a, b)| &line[a..b]).collect::<Vec<_>>(), ["Šiš"]);
            // (two words, one of them twice: each place, in order)
            let (line, marks) = found_line("plan A, Plán B, budget", &terms("budget plan"), 300.0, Font::Body, s).unwrap();
            assert_eq!(marks.iter().map(|&(a, b)| &line[a..b]).collect::<Vec<_>>(), ["plan", "Plán", "budget"]);
            // (in a later line: that line shows)
            let (line, marks) = found_line("Dear Ana,\nthanks for the   note.\nThe plan is attached.", &terms("NOTE"), 240.0, Font::Body, s).unwrap();
            assert_eq!(line, "thanks for the note.");
            assert_eq!(&line[marks[0].0..marks[0].1], "note");
            // (far along a long line, as the words of a picture are: shown from a little
            // before the word, which is in view and marked)
            let long = format!("{} invoice total 240 EUR and more words after it", "word ".repeat(300));
            let (line, marks) = found_line(&long, &terms("invoice"), 200.0, Font::Body, s).unwrap();
            assert!(line.starts_with('…') && text::measure(&line, Font::Body, s).0 as f32 / s <= 200.0 + 1.0, "{line}");
            assert_eq!(marks.iter().map(|&(a, b)| &line[a..b]).collect::<Vec<_>>(), ["invoice"], "{line}");
            // (ß is searched as ss: a half of it found marks the whole letter)
            let (line, marks) = found_line("Straße", &terms("stras"), 200.0, Font::Body, s).unwrap();
            assert_eq!(&line[marks[0].0..marks[0].1], "Straß");
            assert!(found_line("nothing here", &terms("plan"), 200.0, Font::Body, s).is_none());
        }
    }

    #[test]
    fn the_field_shows_the_end_of_a_long_search() {
        for s in [1.0f32, 2.0] {
            assert_eq!(fit_start("plan", 300.0, Font::Body, s), "plan");
            let long = "the quick brown fox jumps over the lazy dog and runs on and on to Thursday";
            let cut = fit_start(long, 200.0, Font::Body, s);
            assert!(cut.starts_with('…') && cut.ends_with("Thursday"), "{cut}");
            assert!(text::measure(&cut, Font::Body, s).0 as f32 / s <= 200.0);
        }
    }

    #[test]
    fn the_field_and_its_cross_are_there_to_click_and_clear_all_is_not_while_searching() {
        closed();
        let v = view(3);
        assert_eq!(rect_of(&v, Item::Search).is_some(), SEARCH);
        assert!(rect_of(&v, Item::Erase).is_none());
        assert!(rect_of(&v, Item::Clear).is_some());
        // (the window is as high as before but for the field, and nothing lies on anything)
        assert_eq!(H, if SEARCH { 562.0 } else { 522.0 });
        if !SEARCH {
            return;
        }
        let (f, p) = (rect_of(&v, Item::Search).unwrap(), pills()[0].2);
        assert!(f[1] >= HEAD && f[1] + f[3] < p[1] && p[1] + p[3] < CARD_Y);
        assert_eq!(at(&v, f[0] + 40.0, f[1] + f[3] / 2.0), Some(Item::Search));
        set_query("entry");
        let x = rect_of(&v, Item::Erase).expect("the cross");
        assert_eq!(at(&v, x[0] + x[2] / 2.0, x[1] + x[3] / 2.0), Some(Item::Erase));
        assert_eq!(at(&v, f[0] + 40.0, f[1] + f[3] / 2.0), Some(Item::Search));
        assert!(rect_of(&v, Item::Clear).is_none(), "Clear all shows while the list is searched");
        closed();
    }

    #[test]
    fn a_searched_list_marks_its_words_and_says_when_nothing_has_them() {
        if !SEARCH {
            return;
        }
        closed();
        let mut v = view(3);
        v.pinned = true;
        let row = rect_of(&v, Item::Row(1)).unwrap();
        let (field, card) = ([P - 4.0, FIELD_Y - 4.0, W - 2.0 * P + 8.0, FIELD_H + 8.0], [P, CARD_Y, W - 2.0 * P, CARD_H]);
        // (other tests change the theme for a moment while this one draws: looked at again then)
        let look = |v: &mut View, s: f32| -> Result<(), &'static str> {
            closed();
            let (plain_row, plain_field) = (drawn(v, s, row), drawn(v, s, field));
            set_focus(true);
            let ringed = drawn(v, s, field);
            set_query("entry");
            let (marked, typed) = (drawn(v, s, row), drawn(v, s, field));
            // (nothing has the words: the list is empty, and says why)
            let all = std::mem::take(&mut v.entries);
            let none = drawn(v, s, card);
            closed();
            let empty = drawn(v, s, card);
            v.entries = all;
            if plain_field == ringed {
                return Err("the field with the keyboard has no ring");
            }
            if ringed == typed {
                return Err("what is typed does not show in the field");
            }
            if plain_row == marked {
                return Err("the word found is not marked in its row");
            }
            if none == empty {
                return Err("a search that finds nothing looks like an empty history");
            }
            Ok(())
        };
        for s in [1.0, 2.0] {
            let mut last = Ok(());
            for _ in 0..6 {
                let before = theme();
                last = look(&mut v, s);
                if last.is_ok() && theme() == before {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            last.unwrap();
        }
        closed();
    }

    /// A letter typed into the search of a history of a thousand entries filters the list and
    /// draws the window within a frame of a 120 Hz screen, at 200 % (a 4K screen).
    #[test]
    fn a_letter_typed_into_a_thousand_entries_is_drawn_within_a_frame() {
        closed();
        let all: Vec<Entry> = (0..1000u64)
            .map(|i| match i % 4 {
                3 => Entry { image: format!("made-up-{i}"), size: (1920, 1080), words: Some(format!("Screen {i}: meeting notes for Thursday, budget čćžšđ and the release plan")), at: 100_000 - i, ..Default::default() },
                _ => Entry { text: format!("Entry number {i}: the meeting was moved to Thursday at {}\nsecond line of {i}", i % 12), at: 100_000 - i, ..Default::default() },
            })
            .collect();
        // (what the search is to find, counted another way: the words are plain letters here)
        let want = all.iter().filter(|e| ["thursday", "meeting", "11"].iter().all(|w| format!("{}{}", e.text, e.words.as_deref().unwrap_or("")).to_lowercase().contains(w))).count();
        assert!(want > 5 && want < 300, "{want}");
        let found = Found::of(all);
        let s = 2.0;
        let (lw, lh) = (((W + 2.0 * M) * s).round() as i32, ((H + 2.0 * M) * s).round() as i32);
        let mut buf = vec![0u8; (lw * lh * 4) as usize];
        let mut v = view(0);
        // (each letter's best of several rounds: other tests run beside this one and take the
        // cores for a while; rounds go on, up to 40, until every letter has had a quiet moment)
        let typed = "thursday meeting 11";
        let mut best = vec![f64::MAX; typed.chars().count()];
        for round in 0..40 {
            if round >= 6 && best.iter().all(|b| *b < 8.3) {
                break;
            }
            set_query("");
            for (k, c) in typed.chars().enumerate() {
                let t0 = crate::ui::anim::now();
                assert!(type_char(c));
                let (list, counts) = found.pick(&terms(&query()), true, true);
                FIELD.with(|f| f.borrow_mut().counts = counts);
                v.entries = list;
                draw(&mut buf, lw, lh, s, &v, None);
                best[k] = best[k].min(crate::ui::anim::since(t0).as_secs_f64() * 1000.0);
            }
        }
        // (the words narrow the list: all of them, then those of the eleventh hour)
        assert_eq!(v.entries.len(), want, "what \"thursday meeting 11\" finds");
        let worst = best.iter().copied().fold(0.0, f64::max);
        println!("search of 1000 entries at scale {s}: {worst:.2} ms for the slowest letter");
        assert!(worst < 8.3, "a letter took {worst:.2} ms");
        closed();
    }

    #[test]
    fn the_list_follows_the_chosen_entry() {
        let mut v = view(ROWS + 6);
        v.selected = ROWS + 3;
        follow(&mut v);
        assert!(v.selected >= v.scroll && v.selected < v.scroll + ROWS);
        v.selected = 0;
        follow(&mut v);
        assert_eq!(v.scroll, 0);
    }
}
