//! Throwaway spike: arrangement canvas with 50 tracks x 60 clips and two-tone waveforms.
//!
//! Waveforms are drawn by a wgpu paint callback from a peak pyramid uploaded once
//! (`gpu.rs`, `waveform.wgsl`). The egui side only paints lanes, clip bodies and names.
//! `Mode::CpuMesh` rebuilds the waveform as egui meshes every frame, for comparison with
//! the reference measurement in `docs/architecture.md`.

pub mod gpu;

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Vec2, pos2, vec2};

pub const RATE: f32 = 48_000.0;
pub const TRACKS: usize = 50;
pub const CLIPS_PER_TRACK: usize = 60;
pub const SOURCES: usize = 20;
pub const SOURCE_SECONDS: f32 = 8.0;
pub const BASE: usize = 16;
pub const LEVELS: usize = 12;

pub const LANE: Color32 = Color32::from_rgb(0x11, 0x12, 0x15);
pub const WINDOW: Color32 = Color32::from_rgb(0x17, 0x18, 0x1B);
pub const GRID: Color32 = Color32::from_rgb(0x1E, 0x20, 0x24);
const TITLE_H: f32 = 11.0;

/// One audio file's peak pyramid: level `l` holds one (min, max, rms, 0) per `BASE << l` samples.
#[derive(Debug)]
pub struct Source {
    pub levels: Vec<Vec<[f32; 4]>>,
    pub len_samples: usize,
}

#[derive(Debug, Clone)]
pub struct Clip {
    pub start: f32, // seconds
    pub len: f32,   // seconds
    pub offset: f32, // seconds into the source
    pub source: usize,
    pub name: String,
}

#[derive(Debug)]
pub struct Track {
    pub color: Color32,
    pub clips: Vec<Clip>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Gpu,
    CpuMesh,
}

#[derive(Debug)]
pub struct Arrangement {
    pub sources: Vec<Source>,
    pub tracks: Vec<Track>,
    pub length: f32,
    /// Horizontal zoom, points per second.
    pub pts_per_sec: f32,
    /// Left edge of the view, seconds.
    pub scroll_x: f32,
    /// Top edge of the view, points.
    pub scroll_y: f32,
    pub track_h: f32,
    pub mode: Mode,
    /// Statistics of the last frame.
    pub visible_clips: usize,
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
    }
}

fn synth(kind: usize, rng: &mut Rng) -> Vec<f32> {
    let n = (RATE * SOURCE_SECONDS) as usize;
    let mut s = vec![0.0f32; n];
    let beat = (RATE * 0.5) as usize;
    for (i, v) in s.iter_mut().enumerate() {
        let t = i as f32 / RATE;
        let tb = (i % beat) as f32 / RATE;
        *v = match kind % 5 {
            0 => (std::f32::consts::TAU * (50.0 + 120.0 * (-tb * 30.0).exp()) * tb).sin() * (-tb * 8.0).exp(),
            1 => rng.next() * (-((i % (beat / 2)) as f32 / RATE) * 40.0).exp() * 0.6,
            2 => (std::f32::consts::TAU * 220.0 * t).sin() * (0.5 + 0.4 * (t * 1.3).sin()) * 0.7,
            3 => ((t * 110.0).fract() * 2.0 - 1.0) * (-tb * 3.0).exp() * 0.8,
            _ => (rng.next() * 0.3 + (std::f32::consts::TAU * 330.0 * t).sin() * 0.4) * (0.6 + 0.4 * (t * 0.25).sin()),
        };
    }
    s
}

fn pyramid(samples: &[f32]) -> Vec<Vec<[f32; 4]>> {
    let mut levels = Vec::with_capacity(LEVELS);
    let base: Vec<[f32; 4]> = samples
        .chunks(BASE)
        .map(|c| {
            let lo = c.iter().copied().fold(f32::MAX, f32::min);
            let hi = c.iter().copied().fold(f32::MIN, f32::max);
            let rms = (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt();
            [lo, hi, rms, 0.0]
        })
        .collect();
    levels.push(base);
    while levels.len() < LEVELS {
        let prev = levels.last().map(Vec::as_slice).unwrap_or_default();
        let next: Vec<[f32; 4]> = prev
            .chunks(2)
            .map(|c| {
                let lo = c.iter().map(|t| t[0]).fold(f32::MAX, f32::min);
                let hi = c.iter().map(|t| t[1]).fold(f32::MIN, f32::max);
                let ms = c.iter().map(|t| t[2] * t[2]).sum::<f32>() / c.len() as f32;
                [lo, hi, ms.sqrt(), 0.0]
            })
            .collect();
        levels.push(next);
    }
    levels
}

/// Track colour: OKLCH with L 0.76, C 0.12, one hue every 15 degrees (docs/design-ui.md).
pub fn track_color(i: usize) -> Color32 {
    let h = (i % 24) as f32 * 15.0_f32.to_radians();
    let (l, c) = (0.76f32, 0.12f32);
    let (a, b) = (c * h.cos(), c * h.sin());
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    let r = 4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3;
    let g = -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3;
    let bl = -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3;
    let enc = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        let y = if x <= 0.003_130_8 { 12.92 * x } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
        (y * 255.0).round() as u8
    };
    Color32::from_rgb(enc(r), enc(g), enc(bl))
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

impl Arrangement {
    pub fn new(mode: Mode) -> Self {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let sources: Vec<Source> = (0..SOURCES)
            .map(|k| {
                let s = synth(k, &mut rng);
                Source { len_samples: s.len(), levels: pyramid(&s) }
            })
            .collect();
        let names = ["Kick", "Hats", "Pad", "Bass", "Texture", "Vox", "Perc", "Lead"];
        let mut length: f32 = 0.0;
        let tracks = (0..TRACKS)
            .map(|t| {
                let mut at = (rng.next().abs() * 2.0).floor() * 0.5;
                let clips = (0..CLIPS_PER_TRACK)
                    .map(|c| {
                        let len = 1.0 + (rng.next().abs() * 4.0).floor() * 0.5;
                        let clip = Clip {
                            start: at,
                            len,
                            offset: (rng.next().abs() * 6.0).floor() * 0.5,
                            source: (t * 7 + c) % SOURCES,
                            name: format!("{} {}", names[(t + c) % names.len()], c + 1),
                        };
                        at += len + if rng.next() > 0.6 { 0.5 } else { 0.0 };
                        clip
                    })
                    .collect::<Vec<_>>();
                length = length.max(at);
                Track { color: track_color(t * 5), clips }
            })
            .collect();
        Self {
            sources,
            tracks,
            length,
            pts_per_sec: 10.0,
            scroll_x: 0.0,
            scroll_y: 0.0,
            track_h: 28.0,
            mode,
            visible_clips: 0,
        }
    }

    /// Fit the whole arrangement and every track into `size`.
    pub fn fit(&mut self, size: Vec2) {
        self.pts_per_sec = size.x / self.length;
        self.track_h = (size.y / TRACKS as f32).floor();
        self.scroll_x = 0.0;
        self.scroll_y = 0.0;
    }

    /// Zoom around `anchor_x` (points from the canvas left edge).
    pub fn zoom(&mut self, factor: f32, anchor_x: f32) {
        let t = self.scroll_x + anchor_x / self.pts_per_sec;
        self.pts_per_sec = (self.pts_per_sec * factor).clamp(0.5, 48_000.0);
        self.scroll_x = (t - anchor_x / self.pts_per_sec).max(0.0);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        if response.hovered() {
            let (zoom, scroll, hover) =
                ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta(), i.pointer.hover_pos()));
            if zoom != 1.0 {
                let ax = hover.map_or(rect.width() / 2.0, |p| p.x - rect.left());
                self.zoom(zoom, ax);
            }
            self.scroll_x = (self.scroll_x - scroll.x / self.pts_per_sec).max(0.0);
            let max_y = (TRACKS as f32 * self.track_h - rect.height()).max(0.0);
            self.scroll_y = (self.scroll_y - scroll.y).clamp(0.0, max_y);
        }
        self.paint(ui, rect);
    }

    pub fn paint(&mut self, ui: &egui::Ui, rect: Rect) {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, LANE);
        let ppp = ui.ctx().pixels_per_point();
        let t0 = self.scroll_x;
        let t1 = t0 + rect.width() / self.pts_per_sec;
        let first = (self.scroll_y / self.track_h).floor().max(0.0) as usize;
        let font = egui::FontId::proportional(10.0);
        let mut instances = Vec::new();
        let mut names = Vec::new();
        let mut mesh = egui::Mesh::default();
        let mut visible = 0;
        for (ti, track) in self.tracks.iter().enumerate().skip(first) {
            let y = rect.top() + ti as f32 * self.track_h - self.scroll_y;
            if y > rect.bottom() {
                break;
            }
            painter.hline(rect.x_range(), y + self.track_h - 0.5, egui::Stroke::new(1.0, GRID));
            let body = mix(track.color, LANE, 0.72);
            let peak = mix(track.color, LANE, 0.05);
            let rms = mix(track.color, Color32::WHITE, 0.45);
            for clip in &track.clips {
                if clip.start + clip.len < t0 || clip.start > t1 {
                    continue;
                }
                visible += 1;
                let x0 = rect.left() + (clip.start - t0) * self.pts_per_sec;
                let x1 = rect.left() + (clip.start + clip.len - t0) * self.pts_per_sec;
                let r = Rect::from_min_max(pos2(x0, y + 1.0), pos2(x1, y + self.track_h - 1.0));
                let title = Rect::from_min_max(r.min, pos2(r.right(), r.top() + TITLE_H));
                // Names start at the visible left edge, like a sticky label.
                let label = Rect::from_min_max(pos2(title.left().max(rect.left()), title.top()), title.max);
                names.push((label, ti, &clip.name));
                match self.mode {
                    Mode::Gpu => instances.push(gpu::Instance {
                        rect: [
                            (r.left() - rect.left()) * ppp,
                            (r.top() - rect.top()) * ppp,
                            (r.right() - rect.left()) * ppp,
                            (r.bottom() - rect.top()) * ppp,
                        ],
                        start_sample: clip.offset * RATE,
                        samples_per_px: RATE / (self.pts_per_sec * ppp),
                        source: clip.source as u32,
                        peak_color: u32::from_le_bytes(peak.to_array()),
                        rms_color: u32::from_le_bytes(rms.to_array()),
                        source_len: self.sources[clip.source].len_samples as f32,
                        title_color: u32::from_le_bytes(track.color.to_array()),
                        body_color: u32::from_le_bytes(body.to_array()),
                        title_h: TITLE_H * ppp,
                        radius: 2.0 * ppp,
                    }),
                    Mode::CpuMesh => {
                        painter.rect_filled(r, 2.0, body);
                        painter.rect_filled(title, egui::CornerRadius { nw: 2, ne: 2, sw: 0, se: 0 }, track.color);
                        let wave = Rect::from_min_max(pos2(r.left(), title.bottom()), r.max).intersect(rect);
                        if wave.width() > 0.0 && wave.height() >= 2.0 {
                            let left_t = clip.offset + (wave.left() - x0) / self.pts_per_sec;
                            self.mesh_wave(&mut mesh, wave, left_t, clip.source, ppp, peak, rms);
                        }
                    }
                }
            }
        }
        self.visible_clips = visible;
        match self.mode {
            Mode::Gpu => {
                painter.add(eframe::egui_wgpu::Callback::new_paint_callback(
                    rect,
                    gpu::WaveCallback { instances, canvas_px: [rect.width() * ppp, rect.height() * ppp] },
                ));
            }
            Mode::CpuMesh => {
                painter.add(egui::Shape::mesh(mesh));
            }
        }
        // Names after the clips, so they are drawn on top of the callback.
        for (label, _track, name) in names {
            self.paint_name(&painter, &font, name, label);
        }
    }

    /// Clip names are cut, not wrapped: lay out the longest prefix that fits, so that
    /// egui's galley cache stays warm while zooming.
    fn paint_name(&self, painter: &egui::Painter, font: &egui::FontId, name: &str, title: Rect) {
        let avail = title.width() - 6.0;
        if avail < 6.0 || title.height() < 9.0 {
            return;
        }
        let full = painter.layout_no_wrap(name.to_owned(), font.clone(), Color32::BLACK);
        let galley = if full.size().x <= avail {
            full
        } else {
            let n = full.rows[0].glyphs.iter().take_while(|g| g.max_x() <= avail).count();
            if n == 0 {
                return;
            }
            let cut: String = name.chars().take(n).collect();
            painter.layout_no_wrap(cut, font.clone(), Color32::BLACK)
        };
        let pos = Pos2::new(title.left() + 3.0, title.center().y - galley.size().y / 2.0);
        painter.galley(pos, galley, Color32::BLACK);
    }

    #[allow(clippy::too_many_arguments)]
    fn mesh_wave(&self, mesh: &mut egui::Mesh, wave: Rect, left_t: f32, source: usize, ppp: f32, peak: Color32, rms: Color32) {
        let src = &self.sources[source];
        let spp = RATE / (self.pts_per_sec * ppp);
        let l = ((spp / BASE as f32).max(1.0).log2().floor() as usize).min(LEVELS - 1);
        let lv = &src.levels[l];
        let texel = (BASE << l) as f32;
        let cols = (wave.width() * ppp).ceil() as usize;
        let mid = wave.center().y;
        let half = wave.height() / 2.0;
        for c in 0..cols {
            let a = left_t * RATE + c as f32 * spp;
            let i = ((a / texel) as usize) % lv.len();
            let t = lv[i];
            let x = wave.left() + c as f32 / ppp;
            let w = 1.0 / ppp;
            mesh.add_colored_rect(Rect::from_min_max(pos2(x, mid - t[1] * half), pos2(x + w, mid - t[0] * half)), peak);
            mesh.add_colored_rect(Rect::from_min_max(pos2(x, mid - t[2] * half), pos2(x + w, mid + t[2] * half)), rms);
        }
    }
}

pub fn central(ui: &mut egui::Ui, arr: &mut Arrangement) {
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(WINDOW))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            arr.ui(ui);
        });
}
