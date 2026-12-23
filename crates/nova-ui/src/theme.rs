//! Theme tokens. Every colour, size and spacing a widget uses comes from here
//! (`docs/design-ui.md`).

use egui::{Color32, FontFamily, FontId, Stroke};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub window: Color32,
    pub lane: Color32,
    pub panel: Color32,
    pub raised: Color32,
    /// Buttons and fields: they stand out by their fill, not by an outline.
    pub control: Color32,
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
    /// Text drawn on top of `accent`.
    pub on_accent: Color32,
    /// Under the mouse.
    pub hover: Color32,
    /// What brings a colour forward: light on dark, dark on light.
    pub lift: Color32,
    /// How far waveforms are from the colour of their clip, towards `INK`.
    pub wave: f32,
    /// Meter colours: normal, near the top, over 0 dBFS.
    pub meter: Color32,
    pub meter_hot: Color32,
    pub meter_clip: Color32,
}

/// What is written and drawn on the colour of a track.
pub const INK: Color32 = Theme::DARK.on_accent;

impl Theme {
    pub const DARK: Theme = Theme {
        window: Color32::from_rgb(0x08, 0x09, 0x0B),
        lane: Color32::from_rgb(0x10, 0x11, 0x14),
        panel: Color32::from_rgb(0x17, 0x18, 0x1C),
        raised: Color32::from_rgb(0x1E, 0x1F, 0x24),
        control: Color32::from_rgb(0x28, 0x2A, 0x31),
        text: Color32::from_rgb(0xED, 0xEE, 0xF2),
        text2: Color32::from_rgb(0xA8, 0xAB, 0xB6),
        text3: Color32::from_rgb(0x8B, 0x8E, 0x9A),
        accent: Color32::from_rgb(0x93, 0xA1, 0xFF),
        play: Color32::from_rgb(0x4A, 0xDE, 0x80),
        rec: Color32::from_rgb(0xFF, 0x5C, 0x62),
        solo: Color32::from_rgb(0xF6, 0xC4, 0x53),
        automation: Color32::from_rgb(0xFF, 0x8A, 0x7A),
        modulation: Color32::from_rgb(0x6C, 0xC4, 0xFF),
        line: Color32::from_rgb(0x2A, 0x2C, 0x33),
        on_accent: Color32::from_rgb(0x12, 0x13, 0x18),
        hover: Color32::from_rgb(0x34, 0x37, 0x41),
        lift: Color32::WHITE,
        wave: 0.72,
        meter: Color32::from_rgb(0x4A, 0xDE, 0x80),
        meter_hot: Color32::from_rgb(0xF6, 0xC4, 0x53),
        meter_clip: Color32::from_rgb(0xFF, 0x5C, 0x62),
    };

    pub const LIGHT: Theme = Theme {
        window: Color32::from_rgb(0xD9, 0xDB, 0xE1),
        lane: Color32::from_rgb(0xF8, 0xF8, 0xFA),
        panel: Color32::from_rgb(0xED, 0xEE, 0xF2),
        raised: Color32::from_rgb(0xFF, 0xFF, 0xFF),
        control: Color32::from_rgb(0xE0, 0xE2, 0xE8),
        text: Color32::from_rgb(0x18, 0x1A, 0x20),
        text2: Color32::from_rgb(0x48, 0x4C, 0x57),
        text3: Color32::from_rgb(0x59, 0x5D, 0x69),
        accent: Color32::from_rgb(0x44, 0x50, 0xC8),
        play: Color32::from_rgb(0x17, 0x70, 0x3D),
        rec: Color32::from_rgb(0xC0, 0x2A, 0x2A),
        solo: Color32::from_rgb(0x8A, 0x5A, 0x00),
        automation: Color32::from_rgb(0xB8, 0x39, 0x2B),
        modulation: Color32::from_rgb(0x1D, 0x6F, 0xA5),
        line: Color32::from_rgb(0xCF, 0xD2, 0xDA),
        on_accent: Color32::WHITE,
        hover: Color32::from_rgb(0xD2, 0xD5, 0xDE),
        lift: Color32::from_rgb(0x18, 0x1A, 0x20),
        wave: 0.72,
        meter: Color32::from_rgb(0x2B, 0x9A, 0x5B),
        meter_hot: Color32::from_rgb(0xC4, 0x86, 0x0A),
        meter_clip: Color32::from_rgb(0xD0, 0x31, 0x31),
    };

    /// After its lanes, where the song is.
    pub fn is_light(&self) -> bool {
        contrast(self.lane, Color32::BLACK) > contrast(self.lane, Color32::WHITE)
    }

    /// Text that is read on `fill`, a track colour for instance.
    pub fn ink(&self, fill: Color32) -> Color32 {
        if contrast(INK, fill) >= contrast(Color32::WHITE, fill) { INK } else { Color32::WHITE }
    }

    /// Behind something that is on, without shouting: `color` over a control.
    pub fn tint(&self, color: Color32) -> Color32 {
        mix(self.control, color, 0.2)
    }

    /// The cap of a fader: the brightest thing on a strip, in both themes.
    pub fn fader(&self) -> Color32 {
        Color32::from_rgb(0xF6, 0xF4, 0xEE)
    }

    pub fn current(ctx: &egui::Context) -> Theme {
        ctx.data(|d| d.get_temp(egui::Id::NULL)).unwrap_or(Theme::DARK)
    }
}

/// Spacing unit: every gap is a multiple of it.
pub const GRID: f32 = 4.0;
pub const RADIUS: u8 = 6;
pub const RADIUS_CLIP: u8 = 4;
pub const RADIUS_DEVICE: u8 = 10;
pub const RADIUS_PANE: u8 = 10;
/// Around each pane: the window shows between two of them.
pub const MARGIN: f32 = GRID / 2.0;
pub const CONTROL_BAR_HEIGHT: f32 = 12.0 * GRID;
pub const STATUS_BAR_HEIGHT: f32 = 6.0 * GRID;
pub const CONTROL_HEIGHT: f32 = 6.0 * GRID;
pub const SEPARATOR_GAP: f32 = 3.0 * GRID;
pub const METER_WIDTH: f32 = 1.5 * GRID;

/// Marks of a scale.
pub const SIZE_TINY: f32 = 9.0;
pub const SIZE_SMALL: f32 = 11.0;
pub const SIZE_BODY: f32 = 12.0;
pub const SIZE_LARGE: f32 = 13.0;
/// Where the song is.
pub const SIZE_READOUT: f32 = 16.0;

pub const ICONS_FAMILY: &str = "phosphor";
const SOLID_FAMILY: &str = "phosphor-fill";
const STRONG_FAMILY: &str = "strong";

/// Numbers: all digits have the same width, so that they do not move as they change.
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn icons(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(ICONS_FAMILY.into()))
}

/// The same icons, filled: the transport.
pub fn solid_icons(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SOLID_FAMILY.into()))
}

/// Names and titles.
pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(STRONG_FAMILY.into()))
}

fn fonts() -> egui::FontDefinitions {
    use std::sync::Arc;
    let mut f = egui::FontDefinitions::empty();
    let add = |f: &mut egui::FontDefinitions, name: &str, bytes: &'static [u8]| {
        f.font_data.insert(name.to_owned(), Arc::new(egui::FontData::from_static(bytes)));
    };
    add(&mut f, "inter", include_bytes!("../assets/fonts/Inter-Medium.ttf"));
    add(&mut f, "inter-strong", include_bytes!("../assets/fonts/Inter-SemiBold.ttf"));
    // Inter with its tabular digits in the place of the usual ones.
    add(&mut f, "digits", include_bytes!("../assets/fonts/NovaDigits.ttf"));
    f.families.insert(FontFamily::Proportional, vec!["inter".into()]);
    f.families.insert(FontFamily::Monospace, vec!["digits".into(), "inter".into()]);
    // Registers the `phosphor` family and makes it a fallback for proportional text.
    egui_phosphor::add_to_fonts(&mut f, egui_phosphor::Variant::Regular);
    f.families.insert(FontFamily::Name(STRONG_FAMILY.into()), vec!["inter-strong".into(), ICONS_FAMILY.into()]);
    // The icon families must hold Phosphor alone: Inter has glyphs in the private use area too,
    // and would shadow the icons.
    f.families.insert(FontFamily::Name(ICONS_FAMILY.into()), vec![ICONS_FAMILY.into()]);
    let tweak = egui::FontTweak { y_offset_factor: 0.1, ..Default::default() };
    let solid = egui::FontData::from_static(egui_phosphor::Variant::Fill.font_bytes()).tweak(tweak);
    f.font_data.insert(SOLID_FAMILY.into(), Arc::new(solid));
    f.families.insert(FontFamily::Name(SOLID_FAMILY.into()), vec![SOLID_FAMILY.into()]);
    f
}

/// Installs the fonts. Call once per context.
pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    // The keymap has the keys for it.
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
}

/// Uses `theme` from now on, with or without motion.
pub fn dress(ctx: &egui::Context, theme: Theme, animate: bool) {
    let worn = (theme, animate);
    if ctx.data(|d| d.get_temp::<(Theme, bool)>(egui::Id::NULL)) == Some(worn) {
        return;
    }
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::NULL, theme);
        d.insert_temp(egui::Id::NULL, worn);
    });
    let light = theme.is_light();
    let mut style = (*ctx.global_style()).clone();
    use egui::TextStyle as T;
    style.text_styles = [
        (T::Small, body(SIZE_SMALL)),
        (T::Body, body(SIZE_BODY)),
        (T::Button, body(SIZE_BODY)),
        (T::Heading, strong(SIZE_LARGE)),
        (T::Monospace, mono(SIZE_BODY)),
    ]
    .into();
    let s = &mut style.spacing;
    s.item_spacing = egui::vec2(GRID * 2.0, GRID);
    s.button_padding = egui::vec2(GRID * 2.0, GRID);
    s.interact_size = egui::vec2(GRID * 6.0, CONTROL_HEIGHT);
    s.window_margin = egui::Margin::same((GRID * 4.0) as i8);
    s.menu_margin = egui::Margin::same((GRID * 2.0) as i8);
    style.animation_time = if animate { 0.1 } else { 0.0 };
    let v = &mut style.visuals;
    *v = if light { egui::Visuals::light() } else { egui::Visuals::dark() };
    v.override_text_color = None;
    v.panel_fill = theme.panel;
    v.window_fill = theme.raised;
    v.extreme_bg_color = theme.lane;
    v.faint_bg_color = theme.panel;
    v.window_stroke = Stroke::new(1.0, theme.line);
    v.window_corner_radius = egui::CornerRadius::same(RADIUS_PANE);
    v.menu_corner_radius = egui::CornerRadius::same(RADIUS_PANE);
    v.window_shadow = egui::Shadow {
        offset: [0, 8],
        blur: 32,
        spread: 0,
        color: Color32::from_black_alpha(if light { 50 } else { 150 }),
    };
    v.popup_shadow = v.window_shadow;
    v.selection.bg_fill = theme.tint(theme.accent);
    v.selection.stroke = Stroke::new(1.0, theme.accent);
    v.hyperlink_color = theme.accent;
    v.warn_fg_color = theme.accent;
    v.error_fg_color = theme.rec;
    let w = &mut v.widgets;
    for (wv, bg, fg) in [
        (&mut w.noninteractive, theme.panel, theme.text2),
        (&mut w.inactive, theme.control, theme.text),
        (&mut w.hovered, theme.hover, theme.text),
        (&mut w.active, theme.hover, theme.accent),
        (&mut w.open, theme.hover, theme.text),
    ] {
        // Boxes and rails have no text to show where they are.
        wv.bg_fill = if bg == theme.panel { bg } else { mix(bg, theme.text3, 0.3) };
        wv.weak_bg_fill = bg;
        wv.fg_stroke = Stroke::new(1.0, fg);
        wv.bg_stroke = Stroke::NONE;
        wv.corner_radius = egui::CornerRadius::same(RADIUS);
        wv.expansion = 0.0;
    }
    // Separators, and the outline of the field that is written in.
    w.noninteractive.bg_stroke = Stroke::new(1.0, theme.line);
    ctx.set_theme(if light { egui::Theme::Light } else { egui::Theme::Dark });
    ctx.set_global_style(style);
}

/// Track colour `i` of 24: OKLCH hues every 15°, lightness 0.76, chroma 0.135.
pub fn track_color(i: u8) -> Color32 {
    let h = (i % 24) as f32 * 15.0_f32.to_radians();
    let (l, c) = (0.76f32, 0.135f32);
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

/// Contrast ratio of WCAG 2, from 1 to 21.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let light = |c: Color32| {
        let l = |x: u8| {
            let x = x as f32 / 255.0;
            if x <= 0.040_45 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * l(c.r()) + 0.7152 * l(c.g()) + 0.0722 * l(c.b())
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Linear mix of two colours: `t` = 0 gives `a`.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// `c`, moved towards black or white until it can be read on all of `backs`.
pub fn readable(c: Color32, backs: &[Color32], least: f32) -> Color32 {
    let worst = |c: Color32| backs.iter().map(|b| contrast(c, *b)).fold(f32::MAX, f32::min);
    let end = if worst(Color32::WHITE) > worst(Color32::BLACK) { Color32::WHITE } else { Color32::BLACK };
    (0..=20).map(|i| mix(c, end, i as f32 / 20.0)).find(|c| worst(*c) >= least).unwrap_or(end)
}

/// Height (0..1) of a fade curve halfway along the fade.
pub fn fade_point(curve: f32, _rising: bool) -> f32 {
    0.5f32.powf(4f32.powf(curve))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_readable_in_both_themes() {
        for t in [Theme::DARK, Theme::LIGHT] {
            for back in [t.lane, t.panel, t.raised] {
                for (text, least) in [(t.text, 7.0), (t.text2, 4.5), (t.text3, 4.5), (t.accent, 4.5), (t.rec, 4.5)] {
                    let c = contrast(text, back);
                    assert!(c >= least, "{text:?} on {back:?}: {c:.2}");
                }
            }
            for fill in [t.accent, t.play, t.rec, t.solo] {
                assert!(contrast(t.on_accent, fill) >= 4.5, "on {fill:?}: {:.2}", contrast(t.on_accent, fill));
            }
            for k in 0..24 {
                assert!(contrast(t.ink(track_color(k)), track_color(k)) >= 4.5);
            }
        }
    }
}
