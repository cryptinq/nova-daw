//! MIDI ports: found and opened in the background, plugged and unplugged at any time.
//!
//! Notes go straight from the thread of the port to the audio thread, with the time they
//! arrived. Notes to send wait in their own thread until they are due.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use midir::{MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use nova_core::midi::{ALL_NOTES_OFF, Message};
use nova_core::remote::{By, How};
use nova_core::sync::Sync;
use nova_engine::live::{LiveEvent, Out, OutEvent, Pulse, Source};

const CLIENT: &str = "Nova";
/// How often the list of ports is read again.
const SCAN: Duration = Duration::from_millis(1_000);
/// Precision of what is sent.
const TICK: Duration = Duration::from_millis(1);

/// What the user asked for.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Wanted {
    /// Inputs turned on or off; the others follow [`on_by_default`].
    pub inputs: BTreeMap<String, bool>,
    /// Outputs in use.
    pub outputs: BTreeSet<String>,
    /// Inputs that move controls, and outputs that are told where controls are.
    pub remote_in: BTreeSet<String>,
    pub remote_out: BTreeSet<String>,
    /// What is mapped to a control: tracks do not hear it.
    pub claimed: Vec<(By, How)>,
    /// Inputs that give a clock to follow, and outputs that follow the song.
    pub sync_in: BTreeSet<String>,
    pub sync_out: BTreeMap<String, SyncOut>,
}

/// How a port follows the song.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct SyncOut {
    /// For what knows no song position: it starts on a bar.
    pub pattern: bool,
    /// Tenths of a millisecond.
    pub delay: i32,
}

impl SyncOut {
    /// What the port is told. `place`: the last place given.
    fn say(self, p: Pulse, place: u16) -> Option<Sync> {
        Some(match p {
            Pulse::Clock => Sync::Clock,
            Pulse::Stop => Sync::Stop,
            Pulse::Bar if self.pattern => Sync::Start,
            Pulse::Place(at) if !self.pattern => Sync::Position(at),
            Pulse::Go if !self.pattern && place == 0 => Sync::Start,
            Pulse::Go if !self.pattern => Sync::Continue,
            _ => return None,
        })
    }

    fn due(self, at: Instant) -> Instant {
        let d = Duration::from_micros(u64::from(self.delay.unsigned_abs()) * 100);
        if self.delay < 0 { at.checked_sub(d).unwrap_or(at) } else { at + d }
    }
}

/// Called when a message is there for the interface.
pub type Wake = Arc<dyn Fn() + Send + std::marker::Sync>;

/// Messages for the interface.
#[derive(Default)]
struct Remote {
    wake: Option<Wake>,
    ports: BTreeSet<u16>,
    claimed: Vec<(By, How)>,
    heard: VecDeque<(u8, Message)>,
    /// Ports whose clock may be followed, the one that is, and what it said.
    sync: BTreeSet<u16>,
    leader: Option<(u16, Instant)>,
    clock: VecDeque<(Instant, Sync)>,
}

/// More than this many messages in a frame are too many to follow: the oldest are left out.
const MAX_HEARD: usize = 4_096;
/// After this long without a word, a clock is given up.
const SILENCE: Duration = Duration::from_secs(1);

impl Remote {
    /// One clock at a time: another port is heard once the first has been silent for a while.
    fn hear_sync(&mut self, port: u16, at: Instant, s: Sync) -> bool {
        let taken = self.leader.is_some_and(|(p, t)| p != port && at.saturating_duration_since(t) < SILENCE);
        if taken || !self.sync.contains(&port) {
            return false;
        }
        self.leader = Some((port, at));
        if self.clock.len() == MAX_HEARD {
            self.clock.pop_front();
        }
        self.clock.push_back((at, s));
        true
    }

    fn takes(&self, port: u16) -> bool {
        self.ports.contains(&port)
    }

    /// Keeps a message, and tells whether tracks hear it.
    fn hear(&mut self, port: u16, channel: u8, m: Message) -> bool {
        if !self.takes(port) {
            return true;
        }
        if self.heard.len() == MAX_HEARD {
            self.heard.pop_front();
        }
        self.heard.push_back((channel, m));
        !self.claimed.iter().any(|(by, how)| by.takes(*how, channel, m))
    }
}

/// The loopback port of Linux would hand back what is sent to it.
pub fn on_by_default(input: &str) -> bool {
    !input.starts_with("Midi Through")
}

impl Wanted {
    pub fn input_on(&self, name: &str) -> bool {
        self.inputs.get(name).copied().unwrap_or_else(|| on_by_default(name))
    }
}

#[derive(Debug, Clone, Default)]
struct State {
    wanted: Wanted,
    inputs: Vec<String>,
    outputs: Vec<String>,
    /// Every name seen, by number. Numbers never change.
    names: Arc<[String]>,
}

impl State {
    /// Ports that follow the song.
    fn followers(&self) -> Vec<(u16, SyncOut)> {
        let number = |name: &str| self.names.iter().position(|n| n == name).map(|i| i as u16);
        self.wanted.sync_out.iter().filter_map(|(n, how)| Some((number(n)?, *how))).collect()
    }

    fn number(&mut self, name: &str) -> u16 {
        if let Some(i) = self.names.iter().position(|n| n == name) {
            return i as u16;
        }
        self.names = self.names.iter().cloned().chain([name.to_owned()]).collect();
        (self.names.len() - 1) as u16
    }
}

type Live = Mutex<Option<rtrb::Producer<LiveEvent>>>;

#[derive(Default)]
struct Shared {
    state: Arc<Mutex<State>>,
    live: Arc<Live>,
    remote: Arc<Mutex<Remote>>,
    /// What the engine sends. `true`: from another engine than before.
    sent: Mutex<(Option<rtrb::Consumer<OutEvent>>, bool)>,
    open: Mutex<HashMap<u16, MidiOutputConnection>>,
    quit: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The MIDI ports of the computer.
pub struct MidiPorts {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

impl std::fmt::Debug for MidiPorts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MidiPorts").field("state", &*lock(&self.shared.state)).finish_non_exhaustive()
    }
}

impl Default for MidiPorts {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for MidiPorts {
    fn drop(&mut self) {
        self.shared.quit.store(true, Release);
        for t in self.threads.drain(..) {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

impl MidiPorts {
    pub fn new() -> MidiPorts {
        let shared = Arc::new(Shared::default());
        let start = |name: &str, run: fn(&Shared)| {
            let shared = shared.clone();
            std::thread::Builder::new().name(name.into()).spawn(move || run(&shared)).ok()
        };
        let threads = [start("midi-ports", watch), start("midi-out", send)].into_iter().flatten().collect();
        MidiPorts { shared, threads }
    }

    /// Connects the ports to an engine, in place of the one before.
    pub fn attach(&self, live: rtrb::Producer<LiveEvent>, sent: rtrb::Consumer<OutEvent>) {
        *lock(&self.shared.live) = Some(live);
        *lock(&self.shared.sent) = (Some(sent), true);
    }

    /// Plays a note that does not come from a port.
    pub fn play(&self, e: LiveEvent) -> bool {
        give(&self.shared.live, e)
    }

    pub fn inputs(&self) -> Vec<String> {
        lock(&self.shared.state).inputs.clone()
    }

    pub fn outputs(&self) -> Vec<String> {
        lock(&self.shared.state).outputs.clone()
    }

    /// Names by number, as the render plan needs them.
    pub fn names(&self) -> Arc<[String]> {
        lock(&self.shared.state).names.clone()
    }

    pub fn set_wanted(&self, wanted: &Wanted) {
        let mut st = lock(&self.shared.state);
        if st.wanted != *wanted {
            st.wanted = wanted.clone();
            let sync = wanted.sync_out.keys().chain(&wanted.sync_in);
            for name in wanted.outputs.iter().chain(&wanted.remote_out).chain(&wanted.remote_in).chain(sync) {
                st.number(name);
            }
            let mut remote = lock(&self.shared.remote);
            remote.ports = wanted.remote_in.iter().map(|n| st.number(n)).collect();
            remote.claimed = wanted.claimed.clone();
            remote.sync = wanted.sync_in.iter().map(|n| st.number(n)).collect();
            drop(remote);
            drop(st);
            self.threads.iter().for_each(|t| t.thread().unpark());
        }
    }
}

impl MidiPorts {
    pub fn wake_with(&self, wake: Wake) {
        lock(&self.shared.remote).wake = Some(wake);
    }

    /// What was received for controls since the last call.
    pub fn remote(&self) -> Vec<(u8, Message)> {
        lock(&self.shared.remote).heard.drain(..).collect()
    }

    /// What the clock that is followed said since the last call.
    pub fn sync(&self) -> Vec<(Instant, Sync)> {
        lock(&self.shared.remote).clock.drain(..).collect()
    }

    /// Tells the controllers where a control is.
    pub fn feedback(&self, channel: u8, m: Message) {
        let numbers: Vec<u16> = {
            let mut st = lock(&self.shared.state);
            let names = st.wanted.remote_out.clone();
            names.iter().map(|n| st.number(n)).collect()
        };
        let mut open = lock(&self.shared.open);
        for n in numbers {
            if let Some(c) = open.get_mut(&n) {
                let (bytes, len) = m.bytes(channel);
                let _ = c.send(&bytes[..len]);
            }
        }
    }
}

fn give(live: &Live, e: LiveEvent) -> bool {
    lock(live).as_mut().is_some_and(|p| p.push(e).is_ok())
}

/// ALSA ends names with an address that changes each time: "Keys:Keys MIDI 1 24:0".
fn stable_name(raw: &str) -> &str {
    let Some((name, end)) = raw.rsplit_once(' ') else { return raw };
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    match end.split_once(':') {
        Some((a, b)) if number(a) && number(b) => name,
        _ => raw,
    }
}

/// Names of a list of ports, told apart when two are the same; Nova's own are left out.
fn names<P>(ports: Vec<P>, name: impl Fn(&P) -> Option<String>) -> Vec<(String, P)> {
    let mut out: Vec<(String, P)> = Vec::new();
    for p in ports {
        let Some(raw) = name(&p) else { continue };
        let base = stable_name(&raw);
        if base.starts_with(&format!("{CLIENT}:")) || base == CLIENT {
            continue;
        }
        let same = |n: &str| out.iter().any(|(o, _)| o == n);
        let mut name = base.to_owned();
        let mut k = 2;
        while same(&name) {
            name = format!("{base} ({k})");
            k += 1;
        }
        out.push((name, p));
    }
    out
}

/// Follows the ports that come and go, and opens those that are wanted.
fn watch(shared: &Shared) {
    let mut inputs: HashMap<String, (u16, MidiInputConnection<()>)> = HashMap::new();
    while !shared.quit.load(Acquire) {
        scan_inputs(shared, &mut inputs);
        scan_outputs(shared);
        std::thread::park_timeout(SCAN);
    }
}

fn scan_inputs(shared: &Shared, open: &mut HashMap<String, (u16, MidiInputConnection<()>)>) {
    let Ok(client) = MidiInput::new(CLIENT) else { return };
    let found = names(client.ports(), |p| client.port_name(p).ok());
    let wanted = {
        let mut st = lock(&shared.state);
        st.inputs = found.iter().map(|f| f.0.clone()).collect();
        st.wanted.clone()
    };
    let used = |name: &str| wanted.input_on(name) || wanted.remote_in.contains(name) || wanted.sync_in.contains(name);
    let keep = |name: &str| used(name) && found.iter().any(|f| f.0 == name);
    let gone: Vec<String> = open.keys().filter(|n| !keep(n)).cloned().collect();
    for name in gone {
        let Some((port, connection)) = open.remove(&name) else { continue };
        connection.close();
        // Whatever it held ends.
        for channel in 0..16 {
            let message = Message::Control { controller: ALL_NOTES_OFF, value: 0 };
            give(&shared.live, LiveEvent { from: Source::Port(port), at: None, channel, message });
        }
    }
    for (name, port) in found {
        if open.contains_key(&name) || !used(&name) {
            continue;
        }
        let Ok(client) = MidiInput::new(CLIENT) else { continue };
        let number = lock(&shared.state).number(&name);
        let (live, remote, state) = (shared.live.clone(), shared.remote.clone(), shared.state.clone());
        let own = name.clone();
        let received = move |_: u64, bytes: &[u8], _: &mut ()| {
            let now = Instant::now();
            if let Some(s) = Sync::parse(bytes) {
                let mut r = lock(&remote);
                let news = r.hear_sync(number, now, s) && s != Sync::Clock;
                let wake = r.wake.clone().filter(|_| news);
                drop(r);
                return wake.into_iter().for_each(|w| w());
            }
            let at = Some(now);
            if let Some((channel, message)) = Message::parse(bytes) {
                let (heard, wake) = {
                    let mut r = lock(&remote);
                    let heard = r.hear(number, channel, message);
                    (heard, r.wake.clone().filter(|_| r.takes(number)))
                };
                if let Some(wake) = wake {
                    wake();
                }
                // A port may be there for controls only.
                if heard && lock(&state).wanted.input_on(&own) {
                    give(&live, LiveEvent { from: Source::Port(number), at, channel, message });
                }
            }
        };
        if let Ok(c) = client.connect(&port, "in", received, ()) {
            open.insert(name, (number, c));
        }
    }
}

fn scan_outputs(shared: &Shared) {
    let Ok(client) = MidiOutput::new(CLIENT) else { return };
    let found = names(client.ports(), |p| client.port_name(p).ok());
    let mut wanted = Vec::new();
    {
        let mut st = lock(&shared.state);
        st.outputs = found.iter().map(|f| f.0.clone()).collect();
        for (name, port) in found {
            let w = &st.wanted;
            if w.outputs.contains(&name) || w.remote_out.contains(&name) || w.sync_out.contains_key(&name) {
                wanted.push((st.number(&name), port));
            }
        }
    }
    let mut open = lock(&shared.open);
    open.retain(|n, _| wanted.iter().any(|w| w.0 == *n));
    for (number, port) in wanted {
        if let std::collections::hash_map::Entry::Vacant(v) = open.entry(number)
            && let Ok(client) = MidiOutput::new(CLIENT)
            && let Ok(c) = client.connect(&port, "out")
        {
            v.insert(c);
        }
    }
}

/// Sends each message when it is due.
fn send(shared: &Shared) {
    // By time, the earliest last: port, bytes and how many.
    let mut waiting: Vec<(Instant, u16, [u8; 3], usize)> = Vec::new();
    // Last place of the song that was given.
    let mut place = 0;
    let silence = || {
        for c in lock(&shared.open).values_mut() {
            for channel in 0..16 {
                let (bytes, n) = Message::Control { controller: ALL_NOTES_OFF, value: 0 }.bytes(channel);
                let _ = c.send(&bytes[..n]);
            }
        }
    };
    while !shared.quit.load(Acquire) {
        {
            let mut sent = lock(&shared.sent);
            if std::mem::take(&mut sent.1) {
                waiting.clear();
                silence();
            }
            while let Some(e) = sent.0.as_mut().and_then(|c| c.pop().ok()) {
                let mut wait = |at: Instant, port: u16, (bytes, n): ([u8; 3], usize)| {
                    // After those due at the same time.
                    let k = waiting.partition_point(|w| w.0 > at);
                    waiting.insert(k, (at, port, bytes, n));
                };
                match e.what {
                    Out::Message { port, channel, message } => wait(e.at, port, message.bytes(channel)),
                    Out::Pulse(p) => {
                        if let Pulse::Place(at) = p {
                            place = at;
                        }
                        for (port, how) in lock(&shared.state).followers() {
                            if let Some(s) = how.say(p, place) {
                                wait(how.due(e.at), port, s.bytes());
                            }
                        }
                    }
                }
            }
        }
        let now = Instant::now();
        let idle = {
            let mut open = lock(&shared.open);
            while let Some((_, port, bytes, n)) = waiting.pop_if(|e| e.0 <= now) {
                if let Some(c) = open.get_mut(&port) {
                    let _ = c.send(&bytes[..n]);
                }
            }
            open.is_empty()
        };
        std::thread::park_timeout(if idle { 50 * TICK } else { TICK });
    }
    silence();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_not_part_of_names() {
        assert_eq!(stable_name("Keys:Keys MIDI 1 24:0"), "Keys:Keys MIDI 1");
        assert_eq!(stable_name("Ratio 4:x"), "Ratio 4:x");
        assert_eq!(stable_name("Launchkey"), "Launchkey");
        let list = vec!["A 20:0", "A 24:0", "Nova:in 128:0", "B"];
        let found: Vec<String> = names(list, |p| Some((*p).to_owned())).into_iter().map(|n| n.0).collect();
        assert_eq!(found, ["A", "A (2)", "B"]);
    }

    #[test]
    fn mapped_messages_are_for_the_controls_only() {
        let mut r =
            Remote { ports: [1].into(), claimed: vec![(By::Control(0, 7), How::Absolute)], ..Default::default() };
        let volume = Message::Control { controller: 7, value: 3 };
        let other = Message::Control { controller: 8, value: 3 };
        assert_eq!((r.hear(1, 0, volume), r.hear(1, 0, other), r.hear(2, 0, volume)), (false, true, true));
        assert_eq!(r.heard, [(0, volume), (0, other)]);
    }

    /// Through the loopback of ALSA, where there is one.
    #[test]
    fn what_is_sent_comes_back_on_time() {
        let ports = MidiPorts::new();
        let wait = |what: &dyn Fn() -> bool| {
            (0..300).any(|_| {
                let done = what();
                if !done {
                    std::thread::sleep(10 * TICK);
                }
                done
            })
        };
        let through = |list: Vec<String>| list.into_iter().find(|n| !on_by_default(n));
        wait(&|| through(ports.outputs()).is_some());
        let Some(name) = through(ports.outputs()) else {
            eprintln!("no loopback port here: not tested");
            return;
        };
        let (live, mut heard) = rtrb::RingBuffer::new(64);
        let (mut give, sent) = rtrb::RingBuffer::new(64);
        ports.attach(live, sent);
        let wanted =
            Wanted { inputs: [(name.clone(), true)].into(), outputs: [name.clone()].into(), ..Default::default() };
        ports.set_wanted(&wanted);
        let number = ports.names().iter().position(|n| *n == name).unwrap() as u16;
        assert!(wait(&|| lock(&ports.shared.open).contains_key(&number)));
        std::thread::sleep(100 * TICK);
        // The ports are silenced when an engine is attached: that may come back too.
        while heard.pop().is_ok() {}
        // Given late first: sent in order of time.
        let start = Instant::now();
        let on = Message::On { key: 60, velocity: 99 };
        let off = Message::Off { key: 60, velocity: 3 };
        for (ms, message) in [(80, off), (40, on)] {
            let what = Out::Message { port: number, channel: 2, message };
            give.push(OutEvent { at: start + ms * TICK, what }).unwrap();
        }
        std::thread::sleep(200 * TICK);
        let got: Vec<LiveEvent> = std::iter::from_fn(|| heard.pop().ok()).collect();
        assert_eq!(got.iter().map(|e| (e.channel, e.message)).collect::<Vec<_>>(), [(2, on), (2, off)]);
        for (e, ms) in got.iter().zip([40.0, 80.0]) {
            let at = (e.at.unwrap() - start).as_secs_f64() * 1e3;
            assert!((ms - 0.1..ms + 15.0).contains(&at), "{at} ms instead of {ms}");
        }

        // For controls: the window is woken, and the tracks hear only what is not mapped.
        let woken = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let count = woken.clone();
        ports.wake_with(Arc::new(move || {
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }));
        let both: BTreeSet<String> = [name.clone()].into();
        let claimed = vec![(By::Control(2, 7), How::Absolute)];
        ports.set_wanted(&Wanted { remote_in: both.clone(), remote_out: both, claimed, ..wanted });
        let [mapped, other] = [7, 8].map(|controller| Message::Control { controller, value: 5 });
        ports.feedback(2, mapped);
        ports.feedback(2, other);
        assert!(wait(&|| woken.load(std::sync::atomic::Ordering::Relaxed) == 2));
        std::thread::sleep(50 * TICK);
        assert_eq!(ports.remote(), [(2, mapped), (2, other)]);
        let got: Vec<Message> = std::iter::from_fn(|| heard.pop().ok()).map(|e| e.message).collect();
        assert_eq!(got, [other]);

        // The clock, 5 ms late.
        let sync_out = [(name.clone(), SyncOut { pattern: false, delay: 50 })].into();
        ports.set_wanted(&Wanted { sync_in: [name.clone()].into(), sync_out, ..Default::default() });
        std::thread::sleep(20 * TICK);
        let start = Instant::now();
        let song = [Pulse::Place(300), Pulse::Go, Pulse::Bar, Pulse::Clock, Pulse::Clock, Pulse::Stop];
        for (k, p) in song.into_iter().enumerate() {
            give.push(OutEvent { at: start + (10 + 20 * k as u32) * TICK, what: Out::Pulse(p) }).unwrap();
        }
        std::thread::sleep(200 * TICK);
        let got = ports.sync();
        let said: Vec<Sync> = got.iter().map(|x| x.1).collect();
        assert_eq!(said, [Sync::Position(300), Sync::Continue, Sync::Clock, Sync::Clock, Sync::Stop]);
        let ms = (got[2].0 - start).as_secs_f64() * 1e3;
        assert!((75.0..90.0).contains(&ms), "{ms}");
    }
}
