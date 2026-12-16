//! Skyshot devices: computers in a group that find each other on the local network and keep a
//! sealed connection to each other. (The design, and why: docs/SYNC.md.)
//!
//! Phase 1: the group, joining it with a six-digit code, finding and connecting. Phase 2: text
//! that is copied on one computer is on the clipboard of the others. Everything here is the
//! same on every system; what a system gives is its own `secret` module (keeping the group's
//! key), watching and setting its clipboard (it calls `send_text`, and gives `on_clip` the
//! function that puts arrived text on the clipboard), and the window that shows all this.

pub mod proto;

use proto::*;
use serde::{Deserialize, Serialize};
use spake2::{Ed25519Group, Identity, Password, Spake2};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
use crate::mac::secret as sys;
#[cfg(windows)]
use crate::win::secret as sys;

/// The port computers announce themselves on and accept connections on.
pub const PORT: u16 = 47913;
const MULTICAST: Ipv4Addr = Ipv4Addr::new(239, 255, 77, 77);
const ANNOUNCE_EVERY: Duration = Duration::from_secs(3);
const PING_EVERY: Duration = Duration::from_secs(10);
/// No frame for this long: the connection is dead (sleep, another network).
const DEAD_AFTER: Duration = Duration::from_secs(30);
const PAIRING_FOR: Duration = Duration::from_secs(120);
/// A member that was seen this long without a connection is connected to from this side too,
/// whatever the order of the ids (a firewall may refuse the usual direction).
const OTHER_WAY_AFTER: Duration = Duration::from_secs(10);
const PAIR_IDENTITY: &[u8] = b"skyshot pairing 1";
/// The largest frame before the other side has proved the group's key, or during joining.
const SMALL_FRAME: usize = 1024;
/// The largest frame of a connection (a clip and its seal).
const SESSION_FRAME: usize = PICTURE_MAX + 1024;
/// At most this many connections from others at once; more are closed at once.
const MAX_INCOMING: usize = 32;
/// The whole handshake (or joining) has to be over in this long.
const HANDSHAKE_FOR: Duration = Duration::from_secs(10);
/// At most this many computers are remembered.
const MAX_PEERS: usize = 64;

/// One computer of the group, as the window shows it.
#[derive(Clone)]
pub struct PeerView {
    /// Its id (for `rename`).
    pub id: String,
    /// The name it is shown by: the one given to it here, or else its own.
    pub name: String,
    pub connected: bool,
}

/// What the Devices window shows.
#[derive(Clone, Default)]
pub struct View {
    pub running: bool,
    /// This computer's name.
    pub name: String,
    pub in_group: bool,
    /// "Add device" is open: the code and the seconds it has left.
    pub code: Option<(String, u64)>,
    pub peers: Vec<PeerView>,
    /// The last thing worth saying ("A computer joined", "The code was not accepted").
    pub note: String,
}

struct Peer {
    /// It said in its Hello that it takes screenshots.
    pictures: bool,
    /// It said in its Hello that it shows a picture it is asked to pin.
    pin: bool,
    name: String,
    /// A name given to it on this computer that it has not been told yet (empty: none). It is
    /// told when it next connects, and is called so meanwhile.
    nick: String,
    addr: Option<SocketAddr>,
    connected: bool,
    connecting: bool,
    first_seen: Option<Instant>,
}

impl Peer {
    /// The name it is shown by here: one given to it here and not yet told, or else its own.
    fn shown(&self) -> String {
        if self.nick.is_empty() { self.name.clone() } else { self.nick.clone() }
    }
}

struct Conn {
    stream: TcpStream,
    sealer: Sealer,
}

/// A connection as the rest of sharing holds it: its writing side (one frame at a time) and a
/// handle of its own that ends it. Ending it never waits for the writing side, which may be
/// in the middle of a frame of 25 MB to a slow computer; whoever ends it (leaving the group,
/// stopping) is often the window's thread, and may hold the state of sharing.
struct Link {
    conn: Mutex<Conn>,
    end: TcpStream,
}

impl Link {
    /// Ends the connection at once: a frame being written stops with an error, and the
    /// connection's thread sees it end.
    fn close(&self) {
        let _ = self.end.shutdown(Shutdown::Both);
    }

    /// Ends it after what was sent: only writing is shut, so the other side reads all of it
    /// before it hears the end, and the connection's thread reads on until the other side
    /// closes (see `part`).
    fn finish(&self) {
        let _ = self.end.shutdown(Shutdown::Write);
    }
}

struct Inner {
    me: Id,
    name: String,
    port: u16,
    group: Option<Group>,
    pairing: Option<(String, Instant)>,
    peers: HashMap<Id, Peer>,
    /// Members with "Add device" open, as a newcomer sees them.
    joinable: HashMap<Id, (SocketAddr, Instant)>,
    conns: HashMap<Id, Arc<Link>>,
    note: String,
    /// Computers taken out of the group: one that comes back is told so and not let in.
    removed: std::collections::HashSet<Id>,
}

type Core = Arc<Mutex<Inner>>;

static CORE: OnceLock<Core> = OnceLock::new();
/// Raised by every start and stop: threads of an older run see it and end.
static GEN: AtomicU64 = AtomicU64::new(0);
static RUNNING: AtomicBool = AtomicBool::new(false);
/// Announce at once instead of waiting for the next round (`announce_now`).
static ANNOUNCE_NOW: AtomicBool = AtomicBool::new(false);
/// The port the run going now holds: its threads sleep until something comes, and are woken
/// through it (`wake`).
static RUN_PORT: AtomicU16 = AtomicU16::new(0);
/// The pinger of the run going now: it sleeps between its rounds, and a stop wakes it to end.
static PINGER: Mutex<Option<std::thread::Thread>> = Mutex::new(None);
/// Connections from others being served now.
static INCOMING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Copied text waiting to go out (sending never holds up the caller: a slow computer cannot
/// stop the clipboard or the window).
static OUTBOX: OnceLock<std::sync::mpsc::SyncSender<(u64, Out)>> = OnceLock::new();

/// What waits to go out.
enum Out {
    Text(String),
    Picture(Vec<u8>),
    /// A picture to be pinned on one computer's screen.
    Pin(Id, Vec<u8>),
}

/// Counts every change of group (made, joined, left). What waits to be sent carries the count
/// it was copied under and is dropped when the group has changed since; an unfinished joining
/// carries it too and does not replace a group made meanwhile.
static GROUP_GEN: AtomicU64 = AtomicU64::new(0);
/// Counts the joinings called off (`cancel_join`): one that is still on its way gives up.
static JOIN_GEN: AtomicU64 = AtomicU64::new(0);

/// Calls off a joining that is under way (the window it was started from was closed, or the
/// user went back): it does not join after all.
pub fn cancel_join() {
    JOIN_GEN.fetch_add(1, Ordering::SeqCst);
}

/// Puts a screenshot that arrived on this computer's clipboard (given by the system, as for
/// text: it hands the PNG over to its main thread).
/// (with the name of the computer it came from, as this one shows it; empty when unknown)
static DELIVER_PICTURE: OnceLock<fn(Vec<u8>, String)> = OnceLock::new();
/// Whether screenshots that come are taken ("Share copied screenshots"; the system says).
static TAKE_PICTURES: AtomicBool = AtomicBool::new(true);

/// The system tells whether "Share copied screenshots" is on (at the start and when it changes).
pub fn take_pictures(on: bool) {
    TAKE_PICTURES.store(on, Ordering::SeqCst);
}

/// Shows a picture another computer asked this one to pin (given by the system: it hands the
/// PNG and that computer's name over to its main thread). Such a picture is shown when
/// "Share copied screenshots" is on here, as a copied screenshot is taken.
static DELIVER_PIN: OnceLock<fn(Vec<u8>, String)> = OnceLock::new();
/// Whether a picture another computer pins on this one is shown ("Show pictures pinned from
/// my other computers"; the system says).
static TAKE_PINS: AtomicBool = AtomicBool::new(true);

/// The system tells whether pictures pinned from the other computers are shown (at the start
/// and when it changes). The computers connected now are told at once, so that they no longer
/// offer this one (or offer it again).
pub fn take_pins(on: bool) {
    if TAKE_PINS.swap(on, Ordering::SeqCst) == on {
        return;
    }
    // (told by the thread that tells, in turn: the switch is in the window, and a connection
    // may be busy with a picture of 25 MB that its word would wait behind)
    tell(Tell::Hello);
}

/// Whether this computer shows a picture it is asked to pin.
fn shows_pins() -> bool {
    TAKE_PINS.load(Ordering::SeqCst) && DELIVER_PIN.get().is_some()
}

/// Gives the function that pins a picture that came to be pinned.
pub fn on_pin(f: fn(Vec<u8>, String)) {
    let _ = DELIVER_PIN.set(f);
}

/// The computers of the group a picture can be pinned on now: connected, and showing such
/// pictures; as (what `send_pin` takes, the computer's name), by name.
pub fn pin_targets() -> Vec<(String, String)> {
    if !active() {
        return Vec::new();
    }
    let i = lock();
    let mut v: Vec<(String, String)> = i.peers.iter().filter(|(id, p)| p.connected && p.pin && p.pictures && i.conns.contains_key(*id)).map(|(id, p)| (hex(id), p.shown())).collect();
    v.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()).then(a.0.cmp(&b.0)));
    v
}

/// Asks one computer of the group (`to`, from `pin_targets`) to pin this picture (its PNG) on
/// its screen. False when it did not go (not in a group, too large, or that computer is not
/// one a picture can be pinned on now).
pub fn send_pin(to: &str, png: Vec<u8>) -> bool {
    if !active() || png.len() > PICTURE_MAX || !png.starts_with(b"\x89PNG") {
        return false;
    }
    let Some(id) = unhex::<16>(to) else { return false };
    if !pin_targets().iter().any(|(t, _)| t == to) {
        return false;
    }
    match OUTBOX.get() {
        Some(tx) => tx.try_send((GROUP_GEN.load(Ordering::SeqCst), Out::Pin(id, png))).is_ok(),
        None => false,
    }
}

/// (on a connection's thread) A picture came to be pinned on this screen.
fn received_pin(png: Vec<u8>, from: &Id) {
    if !TAKE_PINS.load(Ordering::SeqCst) {
        log("a picture came to be pinned, and is not shown (that is switched off here)");
        return;
    }
    // (its size is read first: a small file can describe a picture too large to unpack)
    match crate::output::png_size(&png) {
        Some((w, h)) if w as u64 * h as u64 <= MAX_PICTURE_PIXELS => {}
        _ => {
            log("a picture came to be pinned that is too large, or is not a picture");
            return;
        }
    }
    let name = lock().peers.get(from).map(|p| p.shown()).unwrap_or_default();
    log(&format!("a picture came to be pinned from {} ({} bytes)", hex(from), png.len()));
    if let Some(f) = DELIVER_PIN.get() {
        f(png, name);
    }
}

/// Whether copied text that comes is taken ("Share copied text"; the system says).
static TAKE_TEXT: AtomicBool = AtomicBool::new(true);

/// The system tells whether "Share copied text" is on (at the start and when it changes).
pub fn take_text(on: bool) {
    TAKE_TEXT.store(on, Ordering::SeqCst);
}

/// One picture is unpacked at a time: several arriving together would each need the memory
/// of a whole picture.
static UNPACKING: Mutex<()> = Mutex::new(());
/// The largest picture taken from another computer, in pixels (unpacked it needs four bytes
/// for each).
const MAX_PICTURE_PIXELS: u64 = 100_000_000;

/// The checksum of the last screenshot that came in, and when (see LAST_CLIP).
static LAST_PICTURE: Mutex<Option<([u8; 32], Instant)>> = Mutex::new(None);
/// When each address was last answered directly (at most once a second each).
static ANSWERED: Mutex<Option<HashMap<IpAddr, Instant>>> = Mutex::new(None);
/// `--sync-test` keeps to 127.0.0.1 even when no ports were named.
static TEST_LOOPBACK: AtomicBool = AtomicBool::new(false);
/// Puts a clip that arrived on this computer's clipboard (given by the system; it hands the
/// text over to its main thread).
/// (with the name of the computer it came from, as this one shows it; empty when unknown)
static DELIVER: OnceLock<fn(String, String)> = OnceLock::new();
/// The checksum of the last copied text that came in, and when: putting it on the clipboard
/// changes the clipboard, and that change is not sent back. (Only for a few seconds: copied
/// again later by hand, the same text goes out like any other.)
static LAST_CLIP: Mutex<Option<([u8; 32], Instant)>> = Mutex::new(None);
const ECHO_FOR: Duration = Duration::from_secs(5);

/// `SKYSHOT_LOG=file` appends what sharing did.
pub fn log(line: &str) {
    if let Some(f) = std::env::var_os("SKYSHOT_LOG") {
        if let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
            let _ = writeln!(out, "sync: {line}");
        }
    }
}

// ---- what is kept on disk ----

/// sync.json beside config.json: who this computer is, its group's id, the names of the
/// computers it has met. (The group's key is not here: see `secret`.)
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Stored {
    device_id: String,
    device_name: String,
    group_id: String,
    devices: HashMap<String, String>,
    /// Names given here to others that have not been told yet, by their id.
    nicknames: HashMap<String, String>,
    /// Computers taken out of the group, by their id.
    removed: Vec<String>,
}

fn stored_path() -> PathBuf {
    crate::config::dir().join("sync.json")
}

fn load_stored() -> Stored {
    match std::fs::read_to_string(stored_path()) {
        Ok(s) => match serde_json::from_str(&s) {
            Ok(st) => st,
            // (not readable: kept aside, not replaced by a new identity without a word)
            Err(_) if !s.trim().is_empty() => {
                crate::config::set_aside(&stored_path());
                Stored::default()
            }
            Err(_) => Stored::default(),
        },
        Err(_) => Stored::default(),
    }
}

fn persist(i: &Inner) {
    save(snapshot(i));
}

fn snapshot(i: &Inner) -> Stored {
    Stored {
        device_id: hex(&i.me),
        device_name: i.name.clone(),
        group_id: i.group.as_ref().map(|g| hex(&g.id)).unwrap_or_default(),
        devices: i.peers.iter().map(|(id, p)| (hex(id), p.name.clone())).collect(),
        nicknames: i.peers.iter().filter(|(_, p)| !p.nick.is_empty()).map(|(id, p)| (hex(id), p.nick.clone())).collect(),
        removed: i.removed.iter().map(|id| hex(id)).collect(),
    }
}

fn save(s: Stored) {
    let _ = std::fs::create_dir_all(crate::config::dir());
    if let Ok(t) = serde_json::to_string_pretty(&s) {
        crate::config::write_safely(&stored_path(), t.as_bytes());
    }
}

/// Test instances (`SKYSHOT_CONFIG_DIR`) keep the key in a plain file in their folder, so that
/// they never touch the system's key store or bring up its questions.
fn test_dir() -> bool {
    // (only for test instances, which stay on this computer: an ordinary Skyshot keeps its key
    // in the system's store wherever its settings are)
    std::env::var_os("SKYSHOT_CONFIG_DIR").is_some() && test_ports().is_some()
}

fn load_key() -> Option<[u8; 32]> {
    let b = if test_dir() { std::fs::read(crate::config::dir().join("group.key")).ok()? } else { sys::load()? };
    b.try_into().ok()
}

fn save_key(k: &[u8; 32]) -> bool {
    if test_dir() {
        std::fs::write(crate::config::dir().join("group.key"), k).is_ok()
    } else {
        sys::store(k)
    }
}

fn forget_key() {
    if test_dir() {
        let _ = std::fs::remove_file(crate::config::dir().join("group.key"));
    } else {
        sys::forget();
    }
}

fn computer_name() -> String {
    let n = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_default();
    if n.trim().is_empty() {
        "This computer".into()
    } else {
        n.trim().chars().take(40).collect()
    }
}

fn port() -> u16 {
    std::env::var("SKYSHOT_SYNC_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(PORT)
}

/// Test instances (`SKYSHOT_SYNC_PORTS`, the ports of all of them) stay on this computer: they
/// listen on 127.0.0.1 only and announce only there, so the firewall never asks about them.
fn test_ports() -> Option<Vec<u16>> {
    match std::env::var("SKYSHOT_SYNC_PORTS") {
        Ok(s) => Some(s.split(',').filter_map(|p| p.trim().parse().ok()).collect()),
        Err(_) if TEST_LOOPBACK.load(Ordering::SeqCst) => Some(vec![port()]),
        Err(_) => None,
    }
}

/// Where announcements go: the port on the whole local network (broadcast and multicast).
fn targets() -> Vec<SocketAddr> {
    if let Some(mut ports) = test_ports() {
        // (with no list of ports: this run's own, which the unit tests choose for themselves)
        if std::env::var_os("SKYSHOT_SYNC_PORTS").is_none() {
            ports = vec![lock().port];
        }
        return ports.into_iter().map(|p| SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), p)).collect();
    }
    let mut out = vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::BROADCAST), PORT), SocketAddr::new(IpAddr::V4(MULTICAST), PORT)];
    // (a computer with more than one network, a virtual one for instance, sends the general
    // broadcast out of one of them only: the network it reaches the world through gets its
    // own broadcast too)
    if let Some(b) = home_broadcast() {
        out.push(SocketAddr::new(IpAddr::V4(b), PORT));
    }
    out
}

/// The broadcast address of the network this computer reaches the world through, taken as a
/// /24 (home and office networks nearly always are). Nothing is sent to find it: connecting a
/// UDP socket only asks the system which way it would go.
fn home_broadcast() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    s.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if ip.is_private() => {
            let o = ip.octets();
            Some(Ipv4Addr::new(o[0], o[1], o[2], 255))
        }
        _ => None,
    }
}

fn core() -> &'static Core {
    CORE.get_or_init(|| {
        let s = load_stored();
        let me = unhex::<16>(&s.device_id).unwrap_or_else(random);
        let name = if s.device_name.trim().is_empty() { computer_name() } else { s.device_name.clone() };
        let group = unhex::<8>(&s.group_id).and_then(|id| load_key().map(|key| Group { id, key }));
        let peers = s
            .devices
            .iter()
            .filter_map(|(id, n)| Some((unhex::<16>(id)?, Peer { name: n.clone(), nick: s.nicknames.get(id).cloned().unwrap_or_default(), addr: None, connected: false, connecting: false, first_seen: None, pictures: false, pin: false })))
            .collect();
        let inner = Inner { me, name, port: port(), group, pairing: None, peers, joinable: HashMap::new(), conns: HashMap::new(), note: String::new(), removed: s.removed.iter().filter_map(|id| unhex::<16>(id)).collect() };
        persist(&inner);
        Arc::new(Mutex::new(inner))
    })
}

fn lock() -> std::sync::MutexGuard<'static, Inner> {
    core().lock().unwrap_or_else(|e| e.into_inner())
}

/// Sets the line the Devices window shows at its foot (and writes it to the log).
pub fn note(n: &str) {
    log(n);
    lock().note = n.to_string();
}

// ---- starting and stopping ----

/// The threads that hold a run's sockets (the announcer and the listener) and have not ended
/// yet. After a stop they end within half a second; a start waits for them, up to
/// `LET_GO_WITHIN`, or it would find its own port in use.
static HOLDING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
const LET_GO_WITHIN: Duration = Duration::from_secs(2);

/// One of `HOLDING`, for as long as it lives (raised before its thread starts, so that a stop
/// and a start straight after it see it).
struct Holding;

impl Holding {
    fn new() -> Holding {
        HOLDING.fetch_add(1, Ordering::SeqCst);
        Holding
    }
}

impl Drop for Holding {
    fn drop(&mut self) {
        HOLDING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Starts announcing, listening and connecting. False when the port could not be had.
pub fn start() -> bool {
    if RUNNING.load(Ordering::SeqCst) {
        return true;
    }
    let p = lock().port;
    let ip = if test_ports().is_some() { Ipv4Addr::LOCALHOST } else { Ipv4Addr::UNSPECIFIED };
    // (a run stopped a moment ago may hold the port still: its threads see the stop within
    // half a second and let go of it. Started again sooner, sharing said the port was in use.)
    let until = Instant::now() + LET_GO_WITHIN;
    let mut woken = Instant::now();
    while HOLDING.load(Ordering::SeqCst) > 0 && Instant::now() < until {
        // (they were woken by the stop; again now and then, should a wake have been missed)
        if woken.elapsed() >= Duration::from_millis(100) {
            wake(true);
            woken = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let udp = UdpSocket::bind((ip, p));
    let tcp = TcpListener::bind((ip, p));
    let (Ok(udp), Ok(tcp)) = (udp, tcp) else {
        note(&format!("Port {p} is in use by another program"));
        return false;
    };
    let _ = udp.set_broadcast(true);
    let _ = udp.join_multicast_v4(&MULTICAST, &Ipv4Addr::UNSPECIFIED);
    let gen = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    RUN_PORT.store(p, Ordering::SeqCst);
    RUNNING.store(true, Ordering::SeqCst);
    log(&format!("started on port {p} as {}", lock().name));
    // (each thread lets the count go only after its socket: see `HOLDING`)
    let (a, b) = (Holding::new(), Holding::new());
    std::thread::spawn(move || {
        announcer(udp, gen);
        drop(a);
    });
    std::thread::spawn(move || {
        listener(tcp, gen);
        drop(b);
    });
    let pinger = std::thread::spawn(move || pinger(gen));
    *PINGER.lock().unwrap_or_else(|e| e.into_inner()) = Some(pinger.thread().clone());
    if OUTBOX.get().is_none() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<(u64, Out)>(8);
        if OUTBOX.set(tx).is_ok() {
            std::thread::spawn(move || {
                for (group, o) in rx {
                    deliver_out(group, o);
                }
            });
        }
    }
    true
}

/// Whether this computer is in a group and sharing is running (cheap: for the clipboard's
/// listener to ask before it reads anything).
pub fn active() -> bool {
    RUNNING.load(Ordering::SeqCst) && lock().group.is_some()
}

/// Stops it all: no announcing, no connections.
pub fn stop() {
    GEN.fetch_add(1, Ordering::SeqCst);
    RUNNING.store(false, Ordering::SeqCst);
    // (its announcer, listener and pinger sleep until something comes: they are woken to end)
    wake(true);
    if let Some(t) = PINGER.lock().unwrap_or_else(|e| e.into_inner()).take() {
        t.unpark();
    }
    drop_all();
    log("stopped");
}

/// Announces at once, instead of at the next round.
fn announce_now() {
    ANNOUNCE_NOW.store(true, Ordering::SeqCst);
    wake(false);
}

/// Wakes the announcer of the run that holds `RUN_PORT` (a datagram of one byte, which is
/// no announcement) and, with `listener`, its listener too (a connection that is dropped). They
/// sleep until something comes: nothing wakes Skyshot while nothing happens. (On a thread of
/// its own: whoever asks never waits for it.)
fn wake(listener: bool) {
    let p = RUN_PORT.load(Ordering::SeqCst);
    if p == 0 {
        return;
    }
    let to = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), p);
    if let Ok(u) = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)) {
        let _ = u.send_to(&[0], to);
    }
    if listener {
        std::thread::spawn(move || {
            let _ = TcpStream::connect_timeout(&to, Duration::from_millis(500));
        });
    }
}

fn alive(gen: u64) -> bool {
    GEN.load(Ordering::SeqCst) == gen
}

fn drop_all() {
    // (taken out while the state is held, ended once it is let go; and ended without waiting
    // for a frame being written: see `Link`)
    let links: Vec<Arc<Link>> = {
        let mut i = lock();
        for p in i.peers.values_mut() {
            p.connected = false;
        }
        i.conns.drain().map(|(_, c)| c).collect()
    };
    for c in links {
        c.close();
    }
}

// ---- the group ----

/// Makes a new group with this computer in it (when it is in none).
pub fn create_group() -> bool {
    let mut i = lock();
    if i.group.is_some() {
        return true;
    }
    let g = Group { id: random(), key: random() };
    if !save_key(&g.key) {
        i.note = "The group's key could not be stored".into();
        return false;
    }
    i.group = Some(g);
    GROUP_GEN.fetch_add(1, Ordering::SeqCst);
    JOIN_GEN.fetch_add(1, Ordering::SeqCst);
    persist(&i);
    log("made a new group");
    true
}

/// Opens "Add device": a six-digit code that lets one newcomer join, for two minutes.
pub fn open_pairing() -> Option<String> {
    let n = u32::from_le_bytes(random()) % 1_000_000;
    open_pairing_with(&format!("{n:06}"))
}

pub fn open_pairing_with(code: &str) -> Option<String> {
    if !create_group() {
        return None;
    }
    lock().pairing = Some((code.to_string(), Instant::now() + PAIRING_FOR));
    announce_now();
    log("Add device is open");
    Some(code.to_string())
}

pub fn close_pairing() {
    lock().pairing = None;
    announce_now();
}

/// Leaves the group: the key is forgotten and every connection ends.
pub fn leave() {
    drop_all();
    forget_key();
    let mut i = lock();
    i.group = None;
    GROUP_GEN.fetch_add(1, Ordering::SeqCst);
    JOIN_GEN.fetch_add(1, Ordering::SeqCst);
    i.pairing = None;
    i.peers.clear();
    i.removed.clear();
    // (a new id: the others may have taken this computer out, and do not let that id back in;
    // added again with a code, it is a new member)
    i.me = random();
    i.note = "Left the group".into();
    persist(&i);
    log("left the group");
}

/// Takes a computer out of the group (`id` from `PeerView`), on every computer of it: the
/// connected ones are told at once, and every one of them forgets it and does not let it back
/// in. The computer itself leaves the group when it is told, now or when it next connects, and
/// asks whether to clear its clipboard history. (It can be added again with a code.)
pub fn remove(id: &str) {
    let Some(target) = unhex::<16>(id) else { return };
    {
        let mut i = lock();
        if target == i.me || i.group.is_none() {
            return;
        }
        i.peers.remove(&target);
        i.removed.insert(target);
        i.note = "A computer was taken out".into();
        persist(&i);
    }
    log(&format!("took {} out of the group", hex(&target)));
    tell(Tell::Remove(target));
}

/// What one computer tells the others it is connected to (see `tell`).
enum Tell {
    /// `id` is called this now; not told to the computer it came from.
    Name(Id, String, Option<Id>),
    /// `id` was taken out of the group: everyone hears it, then its connection ends.
    Remove(Id),
    /// Whether this computer shows pictures pinned from the others changed: a Hello says so.
    Hello,
}

/// (on a connection's thread) A computer of the group was taken out; this one, perhaps.
fn received_remove(id: &str, from: &Id) {
    let Some(target) = unhex::<16>(id) else { return };
    let (me, by) = {
        let i = lock();
        (i.me, i.peers.get(from).map(|p| p.shown()).unwrap_or_default())
    };
    if target == me {
        log(&format!("this computer was taken out of the group by {}", hex(from)));
        leave();
        lock().note = format!("Taken out of the group by {by}");
        if let Some(f) = ON_REMOVED.get() {
            f(by);
        }
        return;
    }
    let conn = {
        let mut i = lock();
        i.peers.remove(&target);
        i.removed.insert(target);
        persist(&i);
        i.conns.remove(&target)
    };
    if let Some(c) = conn {
        c.close();
    }
    log(&format!("{} was taken out of the group", hex(&target)));
}

/// What this computer does when it is taken out of the group by another (given that one's
/// name): on Windows and the Mac, it asks whether to clear the clipboard history here too.
static ON_REMOVED: OnceLock<Box<dyn Fn(String) + Send + Sync>> = OnceLock::new();

pub fn on_removed(f: impl Fn(String) + Send + Sync + 'static) {
    let _ = ON_REMOVED.set(Box::new(f));
}

/// Renames a computer of the group (`id` from `PeerView`; None: this computer), on every
/// computer of the group: those connected are told at once, the renamed one (when it is away)
/// when it next connects, and the rest learn it from it. (Usually one person's computers: a
/// name changed on one of them is the same on all.) An empty name for this computer takes it
/// back to the system's name; for another one, it changes nothing.
pub fn rename(id: Option<&str>, name: &str) {
    let mut name = clean_name(name);
    let target = {
        let mut i = lock();
        let target = match id {
            None => {
                if name.is_empty() {
                    name = computer_name();
                }
                i.name = name.clone();
                i.me
            }
            Some(id) => {
                let Some(id) = unhex::<16>(id) else { return };
                let Some(p) = i.peers.get_mut(&id) else { return };
                if name.is_empty() || name == p.shown() {
                    return;
                }
                // (back to the name it has: what was not told yet is not told)
                if name == p.name {
                    p.nick.clear();
                } else {
                    p.nick = name.clone();
                }
                id
            }
        };
        persist(&i);
        target
    };
    log(&format!("renamed {} to {name}", hex(&target)));
    tell(Tell::Name(target, name, None));
}

/// What waits to be told, in the order it happened: one thread tells it, so two quick renames
/// (or a rename and a removal) reach every computer in that order.
static TELL: OnceLock<std::sync::mpsc::Sender<Tell>> = OnceLock::new();

/// Tells the connected computers of the group.
fn tell(t: Tell) {
    let tx = TELL.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Tell>();
        std::thread::spawn(move || {
            for t in rx {
                let not = match &t {
                    Tell::Name(_, _, not) => *not,
                    Tell::Remove(_) | Tell::Hello => None,
                };
                let conns: Vec<(Id, Arc<Link>)> = lock().conns.iter().filter(|(c, _)| Some(**c) != not).map(|(c, conn)| (*c, conn.clone())).collect();
                match t {
                    Tell::Name(id, name, _) => {
                        for (c, conn) in conns {
                            if send_to(&conn, &Msg::Rename { id: hex(&id), name: name.clone() }).is_ok() && c == id {
                                told_name(&id, &name);
                            }
                        }
                    }
                    Tell::Remove(id) => {
                        for (_, conn) in &conns {
                            let _ = send_to(conn, &Msg::Remove { id: hex(&id) });
                        }
                        // Then its connection ends: it is no member any more. Only writing is
                        // shut here, after the word. Closed outright while frames of its own
                        // were still unread, the connection would be reset, and a reset can
                        // throw the word away before it is read. It leaves when it reads it,
                        // and its connection's thread ends with it (see `session`).
                        let gone = lock().conns.remove(&id);
                        if let Some(c) = gone {
                            c.finish();
                        }
                    }
                    Tell::Hello => {
                        let hello = Msg::Hello { name: lock().name.clone(), version: env!("CARGO_PKG_VERSION").into(), pictures: true, pin: shows_pins() };
                        for (_, conn) in &conns {
                            let _ = send_to(conn, &hello);
                        }
                    }
                }
            }
        });
        tx
    });
    let _ = tx.send(t);
}

/// The renamed computer has been told its new name: it is its own name now.
fn told_name(id: &Id, name: &str) {
    let mut i = lock();
    if let Some(p) = i.peers.get_mut(id) {
        if p.nick == name {
            p.name = name.to_string();
            p.nick.clear();
        }
    }
    persist(&i);
}

/// (on a connection's thread) Another computer of the group renamed one of them, or this one.
fn received_rename(id: &str, name: &str, from: &Id) {
    let name = clean_name(name);
    if name.is_empty() {
        return;
    }
    let mut i = lock();
    let me = i.me;
    if id == hex(&me) {
        if i.name == name {
            return;
        }
        i.name = name.clone();
        persist(&i);
        drop(i);
        log(&format!("this computer is called {name} now"));
        // (the others it is connected to hear it from it: one that met it before the rename
        // reached it may still have its old name)
        tell(Tell::Name(me, name, Some(*from)));
        return;
    } else if let Some(p) = unhex::<16>(id).and_then(|id| i.peers.get_mut(&id)) {
        p.name = name.clone();
        p.nick.clear();
    } else {
        return;
    }
    persist(&i);
    drop(i);
    log(&format!("{id} is called {name} now"));
}

/// A name as typed, made fit to keep and to show.
fn clean_name(typed: &str) -> String {
    typed.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(40).collect()
}

pub fn view() -> View {
    let i = lock();
    let code = i.pairing.as_ref().and_then(|(c, until)| until.checked_duration_since(Instant::now()).map(|d| (c.clone(), d.as_secs())));
    let mut peers: Vec<PeerView> = i.peers.iter().map(|(id, p)| PeerView { id: hex(id), name: p.shown(), connected: p.connected }).collect();
    peers.sort_by(|a, b| b.connected.cmp(&a.connected).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    View { running: RUNNING.load(Ordering::SeqCst), name: i.name.clone(), in_group: i.group.is_some(), code, peers, note: i.note.clone() }
}

// ---- finding each other ----

fn announcer(udp: UdpSocket, gen: u64) {
    let mut last: Option<Instant> = None;
    let mut buf = [0u8; 256];
    while alive(gen) {
        if last.map(|t| t.elapsed() >= ANNOUNCE_EVERY).unwrap_or(true) | ANNOUNCE_NOW.swap(false, Ordering::SeqCst) {
            let pkt = {
                let mut i = lock();
                if i.pairing.as_ref().map(|(_, until)| Instant::now() >= *until).unwrap_or(false) {
                    i.pairing = None;
                }
                announce(&i.me, i.port, i.pairing.is_some(), i.group.as_ref())
            };
            for t in targets() {
                let _ = udp.send_to(&pkt, t);
            }
            last = Some(Instant::now());
        }
        // (it sleeps until the next round or until something comes: an announcement, or a
        // wake from this computer, `wake`)
        let left = last.map(|t| ANNOUNCE_EVERY.saturating_sub(t.elapsed())).unwrap_or_default();
        let _ = udp.set_read_timeout(Some(left.max(Duration::from_millis(5))));
        if let Ok((n, from)) = udp.recv_from(&mut buf) {
            // (a computer that is not in the group yet, heard while "Add device" is open, is
            // answered straight away: its broadcast got here, ours may not get there)
            if let Some(to) = heard(&buf[..n], from, gen) {
                let pkt = {
                    let i = lock();
                    announce(&i.me, i.port, i.pairing.is_some(), i.group.as_ref())
                };
                let _ = udp.send_to(&pkt, to);
            }
        }
    }
}

/// Takes in an announcement. Returns where to answer it directly, when it should be.
fn heard(b: &[u8], from: SocketAddr, gen: u64) -> Option<SocketAddr> {
    heard_by(&mut lock(), b, from, gen)
}

/// As `heard`, with the state given (held).
fn heard_by(i: &mut Inner, b: &[u8], from: SocketAddr, gen: u64) -> Option<SocketAddr> {
    let a = read_announce(b, i.group.as_ref())?;
    if a.id == i.me {
        return None;
    }
    let addr = SocketAddr::new(from.ip(), a.port);
    i.joinable.retain(|_, (_, at)| at.elapsed() < Duration::from_secs(15));
    if a.pairing && i.group.is_none() && i.joinable.len() < 32 {
        i.joinable.insert(a.id, (addr, Instant::now()));
    } else if !a.pairing {
        i.joinable.remove(&a.id);
    }
    if !a.member {
        // A newcomer is answered directly; a computer that has Add device open itself (of
        // another group) is not, so two of them cannot keep answering each other.
        let open = i.pairing.as_ref().map(|(_, until)| Instant::now() < *until).unwrap_or(false);
        if !open || a.pairing {
            return None;
        }
        let mut answered = ANSWERED.lock().unwrap_or_else(|e| e.into_inner());
        let map = answered.get_or_insert_with(HashMap::new);
        map.retain(|_, t| t.elapsed() < Duration::from_secs(60));
        if map.get(&from.ip()).map(|t| t.elapsed() < Duration::from_secs(1)).unwrap_or(false) || map.len() >= 64 {
            return None;
        }
        map.insert(from.ip(), Instant::now());
        return Some(addr);
    }
    // (a computer taken out of the group still holds its key until it hears so, and goes on
    // announcing itself: it is not met again, nor shown and kept as a new "Computer". It is
    // told when it connects; see `session`.)
    if i.removed.contains(&a.id) {
        return None;
    }
    if !i.peers.contains_key(&a.id) && i.peers.len() >= MAX_PEERS {
        return None;
    }
    let me = i.me;
    let p = i.peers.entry(a.id).or_insert_with(|| Peer { name: "Computer".into(), nick: String::new(), addr: None, connected: false, connecting: false, first_seen: None, pictures: false, pin: false });
    p.addr = Some(addr);
    let first = *p.first_seen.get_or_insert_with(Instant::now);
    if !p.connected && !p.connecting && (me < a.id || first.elapsed() >= OTHER_WAY_AFTER) {
        p.connecting = true;
        let id = a.id;
        std::thread::spawn(move || {
            let r = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(|e| e.to_string()).and_then(|s| session(s, true, Some(id), gen));
            if let Err(e) = r {
                log(&format!("connecting to {addr}: {e}"));
            }
            if let Some(p) = lock().peers.get_mut(&id) {
                p.connecting = false;
            }
        });
    }
    None
}

// ---- connections ----

fn listener(tcp: TcpListener, gen: u64) {
    // (it sleeps in `accept` until a connection comes; a stop wakes it with one of its own)
    while alive(gen) {
        match tcp.accept() {
            Ok(_) if !alive(gen) => break,
            Ok((s, from)) => {
                // (a stranger opening many connections gets no more threads than this)
                if INCOMING.fetch_add(1, Ordering::SeqCst) >= MAX_INCOMING {
                    INCOMING.fetch_sub(1, Ordering::SeqCst);
                    drop(s);
                    continue;
                }
                std::thread::spawn(move || {
                    struct Done;
                    impl Drop for Done {
                        fn drop(&mut self) {
                            INCOMING.fetch_sub(1, Ordering::SeqCst);
                        }
                    }
                    let _done = Done;
                    let _ = s.set_nonblocking(false);
                    let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
                    let mut kind = [0u8; 1];
                    let mut s = s;
                    if s.read_exact(&mut kind).is_err() {
                        return;
                    }
                    let r = match &kind {
                        b"S" => session(s, false, None, gen),
                        b"P" => pair_answer(s),
                        _ => Ok(()),
                    };
                    if let Err(e) = r {
                        log(&format!("from {from}: {e}"));
                    }
                });
            }
            Err(_) => std::thread::sleep(Duration::from_millis(150)),
        }
    }
}

/// The sealed conversation with one member, until it ends. Both sides prove that they hold
/// the group's key and agree on two keys for this connection only.
fn session(mut s: TcpStream, initiator: bool, expect: Option<Id>, gen: u64) -> Result<(), String> {
    let (me, name, g) = {
        let i = lock();
        (i.me, i.name.clone(), i.group.clone().ok_or("not in a group")?)
    };
    let e = |x: std::io::Error| x.to_string();
    let _ = s.set_nodelay(true);
    let deadline = Instant::now() + HANDSHAKE_FOR;
    if initiator {
        s.write_all(b"S").map_err(e)?;
    }
    // Each side: its id, 32 fresh random bytes, and a proof of the group's key over both. (The
    // group's own id is not sent: a stranger cannot tell which group this is.)
    let mine: [u8; 32] = random();
    let mut hello = Vec::with_capacity(80);
    hello.extend_from_slice(&me);
    hello.extend_from_slice(&mine);
    hello.extend_from_slice(&hmac(&g.key, &[b"hello 2", &g.id, &me, &mine]));
    write_frame(&mut s, &hello).map_err(e)?;
    let other = read_frame_by(&mut s, SMALL_FRAME, deadline).map_err(e)?;
    if other.len() != 80 {
        return Err("not a handshake".into());
    }
    let them: Id = other[..16].try_into().unwrap();
    let theirs: [u8; 32] = other[16..48].try_into().unwrap();
    if !same(&other[48..80], &hmac(&g.key, &[b"hello 2", &g.id, &them, &theirs])) || them == me || expect.map(|x| x != them).unwrap_or(false) {
        return Err("did not prove the group's key".into());
    }
    let (lo, hi) = if me < them { (mine, theirs) } else { (theirs, mine) };
    let salt = [lo, hi].concat();
    let up = hkdf(&g.key, &salt, b"skyshot lo->hi");
    let down = hkdf(&g.key, &salt, b"skyshot hi->lo");
    let (send, recv) = if me < them { (up, down) } else { (down, up) };

    let conn = Arc::new(Link { conn: Mutex::new(Conn { stream: s.try_clone().map_err(e)?, sealer: Sealer::new(&send) }), end: s.try_clone().map_err(e)? });
    let _ = s.set_write_timeout(Some(Duration::from_secs(5)));
    let _ = send_to(&conn, &Msg::Hello { name, version: env!("CARGO_PKG_VERSION").into(), pictures: true, pin: shows_pins() });

    // The other side's Hello, sealed with this connection's own keys, has to come first, soon
    // and small. Only a computer that holds the group's key now can make it: a greeting heard
    // earlier and played again cannot. Until it has come, this connection takes no member's
    // place, and is given neither the time nor the room of a connected one.
    let mut opener = Sealer::new(&recv);
    let first = read_frame_by(&mut s, SMALL_FRAME, deadline).map_err(e)?;
    let plain = opener.open(&first).ok_or("a frame that was not sealed with the group's key")?;
    let Some(Msg::Hello { name: their_name, version, pictures, pin }) = decode(&plain) else {
        return Err("did not start with Hello".into());
    };
    {
        let mut i = lock();
        // (left the group, or joined another, while this was being agreed: it does not count)
        if i.group.as_ref() != Some(&g) {
            return Err("not of this group any more".into());
        }
        if i.removed.contains(&them) {
            drop(i);
            let _ = send_to(&conn, &Msg::Remove { id: hex(&them) });
            part(&mut s);
            return Err("taken out of the group".into());
        }
        if i.conns.contains_key(&them) {
            return Err("already connected".into());
        }
        if !i.peers.contains_key(&them) && i.peers.len() >= MAX_PEERS {
            return Err("too many computers".into());
        }
        i.conns.insert(them, conn.clone());
        let p = i.peers.entry(them).or_insert_with(|| Peer { name: "Computer".into(), nick: String::new(), addr: None, connected: false, connecting: false, first_seen: None, pictures: false, pin: false });
        p.addr = s.peer_addr().ok().map(|a| if initiator { a } else { SocketAddr::new(a.ip(), p.addr.map(|x| x.port()).unwrap_or(PORT)) });
        p.connected = true;
        p.pictures = pictures;
        p.pin = pin;
        // (a name given to it here and not yet told wins over the one it says)
        if !their_name.is_empty() && p.nick.is_empty() {
            p.name = their_name.clone();
        }
        // (written while the state is held: two connections cannot write over each other, and
        // an older list cannot replace a newer one)
        save(snapshot(&i));
    }
    log(&format!("connected to {} ({their_name}, Skyshot {version})", hex(&them)));
    // The clipboard histories are brought up to date with each other: each side says what it
    // holds, and gets what it lacks (an older Skyshot does not know this message and lets it be).
    let (takes_text, takes_pictures) = (TAKE_TEXT.load(Ordering::SeqCst), TAKE_PICTURES.load(Ordering::SeqCst));
    if takes_text || takes_pictures {
        // (only of the kinds that are shared: with text switched off, the other computers
        // are not told which texts are here, when they were copied or which are pinned)
        let shared = |picture: bool| if picture { takes_pictures } else { takes_text };
        let items = crate::history::summary().into_iter().filter(|h| shared(h.0)).collect();
        let unpinned = crate::history::unpinned().into_iter().filter(|u| shared(u.0)).collect();
        let _ = send_to(&conn, &Msg::Have { text: takes_text, pictures: takes_pictures, since: crate::history::cleared_at(), pins: true, keeps: crate::history::max_items(), items, unpinned });
    }
    // A name given to it on this computer while it was away: it is told now.
    let untold = lock().peers.get(&them).map(|p| p.nick.clone()).filter(|n| !n.is_empty());
    if let Some(n) = untold {
        if send_to(&conn, &Msg::Rename { id: hex(&them), name: n.clone() }).is_ok() {
            told_name(&them, &n);
        }
    }
    // The computers taken out of the group are named to it too: one that missed that does not
    // let them back in either.
    let gone: Vec<Id> = lock().removed.iter().copied().collect();
    for id in gone {
        let _ = send_to(&conn, &Msg::Remove { id: hex(&id) });
    }
    let mut caught_up = false;

    let _ = s.set_read_timeout(Some(DEAD_AFTER));
    let end = loop {
        if !alive(gen) {
            break "stopped".to_string();
        }
        let frame = match read_frame_max(&mut s, SESSION_FRAME) {
            Ok(f) => f,
            Err(x) => break x.to_string(),
        };
        let gone = {
            let i = lock();
            if i.group.as_ref() != Some(&g) {
                break "left the group".into();
            }
            i.removed.contains(&them)
        };
        // (taken out of the group while connected: nothing more it says counts. It is told
        // here too, in case this frame came before the word from `tell` went: once writing is
        // shut, that word could not go. Told twice, it leaves at the first and drops the rest.
        // What it still sends is let go until it closes.)
        if gone {
            let _ = send_to(&conn, &Msg::Remove { id: hex(&them) });
            part(&mut s);
            break "taken out of the group".into();
        }
        let Some(plain) = opener.open(&frame) else { break "a frame that was not sealed with the group's key".into() };
        match decode(&plain) {
            // (a second Hello says nothing new)
            // (a second Hello says whether it shows pinned pictures now: told when that changes)
            Some(Msg::Hello { pin, .. }) => {
                if let Some(p) = lock().peers.get_mut(&them) {
                    p.pin = pin;
                }
            }
            Some(Msg::Have { text, pictures, since, pins, keeps, items, unpinned }) => {
                // (once for each connection, on a thread of its own: pictures take a while)
                if !caught_up {
                    caught_up = true;
                    // What it holds pinned, and what it unpinned, counts here too where it is
                    // the later choice (for the kinds this computer shares).
                    for (pic, id, at) in &unpinned {
                        if takes(*pic) {
                            crate::history::apply_pin(*pic, id, false, *at);
                        }
                    }
                    for (pic, id, _, pinned, pin_at) in &items {
                        if *pinned && takes(*pic) {
                            crate::history::apply_pin(*pic, id, true, *pin_at);
                        }
                    }
                    let (conn, g) = (conn.clone(), g.clone());
                    std::thread::spawn(move || send_past(conn, g, gen, Wants { text, pictures, since, pins, keeps }, items));
                }
            }
            Some(Msg::PinnedText { at, pin_at, from, text }) => {
                let t = lf(&text);
                if takes(false) && t.len() <= CLIP_MAX && crate::history::merge_pinned_text(&t, at, pin_at, &from) {
                    log(&format!("a pinned text came into the history ({} bytes)", t.len()));
                }
            }
            Some(Msg::PinnedPicture { at, pin_at, from, png }) => received_pinned_picture(png, at, pin_at, &from),
            Some(Msg::Unpin { picture, id, at }) => {
                if takes(picture) {
                    crate::history::apply_pin(picture, &id, false, at);
                    log("an entry was unpinned on another computer");
                }
            }
            Some(Msg::Past { at, from, text }) => {
                let t = lf(&text);
                if TAKE_TEXT.load(Ordering::SeqCst) && t.len() <= CLIP_MAX && crate::history::merge_text(&t, at, &from) {
                    log(&format!("an older text came into the history ({} bytes)", t.len()));
                }
            }
            Some(Msg::PastPicture { at, from, png }) => received_past_picture(png, at, &from),
            Some(Msg::Clip { text }) => received(text, &them),
            Some(Msg::Picture { png }) => received_picture(png, &them),
            Some(Msg::Pin { png }) => received_pin(png, &them),
            Some(Msg::Rename { id, name }) => received_rename(&id, &name, &them),
            Some(Msg::Remove { id }) => received_remove(&id, &them),
            Some(Msg::Ping) | None => {}
        }
    };
    let _ = s.shutdown(Shutdown::Both);
    let mut i = lock();
    if i.conns.get(&them).map(|c| Arc::ptr_eq(c, &conn)).unwrap_or(false) {
        i.conns.remove(&them);
        if let Some(p) = i.peers.get_mut(&them) {
            p.connected = false;
        }
    }
    log(&format!("connection to {} ended: {end}", hex(&them)));
    Ok(())
}

fn send_to(conn: &Link, m: &Msg) -> std::io::Result<()> {
    let mut c = conn.conn.lock().unwrap_or_else(|e| e.into_inner());
    let sealed = c.sealer.seal(&encode(m));
    write_frame(&mut c.stream, &sealed)
}

/// How long a connection that ends after a last word waits for the other side to close it.
const PART_FOR: Duration = Duration::from_secs(3);

/// Ends a connection after a last word (Remove) was written to it. Writing is shut first, so
/// the word goes out before the end; then whatever the other side still sends is read and
/// let go until it closes (or for `PART_FOR`). Closed with its frames unread, the connection
/// is reset, and a reset can throw the word away on the other side before it is read.
fn part(s: &mut TcpStream) {
    let _ = s.shutdown(Shutdown::Write);
    let until = Instant::now() + PART_FOR;
    let mut buf = [0u8; 16 * 1024];
    while let Some(left) = until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
        if s.set_read_timeout(Some(left)).is_err() {
            break;
        }
        match s.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
}

fn pinger(gen: u64) {
    while alive(gen) {
        // (woken early only by a stop)
        let until = Instant::now() + PING_EVERY;
        while let Some(left) = until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
            if !alive(gen) {
                return;
            }
            std::thread::park_timeout(left);
        }
        if !alive(gen) {
            return;
        }
        let conns: Vec<Arc<Link>> = lock().conns.values().cloned().collect();
        for c in conns {
            if send_to(&c, &Msg::Ping).is_err() {
                c.close();
            }
        }
    }
}

/// A frame of at most `max` bytes that has to be all here by `deadline`: a side that sends a
/// byte now and then cannot keep the connection waiting longer than that.
fn read_frame_by(s: &mut TcpStream, max: usize, deadline: Instant) -> std::io::Result<Vec<u8>> {
    let mut exact = |buf: &mut [u8]| -> std::io::Result<()> {
        let mut got = 0;
        while got < buf.len() {
            let left = deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::TimedOut, "too slow"))?;
            s.set_read_timeout(Some(left))?;
            match s.read(&mut buf[got..])? {
                0 => return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "closed")),
                n => got += n,
            }
        }
        Ok(())
    };
    let mut len = [0u8; 4];
    exact(&mut len)?;
    let len = u32::from_be_bytes(len) as usize;
    if len > max {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "frame too large"));
    }
    let mut data = vec![0u8; len];
    exact(&mut data)?;
    Ok(data)
}

// ---- copied text ----

/// Gives the function that puts a clip that arrived on this computer's clipboard.
pub fn on_clip(f: fn(String, String)) {
    let _ = DELIVER.set(f);
}

/// Text travels with LF line ends; each system puts its own back when it sets its clipboard.
fn lf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn digest(text: &str) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(text.as_bytes()).into()
}

/// This computer's clipboard became this text: it goes to the other computers of the group.
/// False when it did not go (not in a group, too long, or the very text that just came in).
pub fn send_text(text: &str) -> bool {
    if !RUNNING.load(Ordering::SeqCst) || lock().group.is_none() {
        return false;
    }
    let t = lf(text);
    if t.trim().is_empty() || t.len() > CLIP_MAX {
        return false;
    }
    let d = digest(&t);
    {
        let last = LAST_CLIP.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*last, Some((x, at)) if x == d && at.elapsed() < ECHO_FOR) {
            return false;
        }
    }
    match OUTBOX.get() {
        Some(tx) => tx.try_send((GROUP_GEN.load(Ordering::SeqCst), Out::Text(t))).is_ok(),
        None => false,
    }
}

/// A screenshot Skyshot copied on this computer (its PNG): it goes to the other computers of
/// the group that take screenshots. False when it did not go (not in a group, too large, or
/// the very picture that just came in).
pub fn send_picture(png: Vec<u8>) -> bool {
    if !active() || png.len() > PICTURE_MAX || !png.starts_with(b"\x89PNG") {
        return false;
    }
    let d = digest_bytes(&png);
    {
        let last = LAST_PICTURE.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*last, Some((x, at)) if x == d && at.elapsed() < ECHO_FOR) {
            return false;
        }
    }
    match OUTBOX.get() {
        Some(tx) => tx.try_send((GROUP_GEN.load(Ordering::SeqCst), Out::Picture(png))).is_ok(),
        None => false,
    }
}

/// Gives the function that puts a screenshot that arrived on this computer's clipboard.
pub fn on_picture(f: fn(Vec<u8>, String)) {
    let _ = DELIVER_PICTURE.set(f);
}

fn digest_bytes(b: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(b).into()
}

/// (on a connection's thread) A screenshot came from another computer: into the history, and
/// onto the clipboard.
fn received_picture(png: Vec<u8>, from: &Id) {
    if !TAKE_PICTURES.load(Ordering::SeqCst) {
        log("a screenshot came, and is not taken (Share copied screenshots is off)");
        return;
    }
    // (its size is read first: a small file can describe a picture too large to unpack)
    match crate::output::png_size(&png) {
        Some((w, h)) if w as u64 * h as u64 <= MAX_PICTURE_PIXELS => {}
        Some((w, h)) => {
            log(&format!("a screenshot came that is too large to take ({w} x {h})"));
            return;
        }
        None => {
            log("a picture came that is not one");
            return;
        }
    }
    let _one = UNPACKING.lock().unwrap_or_else(|e| e.into_inner());
    let Some(img) = crate::output::decode_png(&png) else {
        log("a picture came that is not one");
        return;
    };
    *LAST_PICTURE.lock().unwrap_or_else(|e| e.into_inner()) = Some((digest_bytes(&png), Instant::now()));
    log(&format!("a screenshot came from {} ({} x {}, {} bytes)", hex(from), img.w, img.h, png.len()));
    let name = lock().peers.get(from).map(|p| p.shown()).unwrap_or_default();
    crate::history::add_image(&img, &png, Some(&name));
    if let Some(f) = DELIVER_PICTURE.get() {
        f(png, name);
    }
}

/// The most pictures' bytes sent to one computer to bring its history up to date.
const PAST_PICTURES_MAX: usize = 150 * 1024 * 1024;

/// What the other computer said in its Have about what it takes (see `Msg::Have`).
struct Wants {
    text: bool,
    pictures: bool,
    since: u64,
    pins: bool,
    keeps: usize,
}

/// (a thread of its own) Sends the other computer what its history lacks of this one's:
/// text if both share text, screenshots if both share screenshots; newest first.
fn send_past(conn: Arc<Link>, g: Group, gen: u64, wants: Wants, theirs: Vec<crate::history::Held>) {
    let Wants { text, pictures, since, pins, keeps } = wants;
    let my_name = lock().name.clone();
    let mut sent = (0usize, 0usize);
    let mut bytes = 0usize;
    // The pinned entries first (they are the ones meant to be kept), then the rest.
    let pinned = if pins { crate::history::pinned_lacking(&theirs) } else { Vec::new() };
    for e in pinned.into_iter().chain(crate::history::lacking(&theirs, since, keeps)) {
        if !alive(gen) || lock().group.as_ref() != Some(&g) {
            return;
        }
        let from = if e.from.is_empty() { my_name.clone() } else { e.from.clone() };
        let msg = if e.is_image() {
            if !pictures || !TAKE_PICTURES.load(Ordering::SeqCst) {
                continue;
            }
            let Some(png) = crate::history::image_png(&e) else { continue };
            if png.len() > PICTURE_MAX || bytes + png.len() > PAST_PICTURES_MAX {
                continue;
            }
            bytes += png.len();
            sent.1 += 1;
            if e.pinned {
                Msg::PinnedPicture { at: e.at, pin_at: e.pin_at, from, png }
            } else {
                Msg::PastPicture { at: e.at, from, png }
            }
        } else {
            if !text || !TAKE_TEXT.load(Ordering::SeqCst) || e.text.len() > CLIP_MAX {
                continue;
            }
            sent.0 += 1;
            if e.pinned {
                Msg::PinnedText { at: e.at, pin_at: e.pin_at, from, text: lf(&e.text) }
            } else {
                Msg::Past { at: e.at, from, text: lf(&e.text) }
            }
        };
        if send_to(&conn, &msg).is_err() {
            return;
        }
    }
    if sent != (0, 0) {
        log(&format!("history brought up to date there: {} text(s) and {} screenshot(s) sent", sent.0, sent.1));
    }
}

/// Whether this computer shares that kind (pictures, or text) now.
fn takes(picture: bool) -> bool {
    if picture {
        TAKE_PICTURES.load(Ordering::SeqCst)
    } else {
        TAKE_TEXT.load(Ordering::SeqCst)
    }
}

/// (on a connection's thread) A pinned screenshot from another computer: into this history,
/// pinned. The clipboard is not touched.
fn received_pinned_picture(png: Vec<u8>, at: u64, pin_at: u64, from: &str) {
    if !takes(true) {
        return;
    }
    match crate::output::png_size(&png) {
        Some((w, h)) if w as u64 * h as u64 <= MAX_PICTURE_PIXELS => {}
        _ => return,
    }
    // (unpacked only when the history does not hold it already: it knows it by its checksum)
    let _one = UNPACKING.lock().unwrap_or_else(|e| e.into_inner());
    if crate::history::merge_pinned_image(&png, at, pin_at, from, || crate::output::decode_png(&png)) {
        log(&format!("a pinned screenshot came into the history ({} bytes)", png.len()));
    }
}

/// An entry was pinned or unpinned by hand on this computer: the connected computers of the
/// group are told at once (those that are not connected learn it when they next connect).
pub fn pin_changed(e: &crate::history::Entry) {
    if !active() || !takes(e.is_image()) {
        return;
    }
    let e = e.clone();
    std::thread::spawn(move || {
        let (conns, my_name): (Vec<Arc<Link>>, String) = {
            let i = lock();
            let picture = e.is_image();
            (i.conns.iter().filter(|(id, _)| i.peers.get(*id).map(|p| p.connected && (p.pictures || !picture)).unwrap_or(false)).map(|(_, c)| c.clone()).collect(), i.name.clone())
        };
        let from = if e.from.is_empty() { my_name } else { e.from.clone() };
        let msg = if !e.pinned {
            let (picture, id) = e.id();
            Msg::Unpin { picture, id, at: e.pin_at }
        } else if e.is_image() {
            let Some(png) = crate::history::image_png(&e).filter(|p| p.len() <= PICTURE_MAX) else { return };
            Msg::PinnedPicture { at: e.at, pin_at: e.pin_at, from, png }
        } else {
            Msg::PinnedText { at: e.at, pin_at: e.pin_at, from, text: lf(&e.text) }
        };
        for c in &conns {
            let _ = send_to(c, &msg);
        }
        log(&format!("{} told to {} computer(s)", if e.pinned { "a pin" } else { "an unpin" }, conns.len()));
    });
}

/// (on a connection's thread) A screenshot from another computer's history: into this one's,
/// at its own time. The clipboard is not touched.
fn received_past_picture(png: Vec<u8>, at: u64, from: &str) {
    if !TAKE_PICTURES.load(Ordering::SeqCst) {
        return;
    }
    match crate::output::png_size(&png) {
        Some((w, h)) if w as u64 * h as u64 <= MAX_PICTURE_PIXELS => {}
        _ => return,
    }
    // (unpacked only when it would be taken: a catch-up brings many a picture that is here
    // already, and the history knows it by its checksum)
    let _one = UNPACKING.lock().unwrap_or_else(|e| e.into_inner());
    if crate::history::merge_image(&png, at, from, || crate::output::decode_png(&png)) {
        log(&format!("an older screenshot came into the history ({} bytes)", png.len()));
    }
}

/// (the sending thread) What waits goes to every computer that is connected (screenshots only
/// to those that take them).
fn deliver_out(group: u64, o: Out) {
    // (a picture to be pinned goes to the one computer chosen for it, whatever is shared)
    if let Out::Pin(to, png) = o {
        if group != GROUP_GEN.load(Ordering::SeqCst) {
            return;
        }
        let conn = {
            let i = lock();
            i.peers.get(&to).filter(|p| p.connected && p.pin && p.pictures).and_then(|_| i.conns.get(&to).cloned())
        };
        let Some(c) = conn else {
            log("a picture to be pinned did not go: that computer is not connected now");
            return;
        };
        if send_to(&c, &Msg::Pin { png }).is_err() {
            c.close();
        }
        log("a picture went to be pinned on another computer");
        return;
    }
    let pictures = matches!(o, Out::Picture(_));
    // (it waited: the group may have changed since, or that kind of sharing been switched off)
    let wanted = if pictures { TAKE_PICTURES.load(Ordering::SeqCst) } else { TAKE_TEXT.load(Ordering::SeqCst) };
    if group != GROUP_GEN.load(Ordering::SeqCst) || !wanted {
        log("something that waited to be sent is dropped (the group or the sharing changed)");
        return;
    }
    let conns: Vec<Arc<Link>> = {
        let i = lock();
        i.conns.iter().filter(|(id, _)| i.peers.get(*id).map(|p| p.connected && (p.pictures || !pictures)).unwrap_or(false)).map(|(_, c)| c.clone()).collect()
    };
    let msg = match o {
        Out::Text(t) => Msg::Clip { text: t },
        Out::Picture(png) => Msg::Picture { png },
        Out::Pin(..) => return,
    };
    for c in &conns {
        if send_to(c, &msg).is_err() {
            c.close();
        }
    }
    log(&format!("{} sent to {} computer(s)", if pictures { "a screenshot" } else { "copied text" }, conns.len()));
}

/// Copied text came from another computer (on that connection's thread).
fn received(text: String, from: &Id) {
    // (before anything is kept of it: not into the history either)
    if !TAKE_TEXT.load(Ordering::SeqCst) {
        log("copied text came, and is not taken (Share copied text is off)");
        return;
    }
    let t = lf(&text);
    // (bytes that were not text become longer when read as text: the limit is the text's)
    if t.is_empty() || t.len() > CLIP_MAX {
        return;
    }
    *LAST_CLIP.lock().unwrap_or_else(|e| e.into_inner()) = Some((digest(&t), Instant::now()));
    log(&format!("copied text came from {} ({} bytes)", hex(from), t.len()));
    let name = lock().peers.get(from).map(|p| p.shown()).unwrap_or_default();
    crate::history::add(&t, Some(&name));
    if let Some(f) = DELIVER.get() {
        f(t, name);
    }
}

// ---- joining ----

fn pake(code: &str) -> (Spake2<Ed25519Group>, Vec<u8>) {
    Spake2::<Ed25519Group>::start_symmetric(&Password::new(code.as_bytes()), &Identity::new(PAIR_IDENTITY))
}

/// The member's side of joining: one try per code, right or wrong.
fn pair_answer(mut s: TcpStream) -> Result<(), String> {
    // The code is taken out at once: whatever this connection does with it, it was its one
    // try, and a second connection at the same moment finds joining closed.
    let (code, g, me, name) = {
        let mut i = lock();
        let open = i.pairing.take().filter(|(_, until)| Instant::now() < *until).map(|(c, _)| c);
        match (open, i.group.clone()) {
            (Some(c), Some(g)) => (c, g, i.me, i.name.clone()),
            _ => return Err("joining is not open".into()),
        }
    };
    announce_now();
    let e = |x: std::io::Error| x.to_string();
    let deadline = Instant::now() + HANDSHAKE_FOR;
    let (state, out) = pake(&code);
    write_frame(&mut s, &out).map_err(e)?;
    let theirs = read_frame_by(&mut s, SMALL_FRAME, deadline).map_err(e)?;
    let k = state.finish(&theirs).map_err(|_| "a broken joining message".to_string())?;
    let confirm = read_frame_by(&mut s, SMALL_FRAME, deadline).map_err(e)?;
    if !same(&confirm, &hmac(&k, &[b"joiner"])) {
        note("A wrong code was typed");
        return Err("wrong code".into());
    }
    write_frame(&mut s, &hmac(&k, &[b"member"])).map_err(e)?;
    let mut payload = Vec::new();
    payload.extend_from_slice(&g.id);
    payload.extend_from_slice(&g.key);
    payload.extend_from_slice(&me);
    payload.extend_from_slice(name.as_bytes());
    let mut sealer = Sealer::new(&hkdf(&k, b"", b"skyshot pair seal"));
    write_frame(&mut s, &sealer.seal(&payload)).map_err(e)?;
    note("A computer joined");
    Ok(())
}

/// Joins the group of a computer that has "Add device" open, with the code it shows. Takes a
/// few seconds: call it off the main thread. Ok with the name of the computer joined through.
pub fn join(code: &str) -> Result<String, String> {
    let code: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
    if code.len() != 6 {
        return Err("Type the six digits".into());
    }
    if lock().group.is_some() {
        return Err("This computer is already in a group".into());
    }
    start();
    let (joining, group) = (JOIN_GEN.load(Ordering::SeqCst), GROUP_GEN.load(Ordering::SeqCst));
    // Wait a little for an announcement from a computer with "Add device" open.
    let t0 = Instant::now();
    let mut found = Vec::new();
    while t0.elapsed() < Duration::from_secs(8) {
        announce_now();
        found = lock().joinable.iter().filter(|(_, (_, at))| at.elapsed() < Duration::from_secs(15)).map(|(id, (a, _))| (*id, *a)).collect();
        if !found.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    if found.is_empty() {
        return Err("No computer with \"Add device\" open was found on this network".into());
    }
    // The code is good for one try on the computer that shows it. With more than one computer
    // offering, it is not guessed which one was meant: the try would be spent on the wrong one.
    if found.len() > 1 {
        return Err("More than one computer has \"Add device\" open. Close it on the others and try again".into());
    }
    let mut last = String::new();
    for (_, addr) in found {
        match pair_ask(addr, &code, joining, group) {
            Ok(name) => {
                note(&format!("Joined through {name}"));
                return Ok(name);
            }
            Err(e) => {
                log(&format!("joining through {addr}: {e}"));
                last = e;
            }
        }
    }
    Err(last)
}

fn pair_ask(addr: SocketAddr, code: &str, joining: u64, group: u64) -> Result<String, String> {
    let e = |x: std::io::Error| x.to_string();
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(e)?;
    s.set_read_timeout(Some(Duration::from_secs(10))).map_err(e)?;
    s.write_all(b"P").map_err(e)?;
    let (state, out) = pake(code);
    write_frame(&mut s, &out).map_err(e)?;
    let deadline = Instant::now() + HANDSHAKE_FOR;
    let theirs = read_frame_by(&mut s, SMALL_FRAME, deadline).map_err(|_| "That computer is not adding devices now".to_string())?;
    let k = state.finish(&theirs).map_err(|_| "a broken joining message".to_string())?;
    write_frame(&mut s, &hmac(&k, &[b"joiner"])).map_err(e)?;
    let confirm = read_frame_by(&mut s, SMALL_FRAME, deadline).map_err(|_| "The code was not accepted".to_string())?;
    if !same(&confirm, &hmac(&k, &[b"member"])) {
        return Err("The code was not accepted".into());
    }
    let sealed = read_frame_by(&mut s, SMALL_FRAME, deadline).map_err(e)?;
    let mut opener = Sealer::new(&hkdf(&k, b"", b"skyshot pair seal"));
    let p = opener.open(&sealed).ok_or("The code was not accepted")?;
    if p.len() < 8 + 32 + 16 {
        return Err("a broken joining message".into());
    }
    let g = Group { id: p[..8].try_into().unwrap(), key: p[8..40].try_into().unwrap() };
    let member: Id = p[40..56].try_into().unwrap();
    let name = String::from_utf8_lossy(&p[56..]).chars().take(64).collect::<String>();
    // Called off meanwhile, or a group was made or left meanwhile: this joining no longer
    // counts, and nothing of it is kept. (Looked at while the state is held, so that it cannot
    // change between the look and the joining.)
    let mut i = lock();
    if JOIN_GEN.load(Ordering::SeqCst) != joining || GROUP_GEN.load(Ordering::SeqCst) != group || i.group.is_some() {
        return Err("Joining was called off".into());
    }
    if !save_key(&g.key) {
        return Err("The group's key could not be stored".into());
    }
    i.group = Some(g);
    GROUP_GEN.fetch_add(1, Ordering::SeqCst);
    i.joinable.clear();
    i.peers.insert(member, Peer { name: name.clone(), nick: String::new(), addr: Some(addr), connected: false, connecting: false, first_seen: None, pictures: false, pin: false });
    persist(&i);
    drop(i);
    announce_now();
    Ok(name)
}

// ---- trying it without a window ----

/// `skyshot --sync-test`: runs sharing without any window, for trying several instances on one
/// computer. `SKYSHOT_SYNC_ROLE` = host (makes a group and opens "Add device" with
/// `SKYSHOT_SYNC_CODE`), join (joins with that code) or run; `SKYSHOT_SYNC_SECONDS` how long.
/// Give each instance its own `SKYSHOT_CONFIG_DIR` and `SKYSHOT_SYNC_PORT`, and all of them the
/// list `SKYSHOT_SYNC_PORTS`. What happens goes to `SKYSHOT_LOG`.
pub fn test_main() {
    TEST_LOOPBACK.store(true, Ordering::SeqCst);
    let role = std::env::var("SKYSHOT_SYNC_ROLE").unwrap_or_else(|_| "run".into());
    let code = std::env::var("SKYSHOT_SYNC_CODE").unwrap_or_else(|_| "123456".into());
    let secs: u64 = std::env::var("SKYSHOT_SYNC_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(20);
    if let Ok(n) = std::env::var("SKYSHOT_SYNC_NAME") {
        let mut i = lock();
        i.name = n;
        persist(&i);
    }
    // (a file stands in for the clipboard: what arrives is appended to it)
    if crate::test_env("SKYSHOT_SYNC_CLIP").is_some() {
        on_clip(|t, _from| {
            if let Some(f) = crate::test_env("SKYSHOT_SYNC_CLIP") {
                if let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
                    let _ = writeln!(out, "{t}");
                }
            }
            // (as a real clipboard would: the change this causes comes back to be sent, and must not go)
            log(&format!("echo sent back: {}", send_text(&t)));
        });
    }
    // (`SKYSHOT_SYNC_TAKE_TEXT=0`: this instance has "Share copied text" off)
    if crate::test_env("SKYSHOT_SYNC_TAKE_TEXT").as_deref() == Some("0") {
        take_text(false);
    }
    let mut to_send = std::env::var("SKYSHOT_SYNC_TEXT").ok();
    let mut picture = crate::test_env("SKYSHOT_SYNC_PICTURE").and_then(|p| std::fs::read(p).ok());
    if crate::test_env("SKYSHOT_SYNC_CLIP").is_some() {
        on_picture(|png, _from| {
            if let Some(f) = crate::test_env("SKYSHOT_SYNC_CLIP") {
                let _ = std::fs::write(format!("{f}.png"), &png);
            }
            log(&format!("picture echo sent back: {}", send_picture(png)));
        });
    }
    // (`SKYSHOT_SYNC_PIN=file.png`: once a computer is connected that shows pinned pictures,
    // this one is sent to be pinned there; what comes to be pinned here is written beside
    // the file that stands in for the clipboard, as "….pin.png")
    let mut to_pin = crate::test_env("SKYSHOT_SYNC_PIN").and_then(|p| std::fs::read(p).ok());
    if crate::test_env("SKYSHOT_SYNC_CLIP").is_some() {
        on_pin(|png, from| {
            if let Some(f) = crate::test_env("SKYSHOT_SYNC_CLIP") {
                let _ = std::fs::write(format!("{f}.pin.png"), &png);
            }
            log(&format!("a picture to pin was handed over, from {from}"));
        });
    }
    if !start() {
        log("could not start");
        return;
    }
    // (a host may be given several codes: when one has had its try, the next is opened)
    let mut codes: Vec<String> = code.split(',').map(|c| c.trim().to_string()).collect();
    codes.reverse();
    match role.as_str() {
        "host" => {
            if let Some(c) = codes.pop() {
                open_pairing_with(&c);
            }
        }
        "join" => {
            std::thread::sleep(Duration::from_millis(800));
            match join(&code) {
                Ok(n) => log(&format!("joined through {n}")),
                Err(e) => log(&format!("could not join: {e}")),
            }
        }
        "leave" => leave(),
        _ => {}
    }
    // (`SKYSHOT_SYNC_RENAME=name`: once another computer is connected, it is renamed so, on
    // every computer of the group)
    let mut to_rename = std::env::var("SKYSHOT_SYNC_RENAME").ok();
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_millis(500));
        // (`SKYSHOT_SYNC_REMOVE=1`: once another computer is connected, it is taken out)
        if crate::test_env("SKYSHOT_SYNC_REMOVE").is_some() && to_rename.is_none() && !lock().conns.is_empty() && lock().removed.is_empty() {
            std::thread::sleep(Duration::from_millis(500));
            let id = lock().conns.keys().next().map(|k| hex(k));
            if let Some(id) = id {
                remove(&id);
            }
        }
        if to_rename.is_some() && !lock().conns.is_empty() {
            let id = lock().conns.keys().next().map(|k| hex(k));
            if let (Some(id), Some(n)) = (id, to_rename.take()) {
                rename(Some(&id), &n);
            }
        }
        // (the text to send goes once another computer is connected)
        if to_send.is_some() && !lock().conns.is_empty() {
            std::thread::sleep(Duration::from_millis(300));
            let t = to_send.take().unwrap();
            log(&format!("sending copied text: {}", send_text(&t)));
            log(&format!("the same again, by hand: {}", send_text(&t)));
        }
        if picture.is_some() && lock().peers.values().any(|p| p.connected && p.pictures) {
            std::thread::sleep(Duration::from_millis(300));
            log(&format!("sending a screenshot: {}", send_picture(picture.take().unwrap())));
        }
        if to_pin.is_some() {
            let targets = pin_targets();
            log(&format!("computers a picture can be pinned on: {:?}", targets.iter().map(|t| &t.1).collect::<Vec<_>>()));
            if let Some((id, _)) = targets.first() {
                log(&format!("sending a picture to be pinned: {}", send_pin(id, to_pin.take().unwrap())));
                log(&format!("to a computer that is none: {}", send_pin("00000000000000000000000000000000", b"\x89PNG".to_vec())));
            }
        }
        // (`SKYSHOT_SYNC_PINS_OFF_AT=s`: this computer stops showing pinned pictures after s
        // seconds; `SKYSHOT_SYNC_WATCH_PINS=1`: say each round whom a picture can be pinned on)
        if let Some(at) = crate::test_env("SKYSHOT_SYNC_PINS_OFF_AT").and_then(|v| v.parse::<u64>().ok()) {
            if t0.elapsed() >= Duration::from_secs(at) && TAKE_PINS.load(Ordering::SeqCst) {
                take_pins(false);
                log("pinned pictures switched off here");
            }
        }
        if crate::test_env("SKYSHOT_SYNC_WATCH_PINS").is_some() {
            log(&format!("can pin on: {:?}", pin_targets().iter().map(|t| &t.1).collect::<Vec<_>>()));
        }
        if role == "host" && lock().pairing.is_none() {
            if let Some(c) = codes.pop() {
                open_pairing_with(&c);
            }
        }
    }
    let v = view();
    let peers: Vec<String> = v.peers.iter().map(|p| format!("{}{}", p.name, if p.connected { " (connected)" } else { "" })).collect();
    log(&format!("{} at the end: in a group {}, computers: [{}]", v.name, v.in_group, peers.join(", ")));
    stop();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (the tests here share the state of sharing: one at a time)
    static ONE: Mutex<()> = Mutex::new(());

    fn one() -> std::sync::MutexGuard<'static, ()> {
        ONE.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A port that is free for both TCP and UDP and lies below the range the system hands out
    /// by itself (49152 and up): a port taken from that range and let go could be handed to
    /// another test running at the same time before this one took it again ("Port 51201 is in
    /// use by another program").
    fn fixed_free_port() -> u16 {
        let start = 20_000 + (std::process::id() % 5_000) as u16;
        (0..5_000u16)
            .map(|k| 20_000 + (start - 20_000 + k) % 10_000)
            .find(|&p| TcpListener::bind((Ipv4Addr::LOCALHOST, p)).is_ok() && UdpSocket::bind((Ipv4Addr::LOCALHOST, p)).is_ok())
            .expect("a free port between 20000 and 30000")
    }

    /// The two ends of a connection on this computer.
    fn pair() -> (TcpStream, TcpStream) {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let a = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (b, _) = l.accept().unwrap();
        (a, b)
    }

    #[test]
    fn ending_every_connection_does_not_wait_for_a_frame_being_written() {
        let _one = one();
        let (a, mut b) = pair();
        let link = Arc::new(Link { conn: Mutex::new(Conn { stream: a.try_clone().unwrap(), sealer: Sealer::new(&random()) }), end: a });
        let id: Id = random();
        lock().conns.insert(id, link.clone());
        // (a frame of 25 MB is being written to a slow computer: its writing side is held)
        let writing = link.conn.lock().unwrap();
        let (done, ended) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            drop_all();
            let _ = done.send(());
        });
        assert!(ended.recv_timeout(Duration::from_secs(5)).is_ok(), "leaving the group waited for the frame being written");
        assert!(!lock().conns.contains_key(&id));
        drop(writing);
        // (and the connection was ended: the other side hears it)
        b.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut buf = [0u8; 8];
        assert!(matches!(b.read(&mut buf), Ok(0)), "the connection was not ended");
    }

    #[test]
    fn a_last_word_is_read_though_the_other_side_had_more_to_say() {
        let (mut here, mut there) = pair();
        // (set while the connection is whole: macOS refuses it once both sides are shut)
        there.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        // (the other side says a good deal that is never read here, and is done)
        there.write_all(&vec![7u8; 32 * 1024]).unwrap();
        there.shutdown(Shutdown::Write).unwrap();
        // (the last word, then the end)
        let word = b"you were taken out of the group";
        write_frame(&mut here, word).unwrap();
        let t0 = Instant::now();
        part(&mut here);
        drop(here);
        assert!(t0.elapsed() < PART_FOR, "parting waited though the other side had closed");
        let mut got = Vec::new();
        there.read_to_end(&mut got).expect("the connection was reset before the word was read");
        assert_eq!(got, [&(word.len() as u32).to_be_bytes()[..], word].concat());
    }

    #[test]
    fn a_computer_taken_out_that_still_announces_itself_does_not_come_back() {
        let g = Group { id: random(), key: random() };
        let mut i = Inner { me: [0xff; 16], name: "Here".into(), port: 0, group: Some(g.clone()), pairing: None, peers: HashMap::new(), joinable: HashMap::new(), conns: HashMap::new(), note: String::new(), removed: Default::default() };
        let gone: Id = [1; 16];
        i.removed.insert(gone);
        let from = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9);
        // (it still holds the group's key until it hears it was taken out: a member's announcement)
        assert_eq!(heard_by(&mut i, &announce(&gone, 9, false, Some(&g)), from, 0), None);
        assert!(i.peers.is_empty(), "a computer taken out came back as a new one");
        assert!(!snapshot(&i).devices.contains_key(&hex(&gone)), "and would be written to sync.json");
        // (another member is met as before; this side waits for it to connect, as its id is lower)
        let other: Id = [2; 16];
        heard_by(&mut i, &announce(&other, 9, false, Some(&g)), from, 0);
        assert!(i.peers.contains_key(&other));
    }

    /// A run's threads sleep until something comes (nothing wakes them while nothing
    /// happens), and a stop wakes them to end at once: well within the time they used to look
    /// up by themselves (the listener every 150 ms, the announcer every 400 ms).
    #[test]
    fn a_stop_ends_the_sleeping_threads_at_once() {
        let _one = one();
        let loopback = TEST_LOOPBACK.swap(true, Ordering::SeqCst);
        let free = fixed_free_port();
        let port = std::mem::replace(&mut lock().port, free);
        assert!(start(), "{}", view().note);
        std::thread::sleep(Duration::from_millis(600));
        let t0 = Instant::now();
        stop();
        while HOLDING.load(Ordering::SeqCst) > 0 && t0.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(2));
        }
        let took = t0.elapsed();
        lock().port = port;
        TEST_LOOPBACK.store(loopback, Ordering::SeqCst);
        assert!(took < Duration::from_millis(120), "the threads ended {took:?} after the stop");
    }

    /// (by hand, on Windows) How often sharing wakes this process while nothing happens: its
    /// threads of a run that is announcing and listening, counted for 9 s. It was about 9 a
    /// second (the listener every 150 ms, the announcer every 400 ms); now its rounds alone, one
    /// announcement every 3 s. `cargo test --release sharing_at_rest -- --ignored --nocapture`
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn sharing_at_rest_wakes_only_for_its_rounds() {
        use crate::win::weigh;
        let _one = one();
        let loopback = TEST_LOOPBACK.swap(true, Ordering::SeqCst);
        let free = fixed_free_port();
        let port = std::mem::replace(&mut lock().port, free);
        let before: Vec<u32> = weigh::now().threads.iter().map(|t| t.id).collect();
        assert!(start(), "{}", view().note);
        std::thread::sleep(Duration::from_millis(500));
        let a = weigh::now();
        std::thread::sleep(Duration::from_secs(9));
        let b = weigh::now();
        stop();
        lock().port = port;
        TEST_LOOPBACK.store(loopback, Ordering::SeqCst);
        let ours: Vec<(u32, f64)> = weigh::wakes(&a, &b, 9.0).into_iter().filter(|(id, _)| !before.contains(id)).collect();
        let all: f64 = ours.iter().map(|w| w.1).sum();
        eprintln!("sharing's threads at rest: {ours:?}, {all:.2} wakes a second in all");
        assert!(all < 1.0, "{all:.2} wakes a second");
    }

    #[test]
    fn sharing_started_again_straight_after_a_stop_gets_its_port() {
        let _one = one();
        // (on this computer only, on a port of its own: see `test_ports` and `targets`)
        let loopback = TEST_LOOPBACK.swap(true, Ordering::SeqCst);
        let free = fixed_free_port();
        let port = std::mem::replace(&mut lock().port, free);
        assert!(start(), "{}", view().note);
        stop();
        let again = start();
        let note = view().note;
        stop();
        lock().port = port;
        TEST_LOOPBACK.store(loopback, Ordering::SeqCst);
        assert!(again, "started again at once: {note}");
    }
}
