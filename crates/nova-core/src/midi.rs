//! Channel messages, as devices and plug-ins exchange them.

/// Controller of the sustain pedal.
pub const SUSTAIN: u8 = 64;
/// Controllers that end every sound or note of a channel.
pub const ALL_SOUND_OFF: u8 = 120;
pub const ALL_NOTES_OFF: u8 = 123;
/// Pitch bend at rest.
pub const BEND_CENTER: u16 = 8_192;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Message {
    /// Velocity from 1.
    On {
        key: u8,
        velocity: u8,
    },
    Off {
        key: u8,
        velocity: u8,
    },
    Control {
        controller: u8,
        value: u8,
    },
    /// 0 to 16383.
    Bend(u16),
    Pressure(u8),
    KeyPressure {
        key: u8,
        value: u8,
    },
}

pub const PITCHES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

pub fn pitch_class(k: u8) -> &'static str {
    PITCHES[k as usize % 12]
}

/// 60 is C3.
pub fn key_name(k: u8) -> String {
    format!("{}{}", pitch_class(k), k as i32 / 12 - 2)
}

impl Message {
    /// Reads a channel message: its channel from zero, and what it says. System messages and
    /// program changes give `None`.
    pub fn parse(bytes: &[u8]) -> Option<(u8, Message)> {
        let (&status, data) = bytes.split_first()?;
        let a = data.first()? & 0x7F;
        let b = data.get(1).map(|b| b & 0x7F);
        let message = match status & 0xF0 {
            0x80 => Message::Off { key: a, velocity: b? },
            // A start without velocity is an end.
            0x90 if b? == 0 => Message::Off { key: a, velocity: 64 },
            0x90 => Message::On { key: a, velocity: b? },
            0xA0 => Message::KeyPressure { key: a, value: b? },
            0xB0 => Message::Control { controller: a, value: b? },
            0xD0 => Message::Pressure(a),
            0xE0 => Message::Bend(u16::from(b?) << 7 | u16::from(a)),
            _ => return None,
        };
        Some((status & 0x0F, message))
    }

    /// The bytes to send, and how many.
    pub fn bytes(self, channel: u8) -> ([u8; 3], usize) {
        let (status, a, b) = match self {
            Message::Off { key, velocity } => (0x80, key, velocity),
            Message::On { key, velocity } => (0x90, key, velocity.max(1)),
            Message::KeyPressure { key, value } => (0xA0, key, value),
            Message::Control { controller, value } => (0xB0, controller, value),
            Message::Pressure(v) => return ([0xD0 | channel & 0x0F, v & 0x7F, 0], 2),
            Message::Bend(v) => (0xE0, (v & 0x7F) as u8, (v >> 7) as u8),
        };
        ([status | channel & 0x0F, a & 0x7F, b & 0x7F], 3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_their_bytes() {
        let all = [
            Message::On { key: 60, velocity: 1 },
            Message::Off { key: 127, velocity: 64 },
            Message::Control { controller: SUSTAIN, value: 127 },
            Message::Bend(0),
            Message::Bend(BEND_CENTER),
            Message::Bend(16_383),
            Message::Pressure(9),
            Message::KeyPressure { key: 3, value: 4 },
        ];
        for m in all {
            let (b, n) = m.bytes(15);
            assert_eq!(Message::parse(&b[..n]), Some((15, m)));
        }
        assert_eq!(Message::parse(&[0x92, 60, 0]), Some((2, Message::Off { key: 60, velocity: 64 })));
        // Cut messages, clock, exclusive.
        for bad in [&[][..], &[0x90], &[0x90, 60], &[0xF8], &[0xF0, 1, 2, 0xF7]] {
            assert_eq!(Message::parse(bad), None);
        }
    }
}
