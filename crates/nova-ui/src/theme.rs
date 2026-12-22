//! Theme tokens. Every colour, size and spacing a widget uses comes from here
//! (`docs/design-ui.md`).

use egui::{Color32, FontFamily, FontId, Stroke};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub window: Color32,
    pub lane: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub text: Color32,
    pub text2: Color32,
    pub text3: Color32,
    pub accent: Color32,
    pub play: Color32,
    pub rec: Color32,
    pub solo: Color32,
    pub automation: Color32,
    /// Envelopes of clips.
    pub modulation: Color32,
    /// One-pixel separators.
    pub line: Color32,
    /// Text drawn on top of `accent` or a track colour.
    pub on_accent: Color32,
    /// Meter colours: normal, near the top, over 0 dBFS.
    pub meter: Color32,
    pub meter_hot: Color32,
    pub meter_clip: Color32,
}

impl Theme {
    pub const DARK: Theme = Theme {
        window: Color32::from_rgb(0x17, 0x18, 0x1B),
        lane: Color32::from_rgb(0x11, 0x12, 0x15),
        panel: Color32::from_rgb(0x1E, 0x20, 0x24),
        raised: Color32::from_rgb(0x29, 0x2C, 0x31),
        text: Color32::from_rgb(0xEC, 0xED, 0xEF),
        text2: Color32::from_rgb(0xA9, 0xAE, 0xB6),
        text3: Color32::from_rgb(0x8E, 0x94, 0x9D),
        accent: Color32::from_rgb(0xF2, 0xC1, 0x4E),
        play: Color32::from_rgb(0x5F, 0xD3, 0x8D),
        rec: Color32::from_rgb(0xFF, 0x5D, 0x5D),
        solo: Color32::from_rgb(0x6F, 0xA8, 0xFF),
        automation: Color32::from_rgb(0xFF, 0x8A, 0x7A),
        modulation: Color32::from_rgb(0x6C, 0xC4, 0xFF),
        line: Color32::from_rgb(0x33, 0x36, 0x3C),
        on_accent: Color32::from_rgb(0x17, 0x18, 0x1B),
        meter: Color32::from_rgb(0x5F, 0xD3, 0x8D),
        meter_hot: Color32::from_rgb(0xF2, 0xC1, 0x4E),
        meter_clip: Color32::from_rgb(0xFF, 0x5D, 0x5D),
    };

    pub fn current(ctx: &egui::Context) -> Theme {
        ctx.data(|d| d.get_temp(egui::Id::NULL)).unwrap_or(Theme::DARK)
    }
}

/// Spacing unit: every gap is a multiple of it.
pub const GRID: f32 = 4.0;
pub const RADIUS: u8 = 4;
pub const RADIUS_DEVICE: u8 = 6;
pub const CONTROL_BAR_HEIGHT: f32 = 10.0 * GRID;
pub const STATUS_BAR_HEIGHT: f32 = 6.0 * GRID;
pub const CONTROL_HEIGHT: f32 = 6.0 * GRID;
pub const METER_WIDTH: f32 = 1.5 * GRID;
pub const SEPARATOR_GAP: f32 = 3.0 * GRID;

pub const SIZE_SMALL: f32 = 11.0;
pub const SIZE_BODY: f32 = 12.0;
pub const SIZE_LARGE: f32 = 13.0;

pub const ICONS_FAMILY: &str = "phosphor";

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn icons(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(ICONS_FAMILY.into()))
}

fn fonts() -> egui::FontDefinitions {
    use std::sync::Arc;
    let mut f = egui::FontDefinitions::empty();
    let add = |f: &mut egui::FontDefinitions, name: &str, bytes: &'static [u8]| {
        f.font_data.insert(name.to_owned(), Arc::new(egui::FontData::from_static(bytes)));
    };
    add(&mut f, "inter", include_bytes!("../assets/fonts/Inter-Regular.ttf"));
    add(&mut f, "jetbrains-mono", include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"));
    f.families.insert(FontFamily::Proportional, vec!["inter".into()]);
    f.families.insert(FontFamily::Monospace, vec!["jetbrains-mono".into(), "inter".into()]);
    // Registers the `phosphor` family and makes it a fallback for proportional text.
    egui_phosphor::add_to_fonts(&mut f, egui_phosphor::Variant::Regular);
    // The icon family must hold Phosphor alone: Inter has glyphs in the private use area too,
    // and would shadow the icons.
    f.families.insert(FontFamily::Name(ICONS_FAMILY.into()), vec![ICONS_FAMILY.into()]);
    f
}

/// Installs fonts and style. Call once per context.
pub fn install(ctx: &egui::Context, theme: Theme) {
    ctx.set_fonts(fonts());
    ctx.data_mut(|d| d.insert_temp(egui::Id::NULL, theme));
    let mut style = (*ctx.global_style()).clone();
    use egui::TextStyle as T;
    style.text_styles = [
        (T::Small, body(SIZE_SMALL)),
        (T::Body, body(SIZE_BODY)),
        (T::Button, body(SIZE_BODY)),
        (T::Heading, body(SIZE_LARGE)),
        (T::Monospace, mono(SIZE_BODY)),
    ]
    .into();
    let s = &mut style.spacing;
    s.item_spacing = egui::vec2(GRID * 2.0, GRID);
    s.button_padding = egui::vec2(GRID * 2.0, GRID);
    s.interact_size = egui::vec2(GRID * 6.0, CONTROL_HEIGHT);
    s.window_margin = egui::Margin::same((GRID * 4.0) as i8);
    s.menu_margin = egui::Margin::same((GRID * 2.0) as i8);
    style.animation_time = 0.1;
    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.override_text_color = None;
    v.panel_fill = theme.panel;
    v.window_fill = theme.raised;
    v.extreme_bg_color = theme.lane;
    v.faint_bg_color = theme.panel;
    v.window_stroke = Stroke::new(1.0, theme.line);
    v.window_corner_radius = egui::CornerRadius::same(RADIUS_DEVICE);
    v.menu_corner_radius = egui::CornerRadius::same(RADIUS_DEVICE);
    v.selection.bg_fill = theme.accent;
    v.selection.stroke = Stroke::new(1.0, theme.on_accent);
    v.hyperlink_color = theme.accent;
    v.warn_fg_color = theme.accent;
    v.error_fg_color = theme.rec;
    let w = &mut v.widgets;
    for (wv, bg, fg) in [
        (&mut w.noninteractive, theme.panel, theme.text2),
        (&mut w.inactive, theme.raised, theme.text),
        (&mut w.hovered, theme.raised.gamma_multiply(1.25), theme.text),
        (&mut w.active, theme.lane, theme.accent),
        (&mut w.open, theme.lane, theme.text),
    ] {
        wv.bg_fill = bg;
        wv.weak_bg_fill = bg;
        wv.fg_stroke = Stroke::new(1.0, fg);
        wv.bg_stroke = Stroke::new(1.0, theme.line);
        wv.corner_radius = egui::CornerRadius::same(RADIUS);
        wv.expansion = 0.0;
    }
    w.noninteractive.bg_stroke = Stroke::new(1.0, theme.line);
    w.hovered.bg_stroke = Stroke::new(1.0, theme.text3);
    w.active.bg_stroke = Stroke::new(1.0, theme.accent);
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_global_style(style);
}

/// Track colour `i` of 24: OKLCH hues every 15°, lightness 0.76, chroma 0.12.
pub fn track_color(i: u8) -> Color32 {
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

/// Linear mix of two colours: `t` = 0 gives `a`.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// Height (0..1) of a fade curve halfway along the fade.
pub fn fade_point(curve: f32, _rising: bool) -> f32 {
    0.5f32.powf(4f32.powf(curve))
}
