//! Remote controller (DR16 / SBUS) frame codec.

/// Switch position on a 3-way RC toggle switch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RcSwitch {
    #[default]
    Unknown,
    Up,
    Mid,
    Down,
}

impl RcSwitch {
    pub fn from_dr16(val: u8) -> Self {
        match val {
            1 => Self::Up,
            3 => Self::Mid,
            2 => Self::Down,
            _ => Self::Unknown,
        }
    }
}

/// Decoded remote controller state.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RcFrame {
    /// Normalized stick channels `[-1.0, 1.0]`: `[right_x, right_y, left_x, left_y]`.
    pub ch: [f32; 4],
    /// Left and right 3-way switches.
    pub sw_left: RcSwitch,
    pub sw_right: RcSwitch,
    /// Dial wheel normalized `[-1.0, 1.0]`.
    pub wheel: f32,
    /// Keyboard bitmask.
    pub key_bits: u16,
    /// Online / valid flag.
    pub online: bool,
}
