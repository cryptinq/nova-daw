// Whole clip (rounded body, title bar, two-tone waveform), one instanced quad per visible clip.
// Peaks live in one storage buffer as a mip pyramid per source: level l holds one
// (min, max, rms, _) texel per BASE << l frames.

const BASE: f32 = 16.0;
const LEVELS: u32 = 12u;

struct Globals {
    canvas_px: vec2<f32>,   // size of the callback viewport in physical pixels
    _pad: vec2<f32>,
};

struct Instance {
    @location(0) rect: vec4<f32>,        // x0, y0, x1, y1 in viewport pixels
    @location(1) start_sample: f32,      // source sample under the clip's visible left edge
    @location(2) samples_per_px: f32,
    @location(3) source: u32,
    @location(4) peak_color: u32,        // premultiplied sRGB, RGBA8
    @location(5) rms_color: u32,
    @location(6) source_len: f32,        // in frames; outside the file only the body shows
    @location(7) title_color: u32,
    @location(8) body_color: u32,
    @location(9) title_h: f32,           // px
    @location(10) radius: f32,           // px
    @location(11) amp: f32,              // display gain (clip gain times waveform zoom)
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var<storage, read> peaks: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> levels: array<vec2<u32>>; // (offset, len) per source*LEVELS+l

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) @interpolate(flat) start_sample: f32,
    @location(2) @interpolate(flat) spp: f32,
    @location(3) @interpolate(flat) source: u32,
    @location(4) @interpolate(flat) peak_color: vec4<f32>,
    @location(5) @interpolate(flat) rms_color: vec4<f32>,
    @location(6) @interpolate(flat) height: f32,
    @location(7) @interpolate(flat) source_len: f32,
    @location(8) @interpolate(flat) title_color: vec4<f32>,
    @location(9) @interpolate(flat) body_color: vec4<f32>,
    @location(10) @interpolate(flat) title_h: f32,
    @location(11) @interpolate(flat) radius: f32,
    @location(12) @interpolate(flat) width: f32,
    @location(13) @interpolate(flat) amp: f32,
};

fn unpack(c: u32) -> vec4<f32> {
    return vec4<f32>(f32(c & 255u), f32((c >> 8u) & 255u), f32((c >> 16u) & 255u), f32(c >> 24u)) / 255.0;
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, inst: Instance) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    );
    let c = corners[vi];
    let size = inst.rect.zw - inst.rect.xy;
    let p = inst.rect.xy + c * size;
    var out: VsOut;
    out.pos = vec4<f32>(p.x / globals.canvas_px.x * 2.0 - 1.0, 1.0 - p.y / globals.canvas_px.y * 2.0, 0.0, 1.0);
    out.local = c * size;
    out.start_sample = inst.start_sample;
    out.spp = inst.samples_per_px;
    out.source = inst.source;
    out.peak_color = unpack(inst.peak_color);
    out.rms_color = unpack(inst.rms_color);
    out.height = size.y;
    out.source_len = inst.source_len;
    out.title_color = unpack(inst.title_color);
    out.body_color = unpack(inst.body_color);
    out.title_h = inst.title_h;
    out.radius = inst.radius;
    out.width = size.x;
    out.amp = inst.amp;
    return out;
}

fn rounded_coverage(p: vec2<f32>, size: vec2<f32>, r: f32) -> f32 {
    let q = abs(p - size * 0.5) - (size * 0.5 - vec2<f32>(r));
    let d = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
    return clamp(0.5 - d, 0.0, 1.0);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let cov = rounded_coverage(in.local, vec2<f32>(in.width, in.height), in.radius);
    if (cov <= 0.0) {
        discard;
    }
    if (in.local.y < in.title_h) {
        return in.title_color * cov;
    }
    let band_h = in.height - in.title_h;
    let x = floor(in.local.x);
    let a = in.start_sample + x * in.spp;
    let b = a + in.spp;
    if (b <= 0.0 || a >= in.source_len) {
        return in.body_color * cov;
    }
    // Coarsest level whose texel still covers at most one pixel.
    let l = u32(clamp(floor(log2(max(in.spp / BASE, 1.0))), 0.0, f32(LEVELS - 1u)));
    let lv = levels[in.source * LEVELS + l];
    let texel = BASE * exp2(f32(l));
    var lo = 1.0;
    var hi = -1.0;
    var rms = 0.0;
    let i0 = floor(a / texel);
    let i1 = max(floor((b - 0.0001) / texel), i0);
    let len_t = f32(lv.y);
    for (var i = max(i0, 0.0); i <= i1 && i < i0 + 4.0 && i < len_t; i = i + 1.0) {
        let t = peaks[lv.x + u32(i)];
        lo = min(lo, t.x * in.amp);
        hi = max(hi, t.y * in.amp);
        rms = max(rms, t.z * in.amp);
    }
    // y: +1 at the top of the waveform band, -1 at the bottom.
    let y = 1.0 - 2.0 * (in.local.y - in.title_h + 0.5) / band_h;
    let px = 2.0 / band_h; // one pixel in normalized units: never let a peak vanish
    var c = in.body_color;
    if (y >= lo - px && y <= hi + px) {
        c = in.peak_color;
        if (abs(y) <= rms + px * 0.5) {
            c = in.rms_color;
        }
    }
    return c * cov;
}
