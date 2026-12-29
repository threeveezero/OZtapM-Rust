//! Small vector and precision helpers matching the osu! framework types used by
//! `SliderPath` and `PathApproximator`.
//!
//! `osuTK.Vector2` is a single-precision vector. Keeping the Rust port in `f32`
//! matters because the C# path approximator's tolerances are `float`.

use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn length_squared(self) -> f32 {
        self.x * self.x + self.y * self.y
    }

    pub fn length(self) -> f32 {
        self.length_squared().sqrt()
    }

    pub fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y
    }

    pub fn distance(self, other: Self) -> f32 {
        (self - other).length()
    }

    pub fn normalized(self) -> Self {
        let length = self.length();

        if length == 0.0 {
            Self::ZERO
        } else {
            self / length
        }
    }
}

impl Add for Vec2 {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }
}

impl AddAssign for Vec2 {
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}

impl Sub for Vec2 {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self::Output {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }
}

impl SubAssign for Vec2 {
    fn sub_assign(&mut self, rhs: Self) {
        *self = *self - rhs;
    }
}

impl Mul<f32> for Vec2 {
    type Output = Self;

    fn mul(self, rhs: f32) -> Self::Output {
        Self::new(self.x * rhs, self.y * rhs)
    }
}

impl Div<f32> for Vec2 {
    type Output = Self;

    fn div(self, rhs: f32) -> Self::Output {
        Self::new(self.x / rhs, self.y / rhs)
    }
}

impl Mul<Vec2> for f32 {
    type Output = Vec2;

    fn mul(self, rhs: Vec2) -> Self::Output {
        Vec2::new(self * rhs.x, self * rhs.y)
    }
}

impl Neg for Vec2 {
    type Output = Self;

    fn neg(self) -> Self::Output {
        Self::new(-self.x, -self.y)
    }
}

/// Port of `osu.Framework.Utils.Precision`.
pub struct Precision;

impl Precision {
    pub const FLOAT_EPSILON: f32 = 1e-3;
    pub const DOUBLE_EPSILON: f64 = 1e-7;

    pub fn almost_equals_f32(a: f32, b: f32) -> bool {
        (a - b).abs() <= Self::FLOAT_EPSILON
    }

    pub fn almost_equals_f64(a: f64, b: f64) -> bool {
        (a - b).abs() <= Self::DOUBLE_EPSILON
    }

    pub fn definitely_bigger_f32(a: f32, b: f32, acceptable_difference: f32) -> bool {
        a - acceptable_difference > b
    }

    pub fn definitely_bigger_f64(a: f64, b: f64, acceptable_difference: f64) -> bool {
        a - acceptable_difference > b
    }
}
