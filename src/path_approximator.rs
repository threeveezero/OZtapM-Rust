//! Port of the parts of `osu.Framework.Utils.PathApproximator` used by
//! `SliderPath`, plus `CircularArcProperties`.
//!
//! Source: osu-framework `osu.Framework/Utils/PathApproximator.cs` and
//! `osu.Framework/Utils/CircularArcProperties.cs` (MIT).
//!
//! Only the curve types reachable from slider paths are ported here: linear,
//! B-spline/Bezier, Catmull, and perfect circular arcs. The optimization-only
//! piecewise-linear-to-spline functions are not part of gameplay parsing.

use crate::geometry::{Precision, Vec2};

const BEZIER_TOLERANCE: f32 = 0.25;
const CATMULL_DETAIL: usize = 50;
const CIRCULAR_ARC_TOLERANCE: f32 = 0.1;

/// Port of `CircularArcProperties`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CircularArcProperties {
    pub is_valid: bool,
    pub theta_start: f64,
    pub theta_range: f64,
    pub direction: f64,
    pub radius: f32,
    pub centre: Vec2,
}

impl CircularArcProperties {
    pub fn theta_end(&self) -> f64 {
        self.theta_start + self.theta_range * self.direction
    }

    /// Port of the `ReadOnlySpan<Vector2>` constructor.
    pub fn from_control_points(control_points: &[Vec2]) -> Self {
        let a = control_points[0];
        let b = control_points[1];
        let c = control_points[2];

        if Precision::almost_equals_f32(0.0, (b.y - a.y) * (c.x - a.x) - (b.x - a.x) * (c.y - a.y))
        {
            return Self::default();
        }

        let d = 2.0 * (a.x * (b - c).y + b.x * (c - a).y + c.x * (a - b).y);
        let a_sq = a.length_squared();
        let b_sq = b.length_squared();
        let c_sq = c.length_squared();

        let centre = Vec2::new(
            a_sq * (b - c).y + b_sq * (c - a).y + c_sq * (a - b).y,
            a_sq * (c - b).x + b_sq * (a - c).x + c_sq * (b - a).x,
        ) / d;

        let d_a = a - centre;
        let d_c = c - centre;
        let radius = d_a.length();

        let theta_start = (d_a.y as f64).atan2(d_a.x as f64);
        let mut theta_end = (d_c.y as f64).atan2(d_c.x as f64);

        while theta_end < theta_start {
            theta_end += 2.0 * std::f64::consts::PI;
        }

        let mut direction = 1.0;
        let mut theta_range = theta_end - theta_start;

        let a_to_c = c - a;
        let ortho_a_to_c = Vec2::new(a_to_c.y, -a_to_c.x);

        if ortho_a_to_c.dot(b - a) < 0.0 {
            direction = -direction;
            theta_range = 2.0 * std::f64::consts::PI - theta_range;
        }

        Self {
            is_valid: true,
            theta_start,
            theta_range,
            direction,
            radius,
            centre,
        }
    }
}

/// Port of `PathApproximator.BSplineToPiecewiseLinear`.
pub fn bspline_to_piecewise_linear(control_points: &[Vec2], degree: i32) -> Vec<Vec2> {
    assert!(degree >= 1, "degree must be at least 1");

    if control_points.len() < 2 {
        return control_points.to_vec();
    }

    let mut degree = degree.min((control_points.len() - 1) as i32);
    let point_count = control_points.len() - 1;
    let mut output = Vec::new();
    let mut to_flatten = bspline_to_bezier_internal(control_points, &mut degree);
    // C# pops the returned stack in insertion order. Our Vec stack is reversed
    // so `pop()` processes segments in the same order.
    to_flatten.reverse();

    while let Some(mut parent) = to_flatten.pop() {
        if bezier_is_flat_enough(&parent) {
            bezier_approximate(&parent, &mut output, degree as usize + 1);
            continue;
        }

        let count = degree as usize + 1;
        let mut left = vec![Vec2::ZERO; count];
        let mut right = vec![Vec2::ZERO; count];
        let mut midpoints = vec![Vec2::ZERO; count];
        bezier_subdivide(&parent, &mut left, &mut right, &mut midpoints, count);

        // C# keeps the parent allocation as the left child. This is
        // behaviourally identical to replacing it.
        parent = left;

        to_flatten.push(right);
        to_flatten.push(parent);
    }

    output.push(control_points[point_count]);
    output
}

/// Port of `PathApproximator.BSplineToBezier` (the public entry point).
pub fn bspline_to_bezier(control_points: &[Vec2], degree: i32) -> Vec<Vec2> {
    assert!(degree >= 1, "degree must be at least 1");

    if control_points.len() < 2 {
        return control_points.to_vec();
    }

    let mut degree = degree;
    bspline_to_bezier_internal(control_points, &mut degree)
        .into_iter()
        .flatten()
        .collect()
}

/// Port of `PathApproximator.BezierToPiecewiseLinear`.
pub fn bezier_to_piecewise_linear(control_points: &[Vec2]) -> Vec<Vec2> {
    bspline_to_piecewise_linear(
        control_points,
        control_points.len().saturating_sub(1).max(1) as i32,
    )
}

/// Port of `PathApproximator.CatmullToPiecewiseLinear`.
pub fn catmull_to_piecewise_linear(control_points: &[Vec2]) -> Vec<Vec2> {
    let mut result =
        Vec::with_capacity(control_points.len().saturating_sub(1) * CATMULL_DETAIL * 2);

    for i in 0..control_points.len().saturating_sub(1) {
        let v1 = if i > 0 {
            control_points[i - 1]
        } else {
            control_points[i]
        };
        let v2 = control_points[i];
        let v3 = if i < control_points.len() - 1 {
            control_points[i + 1]
        } else {
            v2 + v2 - v1
        };
        let v4 = if i < control_points.len() - 2 {
            control_points[i + 2]
        } else {
            v3 + v3 - v2
        };

        for c in 0..CATMULL_DETAIL {
            result.push(catmull_find_point(
                v1,
                v2,
                v3,
                v4,
                c as f32 / CATMULL_DETAIL as f32,
            ));
            result.push(catmull_find_point(
                v1,
                v2,
                v3,
                v4,
                (c + 1) as f32 / CATMULL_DETAIL as f32,
            ));
        }
    }

    result
}

/// Port of `PathApproximator.CircularArcToPiecewiseLinear`.
pub fn circular_arc_to_piecewise_linear(control_points: &[Vec2]) -> Vec<Vec2> {
    let properties = CircularArcProperties::from_control_points(control_points);

    if !properties.is_valid {
        return bezier_to_piecewise_linear(control_points);
    }

    let amount_points = if 2.0 * properties.radius <= CIRCULAR_ARC_TOLERANCE {
        2
    } else {
        let argument = 1.0f32 - CIRCULAR_ARC_TOLERANCE / properties.radius;
        let denominator = 2.0 * (argument as f64).acos();
        let estimated = (properties.theta_range / denominator).ceil();
        let estimated = if estimated.is_finite() {
            estimated as i64
        } else {
            i64::MAX
        };
        estimated.max(2) as usize
    };

    let mut output = Vec::with_capacity(amount_points);

    for i in 0..amount_points {
        let fract = i as f64 / (amount_points - 1) as f64;
        let theta = properties.theta_start + properties.direction * fract * properties.theta_range;
        let offset = Vec2::new(theta.cos() as f32, theta.sin() as f32) * properties.radius;
        output.push(properties.centre + offset);
    }

    output
}

/// Port of `PathApproximator.LinearToPiecewiseLinear`.
pub fn linear_to_piecewise_linear(control_points: &[Vec2]) -> Vec<Vec2> {
    control_points.to_vec()
}

fn bspline_to_bezier_internal(control_points: &[Vec2], degree: &mut i32) -> Vec<Vec<Vec2>> {
    let point_count = control_points.len() - 1;
    *degree = (*degree).min(point_count as i32);

    if *degree == point_count as i32 {
        return vec![control_points.to_vec()];
    }

    let degree = *degree as usize;
    let mut points = control_points.to_vec();
    let mut result = Vec::new();

    for i in 0..point_count - degree {
        let mut sub_bezier = vec![Vec2::ZERO; degree + 1];
        sub_bezier[0] = points[i];

        for j in 0..degree - 1 {
            sub_bezier[j + 1] = points[i + 1];

            for k in 1..degree - j {
                let l = k.min(point_count - degree - i);
                points[i + k] = (l as f32 * points[i + k] + points[i + k + 1]) / (l + 1) as f32;
            }
        }

        sub_bezier[degree] = points[i + 1];
        result.push(sub_bezier);
    }

    result.push(points[point_count - degree..].to_vec());
    result
}

fn bezier_is_flat_enough(control_points: &[Vec2]) -> bool {
    for i in 1..control_points.len() - 1 {
        if (control_points[i - 1] - control_points[i] * 2.0 + control_points[i + 1])
            .length_squared()
            > BEZIER_TOLERANCE * BEZIER_TOLERANCE * 4.0
        {
            return false;
        }
    }

    true
}

fn bezier_subdivide(
    control_points: &[Vec2],
    left: &mut [Vec2],
    right: &mut [Vec2],
    midpoints: &mut [Vec2],
    count: usize,
) {
    for i in 0..count {
        midpoints[i] = control_points[i];
    }

    for i in 0..count {
        left[i] = midpoints[0];
        right[count - i - 1] = midpoints[count - i - 1];

        for j in 0..count - i - 1 {
            midpoints[j] = (midpoints[j] + midpoints[j + 1]) / 2.0;
        }
    }
}

/// Port of `PathApproximator.bezierApproximate` including the C# buffer alias
/// where the right output and the midpoint buffer are the same array.
fn bezier_approximate(control_points: &[Vec2], output: &mut Vec<Vec2>, count: usize) {
    let mut l = vec![Vec2::ZERO; count * 2 - 1];
    let mut r = vec![Vec2::ZERO; count];

    for i in 0..count {
        r[i] = control_points[i];
    }

    for i in 0..count {
        l[i] = r[0];
        // The C# assignment `r[count - i - 1] = midpoints[count - i - 1]`
        // is a self-assignment because `r` and the midpoint buffer alias.
        for j in 0..count - i - 1 {
            r[j] = (r[j] + r[j + 1]) / 2.0;
        }
    }

    for i in 0..count - 1 {
        l[count + i] = r[i + 1];
    }

    output.push(control_points[0]);

    for i in 1..count - 1 {
        let index = 2 * i;
        let p = (l[index - 1] + l[index] * 2.0 + l[index + 1]) * 0.25;
        output.push(p);
    }
}

fn catmull_find_point(v1: Vec2, v2: Vec2, v3: Vec2, v4: Vec2, t: f32) -> Vec2 {
    let t2 = t * t;
    let t3 = t * t2;

    Vec2::new(
        0.5 * (2.0 * v2.x
            + (-v1.x + v3.x) * t
            + (2.0 * v1.x - 5.0 * v2.x + 4.0 * v3.x - v4.x) * t2
            + (-v1.x + 3.0 * v2.x - 3.0 * v3.x + v4.x) * t3),
        0.5 * (2.0 * v2.y
            + (-v1.y + v3.y) * t
            + (2.0 * v1.y - 5.0 * v2.y + 4.0 * v3.y - v4.y) * t2
            + (-v1.y + 3.0 * v2.y - 3.0 * v3.y + v4.y) * t3),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_bezier_has_expected_midpoint() {
        let path = bezier_to_piecewise_linear(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(50.0, 0.0),
            Vec2::new(100.0, 0.0),
        ]);

        assert!(path.len() >= 2);
        assert_eq!(path[0], Vec2::new(0.0, 0.0));
        assert_eq!(*path.last().unwrap(), Vec2::new(100.0, 0.0));
    }

    #[test]
    fn circular_arc_properties_for_a_semicircle() {
        let properties = CircularArcProperties::from_control_points(&[
            Vec2::new(1.0, 0.0),
            Vec2::new(0.0, 1.0),
            Vec2::new(-1.0, 0.0),
        ]);

        assert!(properties.is_valid);
        assert!((properties.radius - 1.0).abs() < 1e-5);
        assert!((properties.centre.x).abs() < 1e-5);
        assert!((properties.centre.y).abs() < 1e-5);
        assert!((properties.theta_range - std::f64::consts::PI).abs() < 1e-5);
    }

    #[test]
    fn collinear_points_do_not_form_a_valid_circular_arc() {
        let properties = CircularArcProperties::from_control_points(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(2.0, 0.0),
        ]);

        assert!(!properties.is_valid);
    }
}
