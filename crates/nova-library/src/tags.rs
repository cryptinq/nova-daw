//! Tags: written `Group/Name`. Some are found in the names of files.

/// Files longer than this are songs or stems: they get no tags of their own.
const LONGEST: f64 = 60.0;
/// A sound without a name that says so is played once when it is this short.
const ONE_SHOT: f64 = 1.5;

pub const LOOP: &str = "Type/Loop";
pub const ONE_SHOT_TAG: &str = "Type/One Shot";

/// Words of file names, and what they say.
const WORDS: [(&[&str], &str); 34] = [
    (&["loop", "loops"], LOOP),
    (&["oneshot", "oneshots", "shot", "shots", "hit", "hits"], ONE_SHOT_TAG),
    (&["kick", "kicks", "kik", "bd", "bassdrum"], "Drums/Kick"),
    (&["snare", "snares", "snr", "sd", "sn"], "Drums/Snare"),
    (&["clap", "claps", "clp"], "Drums/Clap"),
    (&["hat", "hats", "hihat", "hihats", "hh", "ch", "oh", "chh", "ohh"], "Drums/Hi-Hat"),
    (&["cymbal", "cymbals", "crash", "ride", "cym", "splash"], "Drums/Cymbal"),
    (&["tom", "toms"], "Drums/Tom"),
    (&["rim", "rimshot", "rims", "sidestick"], "Drums/Rim"),
    (&["perc", "percs", "percussion", "conga", "bongo", "tambourine", "cowbell", "clave"], "Drums/Percussion"),
    (&["shaker", "shakers", "maraca", "maracas", "cabasa"], "Drums/Shaker"),
    (&["break", "breaks", "breakbeat", "breakbeats"], "Drums/Break"),
    (&["drum", "drums", "beat", "beats", "drumloop"], "Drums/Drums"),
    (&["bass", "basses", "bassline", "sub", "808", "reese"], "Sounds/Bass"),
    (&["lead", "leads"], "Sounds/Lead"),
    (&["pad", "pads", "atmo", "atmos", "atmosphere"], "Sounds/Pad"),
    (&["pluck", "plucks", "plucked"], "Sounds/Pluck"),
    (&["synth", "synths", "arp", "arps", "stab", "stabs"], "Sounds/Synth"),
    (&["piano", "pianos", "keys", "rhodes", "wurlitzer", "epiano"], "Sounds/Piano & Keys"),
    (&["organ", "organs"], "Sounds/Organ"),
    (&["guitar", "guitars", "gtr"], "Sounds/Guitar"),
    (&["string", "strings", "violin", "cello", "viola"], "Sounds/Strings"),
    (&["brass", "trumpet", "trombone", "horn", "horns", "sax", "saxophone"], "Sounds/Brass & Winds"),
    (&["flute", "clarinet", "oboe", "wind", "winds"], "Sounds/Brass & Winds"),
    (&["bell", "bells", "mallet", "mallets", "marimba", "vibraphone", "glockenspiel"], "Sounds/Bells & Mallets"),
    (&["vocal", "vocals", "vox", "voice", "voices", "choir", "acapella", "adlib"], "Sounds/Voice"),
    (&["fx", "sfx", "riser", "risers", "impact", "impacts", "sweep", "sweeps", "downlifter"], "Sounds/Effects"),
    (&["foley", "field", "ambience", "ambient", "rain", "crowd", "noise"], "Sounds/Ambience & Foley"),
    (&["dark"], "Character/Dark"),
    (&["bright"], "Character/Bright"),
    (&["warm"], "Character/Warm"),
    (&["dirty", "distorted", "dist", "gritty"], "Character/Distorted"),
    (&["clean", "dry"], "Character/Clean"),
    (&["wet", "reverb", "hall"], "Character/Wet"),
];

/// Every tag that names can give, sorted.
pub fn all() -> Vec<&'static str> {
    let mut all: Vec<&str> = WORDS.iter().map(|w| w.1).collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// The words of a name: cut at signs, between letters and digits, and where a capital starts.
fn words(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut last = ' ';
    for c in name.chars() {
        let cut = !c.is_alphanumeric()
            || c.is_uppercase() && last.is_lowercase()
            || c.is_numeric() != last.is_numeric() && last.is_alphanumeric();
        if cut || out.is_empty() {
            out.push(String::new());
        }
        if c.is_alphanumeric()
            && let Some(w) = out.last_mut()
        {
            w.extend(c.to_lowercase());
        }
        last = c;
    }
    out.retain(|w| !w.is_empty());
    out
}

/// What the name of a sound, that of its folder and its length say of it.
pub fn of_sound(name: &str, folder: &str, seconds: Option<f64>) -> Vec<String> {
    if seconds.is_some_and(|s| s > LONGEST) {
        return Vec::new();
    }
    let said = |text: &str| -> Vec<&'static str> {
        let words = words(text);
        let pairs: Vec<String> = words.windows(2).map(|w| w.concat()).collect();
        let is = |all: &&(&[&str], &'static str)| all.0.iter().any(|w| words.iter().chain(&pairs).any(|x| x == w));
        WORDS.iter().filter(is).map(|w| w.1).collect()
    };
    let mut out = said(name);
    let has = |out: &[&str], group: &str| out.iter().any(|t| t.starts_with(group));
    // The folder speaks for names that do not.
    for t in said(folder) {
        let what = has(&out, "Drums/") || has(&out, "Sounds/");
        let group = t.split('/').next().unwrap_or_default();
        if !(has(&out, group) || what && matches!(group, "Drums" | "Sounds")) {
            out.push(t);
        }
    }
    let tempo = words(name).iter().any(|w| w == "bpm");
    if !has(&out, "Type/") {
        match seconds {
            _ if tempo => out.push(LOOP),
            Some(s) if s < ONE_SHOT => out.push(ONE_SHOT_TAG),
            _ => {}
        }
    }
    let mut out: Vec<String> = out.into_iter().map(str::to_owned).collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_say_what_a_sound_is() {
        let of = |n: &str, f: &str, s: f64| of_sound(n, f, Some(s)).join(" ");
        assert_eq!(of("Kick 01", "Drums", 0.4), "Drums/Kick Type/One Shot");
        assert_eq!(of("HiHat_Open_120bpm", "", 4.0), "Drums/Hi-Hat Type/Loop");
        assert_eq!(of("DarkBassLoop", "", 4.0), "Character/Dark Sounds/Bass Type/Loop");
        assert_eq!(of("SD0050", "", 0.3), "Drums/Snare Type/One Shot");
        // The folder is heard when the name says nothing.
        assert_eq!(of("take 3", "Snares", 2.0), "Drums/Snare");
        assert_eq!(of("My song about a kick", "", 200.0), "");
        assert_eq!(of("chatter", "", 5.0), "");
    }
}
