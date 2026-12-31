pub mod blacklist;
pub mod clips;
pub(crate) mod clips_critter;
pub(crate) mod clips_floater;
pub mod config;
pub mod controller;
pub mod cursor_morph;
pub mod ipc;
pub mod motion;
pub mod pointer_physics;
pub mod pose;
pub mod recovery;
pub mod state_machine;
pub mod update;

use serde::{Deserialize, Serialize};
use std::f32::consts::{FRAC_PI_8, PI};

pub use pose::{RigArchetype, TorsoShape, WalkStance};

/// 2D point or vector in logical screen coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    #[inline]
    pub fn length_sq(self) -> f32 {
        self.x * self.x + self.y * self.y
    }

    #[inline]
    pub fn length(self) -> f32 {
        self.length_sq().sqrt()
    }

    #[inline]
    pub fn distance(self, other: Self) -> f32 {
        (self - other).length()
    }

    #[inline]
    pub fn normalized_or_zero(self) -> Self {
        let len = self.length();
        if len > 1e-6 && len.is_finite() {
            Self::new(self.x / len, self.y / len)
        } else {
            Self::ZERO
        }
    }

    #[inline]
    pub fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y
    }

    #[inline]
    pub fn lerp(self, other: Self, t: f32) -> Self {
        Self::new(
            self.x + (other.x - self.x) * t,
            self.y + (other.y - self.y) * t,
        )
    }

    #[inline]
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

impl std::ops::Add for Vec2 {
    type Output = Self;

    #[inline]
    fn add(self, rhs: Self) -> Self::Output {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }
}

impl std::ops::Sub for Vec2 {
    type Output = Self;

    #[inline]
    fn sub(self, rhs: Self) -> Self::Output {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }
}

impl std::ops::Mul<f32> for Vec2 {
    type Output = Self;

    #[inline]
    fn mul(self, rhs: f32) -> Self::Output {
        Self::new(self.x * rhs, self.y * rhs)
    }
}

/// Axis-aligned rectangle in logical screen coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    #[inline]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[inline]
    pub fn union(self, other: Self) -> Self {
        let min_x = self.x.min(other.x);
        let min_y = self.y.min(other.y);
        let max_x = (self.x + self.width).max(other.x + other.width);
        let max_y = (self.y + self.height).max(other.y + other.height);
        Self::new(
            min_x,
            min_y,
            (max_x - min_x).max(0.0),
            (max_y - min_y).max(0.0),
        )
    }

    #[inline]
    pub fn contains(self, p: Vec2) -> bool {
        p.x >= self.x && p.x <= self.x + self.width && p.y >= self.y && p.y <= self.y + self.height
    }
}

/// 8-way compass facing direction matching PetPack v1 row layout:
/// S, SE, E, NE, N, NW, W, SW (screen coordinates: +X right, +Y down).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Direction8 {
    South = 0,
    SouthEast = 1,
    #[default]
    East = 2,
    NorthEast = 3,
    North = 4,
    NorthWest = 5,
    West = 6,
    SouthWest = 7,
}

impl Direction8 {
    pub const ALL: [Self; 8] = [
        Self::South,
        Self::SouthEast,
        Self::East,
        Self::NorthEast,
        Self::North,
        Self::NorthWest,
        Self::West,
        Self::SouthWest,
    ];

    /// Converts a screen-space angle in radians (`atan2(dy, dx)`, +X right, +Y down)
    /// into the closest 8-way compass direction.
    pub fn from_angle(radians: f32) -> Self {
        if !radians.is_finite() {
            return Self::East;
        }
        // Normalize angle relative to South (+PI/2) going counter-clockwise in screen space
        // S = +PI/2, SE = +PI/4, E = 0, NE = -PI/4, N = -PI/2, NW = -3PI/4, W = +-PI, SW = +3PI/4
        let rel = wrap_angle(FRAC_PI_2_VAL - radians);
        let shifted = (rel + FRAC_PI_8).rem_euclid(2.0 * PI);
        let sector = ((shifted / (PI / 4.0)).floor() as usize) % 8;
        Self::ALL[sector]
    }

    #[inline]
    pub fn row_index_8dir(self) -> usize {
        self as usize
    }

    /// Maps into 4-direction sprite row order: S(0), E(1), N(2), W(3).
    #[inline]
    pub fn row_index_4dir(self) -> usize {
        match self {
            Self::South => 0,
            Self::SouthEast | Self::East | Self::NorthEast => 1,
            Self::North => 2,
            Self::NorthWest | Self::West | Self::SouthWest => 3,
        }
    }

    /// Returns whether this direction faces predominantly left.
    #[inline]
    pub fn is_left(self) -> Option<bool> {
        match self {
            Self::NorthWest | Self::West | Self::SouthWest => Some(true),
            Self::NorthEast | Self::East | Self::SouthEast => Some(false),
            Self::North | Self::South => None,
        }
    }
}

const FRAC_PI_2_VAL: f32 = std::f32::consts::FRAC_PI_2;

/// Wraps an angle in radians into `(-PI, PI]`.
#[inline]
pub fn wrap_angle(angle: f32) -> f32 {
    if !angle.is_finite() {
        return 0.0;
    }
    let mut a = (angle + PI).rem_euclid(2.0 * PI) - PI;
    if a <= -PI {
        a += 2.0 * PI;
    }
    a
}

/// Mouse button bitflags sampled each frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MouseButtons {
    pub left: bool,
    pub right: bool,
    pub middle: bool,
}

impl MouseButtons {
    #[inline]
    pub fn any(self) -> bool {
        self.left || self.right || self.middle
    }
}

/// Hardware volume key press event used to trigger loud/soft overlay meows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VolumeEvent {
    Up,
    Down,
    Mute,
}

/// Platform-agnostic per-frame input snapshot fed into the core simulation.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct InputSnapshot {
    /// Cursor position in logical screen coordinates.
    pub cursor_pos: Vec2,
    /// Currently pressed buttons.
    pub buttons: MouseButtons,
    /// Button press edges that happened since the previous sample.
    pub just_pressed: MouseButtons,
    /// Accumulated vertical scroll wheel delta since the previous sample.
    pub scroll_delta: f32,
    /// Accumulated horizontal scroll wheel delta since the previous sample.
    #[serde(default)]
    pub scroll_delta_x: f32,
    /// Optional media volume key event since the previous sample.
    #[serde(default)]
    pub volume_event: Option<VolumeEvent>,
}
