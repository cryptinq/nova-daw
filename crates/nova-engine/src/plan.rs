//! The render plan: an immutable snapshot of what the engine must play, compiled from the
//! document on the interface thread.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use nova_core::arrangement::{AssetId, Clip, EDGE_FADE_SECONDS, Fades, Placement, Track, TrackId};
use nova_core::automation::{Envelope, ParamId};
use nova_core::clip_envelope::{self, ClipParam, Written};
use nova_core::freeze;
use nova_core::groove;
use nova_core::native::instruments::SLICING;
use nova_core::native::{Native, sampler};
use nova_core::project::{ClickDivision, Project};

use crate::audio_data::AudioData;
use crate::automation::{Curve, Curves};
use crate::chain::SamplePlan;
use crate::clip::Place;
use crate::graph::{CHUNK, Chunk, GraphPlan, GraphState, HostedDevices, Segment, TrackEvents, Transport};
use crate::notes::NotePlan;
use nova_core::time::{Meter, Signature, TempoMap, Ticks};
use nova_dsp::analysis::Analysis;
use nova_dsp::stretch::{At, Stretchers};
use nova_dsp::voice::{Source, Voice};

/// Click length: 40 ms.
const CLICK_SECONDS: f64 = 0.040;

/// When the metronome is heard. A count-in always is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickOn {
    Never,
    Recording,
    Always,
}

#[derive(Debug, Clone)]
pub struct ClickPlan {
    pub on: ClickOn,
    /// Pre-rendered click sounds, accented (first beat of a bar) and normal.
    pub accent: Vec<f32>,
    pub normal: Vec<f32>,
    pub division: ClickDivision,
}

#[derive(Debug, Clone)]
pub struct RenderPlan {
    pub rate: u32,
    pub tempo: TempoMap,
    /// Changes with the tempo map; zero for a plan made alone.
    pub tempo_id: u32,
    pub meter: Meter,
    /// Loop range on the song timeline, in samples from tick 0, when the loop is on.
    pub loop_samples: Option<(i64, i64)>,
    /// Of the set.
    pub scale: nova_core::scale::Scale,
    /// Global amount of the grooves.
    pub groove: f64,
    pub click: ClickPlan,
    pub graph: GraphPlan,
    /// Recording adds to the clips instead of replacing them.
    pub overdub: bool,
    /// Samples of the song that recording is limited to.
    pub punch: (i64, i64),
}

/// One clip on the song timeline, in samples at the plan's rate.
#[derive(Debug, Clone)]
pub struct ClipEvent {
    /// Its placement: what is kept while it plays follows it from one plan to the next.
    pub key: u64,
    pub start: i64,
    pub end: i64,
    pub data: Arc<AudioData>,
    pub gain: f32,
    pub fade_in: i64,
    pub fade_out: i64,
    pub in_curve: f32,
    pub out_curve: f32,
    pub voice: Voice,
}

impl ClipEvent {
    fn source(&self) -> Source<'_> {
        Source { left: self.data.channel(0), right: self.data.channel(1) }
    }

    fn at(&self, song: i64) -> At {
        At { key: self.key, song, from: song - self.start }
    }

    /// Fade gain at `i` samples from the clip start.
    pub fn envelope(&self, i: i64) -> f32 {
        let len = self.end - self.start;
        let mut g = 1.0f32;
        if i < self.fade_in {
            g *= fade_shape((i as f32 + 0.5) / self.fade_in as f32, self.in_curve);
        }
        let from_end = len - i;
        if from_end <= self.fade_out {
            g *= fade_shape((from_end as f32 - 0.5) / self.fade_out as f32, self.out_curve);
        }
        g
    }
}

/// Fade shape on `x` in 0..1; curvature −1..1 bends it (0 is linear).
pub fn fade_shape(x: f32, curve: f32) -> f32 {
    x.clamp(0.0, 1.0).powf(4f32.powf(curve))
}

/// Reader of warped clips, built once: call [`warm_up`] before the audio starts.
static SINC: LazyLock<nova_dsp::sinc::Sinc> = LazyLock::new(nova_dsp::sinc::Sinc::new);

/// Builds the tables the audio threads read.
pub fn warm_up() {
    LazyLock::force(&SINC);
    nova_dsp::kernel::prepare();
    nova_dsp::blep::prepare();
}

/// Adds the clips (sorted; neighbours may overlap) heard during `segments`, `share` being the
/// envelope of their gain; `busy` tells where one plays.
pub fn render_events(
    events: &[ClipEvent],
    share: Option<&Curve>,
    segments: &[Segment],
    [left, right]: [&mut [f32]; 2],
    busy: &mut [bool],
    stretchers: &mut Stretchers,
) {
    let sinc = &*SINC;
    let share = |s: i64| share.map_or(1.0, |c| c.value(s) as f32);
    let mut buf = [[0.0f32; CHUNK]; 2];
    for seg in segments {
        let first = events.partition_point(|e| e.end <= seg.song);
        for from in (0..seg.n).step_by(CHUNK) {
            let (s0, offset) = (seg.song + from as i64, seg.offset + from);
            let s1 = s0 + (seg.n - from).min(CHUNK) as i64;
            for ev in events[first..].iter().take_while(|e| e.start < s1).filter(|e| e.end > s0) {
                let (a, b) = (ev.start.max(s0), ev.end.min(s1));
                let n = (b - a) as usize;
                let [bl, br] = &mut buf;
                ev.voice.render(sinc, &ev.source(), ev.at(a), stretchers, [&mut bl[..n], &mut br[..n]]);
                let at = offset + (a - s0) as usize;
                busy[at..at + n].fill(true);
                for i in 0..n {
                    let s = a + i as i64;
                    let g = ev.gain * share(s) * ev.envelope(s - ev.start);
                    left[at + i] += bl[i] * g;
                    right[at + i] += br[i] * g;
                }
            }
        }
    }
}

/// Gets the vocoders ready for the clips to come, while `n` samples up to `song` go by. `cycle`:
/// where the song loops.
pub fn prepare_events(
    events: &[ClipEvent],
    (song, n): (i64, usize),
    cycle: Option<(i64, i64)>,
    stretchers: &mut Stretchers,
) {
    let notice = stretchers.notice();
    let mut prepare = |ev: &ClipEvent, at: i64| {
        if let Voice::Stretch(s) = &ev.voice {
            stretchers.prepare(s, &ev.source(), ev.at(at), n);
        }
    };
    let coming = events.partition_point(|e| e.start < song);
    let before = cycle.map_or(i64::MAX, |c| if song <= c.1 { c.1 } else { i64::MAX });
    if let Some(e) = events.get(coming).filter(|e| e.start < before.min(song + notice)) {
        prepare(e, e.start);
    }
    if let Some((a, b)) = cycle.filter(|c| song <= c.1 && song + notice > c.1) {
        let k = events.partition_point(|e| e.end <= a);
        if let Some(e) = events.get(k).filter(|e| e.start < b) {
            prepare(e, e.start.max(a));
        }
    }
}

/// Decoded files, already converted to one rate.
#[derive(Debug, Clone, Default)]
pub struct Library {
    pub rate: u32,
    pub files: HashMap<AssetId, Arc<AudioData>>,
    /// Their transients and pitch, in the frames of the original files.
    pub analysis: HashMap<AssetId, Arc<Analysis>>,
    /// Loaded plug-ins.
    pub hosted: HostedDevices,
    /// Values of the parameters that clips modulate, where the document does not hold them.
    pub bases: HashMap<ParamId, f64>,
    /// MIDI ports, by number.
    pub ports: Arc<[String]>,
}

/// Options that come from the settings rather than the document.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderOptions {
    /// "Create Fades on Clip Edges": 4 ms at least on every clip edge.
    pub edge_fades: bool,
    /// "Solo in Place": the returns of a soloed track stay audible.
    pub solo_in_place: bool,
    /// Delay compensation. Track delays need it.
    pub compensation: bool,
    /// "Chase MIDI Notes": starting in the middle of a note plays it.
    pub chase_notes: bool,
    /// "MIDI Envelope Auto-Reset": controllers go back to rest where a clip without them starts.
    pub auto_reset: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions {
            edge_fades: true,
            solo_in_place: false,
            compensation: true,
            chase_notes: true,
            auto_reset: true,
        }
    }
}

fn click_wave(rate: u32, freq: f64, gain: f64) -> Vec<f32> {
    let n = (CLICK_SECONDS * rate as f64).round() as usize;
    let tau = 0.008 * rate as f64;
    (0..n)
        .map(|i| {
            let t = i as f64;
            // Starts at full amplitude so the onset sample is exact; short fade at the end.
            let fade = ((n - i) as f64 / (0.004 * rate as f64)).min(1.0);
            (gain * (-t / tau).exp() * (std::f64::consts::TAU * freq * t / rate as f64).cos() * fade) as f32
        })
        .collect()
}

/// The sound of a sampler; `None` while its file is not there.
pub(crate) fn sample_plan(p: &Project, lib: &Library, rate: u32, n: &Native, values: &[f64]) -> Option<SamplePlan> {
    let s = n.sample.as_ref()?;
    let (data, file) = (lib.files.get(&s.asset)?.clone(), p.assets.get(&s.asset)?);
    let k = f64::from(rate) / f64::from(file.rate.max(1));
    let at = |frame: i64| if file.rate == rate { frame } else { (frame as f64 * k).round() as i64 };
    let v: Vec<f64> = n.model.specs().iter().zip(values).map(|(s, v)| s.plain(*v)).collect();
    let slices = if v[sampler::MODE] as usize == SLICING {
        let found = lib.analysis.get(&s.asset).map(|a| &**a);
        nova_dsp::sampler::slices(&v, s, file, found, p.tempo.bpm_at(Ticks::ZERO)).into_iter().map(at).collect()
    } else {
        Vec::new()
    };
    let to = at(s.to).min(data.frames as i64);
    Some(SamplePlan { from: at(s.from).clamp(0, to), to, slices, data })
}

fn clip_event(
    project: &Project,
    tempo: &TempoMap,
    rate: u32,
    library: &Library,
    pl: &Placement,
    edge: i64,
    [first, last]: [Option<(i64, i64)>; 2],
) -> Option<ClipEvent> {
    if !pl.clip.active {
        return None;
    }
    let (asset, offset) = pl.clip.audio()?;
    let data = library.files.get(&asset)?.clone();
    let file = project.assets.get(&asset)?;
    let file_rate = file.rate;
    let start = tempo.sample_at(pl.start, rate);
    let end = tempo.sample_at(pl.end(), rate);
    if end <= start {
        return None;
    }
    // Same rate: exact. Otherwise the offset is converted to the resampled file.
    let src_start =
        if file_rate == rate { offset } else { (offset as f64 * rate as f64 / file_rate as f64).round() as i64 };
    let f = pl.clip.fades;
    // Across a crossfade, the clip plays on beyond its edge.
    let fade = |own: i64, joint: Option<(i64, i64)>| joint.map_or(own.max(edge), |(a, b)| a + b);
    // The output of a track begins and ends as it did.
    let whole = pl.clip.rendered;
    let first = first.or(whole.filter(|w| w.0 == offset && f.fade_in == Ticks::ZERO).map(|_| (0, 0)));
    let ends = |w: &(i64, i64)| (nova_core::edit::frame_at(project, pl, pl.end()) - w.1 as f64).abs() <= 1.0;
    let last = last.or(whole.filter(ends).filter(|_| f.fade_out == Ticks::ZERO).map(|_| (0, 0)));
    let fade_in = fade(tempo.sample_at(pl.start + f.fade_in, rate) - start, first);
    let fade_out = fade(end - tempo.sample_at(pl.end() - f.fade_out, rate), last);
    let before = first.map_or(0, |j| j.0);
    let src_start = src_start - (before as f64 * pl.clip.speed()).round() as i64;
    let (start, end) = (start - before, end + last.map_or(0, |j| j.1));
    let len = end - start;
    let place = Place { tempo, rate, pl, k: rate as f64 / file_rate as f64, start, end };
    let turn = place.turn();
    let sounds = library.analysis.get(&asset).map(|a| &**a);
    let voice = place.voice(&pl.clip, src_start, &data, sounds, (file_rate, file.frames), turn);
    Some(ClipEvent {
        key: pl.id.0,
        start,
        end,
        voice,
        data,
        gain: pl.clip.gain(),
        fade_in: fade_in.min(len),
        fade_out: fade_out.min(len),
        in_curve: f.in_curve,
        out_curve: f.out_curve,
    })
}

/// Whether two neighbours are one sound that was cut.
fn goes_on(p: &Project, l: &Placement, r: &Placement) -> bool {
    let (l, r, end) = (&*l.clip, &*r.clip, nova_core::edit::frame_at(p, l, l.end()));
    let whole = |c: &Clip| c.rendered.is_some() && c.gain_db == 0.0 && c.fades == Fades::default() && c.speed() == 1.0;
    let one = l.audio().map(|a| a.0) == r.audio().map(|a| a.0);
    one && whole(l) && whole(r) && r.audio().is_some_and(|(_, o)| (o as f64 - end).abs() <= 1.0)
}

/// Samples that two neighbours play before and after the edge they share: a crossfade. Their
/// fades when both have one, half of `edge` each when none has. `None` when a file has nothing
/// there.
fn crossfade(p: &Project, tempo: &TempoMap, rate: u32, l: &Placement, r: &Placement, edge: i64) -> Option<(i64, i64)> {
    if l.end() != r.start || !l.clip.active || !r.clip.active {
        return None;
    }
    let (al, ar) = (l.clip.audio()?.0, r.clip.audio()?.0);
    if goes_on(p, l, r) {
        return Some((0, 0));
    }
    let at = |t: Ticks| tempo.sample_at(t, rate);
    let (a, b, c) = (at(l.start), at(l.end()), at(r.end()));
    let (out, into) = (b - at(l.end() - l.clip.fades.fade_out), at(r.start + r.clip.fades.fade_in) - b);
    let (before, after) = match (out > 0, into > 0) {
        (true, true) => (out, into),
        (false, false) => ((edge / 2).min((b - a) / 2), (edge / 2).min((c - b) / 2)),
        _ => return None,
    };
    if before + after == 0 {
        return None;
    }
    let speed = |id: AssetId| p.assets.get(&id).map(|a| (a.frames as f64, f64::from(a.rate) / f64::from(rate)));
    let ((frames, k), (_, kr)) = (speed(al)?, speed(ar)?);
    // The very end of a loop is its start again.
    let end = nova_core::edit::frame_at(p, l, l.end() - Ticks(1));
    let start = nova_core::edit::frame_at(p, r, r.start);
    // A warped clip may read at another speed; the sinc reads silence past the ends.
    let (k, kr) = (k * l.clip.speed(), kr * r.clip.speed());
    let there = end + after as f64 * k <= frames + 1.0 && start - before as f64 * kr >= -1.0;
    there.then_some((before, after))
}

/// Clip events of the last compilation: moving a fader must not follow every warp path again.
#[derive(Debug, Default)]
struct Cache {
    /// What all events depend on.
    tempo: TempoMap,
    tempo_id: u32,
    rate: u32,
    edge_fades: bool,
    tracks: HashMap<TrackId, (Vec<Placement>, TrackEvents)>,
    curves: HashMap<TrackId, (Vec<(ParamId, Envelope)>, Curves)>,
}

impl Cache {
    fn curves(&mut self, t: &Track, tempo: &TempoMap, rate: u32) -> Curves {
        let same = |(a, x): (ParamId, &Envelope), (b, y): &(ParamId, Envelope)| {
            a == *b && x.stepped == y.stepped && Arc::ptr_eq(&x.points, &y.points)
        };
        if let Some((e, c)) = self.curves.get(&t.id)
            && t.active_envelopes().count() == e.len()
            && t.active_envelopes().zip(e).all(|(a, b)| same(a, b))
        {
            return Curves { links: Curves::links(t), ..c.clone() };
        }
        let c = Curves::compile(t, tempo, rate);
        self.curves.insert(t.id, (t.active_envelopes().map(|(id, e)| (id, e.clone())).collect(), c.clone()));
        c
    }

    fn events(
        &mut self,
        project: &Project,
        t: &Track,
        tempo: &TempoMap,
        rate: u32,
        library: &Library,
        opts: RenderOptions,
    ) -> TrackEvents {
        let known = |m: &[(ParamId, Curve)]| -> Vec<_> {
            m.iter().map(|(id, c)| (*id, c.clone(), library.bases.get(id).copied())).collect()
        };
        let decoded = (library.rate == rate).then_some(library);
        if (self.rate, self.edge_fades) != (rate, opts.edge_fades) || self.tempo != *tempo {
            self.tracks.clear();
            self.curves.clear();
            (self.tempo, self.rate, self.edge_fades) = (tempo.clone(), rate, opts.edge_fades);
        }
        let curves = self.curves(t, tempo, rate);
        let same = |a: &Placement, b: &Placement| {
            (a.start, a.len) == (b.start, b.len) && (Arc::ptr_eq(&a.clip, &b.clip) || a.clip == b.clip)
        };
        if let Some((clips, events)) = self.tracks.get(&t.id)
            && clips.len() == t.heard_clips().len()
            && clips.iter().zip(t.heard_clips()).all(|(a, b)| same(a, b))
        {
            let events = events.clone();
            return TrackEvents { curves: Curves { modulation: known(&events.modulation), ..curves }, ..events };
        }
        let edge = if opts.edge_fades { (EDGE_FADE_SECONDS * rate as f64).round() as i64 } else { 0 };
        let written = clip_envelope::on_track(t.heard_clips());
        let curve = |w: &Written| Curve::compile(&w.envelope, tempo, rate);
        let target = |w: &Written| Some((w.param.target()?, curve(w)));
        let modulation: Arc<[_]> = written.iter().filter_map(target).collect();
        let joints: Vec<Option<(i64, i64)>> =
            t.heard_clips().windows(2).map(|w| crossfade(project, tempo, rate, &w[0], &w[1], edge)).collect();
        let clip = |(i, pl): (usize, &Placement)| {
            let near = [i.checked_sub(1).and_then(|i| joints[i]), joints.get(i).copied().flatten()];
            clip_event(project, tempo, rate, decoded?, pl, edge, near)
        };
        let events = TrackEvents {
            clips: t.heard_clips().iter().enumerate().filter_map(clip).collect(),
            gain: written.iter().find(|w| w.param == ClipParam::Gain).map(curve),
            notes: NotePlan::compile(t.heard_clips(), &written, tempo, rate),
            curves: Curves { modulation: known(&modulation), ..curves },
            modulation,
        };
        if decoded.is_none() {
            return events;
        }
        self.tracks.insert(t.id, (t.heard_clips().clone(), events.clone()));
        events
    }
}

/// A plan for the engine, with a new graph state when the running one does not fit it.
#[derive(Debug, Clone)]
pub struct PlanUpdate {
    pub plan: Arc<RenderPlan>,
    pub state: Option<Arc<GraphState>>,
}

impl PlanUpdate {
    /// A plan that needs nothing from a running engine.
    pub fn fresh(plan: RenderPlan) -> PlanUpdate {
        let state = Some(Arc::new(GraphState::new(&plan.graph)));
        PlanUpdate { plan: Arc::new(plan), state }
    }
}

/// Compiles successive versions of a project for one engine.
#[derive(Debug, Default)]
pub struct Compiler {
    cache: Cache,
    tempo: Option<TempoMap>,
    /// What the engine runs once its queue is empty.
    current: Option<(Arc<RenderPlan>, Arc<GraphState>)>,
}

impl Compiler {
    pub fn compile(&mut self, project: &Project, rate: u32, library: &Library, opts: RenderOptions) -> PlanUpdate {
        if self.tempo.as_ref() != Some(&project.tempo) {
            self.tempo = Some(project.tempo.clone());
            self.cache.tempo_id += 1;
        }
        let plan = Arc::new(RenderPlan::compile_cached(project, rate, library, opts, &mut self.cache));
        let fits = self.current.as_ref().is_some_and(|(p, _)| p.graph.same_layout(&plan.graph));
        let state = (!fits).then(|| Arc::new(GraphState::new(&plan.graph)));
        PlanUpdate { plan, state }
    }

    /// To call when the engine accepted `update`.
    pub fn sent(&mut self, update: &PlanUpdate) {
        let state = update.state.clone().or_else(|| self.current.take().map(|(_, s)| s));
        self.current = state.map(|s| (update.plan.clone(), s));
    }

    /// The engine was replaced: the next plan carries its state.
    pub fn engine_replaced(&mut self) {
        self.current = None;
    }

    /// The decoded files changed.
    pub fn library_changed(&mut self) {
        self.cache.tracks.clear();
    }

    /// State of the running graph, for its meters.
    pub fn state(&self) -> Option<&Arc<GraphState>> {
        self.current.as_ref().map(|(_, s)| s)
    }
}

impl RenderPlan {
    /// Compiles `project` for a device running at `rate` Hz.
    pub fn compile(project: &Project, rate: u32) -> RenderPlan {
        Self::compile_with(project, rate, &Library::default(), RenderOptions::default())
    }

    /// Compiles with the decoded files of `library`. Clips whose file is not decoded yet, or
    /// decoded at another rate, are left out.
    pub fn compile_with(project: &Project, rate: u32, library: &Library, opts: RenderOptions) -> RenderPlan {
        Self::compile_cached(project, rate, library, opts, &mut Cache::default())
    }

    fn compile_cached(
        project: &Project,
        rate: u32,
        library: &Library,
        opts: RenderOptions,
        cache: &mut Cache,
    ) -> RenderPlan {
        // Frozen tracks play their files.
        let playing = freeze::playing(project);
        let project = playing.as_ref().unwrap_or(project);
        let grooved = groove::playing(project, |c| {
            let found = c.clip.audio().and_then(|(a, _)| library.analysis.get(&a));
            found.map_or(&[][..], |a| &a.transients)
        });
        let project = grooved.as_ref().unwrap_or(project);
        let tempo = project.tempo.clone();
        let loop_samples = project.loop_on.then(|| {
            (tempo.sample_at(project.loop_brace.start, rate), tempo.sample_at(project.loop_brace.end(), rate))
        });
        let m = &project.metronome;
        let click = ClickPlan {
            on: match (m.on, m.only_while_recording) {
                (false, _) => ClickOn::Never,
                (_, true) => ClickOn::Recording,
                _ => ClickOn::Always,
            },
            accent: click_wave(rate, 1_760.0, 0.5),
            normal: click_wave(rate, 1_320.0, 0.35),
            division: m.division,
        };
        let punch = project.punch_range();
        let punch = (
            punch.0.map_or(i64::MIN, |t| tempo.sample_at(t, rate)),
            punch.1.map_or(i64::MAX, |t| tempo.sample_at(t, rate)),
        );
        let graph =
            GraphPlan::compile(project, rate, opts, library, |t| cache.events(project, t, &tempo, rate, library, opts));
        let meter = project.meter.clone();
        RenderPlan {
            rate,
            tempo,
            tempo_id: cache.tempo_id,
            meter,
            loop_samples,
            scale: project.scale,
            groove: f64::from(project.groove_amount) / 100.0,
            click,
            graph,
            overdub: project.overdub,
            punch,
        }
    }

    /// Transport of a device that hears the song `late` samples behind the start of `chunk`.
    pub fn transport(&self, chunk: &Chunk, late: usize) -> Transport {
        let quarters = |t: Ticks| t.as_quarters();
        // A stopped transport stays where it is.
        let sample = chunk.song - if chunk.playing { late as i64 } else { 0 };
        let at = self.tempo.ticks_at_seconds(sample.max(0) as f64 / self.rate as f64);
        let (start, sig) = self.meter.segment_at(at);
        let bar = sig.bar_len().0;
        let cycle = self.loop_samples.map(|(a, b)| {
            let q = |s: i64| quarters(self.tempo.ticks_at_seconds(s as f64 / self.rate as f64));
            (q(a), q(b))
        });
        Transport {
            playing: chunk.playing,
            rate: self.rate as f64,
            sample,
            position: quarters(at),
            bar: quarters(Ticks(start.0 + (at - start).0.div_euclid(bar) * bar)),
            cycle,
            bpm: self.tempo.bpm_at(at),
            signature: (sig.numerator, sig.denominator),
        }
    }

    /// Length of one click step under `signature`.
    pub fn click_step(division: ClickDivision, signature: Signature) -> Ticks {
        match division {
            ClickDivision::Auto => Ticks::beat(signature.denominator),
            ClickDivision::Note(n) => Ticks::beat(n.max(1)),
        }
    }

    /// First click at or after `t`: its position and whether it starts a bar.
    pub fn next_click(&self, division: ClickDivision, t: Ticks) -> (Ticks, bool) {
        let (start, sig) = self.meter.segment_at(t);
        let step = Self::click_step(division, sig).0;
        let rel = (t - start).0;
        let k = rel.div_euclid(step) + i64::from(rel.rem_euclid(step) != 0);
        let mut at = Ticks(start.0 + k * step);
        if let Some(next) = self.meter.next_change_after(t)
            && at >= next
        {
            at = next;
        }
        let (seg, sig) = self.meter.segment_at(at);
        let accent = (at - seg).0.rem_euclid(sig.bar_len().0) == 0;
        (at, accent)
    }
}
