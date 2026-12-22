//! The MIDI effects of Nova: notes in, notes out. Nothing here allocates once built.

use std::ops::Range;

use nova_core::midi::{Message, SUSTAIN};
use nova_core::native::notes::{self, current, curved, mapped, moved, shifts};
use nova_core::native::{Model, QUARTERS};
use nova_core::scale::Scale;
use nova_dsp::effect::STEP;

use crate::graph::{Block, Processor};
use crate::live::{MidiEvent, insert};

/// Notes an effect may hold or keep for later. Past that, notes are left out, never their ends.
const ROOM: usize = 512;

/// A key and the channel it is on.
type Key = (u8, u8);

/// What an effect knows of the moment.
#[derive(Debug, Clone, Copy)]
struct Now {
    /// Samples since the effect was made, at the start of the block.
    clock: i64,
    rate: f64,
    playing: bool,
    /// Quarter notes at the start of the block, and by sample.
    position: f64,
    pace: f64,
    /// Scale of the clip that plays, or of the set.
    scale: Scale,
}

impl Now {
    /// Samples in one of the synchronized lengths.
    fn division(&self, v: f64) -> f64 {
        QUARTERS[v as usize] / self.pace
    }

    fn ms(&self, v: f64) -> f64 {
        v / 1_000.0 * self.rate
    }
}

trait NoteEffect: Send + Sync + std::fmt::Debug {
    /// Takes an event. The controls are in their own units.
    fn take(&mut self, e: MidiEvent, v: &[f64], now: &Now, out: &mut Vec<MidiEvent>);
    /// Time goes by; `range` is in the block.
    fn pass(&mut self, _range: Range<usize>, _v: &[f64], _now: &Now, _out: &mut Vec<MidiEvent>) {}
    /// It was off: everything it knew has ended.
    fn forget(&mut self);
}

/// Allocates.
pub fn build(m: Model, plain: Vec<f64>, specs: &'static [nova_core::native::Spec]) -> Box<dyn Processor> {
    let effect: Box<dyn NoteEffect> = match m {
        Model::Arpeggiator => Box::new(Arpeggiator::new()),
        Model::Chord => Box::new(Chord { later: Later::new(), dice: Dice(1), voices: Vec::with_capacity(ROOM) }),
        Model::NoteLength => Box::new(NoteLength::new()),
        Model::Random => Box::new(Mapper { pairs: Pairs::new(), kind: Map::Random { dice: Dice(1), turn: 0 } }),
        Model::Scale => Box::new(Mapper { pairs: Pairs::new(), kind: Map::Scale }),
        Model::Velocity => Box::new(Velocity { dice: Dice(1) }),
        _ => Box::new(Mapper { pairs: Pairs::new(), kind: Map::Pitch }),
    };
    Box::new(Runner { effect, specs, plain, clock: 0, down: 0 })
}

#[derive(Debug)]
struct Runner {
    effect: Box<dyn NoteEffect>,
    specs: &'static [nova_core::native::Spec],
    plain: Vec<f64>,
    clock: i64,
    /// Keys that are down, for the eye.
    down: u128,
}

impl Processor for Runner {
    fn process(&mut self, [l, _]: [&mut [f32]; 2], block: Block<'_>) {
        let n = l.len();
        let t = block.transport;
        let now = Now {
            clock: self.clock,
            rate: t.rate,
            playing: t.playing,
            position: t.position,
            pace: t.bpm / 60.0 / t.rate,
            scale: block.scale,
        };
        if block.fresh {
            self.effect.forget();
            self.down = 0;
        }
        for e in block.events {
            match e.message {
                Message::On { key, .. } => self.down |= 1 << (key & 127),
                Message::Off { key, .. } => self.down &= !(1 << (key & 127)),
                _ => {}
            }
        }
        block.meter.hold(self.down);
        for (k, v) in block.values.iter().enumerate().take(self.plain.len()) {
            if !block.moving.iter().any(|p| p.0 as usize == k) {
                self.plain[k] = self.specs[k].plain(*v);
            }
        }
        let mut events = block.events.iter().peekable();
        for from in (0..n).step_by(STEP) {
            let end = (from + STEP).min(n);
            for p in block.params.iter().filter(|p| (from..end).contains(&p.offset)) {
                if let Some(v) = self.plain.get_mut(p.id as usize) {
                    *v = self.specs[p.id as usize].plain(p.value);
                }
            }
            let mut at = from;
            while let Some(e) = events.next_if(|e| e.offset < end) {
                if e.offset > at {
                    self.effect.pass(at..e.offset, &self.plain, &now, block.out);
                    at = e.offset;
                }
                self.effect.take(*e, &self.plain, &now, block.out);
            }
            self.effect.pass(at..end, &self.plain, &now, block.out);
        }
        self.clock += n as i64;
    }
}

/// Draws the same numbers at each rendering.
#[derive(Debug)]
struct Dice(u64);

impl Dice {
    /// From 0 to 1, without 1.
    fn roll(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn below(&mut self, n: usize) -> usize {
        ((self.roll() * n as f64) as usize).min(n.saturating_sub(1))
    }

    fn percent(&mut self, chance: f64) -> bool {
        self.roll() * 100.0 < chance
    }
}

fn event(offset: usize, (channel, key): Key, velocity: Option<u8>) -> MidiEvent {
    let message = match velocity {
        Some(velocity) => Message::On { key, velocity },
        None => Message::Off { key, velocity: 64 },
    };
    MidiEvent { offset, channel, message }
}

fn velocity(x: f64) -> u8 {
    x.round().clamp(1.0, 127.0) as u8
}

fn key(x: i32) -> Option<u8> {
    u8::try_from(x).ok().filter(|k| *k < 128)
}

// ---- One note for one ----

/// What each key held became.
#[derive(Debug)]
struct Pairs(Vec<(Key, u8)>);

impl Pairs {
    fn new() -> Pairs {
        Pairs(Vec::with_capacity(ROOM))
    }

    fn put(&mut self, from: Key, to: u8) -> bool {
        let room = self.0.len() < self.0.capacity();
        if room {
            self.0.push((from, to));
        }
        room
    }

    fn end(&mut self, from: Key) -> Option<u8> {
        let i = self.0.iter().position(|p| p.0 == from)?;
        Some(self.0.remove(i).1)
    }
}

#[derive(Debug)]
enum Map {
    Pitch,
    Random { dice: Dice, turn: usize },
    Scale,
}

#[derive(Debug)]
struct Mapper {
    pairs: Pairs,
    kind: Map,
}

impl Map {
    fn to(&mut self, k: i32, v: &[f64], now: &Now) -> Option<i32> {
        match self {
            Map::Pitch => {
                use notes::pitch::*;
                let k = moved(k, v[PITCH] as i32, current(v[USE_SCALE], now.scale));
                let (low, high) = (v[LOWEST] as i32, v[LOWEST] as i32 + v[RANGE] as i32);
                match v[MODE] as usize {
                    0 => (low..=high).contains(&k).then_some(k),
                    1 if k < low => Some(k + (low - k + 11) / 12 * 12).filter(|k| *k <= high),
                    1 if k > high => Some(k - (k - high + 11) / 12 * 12).filter(|k| *k >= low),
                    1 => Some(k),
                    _ => Some(k.clamp(low, high)),
                }
            }
            Map::Random { dice, turn } => {
                use notes::random::*;
                if !dice.percent(v[CHANCE]) {
                    return Some(k);
                }
                let n = v[CHOICES] as usize;
                let bi = v[SIGN] as usize == 2;
                let mut by = if v[MODE] < 0.5 {
                    dice.below(n) as i32 + 1
                } else {
                    // Up through the choices, then down through them the other way.
                    let len = if bi { 2 * n - 1 } else { n };
                    let i = *turn % len;
                    *turn = (i + 1) % len;
                    if i < n { i as i32 } else { n as i32 - 1 - i as i32 }
                };
                if v[SIGN] as usize == 1 || bi && v[MODE] < 0.5 && dice.percent(50.0) {
                    by = -by;
                }
                Some(moved(k, by * v[INTERVAL] as i32, current(v[USE_SCALE], now.scale)))
            }
            Map::Scale => mapped(v, now.scale, k),
        }
    }
}

impl NoteEffect for Mapper {
    fn take(&mut self, e: MidiEvent, v: &[f64], now: &Now, out: &mut Vec<MidiEvent>) {
        let ch = e.channel;
        let message = match e.message {
            Message::On { key: k, velocity } => {
                let Some(to) = self.kind.to(i32::from(k), v, now).and_then(key) else { return };
                if !self.pairs.put((ch, k), to) {
                    return;
                }
                Message::On { key: to, velocity }
            }
            Message::Off { key, velocity } => match self.pairs.end((ch, key)) {
                Some(key) => Message::Off { key, velocity },
                None => return,
            },
            Message::KeyPressure { key, value } => match self.pairs.0.iter().find(|p| p.0 == (ch, key)) {
                Some(p) => Message::KeyPressure { key: p.1, value },
                None => return,
            },
            m => m,
        };
        insert(out, MidiEvent { message, ..e });
    }

    fn forget(&mut self) {
        self.pairs.0.clear();
    }
}

#[derive(Debug)]
struct Velocity {
    dice: Dice,
}

impl NoteEffect for Velocity {
    fn take(&mut self, mut e: MidiEvent, v: &[f64], _: &Now, out: &mut Vec<MidiEvent>) {
        use notes::velocity::*;
        let operation = v[OPERATION] as usize;
        let mut turn = |x: u8| {
            let y = curved(v, f64::from(x))? + v[RANDOM] * (2.0 * self.dice.roll() - 1.0);
            let (a, b) = (v[OUT_LOW].min(v[OUT_HI]), v[OUT_LOW].max(v[OUT_HI]));
            Some(y.clamp(a, b))
        };
        match &mut e.message {
            Message::On { velocity: x, .. } if operation != 1 => match turn(*x) {
                Some(y) => *x = velocity(y),
                // Its end is dropped too: it never started.
                None => return,
            },
            Message::Off { velocity: x, .. } if operation != 0 => {
                // The end of a note always passes.
                *x = turn(*x).map_or(*x, |y| y.round() as u8);
            }
            _ => {}
        }
        insert(out, e);
    }

    fn forget(&mut self) {}
}

// ---- Notes for later ----

/// Events to come, by time.
#[derive(Debug)]
struct Later(Vec<(i64, MidiEvent)>);

impl Later {
    fn new() -> Later {
        Later(Vec::with_capacity(ROOM))
    }

    /// Room for a note and its end, those already there keeping theirs.
    fn room(&self) -> bool {
        self.0.len() < self.0.capacity() / 2
    }

    fn put(&mut self, at: i64, e: MidiEvent) {
        if self.0.len() < self.0.capacity() {
            let i = self.0.partition_point(|x| x.0 <= at);
            self.0.insert(i, (at, e));
        }
    }

    /// Gives what is due before `end`, an offset in the block.
    fn give(&mut self, end: usize, now: &Now, out: &mut Vec<MidiEvent>) {
        let n = self.0.partition_point(|x| x.0 < now.clock + end as i64);
        for (at, e) in self.0.drain(..n) {
            insert(out, MidiEvent { offset: (at - now.clock).max(0) as usize, ..e });
        }
    }

    /// Ends a note now rather than later, when it sounds.
    fn cut(&mut self, k: Key, offset: usize, out: &mut Vec<MidiEvent>) {
        let is = |e: &MidiEvent| e.channel == k.0 && matches!(e.message, Message::Off { key, .. } if key == k.1);
        if let Some(i) = self.0.iter().position(|x| is(&x.1)) {
            self.0.remove(i);
            insert(out, event(offset, k, None));
        }
    }
}

/// A note of a chord that is held.
#[derive(Debug, Clone, Copy)]
struct Voice {
    from: Key,
    to: u8,
    late: i64,
}

#[derive(Debug)]
struct Chord {
    later: Later,
    dice: Dice,
    voices: Vec<Voice>,
}

impl NoteEffect for Chord {
    fn take(&mut self, e: MidiEvent, v: &[f64], now: &Now, out: &mut Vec<MidiEvent>) {
        use notes::chord::*;
        let Chord { later, dice, voices } = self;
        // What is due by now comes before.
        later.give(e.offset + 1, now, out);
        let at = now.clock + e.offset as i64;
        match e.message {
            Message::On { key: k, velocity: given } => {
                let scale = current(v[USE_SCALE], now.scale);
                let mut all = [(i32::from(k), 1.0); 7];
                let mut n = 1;
                for (i, s) in shifts(v).into_iter().enumerate() {
                    if let Some(s) = s
                        && dice.percent(v[CHANCE_1 + i])
                    {
                        all[n] = (moved(i32::from(k), s, scale), v[VEL_1 + i] / 100.0);
                        n += 1;
                    }
                }
                let last = (n - 1).max(1) as f64;
                for (i, (to, level)) in all[..n].iter().enumerate() {
                    let place = if v[STRUM] < 0.0 { n - 1 - i } else { i } as f64 / last;
                    // Tension: large steps first, then small ones, or the other way.
                    let when = place.powf((-v[TENSION] / 50.0).exp2());
                    let late = (now.ms(v[STRUM].abs()) * last * when).round() as i64;
                    let c = v[CRESCENDO] / 100.0;
                    let swell = if v[STRUM] == 0.0 || n == 1 {
                        1.0
                    } else if c > 0.0 {
                        1.0 - c * (1.0 - place)
                    } else {
                        1.0 + c * place
                    };
                    let Some(to) = key(*to) else { continue };
                    let x = velocity(f64::from(given) * level * swell);
                    if voices.len() < voices.capacity() && later.room() {
                        voices.push(Voice { from: (e.channel, k), to, late });
                        let on = event(e.offset, (e.channel, to), Some(x));
                        if late == 0 { insert(out, on) } else { later.put(at + late, on) }
                    }
                }
            }
            Message::Off { key: k, velocity } => {
                // The first note pressed on this key, with all it made: as many as follow each
                // other from its original.
                let from = (e.channel, k);
                let Some(first) = voices.iter().position(|v| v.from == from) else { return };
                let mut i = first;
                let mut more = false;
                while i < voices.len() && voices[i].from == from && !(more && voices[i].to == k) {
                    more = true;
                    let v = voices.remove(i);
                    let end = MidiEvent { message: Message::Off { key: v.to, velocity }, ..e };
                    if v.late == 0 {
                        insert(out, end)
                    } else {
                        later.put(at + v.late, end)
                    }
                    i = first;
                }
            }
            Message::KeyPressure { key: k, value } => {
                for v in voices.iter().filter(|v| v.from == (e.channel, k)) {
                    insert(out, MidiEvent { message: Message::KeyPressure { key: v.to, value }, ..e });
                }
            }
            _ => insert(out, e),
        }
    }

    fn pass(&mut self, range: Range<usize>, _: &[f64], now: &Now, out: &mut Vec<MidiEvent>) {
        self.later.give(range.end, now, out);
    }

    fn forget(&mut self) {
        self.later.0.clear();
        self.voices.clear();
    }
}

/// A key that is down, or whose note goes on.
#[derive(Debug, Clone, Copy)]
struct Press {
    key: Key,
    velocity: u8,
    at: i64,
    down: bool,
}

#[derive(Debug)]
struct NoteLength {
    later: Later,
    pressed: Vec<Press>,
    /// Notes that last until others come.
    latched: Vec<Key>,
    /// Notes let go of since the last time that all were.
    waiting: Vec<(Key, u8)>,
    pedal: bool,
}

impl NoteLength {
    fn new() -> NoteLength {
        NoteLength {
            later: Later::new(),
            pressed: Vec::with_capacity(ROOM),
            latched: Vec::with_capacity(ROOM),
            waiting: Vec::with_capacity(ROOM),
            pedal: false,
        }
    }

    fn sound(&mut self, k: Key, x: f64, len: Option<f64>, offset: usize, now: &Now, out: &mut Vec<MidiEvent>) {
        if x < 0.5 {
            return;
        }
        self.later.cut(k, offset, out);
        if let Some(i) = self.latched.iter().position(|l| *l == k) {
            self.latched.remove(i);
            insert(out, event(offset, k, None));
        }
        match len {
            Some(len) if self.later.0.len() < ROOM => {
                insert(out, event(offset, k, Some(velocity(x))));
                self.later.put(now.clock + offset as i64 + (len as i64).max(1), event(0, k, None));
            }
            None if self.latched.len() < ROOM => {
                insert(out, event(offset, k, Some(velocity(x))));
                self.latched.push(k);
            }
            _ => {}
        }
    }

    /// Ends what was latched, except the keys that are still down.
    fn unlatch(&mut self, offset: usize, out: &mut Vec<MidiEvent>) {
        let pressed = &self.pressed;
        self.latched.retain(|k| {
            let down = pressed.iter().any(|p| p.key == *k && p.down);
            if !down {
                insert(out, event(offset, *k, None));
            }
            down
        });
    }

    /// All keys are up: what was let go of sounds.
    fn all_up(&mut self, offset: usize, now: &Now, out: &mut Vec<MidiEvent>) {
        if self.pedal || self.pressed.iter().any(|p| p.down) || self.waiting.is_empty() {
            return;
        }
        self.unlatch(offset, out);
        while let Some((k, x)) = self.waiting.pop() {
            self.sound(k, f64::from(x), None, offset, now, out);
        }
    }
}

impl NoteEffect for NoteLength {
    fn take(&mut self, e: MidiEvent, v: &[f64], now: &Now, out: &mut Vec<MidiEvent>) {
        use notes::note_length::*;
        self.later.give(e.offset + 1, now, out);
        let (at, after) = (now.clock + e.offset as i64, v[TRIGGER] > 0.5);
        let latch = v[LATCH] > 0.5;
        let base = if v[SYNC] > 0.5 { now.division(v[DIVISION]) } else { now.ms(v[LENGTH]) };
        let len = base * v[GATE] / 100.0;
        if !latch && !self.latched.is_empty() {
            self.unlatch(e.offset, out);
        }
        match e.message {
            Message::On { key, velocity } => {
                let k = (e.channel, key);
                if !after {
                    if latch {
                        self.unlatch(e.offset, out);
                    }
                    self.sound(k, f64::from(velocity), (!latch).then_some(len), e.offset, now, out);
                }
                if self.pressed.len() < self.pressed.capacity() {
                    self.pressed.push(Press { key: k, velocity, at, down: true });
                }
            }
            Message::Off { key, velocity: release } => {
                let k = (e.channel, key);
                let Some(i) = self.pressed.iter().position(|p| p.key == k) else { return };
                let p = self.pressed.remove(i);
                if !after {
                    return;
                }
                if latch {
                    if self.waiting.len() < self.waiting.capacity() {
                        self.waiting.push((k, p.velocity));
                    }
                    self.all_up(e.offset, now, out);
                    return;
                }
                let decayed = f64::from(p.velocity) * (1.0 - (at - p.at) as f64 / now.ms(v[DECAY])).max(0.0);
                let share = v[RELEASE] / 100.0;
                let x = decayed + (f64::from(release) - decayed) * share;
                let len = len * ((60.0 - f64::from(key)) / 12.0 * v[KEY_SCALE] / 100.0).exp2();
                self.sound(k, x, Some(len), e.offset, now, out);
            }
            Message::KeyPressure { .. } => {}
            Message::Control { controller: SUSTAIN, value } if after && latch => {
                self.pedal = value >= 64;
                self.all_up(e.offset, now, out);
            }
            _ => insert(out, e),
        }
    }

    fn pass(&mut self, range: Range<usize>, _: &[f64], now: &Now, out: &mut Vec<MidiEvent>) {
        self.later.give(range.end, now, out);
    }

    fn forget(&mut self) {
        self.later.0.clear();
        self.pressed.clear();
        self.latched.clear();
        self.waiting.clear();
        self.pedal = false;
    }
}

// ---- Arpeggiator ----

/// Most notes it goes through.
const MOST: usize = 64;

#[derive(Debug)]
struct Arpeggiator {
    /// In the order they were played.
    held: Vec<Press>,
    later: Later,
    dice: Dice,
    /// Steps since the pattern started.
    step: usize,
    /// An order of the notes drawn at random, and for how many.
    drawn: Vec<u8>,
    drawn_for: usize,
    /// Quarter notes, or samples when it is free, since the clock started.
    own: f64,
    /// Last line of the grid that was passed, the length of a step then, and where the next
    /// block should start.
    line: i64,
    length: f64,
    next: f64,
    beat: i64,
    /// When the slope of velocities started.
    slope: i64,
}

impl Arpeggiator {
    fn new() -> Arpeggiator {
        Arpeggiator {
            held: Vec::with_capacity(MOST),
            later: Later::new(),
            dice: Dice(1),
            step: 0,
            drawn: Vec::with_capacity(MOST),
            drawn_for: 0,
            own: 0.0,
            line: 0,
            length: 0.0,
            next: f64::NAN,
            beat: 0,
            slope: 0,
        }
    }

    fn restart(&mut self, v: &[f64], at: i64) {
        self.step = 0;
        if v[notes::arpeggiator::VEL_RETRIGGER] > 0.5 {
            self.slope = at;
        }
    }

    fn shuffle(&mut self, n: usize) {
        self.drawn.clear();
        self.drawn.extend(0..n as u8);
        for i in (1..n).rev() {
            let j = self.dice.below(i + 1);
            self.drawn.swap(i, j);
        }
        self.drawn_for = n;
    }

    /// A line of the grid: the next step sounds.
    fn tick(&mut self, offset: usize, song: f64, v: &[f64], now: &Now, out: &mut Vec<MidiEvent>) {
        use notes::arpeggiator::*;
        let at = now.clock + offset as i64;
        let interval = QUARTERS[v[INTERVAL] as usize];
        let beat = ((song + 1e-3) / interval).floor() as i64;
        if v[RETRIGGER] as usize == 2 && beat != self.beat {
            self.restart(v, at);
        }
        self.beat = beat;
        let n = self.held.len();
        if n == 0 {
            return;
        }
        let style = v[STYLE] as usize;
        let len = style_len(style, n);
        let octaves = v[STEPS] as usize + 1;
        let repeats = v[REPEATS] as usize;
        if repeats > 0 && self.step >= len * octaves * repeats {
            return;
        }
        let turn = self.step / len % octaves;
        let i = (self.step % len + v[OFFSET] as usize) % len;
        let random = style.checked_sub(style::RANDOM);
        if random.is_some_and(|r| r > 0) && (self.drawn_for != n || random == Some(1) && self.step.is_multiple_of(n)) {
            self.shuffle(n);
        }
        self.step += 1;
        let scale = current(v[USE_SCALE], now.scale)
            .or_else(|| (v[SCALE_ON] > 0.5).then_some(Scale { on: true, root: v[ROOT] as u8, kind: v[SCALE] as u8 }));
        let by = turn as i32 * v[DISTANCE] as i32;
        let gate = (self.length * v[GATE] / 100.0 / if v[SYNC] > 0.5 { now.pace } else { 1.0 }).max(1.0) as i64;
        let slope = ((at - self.slope) as f64 / now.ms(v[DECAY])).clamp(0.0, 1.0);
        let mut sorted = [0u8; MOST];
        for (k, s) in sorted[..n].iter_mut().enumerate() {
            *s = k as u8;
        }
        if style != style::PLAYED {
            sorted[..n].sort_unstable_by_key(|k| self.held[usize::from(*k)].key.1);
        }
        let all = style == style::CHORD;
        for c in 0..if all { n } else { 1 } {
            let place = match random {
                _ if all => c,
                Some(0) => self.dice.below(n),
                Some(_) => usize::from(self.drawn[i]),
                None => style_place(style, n, i),
            };
            let p = self.held[usize::from(sorted[place])];
            let mut x = f64::from(p.velocity);
            if v[VELOCITY] > 0.5 {
                x += (v[TARGET] - x) * slope;
            }
            let Some(to) = key(moved(i32::from(p.key.1), by, scale)) else { continue };
            let k = (p.key.0, to);
            if x < 0.5 || !self.later.room() {
                continue;
            }
            self.later.cut(k, offset, out);
            insert(out, event(offset, k, Some(velocity(x))));
            self.later.put(at + gate, event(0, k, None));
        }
    }
}

/// The styles, by what they do with the notes from the lowest.
mod style {
    pub const PLAYED: usize = 13;
    pub const CHORD: usize = 14;
    pub const RANDOM: usize = 15;
}

/// Steps of a pattern of `n` notes.
fn style_len(style: usize, n: usize) -> usize {
    match style {
        2 | 3 | 8 => (2 * n).saturating_sub(2).max(1),
        4 | 5 => 2 * n,
        9 | 11 => (2 * n).saturating_sub(2).max(1),
        10 | 12 => (4 * n).saturating_sub(8).max(2 * n.min(2)).max(1),
        style::CHORD => 1,
        _ => n,
    }
}

/// From the outside to the middle: the lowest, the highest, the second...
fn converge(n: usize, i: usize) -> usize {
    if i.is_multiple_of(2) { i / 2 } else { n - 1 - i / 2 }
}

/// Up then down, the ends once.
fn there_and_back(n: usize, i: usize) -> usize {
    if i < n { i } else { 2 * n - 2 - i }
}

/// Which note, from the lowest, is at step `i`.
fn style_place(style: usize, n: usize, i: usize) -> usize {
    if n < 2 {
        return 0;
    }
    match style {
        1 => n - 1 - i,
        2 => there_and_back(n, i),
        3 => n - 1 - there_and_back(n, i),
        4 => {
            if i < n {
                i
            } else {
                2 * n - 1 - i
            }
        }
        5 => {
            if i < n {
                n - 1 - i
            } else {
                i - n
            }
        }
        6 => converge(n, i),
        7 => converge(n, n - 1 - i),
        8 => converge(n, there_and_back(n, i)),
        // The highest between the others, or the lowest.
        9 | 10 if i % 2 == 1 => n - 1,
        11 | 12 if i.is_multiple_of(2) => 0,
        9 => i / 2,
        11 => 1 + i / 2,
        10 => {
            if n < 3 {
                0
            } else {
                there_and_back(n - 1, i / 2)
            }
        }
        12 => 1 + if n < 3 { 0 } else { there_and_back(n - 1, i / 2) },
        _ => i,
    }
}

impl NoteEffect for Arpeggiator {
    fn take(&mut self, e: MidiEvent, v: &[f64], now: &Now, out: &mut Vec<MidiEvent>) {
        use notes::arpeggiator::*;
        let at = now.clock + e.offset as i64;
        let hold = v[HOLD] > 0.5;
        match e.message {
            Message::On { key, velocity } => {
                let k = (e.channel, key);
                if self.held.iter().all(|p| !p.down) {
                    // The first note of a new pattern.
                    let going = !self.held.is_empty();
                    self.held.clear();
                    self.step = 0;
                    self.slope = at;
                    if !going {
                        self.own = 0.0;
                        self.length = 0.0;
                    }
                } else if v[RETRIGGER] as usize == 1 {
                    self.restart(v, at);
                    if v[SYNC] < 0.5 {
                        (self.own, self.length) = (0.0, 0.0);
                    }
                }
                // Once more on a key that is held: it leaves.
                let there = self.held.iter().position(|p| p.key == k);
                if let Some(i) = there {
                    self.held.remove(i);
                }
                if self.held.len() < MOST && !(there.is_some() && hold) {
                    self.held.push(Press { key: k, velocity, at, down: true });
                }
                self.drawn_for = 0;
            }
            Message::Off { key, .. } => {
                let Some(i) = self.held.iter().position(|p| p.key == (e.channel, key)) else { return };
                if hold {
                    self.held[i].down = false;
                } else {
                    self.held.remove(i);
                    self.drawn_for = 0;
                }
            }
            Message::KeyPressure { .. } => {}
            _ => insert(out, e),
        }
    }

    fn pass(&mut self, range: Range<usize>, v: &[f64], now: &Now, out: &mut Vec<MidiEvent>) {
        use notes::arpeggiator::*;
        if v[HOLD] < 0.5 && self.held.iter().any(|p| !p.down) {
            self.held.retain(|p| p.down);
            self.drawn_for = 0;
        }
        // The grid of the song while it plays, its own otherwise.
        let sync = v[SYNC] > 0.5;
        let song = |f: usize| now.position + f as f64 * now.pace;
        let (pace, start) = match (sync, now.playing) {
            (true, true) => (now.pace, song(range.start)),
            (true, false) => (now.pace, self.own),
            (false, _) => (1.0, self.own),
        };
        let length = if sync { QUARTERS[v[DIVISION] as usize] } else { now.ms(v[RATE]) };
        let jumped = self.next.is_nan() || (start - self.next).abs() >= 16.0 * pace;
        if jumped || length != self.length {
            // A line that falls on the first sample is still to come.
            self.line = ((start - 0.5 * pace) / length).ceil() as i64 - 1;
            self.length = length;
        }
        let end = start + range.len() as f64 * pace;
        loop {
            let line = (self.line + 1) as f64 * length;
            if line >= end - 0.5 * pace {
                break;
            }
            self.line += 1;
            let f = range.start + ((line - start) / pace).round().max(0.0) as usize;
            self.later.give(f + 1, now, out);
            self.tick(f, song(f), v, now, out);
        }
        self.own += range.len() as f64 * pace;
        self.next = end;
        self.later.give(range.end, now, out);
    }

    fn forget(&mut self) {
        self.held.clear();
        self.later.0.clear();
        self.step = 0;
        self.drawn_for = 0;
        self.length = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use nova_core::native::Native;
    use nova_core::native::notes::*;

    use super::*;
    use crate::graph::Transport;

    /// At 120 BPM and 48 kHz: a sixteenth.
    const S: i64 = 6_000;
    const C_MAJOR: Scale = Scale { on: true, root: 0, kind: 0 };

    fn on(at: i64, key: u8, velocity: u8) -> (i64, Message) {
        (at, Message::On { key, velocity })
    }

    fn off(at: i64, key: u8) -> (i64, Message) {
        (at, Message::Off { key, velocity: 100 })
    }

    /// Notes of a length: what goes in.
    fn play(notes: &[(i64, u8, i64)]) -> Vec<(i64, Message)> {
        let mut v: Vec<_> = notes.iter().flat_map(|(at, k, len)| [on(*at, *k, 100), off(at + len, *k)]).collect();
        v.sort_by_key(|e| e.0);
        v
    }

    fn run(m: Model, set: &[(usize, f64)], input: &[(i64, Message)], frames: i64) -> Vec<(i64, Message)> {
        run_at(m, set, input, frames, Some(0.0))
    }

    /// `from`: quarter notes where the song starts, or stopped. Every start has its end.
    fn run_at(
        m: Model,
        set: &[(usize, f64)],
        input: &[(i64, Message)],
        frames: i64,
        from: Option<f64>,
    ) -> Vec<(i64, Message)> {
        let mut n = Native::new(m);
        set.iter().for_each(|(k, x)| n.set(*k, *x));
        let values: Vec<f64> = n.values().collect();
        let mut p = crate::native::build(m, &values, 48_000);
        let mut all = Vec::new();
        let mut at = 0i64;
        let mut size = 1;
        while at < frames {
            // Blocks of every size.
            size = size * 7 % 509 + 1;
            let len = size.min((frames - at) as usize);
            let here = |e: &&(i64, Message)| (at..at + len as i64).contains(&e.0);
            let events: Vec<_> = input
                .iter()
                .filter(here)
                .map(|(t, message)| MidiEvent { offset: (t - at) as usize, channel: 0, message: *message })
                .collect();
            let mut out = Vec::with_capacity(1_024);
            let transport = Transport {
                playing: from.is_some(),
                rate: 48_000.0,
                sample: at,
                position: from.map_or(0.0, |f| f + at as f64 / 24_000.0),
                bar: 0.0,
                cycle: None,
                bpm: 120.0,
                signature: (4, 4),
            };
            let (mut l, mut r) = (vec![0.0; len], vec![0.0; len]);
            let block = Block {
                side: None,
                sound: None,
                transport,
                scale: C_MAJOR,
                events: &events,
                fresh: at == 0,
                params: &[],
                aux: &mut [],
                values: &values,
                moving: &[],
                out: &mut out,
                meter: &Default::default(),
            };
            p.process([&mut l, &mut r], block);
            assert!(out.windows(2).all(|w| w[0].offset <= w[1].offset) && out.iter().all(|e| e.offset < len));
            all.extend(out.iter().map(|e| (at + e.offset as i64, e.message)));
            at += len as i64;
        }
        all
    }

    fn starts(v: &[(i64, Message)]) -> Vec<(i64, u8)> {
        v.iter().filter_map(|(t, m)| if let Message::On { key, .. } = m { Some((*t, *key)) } else { None }).collect()
    }

    fn keys(v: &[(i64, Message)]) -> Vec<u8> {
        starts(v).into_iter().map(|s| s.1).collect()
    }

    fn levels(v: &[(i64, Message)]) -> Vec<u8> {
        v.iter()
            .filter_map(|(_, m)| if let Message::On { velocity, .. } = m { Some(*velocity) } else { None })
            .collect()
    }

    /// (start, key, length) of each note; all of them end.
    fn notes(v: &[(i64, Message)]) -> Vec<(i64, u8, i64)> {
        let mut open: Vec<(i64, u8)> = Vec::new();
        let mut all = Vec::new();
        for (t, m) in v {
            match m {
                Message::On { key, .. } => {
                    assert!(open.iter().all(|o| o.1 != *key), "{key} starts again before its end");
                    open.push((*t, *key));
                }
                Message::Off { key, .. } => {
                    let i = open.iter().position(|o| o.1 == *key).expect("an end without a start");
                    let (at, _) = open.remove(i);
                    all.push((at, *key, t - at));
                }
                _ => {}
            }
        }
        assert!(open.is_empty(), "{open:?} never end");
        all.sort();
        all
    }

    #[test]
    fn pitch_moves_and_keeps_notes_in_its_window() {
        let three = play(&[(0, 60, 100), (200, 64, 100), (400, 71, 100)]);
        let with = |set: &[(usize, f64)]| notes(&run(Model::Pitch, set, &three, 1_000)).iter().map(|n| n.1).collect();
        let v: Vec<u8> = with(&[(pitch::PITCH, 12.0)]);
        assert_eq!(v, [72, 76, 83]);
        let window = [(pitch::LOWEST, 62.0), (pitch::RANGE, 7.0)];
        let mode = |m: f64| -> Vec<u8> { with(&[window[0], window[1], (pitch::MODE, m)]) };
        assert_eq!(mode(0.0), [64]);
        assert_eq!(mode(2.0), [62, 64, 69]);
        // An octave holds every key.
        let v: Vec<u8> = with(&[(pitch::LOWEST, 62.0), (pitch::RANGE, 11.0), (pitch::MODE, 1.0)]);
        assert_eq!(v, [72, 64, 71]);
        // Degrees of the scale of the clip.
        let v: Vec<u8> = with(&[(pitch::PITCH, 2.0), (pitch::USE_SCALE, 1.0)]);
        assert_eq!(v, [64, 67, 74]);
    }

    #[test]
    fn random_follows_the_examples_of_the_manual() {
        let input = play(&(0..400).map(|i| (i * 100, 60, 50)).collect::<Vec<_>>());
        let with = |set: &[(usize, f64)]| keys(&run(Model::Random, set, &input, 41_000));
        use random::*;
        // Half of them an octave up.
        let v = with(&[(CHANCE, 50.0), (CHOICES, 1.0), (INTERVAL, 12.0)]);
        let up = v.iter().filter(|k| **k == 72).count();
        assert!((160..240).contains(&up) && v.iter().all(|k| *k == 60 || *k == 72), "{up}");
        let v = with(&[(CHANCE, 50.0), (CHOICES, 12.0)]);
        let same = v.iter().filter(|k| **k == 60).count();
        assert!((160..240).contains(&same) && (61..=72).all(|k| v.contains(&k)) && *v.iter().max().unwrap() == 72);
        // One after the other.
        let v = with(&[(CHANCE, 100.0), (CHOICES, 2.0), (INTERVAL, 2.0), (MODE, 1.0)]);
        assert_eq!(v[..4], [60, 62, 60, 62]);
        assert!(with(&[(CHANCE, 100.0), (CHOICES, 5.0), (SIGN, 1.0)]).iter().all(|k| (55..60).contains(k)));
        let v = with(&[(CHANCE, 100.0), (CHOICES, 5.0), (SIGN, 2.0)]);
        assert!(v.contains(&55) && v.contains(&65) && !v.contains(&60));
    }

    #[test]
    fn scale_maps_keys() {
        use scale::*;
        let input = play(&[(0, 60, 50), (100, 61, 50), (200, 66, 50), (300, 71, 50)]);
        let with = |set: &[(usize, f64)]| keys(&run(Model::Scale, set, &input, 500));
        assert_eq!(with(&[]), [60, 61, 66, 71]);
        assert_eq!(with(&[(SCALE, 1.0)]), [60, 60, 65, 71]);
        assert_eq!(with(&[(SCALE, 1.0), (TRANSPOSE, 7.0)]), [67, 67, 72, 78]);
        assert_eq!(with(&[(USE_SCALE, 1.0)]), [60, 60, 65, 71]);
        // C goes to A, below when it is folded; C sharp nowhere.
        assert_eq!(with(&[(MAP_0, 10.0), (MAP_1, 0.0)]), [69, 66, 71]);
        assert_eq!(with(&[(MAP_0, 10.0), (MAP_1, 0.0), (FOLD, 1.0)]), [57, 66, 71]);
        // Only there.
        assert_eq!(with(&[(SCALE, 1.0), (LOWEST, 62.0), (RANGE, 12.0)]), [60, 61, 65, 71]);
        // D major: its root is where the grid starts.
        assert_eq!(with(&[(SCALE, 1.0), (BASE, 2.0)]), [59, 61, 66, 71]);
    }

    #[test]
    fn velocities_follow_the_curve() {
        use velocity::*;
        let input: Vec<_> = (0..127).flat_map(|i| [on(i * 10, 60, i as u8 + 1), off(i * 10 + 5, 60)]).collect();
        let with = |set: &[(usize, f64)]| levels(&run(Model::Velocity, set, &input, 1_300));
        let same: Vec<u8> = (1..=127).collect();
        assert_eq!(with(&[]), same);
        let v = with(&[(OUT_LOW, 80.0)]);
        assert!(v[0] == 80 && v[126] == 127 && v.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(with(&[(MODE, 1.0), (LOWEST, 100.0), (RANGE, 10.0)]).len(), 11);
        assert!(with(&[(MODE, 2.0), (OUT_HI, 90.0)]).iter().all(|v| *v == 90));
        let louder = with(&[(DRIVE, 30.0)]);
        assert!(louder[1..126].iter().zip(&same[1..]).all(|(a, b)| a >= b) && louder[63] > 80);
        let apart = with(&[(COMPAND, 30.0)]);
        assert!(apart[31] < 32 && apart[95] > 96);
        let v = with(&[(OUT_LOW, 60.0), (RANDOM, 50.0)]);
        assert!(v.iter().all(|v| (60..=127).contains(v)) && v != with(&[(OUT_LOW, 60.0)]));
        // The end of the notes, not their start.
        let v = run(Model::Velocity, &[(OPERATION, 1.0), (MODE, 2.0), (OUT_HI, 10.0)], &input, 1_300);
        assert_eq!(levels(&v), same);
        assert!(v.iter().all(|e| !matches!(e.1, Message::Off { velocity, .. } if velocity != 10)));
    }

    #[test]
    fn chords_strum_and_end() {
        use chord::*;
        let input = play(&[(100, 60, 5_000)]);
        let with = |set: &[(usize, f64)]| run(Model::Chord, set, &input, 60_000);
        let major = [(SHIFT_1, 4.0), (SHIFT_2, 7.0), (SHIFT_3, 7.0)];
        assert_eq!(notes(&with(&major)), [(100, 60, 5_000), (100, 64, 5_000), (100, 67, 5_000)]);
        let set = |more: &[(usize, f64)]| [&major, more].concat();
        // A tenth of a second between them.
        let v = with(&set(&[(STRUM, 100.0)]));
        assert_eq!(starts(&v), [(100, 60), (4_900, 64), (9_700, 67)]);
        assert!(notes(&v).iter().all(|n| n.2 == 5_000));
        assert_eq!(starts(&with(&set(&[(STRUM, -100.0)]))), [(100, 67), (4_900, 64), (9_700, 60)]);
        // Slow at first.
        let v = starts(&with(&set(&[(STRUM, 100.0), (TENSION, 100.0)])));
        assert!(v[1].0 - v[0].0 > v[2].0 - v[1].0 && v[2].0 == 9_700, "{v:?}");
        let v = levels(&with(&set(&[(STRUM, 100.0), (CRESCENDO, 50.0)])));
        assert_eq!(v, [50, 75, 100]);
        assert_eq!(levels(&with(&set(&[(VEL_1, 50.0)]))), [100, 50, 100]);
        assert_eq!(keys(&with(&set(&[(CHANCE_1, 0.0)]))), [60, 67]);
        assert_eq!(starts(&with(&set(&[(STRUM, 100.0), (DUPLICATES, 1.0)]))).len(), 4);
        // A third is two degrees.
        assert_eq!(keys(&with(&[(SHIFT_1, 2.0), (USE_SCALE, 1.0)])), [60, 64]);
    }

    #[test]
    fn note_length_starts_from_either_end() {
        use note_length::*;
        let input = play(&[(100, 60, 5_000), (20_000, 48, 9_600)]);
        let with = |set: &[(usize, f64)]| run(Model::NoteLength, set, &input, 200_000);
        let on = [(LENGTH, 100.0), (GATE, 50.0)];
        assert_eq!(notes(&with(&on)), [(100, 60, 2_400), (20_000, 48, 2_400)]);
        assert_eq!(notes(&with(&[(SYNC, 1.0), (DIVISION, 14.0)])), [(100, 60, S), (20_000, 48, S)]);
        let after = |more: &[(usize, f64)]| with(&[&on[..], &[(TRIGGER, 1.0)], more].concat());
        assert_eq!(notes(&after(&[])), [(5_100, 60, 2_400), (29_600, 48, 2_400)]);
        // An octave below, twice as long.
        assert_eq!(notes(&after(&[(KEY_SCALE, 100.0)])), [(5_100, 60, 2_400), (29_600, 48, 4_800)]);
        // Half gone after 200 ms out of 400.
        assert_eq!(levels(&after(&[(DECAY, 400.0)]))[1], 50);
        assert_eq!(levels(&after(&[(DECAY, 400.0), (RELEASE, 100.0)]))[1], 100);
        // Until the next one.
        let v = with(&[(LATCH, 1.0)]);
        assert_eq!(starts(&v), [(100, 60), (20_000, 48)]);
        assert!(v.contains(&(20_000, Message::Off { key: 60, velocity: 64 })));
        let chord = play(&[(0, 60, 1_000), (0, 64, 3_000), (9_000, 72, 1_000)]);
        let v = run(Model::NoteLength, &[(LATCH, 1.0), (TRIGGER, 1.0)], &chord, 20_000);
        let mut first = starts(&v);
        first.sort();
        assert_eq!(first, [(3_000, 60), (3_000, 64), (10_000, 72)]);
    }

    #[test]
    fn the_arpeggiator_keeps_to_the_grid() {
        use arpeggiator::*;
        let sixteenths = (DIVISION, 14.0);
        // Pressed between two lines: it waits for the next.
        let input = play(&[(1_000, 60, 5 * S), (1_000, 67, 5 * S), (1_000, 64, 5 * S)]);
        let v = run(Model::Arpeggiator, &[sixteenths], &input, 10 * S);
        assert_eq!(
            notes(&v),
            [(S, 60, 3_000), (2 * S, 64, 3_000), (3 * S, 67, 3_000), (4 * S, 60, 3_000), (5 * S, 64, 3_000)]
        );
        // At once when the song is stopped, or when it is free.
        let v = run_at(Model::Arpeggiator, &[sixteenths], &input, 10 * S, None);
        assert_eq!(starts(&v)[..2], [(1_000, 60), (1_000 + S, 64)]);
        let v = run(Model::Arpeggiator, &[(SYNC, 0.0), (RATE, 100.0)], &input, 10 * S);
        assert_eq!(starts(&v)[..2], [(1_000, 60), (5_800, 64)]);
        // The same wherever the song starts.
        let v = run_at(Model::Arpeggiator, &[sixteenths], &input, 10 * S, Some(7.125));
        assert_eq!(starts(&v)[0], (3_000, 60));
        // Overlapping notes of one key still end one by one.
        let v = run(Model::Arpeggiator, &[sixteenths, (GATE, 200.0)], &play(&[(0, 60, 4 * S)]), 10 * S);
        assert_eq!(notes(&v).len(), 4);
    }

    #[test]
    fn the_arpeggiator_knows_its_styles() {
        use arpeggiator::*;
        let input = play(&[(0, 64, 20 * S), (10, 60, 20 * S), (20, 67, 20 * S), (30, 72, 20 * S)]);
        let order = |style: &str, more: &[(usize, f64)]| {
            let at = STYLES.iter().position(|s| *s == style).unwrap() as f64;
            let set = [&[(STYLE, at), (DIVISION, 14.0)], more].concat();
            // From the second line, when all four are down.
            let v = run_at(Model::Arpeggiator, &set, &input, 14 * S, Some(0.1));
            keys(&v)
        };
        let (a, b, c, d) = (60, 64, 67, 72);
        assert_eq!(order("Up", &[])[..5], [a, b, c, d, a]);
        assert_eq!(order("Down", &[])[..5], [d, c, b, a, d]);
        assert_eq!(order("UpDown", &[])[..8], [a, b, c, d, c, b, a, b]);
        assert_eq!(order("DownUp", &[])[..8], [d, c, b, a, b, c, d, c]);
        assert_eq!(order("Up & Down", &[])[..9], [a, b, c, d, d, c, b, a, a]);
        assert_eq!(order("Down & Up", &[])[..9], [d, c, b, a, a, b, c, d, d]);
        assert_eq!(order("Converge", &[])[..5], [a, d, b, c, a]);
        assert_eq!(order("Diverge", &[])[..5], [c, b, d, a, c]);
        assert_eq!(order("Con & Diverge", &[])[..7], [a, d, b, c, b, d, a]);
        assert_eq!(order("Pinky Up", &[])[..7], [a, d, b, d, c, d, a]);
        assert_eq!(order("Pinky UpDown", &[])[..9], [a, d, b, d, c, d, b, d, a]);
        assert_eq!(order("Thumb Up", &[])[..7], [a, b, a, c, a, d, a]);
        assert_eq!(order("Thumb UpDown", &[])[..9], [a, b, a, c, a, d, a, c, a]);
        assert_eq!(order("Play Order", &[])[..5], [b, a, c, d, b]);
        assert_eq!(order("Chord Trigger", &[])[..8], [a, b, c, d, a, b, c, d]);
        assert_eq!(order("Up", &[(OFFSET, 1.0)])[..5], [b, c, d, a, b]);
        assert_eq!(order("Up", &[(STEPS, 2.0), (DISTANCE, 12.0)])[..9], [a, b, c, d, 72, 76, 79, 84, 84]);
        assert_eq!(order("Up", &[(REPEATS, 2.0)]).len(), 8);
        assert_eq!(order("Up", &[(STEPS, 1.0), (DISTANCE, 1.0), (USE_SCALE, 1.0)])[4..8], [62, 65, 69, 74]);
        // Each of the others before it comes again; always the same order.
        let v = order("Random Other", &[]);
        let sorted = |v: &[u8]| {
            let mut v = v.to_vec();
            v.sort();
            v
        };
        assert!(v.as_chunks::<4>().0.iter().all(|x| sorted(x) == [a, b, c, d]), "{v:?}");
        let v = order("Random Once", &[]);
        assert!(v.as_chunks::<4>().0.iter().all(|x| x[..] == v[..4]) && sorted(&v[..4]) == [a, b, c, d]);
    }

    #[test]
    fn the_arpeggiator_holds_restarts_and_fades() {
        use arpeggiator::*;
        let set = |more: &[(usize, f64)]| [&[(DIVISION, 14.0)], more].concat();
        // Held after the keys are up; more keys join while one is down; then others replace them.
        let input = [on(0, 60, 100), on(S, 64, 100), off(S + 10, 64), off(2 * S, 60), on(5 * S - 10, 72, 100)];
        let v = keys(&run(Model::Arpeggiator, &set(&[(HOLD, 1.0)]), &input, 8 * S));
        assert_eq!(v, [60, 64, 60, 64, 60, 72, 72, 72]);
        // A key pressed again leaves.
        let input = [on(0, 60, 100), on(0, 64, 100), off(10, 64), on(2 * S - 10, 64, 100), off(2 * S, 64)];
        let v = keys(&run(Model::Arpeggiator, &set(&[(HOLD, 1.0)]), &input, 5 * S));
        assert_eq!(v, [60, 64, 60, 60, 60]);
        let three = play(&[(0, 60, 16 * S), (0, 64, 16 * S), (0, 67, 16 * S)]);
        // Every beat.
        let v = keys(&run(Model::Arpeggiator, &set(&[(RETRIGGER, 2.0), (INTERVAL, 9.0)]), &three, 8 * S));
        assert_eq!(v, [60, 64, 67, 60, 60, 64, 67, 60]);
        // Another key: from the start.
        let more = [&three[..], &[on(S + 10, 72, 100), off(9 * S, 72)]].concat();
        let v = keys(&run(Model::Arpeggiator, &set(&[(RETRIGGER, 1.0)]), &more, 4 * S));
        assert_eq!(v, [60, 64, 60, 64]);
        // Down to nothing in half a second: four sixteenths.
        let fade = set(&[(VELOCITY, 1.0), (DECAY, 500.0), (TARGET, 0.0)]);
        let v = levels(&run(Model::Arpeggiator, &fade, &three, 8 * S));
        assert_eq!(v, [100, 75, 50, 25]);
    }
}
