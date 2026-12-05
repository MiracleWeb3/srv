//! Platform-neutral keyboard & mouse hit-region input model for SRV Arcade.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Space,
    Enter,
    Tab,
    Esc,
    PgUp,
    PgDn,
    Action,  // z/e/f
    Alt,     // x/c
    Restart, // r
    Theme,   // t
    Mute,    // m
    Games,   // g
    Help,    // ? / / / F1
    Finish,  // F2 / Ctrl+G
    Quit,    // q
    Lang,    // l
    ZoomIn,  // + / =
    ZoomOut, // - / _
    Digit(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HitAction {
    Key(Key),
    Cell(i32, i32),
    Custom(u32),
}

/// Interactive hit-box in normalized viewport coordinates (`0.0..=1.0`).
#[derive(Clone, Debug)]
pub struct HitRegion {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub action: HitAction,
    pub hover_label: Option<String>,
}

impl HitRegion {
    pub fn contains(&self, nx: f32, ny: f32) -> bool {
        nx >= self.x && nx <= self.x + self.w && ny >= self.y && ny <= self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MouseEvent {
    Click { nx: f32, ny: f32 },
    RightDrag { dx: f32, dy: f32 },
    WheelZoom { delta: f32 },
}
