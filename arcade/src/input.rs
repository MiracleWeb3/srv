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
    Dash,    // Shift / dash button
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

/// Real-time multi-key held state enabling true 8-way (including diagonal!) movement
/// and responsive continuous actions across both GPUI (desktop) and TTY (installer).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeldKeys {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    pub space: bool,
    pub action: bool,
    pub alt: bool,
    pub dash: bool,
}

impl HeldKeys {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn set_key(&mut self, key: Key, down: bool) {
        match key {
            Key::Up => self.up = down,
            Key::Down => self.down = down,
            Key::Left => self.left = down,
            Key::Right => self.right = down,
            Key::Space => self.space = down,
            Key::Action => self.action = down,
            Key::Alt => self.alt = down,
            Key::Dash => self.dash = down,
            _ => {}
        }
    }

    /// Returns a unit-length 8-way movement vector `(dx, dy)` in screen coordinates:
    /// `dx`: `-1.0` left .. `+1.0` right; `dy`: `-1.0` up .. `+1.0` down.
    /// Diagonals are properly normalized (`±0.7071`, `±0.7071`).
    #[inline]
    pub fn move_vec(self) -> (f32, f32) {
        let x = (self.right as i32 - self.left as i32) as f32;
        let y = (self.down as i32 - self.up as i32) as f32;
        let len = x.hypot(y);
        if len > 1e-4 {
            (x / len, y / len)
        } else {
            (0.0, 0.0)
        }
    }

    #[inline]
    pub fn any_move(self) -> bool {
        (self.left != self.right) || (self.up != self.down)
    }
}
