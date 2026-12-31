//! What goes into the engine and what comes out of it.

/// The caller's own name for a card.
pub type TargetId = u64;

/// A point or a distance in the window, in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn scale(self, by: f64) -> Self {
        Self { x: self.x * by, y: self.y * by }
    }

    pub fn norm(self) -> f64 {
        self.x.hypot(self.y)
    }

    pub fn dist(self, other: Self) -> f64 {
        (self - other).norm()
    }
}

impl core::ops::Add for Vec2 {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self { x: self.x + other.x, y: self.y + other.y }
    }
}

impl core::ops::Sub for Vec2 {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self { x: self.x - other.x, y: self.y - other.y }
    }
}

/// A box in the window, in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f64 {
        self.x + self.w
    }

    pub fn bottom(self) -> f64 {
        self.y + self.h
    }

    pub fn center(self) -> Vec2 {
        Vec2::new(self.x + 0.5 * self.w, self.y + 0.5 * self.h)
    }

    pub fn contains(self, at: Vec2) -> bool {
        at.x >= self.x && at.x <= self.right() && at.y >= self.y && at.y <= self.bottom()
    }
}

/// A card that can be pressed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Target {
    pub id: TargetId,
    pub bounds: Rect,
}

/// How much is loaded ahead for a card. A later one includes those before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    /// What is on this device already.
    Local,
    /// The bytes of its art and its short description.
    Warm,
    /// The decoded art and everything else its page shows.
    Full,
}

/// Why nothing new is started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    Resizing,
    Covered,
    Unfocused,
    Dragging,
    Scrolling,
    Shaking,
    SlowFrames,
    RateLimited,
    Loading,
}

impl Hold {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Resizing => "Resizing",
            Self::Covered => "Covered",
            Self::Unfocused => "Unfocused",
            Self::Dragging => "Dragging",
            Self::Scrolling => "Scrolling",
            Self::Shaking => "Shaking",
            Self::SlowFrames => "Slow frames",
            Self::RateLimited => "Rate limited",
            Self::Loading => "Page loading",
        }
    }

    /// Whether what is under way stops too. The cards are no longer where the pointer was heading.
    pub(crate) const fn stops_loads(self) -> bool {
        matches!(self, Self::Resizing | Self::Covered | Self::Unfocused | Self::Scrolling)
    }
}

/// The state of the app at a move of the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conditions {
    pub is_resizing: bool,
    /// Something without cards lies over the page.
    pub is_covered: bool,
    pub is_focused: bool,
    pub is_dragging: bool,
    /// The last few frames all came late.
    pub has_slow_frames: bool,
    pub is_rate_limited: bool,
    /// Pictures in view that are still loading. These go first.
    pub visible_loading: usize,
    /// Pictures that can be decoded at the same time as what runs now.
    pub decoder_headroom: usize,
    /// The room for pictures loaded ahead is used up.
    pub is_memory_full: bool,
    /// The device saves power. Only what is nearly certain is loaded, one card at a time.
    pub saves_power: bool,
}

impl Default for Conditions {
    fn default() -> Self {
        Self {
            is_resizing: false,
            is_covered: false,
            is_focused: true,
            is_dragging: false,
            has_slow_frames: false,
            is_rate_limited: false,
            visible_loading: 0,
            decoder_headroom: 4,
            is_memory_full: false,
            saves_power: false,
        }
    }
}

/// What the caller has to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Start {
        id: TargetId,
        tier: Tier,
    },
    /// Stop a load that is not done.
    Cancel {
        id: TargetId,
    },
}
