//! Commands the host sends and messages the dial sends back.
//!
//! Plaintext layout: `[class] [page] [prop] [kind] [data...]`. Kind 0x01 is a
//! get, 0x04 a set; replies add 0x10 (0x11, 0x14). Input events use class 0x8B.

use crate::auth::Challenge;
use crate::frame::PLAIN_LEN;

/// A physical control, as numbered by the dial in connected mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Control {
    TopLeft,
    TopMiddle,
    TopRight,
    SideLeftUpper,
    SideRightUpper,
    SideLeftLower,
    SideRightLower,
    KnobPress,
    KnobLeft,
    KnobRight,
    KnobPressLeft,
    KnobPressRight,
    Unknown(u8),
}

impl Control {
    /// Maps the dial's event index. Index 11 (press + turn left) is inferred
    /// from 12; every other index was observed on a real dial.
    pub fn from_index(index: u8) -> Self {
        match index {
            1 => Self::TopLeft,
            2 => Self::TopMiddle,
            3 => Self::TopRight,
            4 => Self::SideLeftUpper,
            5 => Self::SideRightUpper,
            6 => Self::SideLeftLower,
            7 => Self::KnobPress,
            8 => Self::SideRightLower,
            9 => Self::KnobLeft,
            10 => Self::KnobRight,
            11 => Self::KnobPressLeft,
            12 => Self::KnobPressRight,
            other => Self::Unknown(other),
        }
    }

    /// By its name in settings and on the local channel.
    pub fn from_key(name: &str) -> Option<Self> {
        Some(match name {
            "top_left" => Self::TopLeft,
            "top_middle" => Self::TopMiddle,
            "top_right" => Self::TopRight,
            "side_left_upper" => Self::SideLeftUpper,
            "side_left_lower" => Self::SideLeftLower,
            "side_right_upper" => Self::SideRightUpper,
            "side_right_lower" => Self::SideRightLower,
            "knob_click" => Self::KnobPress,
            "knob_left" => Self::KnobLeft,
            "knob_right" => Self::KnobRight,
            "knob_press_left" => Self::KnobPressLeft,
            "knob_press_right" => Self::KnobPressRight,
            _ => return None,
        })
    }

    /// True for knob rotation, which reports one event per notch and no release.
    pub fn is_rotation(self) -> bool {
        matches!(self, Self::KnobLeft | Self::KnobRight | Self::KnobPressLeft | Self::KnobPressRight)
    }

    /// Short human name, for logs and the CLI.
    pub fn name(self) -> &'static str {
        match self {
            Self::TopLeft => "top left",
            Self::TopMiddle => "top middle",
            Self::TopRight => "top right",
            Self::SideLeftUpper => "side left upper",
            Self::SideRightUpper => "side right upper",
            Self::SideLeftLower => "side left lower",
            Self::SideRightLower => "side right lower",
            Self::KnobPress => "knob press",
            Self::KnobLeft => "knob left",
            Self::KnobRight => "knob right",
            Self::KnobPressLeft => "knob pressed + left",
            Self::KnobPressRight => "knob pressed + right",
            Self::Unknown(_) => "unknown control",
        }
    }
}

/// A message from the host to the dial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Starts a connected-mode session.
    Unlock(Challenge),
    /// Sent every second to stay connected; `online: false` hands the dial back
    /// to its stored shortcuts at once.
    Heartbeat { online: bool },
    GetVersion,
    GetBattery,
    GetSleepTime,
    GetMotorStrength,
    /// Strength of the knob's haptic click, 0 to 255.
    SetMotorStrength(u8),
    GetVibration,
    /// Accepted by firmware 1.4.4, but no effect has been felt yet.
    SetVibration { time: u32, intensity: u8 },
}

impl Command {
    pub fn to_plain(self) -> [u8; PLAIN_LEN] {
        let mut p = [0u8; PLAIN_LEN];
        let head: &[u8] = match self {
            Self::Unlock(Challenge(c)) => {
                p[4..9].copy_from_slice(&c);
                &[0x06, 0x02, 0x05, 0x01]
            }
            Self::Heartbeat { online } => {
                p[4] = online as u8;
                &[0x06, 0x01, 0x23, 0x00]
            }
            Self::GetVersion => &[0x01, 0x04, 0x04, 0x01],
            Self::GetBattery => &[0x01, 0x01, 0x02, 0x01],
            Self::GetSleepTime => &[0x01, 0x01, 0x42, 0x01],
            Self::GetMotorStrength => &[0x01, 0x06, 0x40, 0x01],
            Self::SetMotorStrength(v) => {
                p[4] = v;
                &[0x01, 0x06, 0x40, 0x04]
            }
            Self::GetVibration => &[0x01, 0x07, 0x35, 0x01],
            Self::SetVibration { time, intensity } => {
                p[4..8].copy_from_slice(&time.to_le_bytes());
                p[8] = intensity;
                &[0x01, 0x07, 0x35, 0x04]
            }
        };
        p[..4].copy_from_slice(head);
        p
    }
}

/// A message from the dial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Message {
    /// Key press/release, or one knob notch (always `pressed: true`).
    Input { control: Control, pressed: bool },
    UnlockReply { index: u8, value: u32 },
    HeartbeatAck { online: bool },
    /// Pushed every 20 s with a percentage; a get reply has voltage only.
    Battery { millivolts: u16, percent: Option<u8> },
    Charging(bool),
    /// The dial napped (`true`) or woke (`false`); see "Nap and sleep" in PROTOCOL.md.
    Nap(bool),
    Version { major: u8, minor: u8, patch: u8 },
    SleepTime { seconds: u16 },
    MotorStrength(u8),
    Vibration { time: u32, intensity: u8 },
    /// Anything not decoded yet, kept whole for logging.
    Other([u8; PLAIN_LEN]),
}

impl Message {
    pub fn parse(p: &[u8; PLAIN_LEN]) -> Self {
        let le16 = |i: usize| u16::from_le_bytes([p[i], p[i + 1]]);
        let le32 = |i: usize| u32::from_le_bytes([p[i], p[i + 1], p[i + 2], p[i + 3]]);
        let reply = p[3] == 0x11 || p[3] == 0x14;
        match (p[0], p[1], p[2]) {
            (0x8B, 0x10, index) => Self::Input { control: Control::from_index(index), pressed: p[3] != 0 },
            (0x8B, 0x6F, _) => Self::Charging(p[2] != 0),
            (0x8B, 0x0D, state) => Self::Nap(state != 0),
            (0x0B, 0x7B, _) => Self::Battery { millivolts: le16(2), percent: Some(p[5]) },
            (0x06, 0x02, 0x05) if p[3] == 0x11 => Self::UnlockReply { index: p[4], value: le32(5) },
            (0x06, 0x01, 0x23) if p[3] == 0x10 => Self::HeartbeatAck { online: p[4] != 0 },
            (0x01, 0x01, 0x02) if reply => Self::Battery { millivolts: le16(4), percent: None },
            (0x01, 0x04, 0x04) if reply => Self::Version { major: p[10], minor: p[11], patch: p[12] },
            (0x01, 0x01, 0x42) if reply => Self::SleepTime { seconds: le16(4) },
            (0x01, 0x06, 0x40) if reply => Self::MotorStrength(p[4]),
            (0x01, 0x07, 0x35) if reply => Self::Vibration { time: le32(4), intensity: p[8] },
            _ => Self::Other(*p),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(bytes: &[u8]) -> [u8; PLAIN_LEN] {
        let mut p = [0u8; PLAIN_LEN];
        p[..bytes.len()].copy_from_slice(bytes);
        p
    }

    #[test]
    fn commands_match_captured_bytes() {
        assert_eq!(Command::Heartbeat { online: true }.to_plain(), plain(&[0x06, 0x01, 0x23, 0x00, 0x01]));
        assert_eq!(Command::Heartbeat { online: false }.to_plain(), plain(&[0x06, 0x01, 0x23, 0x00, 0x00]));
        assert_eq!(Command::SetMotorStrength(40).to_plain(), plain(&[0x01, 0x06, 0x40, 0x04, 0x28]));
        assert_eq!(
            Command::SetVibration { time: 30, intensity: 200 }.to_plain(),
            plain(&[0x01, 0x07, 0x35, 0x04, 0x1E, 0x00, 0x00, 0x00, 0xC8])
        );
        assert_eq!(
            Command::Unlock(Challenge([0x34, 0x2C, 0x0E, 0x61, 0x4D])).to_plain(),
            plain(&[0x06, 0x02, 0x05, 0x01, 0x34, 0x2C, 0x0E, 0x61, 0x4D])
        );
    }

    #[test]
    fn parses_captured_events() {
        assert_eq!(
            Message::parse(&plain(&[0x8B, 0x10, 0x02, 0x01])),
            Message::Input { control: Control::TopMiddle, pressed: true }
        );
        assert_eq!(
            Message::parse(&plain(&[0x8B, 0x10, 0x08, 0x00])),
            Message::Input { control: Control::SideRightLower, pressed: false }
        );
        assert_eq!(
            Message::parse(&plain(&[0x8B, 0x10, 0x0A, 0x01])),
            Message::Input { control: Control::KnobRight, pressed: true }
        );
        assert_eq!(Message::parse(&plain(&[0x8B, 0x0D, 0x01])), Message::Nap(true));
        assert_eq!(Message::parse(&plain(&[0x8B, 0x0D, 0x00])), Message::Nap(false));
    }

    #[test]
    fn parses_captured_replies() {
        assert_eq!(
            Message::parse(&plain(&[0x0B, 0x7B, 0xC7, 0x0F, 0x00, 0x64])),
            Message::Battery { millivolts: 4039, percent: Some(100) }
        );
        assert_eq!(
            Message::parse(&plain(&[0x01, 0x01, 0x02, 0x11, 0xC7, 0x0F, 0x78])),
            Message::Battery { millivolts: 4039, percent: None }
        );
        assert_eq!(
            Message::parse(&plain(&[
                0x01, 0x04, 0x04, 0x11, 0x40, 0x00, 0x37, 0x28, 0x28, 0x01, 0x01, 0x04, 0x04, 0x26, 0x09, 0x21
            ])),
            Message::Version { major: 1, minor: 4, patch: 4 }
        );
        assert_eq!(Message::parse(&plain(&[0x01, 0x01, 0x42, 0x11, 0x20, 0x1C])), Message::SleepTime { seconds: 7200 });
        assert_eq!(Message::parse(&plain(&[0x01, 0x06, 0x40, 0x14, 0xFF])), Message::MotorStrength(255));
        assert_eq!(Message::parse(&plain(&[0x06, 0x01, 0x23, 0x10, 0x01])), Message::HeartbeatAck { online: true });
        assert_eq!(
            Message::parse(&plain(&[0x06, 0x02, 0x05, 0x11, 0x08, 0xA4, 0x17, 0x41, 0x0A])),
            Message::UnlockReply { index: 8, value: 0x0A41_17A4 }
        );
    }
}
