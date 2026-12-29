//! Port of `osu.Game/Rulesets/Objects/SliderPath.cs`,
//! `PathControlPoint.cs`, and `Types/PathType.cs`.
//!
//! The C# class caches its calculated path and invalidates the cache when a
//! control point changes. The Rust port calculates eagerly for constructors and
//! for the only mutable operation currently needed (the old OptmiseCatmull
//! compatibility flag).

use crate::geometry::{Precision, Vec2};
use crate::path_approximator::{
    bspline_to_piecewise_linear, catmull_to_piecewise_linear, circular_arc_to_piecewise_linear,
    linear_to_piecewise_linear, CircularArcProperties,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum SplineType {
    Catmull,
    BSpline,
    Linear,
    PerfectCurve,
}

/// Port of `PathType`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct PathType {
    pub spline_type: SplineType,
    pub degree: Option<i32>,
}

impl PathType {
    pub const CATMULL: Self = Self {
        spline_type: SplineType::Catmull,
        degree: None,
    };
    pub const BEZIER: Self = Self {
        spline_type: SplineType::BSpline,
        degree: None,
    };
    pub const LINEAR: Self = Self {
        spline_type: SplineType::Linear,
        degree: None,
    };
    pub const PERFECT_CURVE: Self = Self {
        spline_type: SplineType::PerfectCurve,
        degree: None,
    };

    pub fn bspline(degree: i32) -> Option<Self> {
        if degree <= 0 {
            None
        } else {
            Some(Self {
                spline_type: SplineType::BSpline,
                degree: Some(degree),
            })
        }
    }
}

/// Port of `PathControlPoint`.
#[derive(Clone, Debug, PartialEq)]
pub struct PathControlPoint {
    pub position: Vec2,
    pub path_type: Option<PathType>,
}

impl PathControlPoint {
    pub fn new(position: Vec2, path_type: Option<PathType>) -> Self {
        Self {
            position,
            path_type,
        }
    }
}

/// Port of `SliderPath`.
#[derive(Clone, Debug, PartialEq)]
pub struct SliderPath {
    control_points: Vec<PathControlPoint>,
    expected_distance: Option<f64>,
    optimise_catmull: bool,
    calculated_path: Vec<Vec2>,
    cumulative_length: Vec<f64>,
    segment_ends: Vec<usize>,
    segment_end_distances: Vec<f64>,
    optimised_length: f64,
    calculated_length: f64,
}

impl SliderPath {
    pub fn new(control_points: Vec<PathControlPoint>, expected_distance: Option<f64>) -> Self {
        let mut path = Self {
            control_points,
            expected_distance,
            optimise_catmull: false,
            calculated_path: Vec::new(),
            cumulative_length: Vec::new(),
            segment_ends: Vec::new(),
            segment_end_distances: Vec::new(),
            optimised_length: 0.0,
            calculated_length: 0.0,
        };
        path.calculate_path();
        path.calculate_length();
        path
    }

    pub fn control_points(&self) -> &[PathControlPoint] {
        &self.control_points
    }

    pub fn expected_distance(&self) -> Option<f64> {
        self.expected_distance
    }

    /// Port of the distance after shortening/lengthening to `ExpectedDistance`.
    pub fn distance(&self) -> f64 {
        self.cumulative_length.last().copied().unwrap_or(0.0)
    }

    /// Port of `CalculatedDistance`.
    pub fn calculated_distance(&self) -> f64 {
        self.calculated_length
    }

    /// Port of `CalculatedPath`.
    pub fn calculated_path(&self) -> &[Vec2] {
        &self.calculated_path
    }

    pub fn has_valid_length_for_placement(&self) -> bool {
        Precision::definitely_bigger_f64(self.distance(), 0.0, 1.0)
    }

    pub fn get_segment_ends(&self) -> Vec<f64> {
        let distance = self.distance();
        self.segment_end_distances
            .iter()
            .map(|d| *d / distance)
            .collect()
    }

    pub fn position_at(&self, progress: f64) -> Vec2 {
        let d = progress.clamp(0.0, 1.0) * self.distance();
        self.interpolate_vertices(self.index_of_distance(d), d)
    }

    pub fn set_optimise_catmull(&mut self, value: bool) {
        if self.optimise_catmull == value {
            return;
        }

        self.optimise_catmull = value;
        self.calculate_path();
        self.calculate_length();
    }

    fn calculate_path(&mut self) {
        self.calculated_path.clear();
        self.segment_ends.clear();
        self.optimised_length = 0.0;

        if self.control_points.is_empty() {
            return;
        }

        let vertices: Vec<Vec2> = self
            .control_points
            .iter()
            .map(|point| point.position)
            .collect();

        let mut start = 0usize;

        for i in 0..self.control_points.len() {
            if self.control_points[i].path_type.is_none() && i < self.control_points.len() - 1 {
                continue;
            }

            let segment_vertices = &vertices[start..=i];
            let segment_type = self.control_points[start]
                .path_type
                .unwrap_or(PathType::LINEAR);

            if segment_vertices.len() == 1 {
                self.calculated_path.push(segment_vertices[0]);
            } else if segment_vertices.len() > 1 {
                let sub_path = self.calculate_sub_path(segment_vertices, segment_type);
                let skip_first = self
                    .calculated_path
                    .last()
                    .is_some_and(|last| sub_path.first().is_some_and(|first| last == first));

                for (index, vertex) in sub_path.into_iter().enumerate() {
                    if skip_first && index == 0 {
                        continue;
                    }
                    self.calculated_path.push(vertex);
                }
            }

            if i > 0 {
                self.segment_ends
                    .push(self.calculated_path.len().saturating_sub(1));
            }

            start = i;
        }
    }

    fn calculate_sub_path(
        &mut self,
        sub_control_points: &[Vec2],
        path_type: PathType,
    ) -> Vec<Vec2> {
        match path_type.spline_type {
            SplineType::Linear => linear_to_piecewise_linear(sub_control_points),
            SplineType::PerfectCurve => {
                if sub_control_points.len() != 3 {
                    return self.fallback_bspline(sub_control_points, path_type);
                }

                let properties = CircularArcProperties::from_control_points(sub_control_points);

                if !properties.is_valid {
                    return self.fallback_bspline(sub_control_points, path_type);
                }

                let sub_points = if 2.0 * properties.radius <= 0.1 {
                    2.0
                } else {
                    let argument = 1.0f32 - 0.1 / properties.radius;
                    let denominator = 2.0 * (argument as f64).acos();
                    properties.theta_range / denominator
                };

                if sub_points.is_finite() && sub_points.ceil() >= 1000.0 {
                    return self.fallback_bspline(sub_control_points, path_type);
                }

                let sub_path = circular_arc_to_piecewise_linear(sub_control_points);

                if sub_path.is_empty() {
                    return self.fallback_bspline(sub_control_points, path_type);
                }

                sub_path
            }
            SplineType::Catmull => {
                let sub_path = catmull_to_piecewise_linear(sub_control_points);

                if !self.optimise_catmull {
                    return sub_path;
                }

                // Port of the stable-style Catmull optimization. This is kept
                // available, although the parser/gameplay path leaves it off.
                const CATMULL_DETAIL: usize = 50;
                const CATMULL_SEGMENT_LENGTH: usize = CATMULL_DETAIL * 2;

                let mut optimised_path = Vec::with_capacity(sub_path.len());
                let mut last_start: Option<Vec2> = None;
                let mut length_removed_since_start: f64 = 0.0;

                for i in 0..sub_path.len() {
                    let Some(start) = last_start else {
                        optimised_path.push(sub_path[i]);
                        last_start = Some(sub_path[i]);
                        continue;
                    };

                    let dist_from_start = start.distance(sub_path[i]);
                    length_removed_since_start += sub_path[i - 1].distance(sub_path[i]) as f64;

                    if dist_from_start > 6.0
                        || (i + 1) % CATMULL_SEGMENT_LENGTH == 0
                        || i == sub_path.len() - 1
                    {
                        optimised_path.push(sub_path[i]);
                        self.optimised_length +=
                            length_removed_since_start - dist_from_start as f64;
                        last_start = None;
                        length_removed_since_start = 0.0;
                    }
                }

                optimised_path
            }
            SplineType::BSpline => self.fallback_bspline(sub_control_points, path_type),
        }
    }

    fn fallback_bspline(&self, sub_control_points: &[Vec2], path_type: PathType) -> Vec<Vec2> {
        let degree = path_type.degree.unwrap_or(sub_control_points.len() as i32);
        bspline_to_piecewise_linear(sub_control_points, degree)
    }

    fn calculate_length(&mut self) {
        self.calculated_length = self.optimised_length;
        self.cumulative_length.clear();
        self.cumulative_length.push(0.0);

        for i in 0..self.calculated_path.len().saturating_sub(1) {
            let diff = self.calculated_path[i + 1] - self.calculated_path[i];
            self.calculated_length += diff.length() as f64;
            self.cumulative_length.push(self.calculated_length);
        }

        self.segment_end_distances = self
            .segment_ends
            .iter()
            .map(|&index| self.cumulative_length.get(index).copied().unwrap_or(0.0))
            .collect();

        let Some(expected_distance) = self.expected_distance else {
            return;
        };

        if self.calculated_length == expected_distance {
            return;
        }

        // In osu-stable, if the last two path points are equal, extension is not
        // performed.
        if self.calculated_path.len() >= 2
            && self.calculated_path[self.calculated_path.len() - 1]
                == self.calculated_path[self.calculated_path.len() - 2]
            && expected_distance > self.calculated_length
        {
            self.cumulative_length.push(self.calculated_length);
            return;
        }

        self.cumulative_length.pop();

        let mut path_end_index = self.calculated_path.len() as isize - 1;

        if self.calculated_length > expected_distance {
            while self
                .cumulative_length
                .last()
                .is_some_and(|length| *length >= expected_distance)
            {
                self.cumulative_length.pop();

                if path_end_index >= 0 {
                    self.calculated_path.remove(path_end_index as usize);
                    path_end_index -= 1;
                }
            }
        }

        if path_end_index <= 0 {
            self.cumulative_length.push(0.0);
            return;
        }

        let path_end = path_end_index as usize;
        let direction =
            (self.calculated_path[path_end] - self.calculated_path[path_end - 1]).normalized();
        let current_length = self.cumulative_length.last().copied().unwrap_or(0.0);
        self.calculated_path[path_end] = self.calculated_path[path_end - 1]
            + direction * ((expected_distance - current_length) as f32);
        self.cumulative_length.push(expected_distance);
    }

    fn index_of_distance(&self, d: f64) -> usize {
        match self
            .cumulative_length
            .binary_search_by(|length| length.total_cmp(&d))
        {
            Ok(index) | Err(index) => index,
        }
    }

    fn interpolate_vertices(&self, index: usize, d: f64) -> Vec2 {
        if self.calculated_path.is_empty() {
            return Vec2::ZERO;
        }

        if index == 0 {
            return self.calculated_path[0];
        }

        if index >= self.calculated_path.len() {
            return *self.calculated_path.last().unwrap();
        }

        let p0 = self.calculated_path[index - 1];
        let p1 = self.calculated_path[index];
        let d0 = self
            .cumulative_length
            .get(index - 1)
            .copied()
            .unwrap_or(0.0);
        let d1 = self.cumulative_length.get(index).copied().unwrap_or(0.0);

        if Precision::almost_equals_f64(d0, d1) {
            return p0;
        }

        let w = (d - d0) / (d1 - d0);
        p0 + (p1 - p0) * (w as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linear_path() -> SliderPath {
        SliderPath::new(
            vec![
                PathControlPoint::new(Vec2::new(0.0, 0.0), Some(PathType::LINEAR)),
                PathControlPoint::new(Vec2::new(100.0, 0.0), None),
            ],
            None,
        )
    }

    #[test]
    fn linear_path_distance_and_position_match() {
        let path = linear_path();

        assert!((path.distance() - 100.0).abs() < 1e-5);
        assert!((path.position_at(0.0).x - 0.0).abs() < 1e-5);
        assert!((path.position_at(0.5).x - 50.0).abs() < 1e-5);
        assert!((path.position_at(1.0).x - 100.0).abs() < 1e-5);
    }

    #[test]
    fn expected_distance_shortens_the_path() {
        let path = SliderPath::new(
            vec![
                PathControlPoint::new(Vec2::new(0.0, 0.0), Some(PathType::LINEAR)),
                PathControlPoint::new(Vec2::new(100.0, 0.0), None),
            ],
            Some(40.0),
        );

        assert!((path.distance() - 40.0).abs() < 1e-5);
        assert!((path.position_at(0.5).x - 20.0).abs() < 1e-5);
    }

    #[test]
    fn quadratic_bezier_has_the_expected_endpoints() {
        let path = SliderPath::new(
            vec![
                PathControlPoint::new(Vec2::new(0.0, 0.0), Some(PathType::BEZIER)),
                PathControlPoint::new(Vec2::new(50.0, 100.0), None),
                PathControlPoint::new(Vec2::new(100.0, 0.0), None),
            ],
            None,
        );

        assert_eq!(path.position_at(0.0), Vec2::new(0.0, 0.0));
        assert_eq!(path.position_at(1.0), Vec2::new(100.0, 0.0));
        assert!(path.distance() > 100.0);
    }

    #[test]
    fn perfect_curve_uses_the_circular_arc_approximation() {
        let path = SliderPath::new(
            vec![
                PathControlPoint::new(Vec2::new(1.0, 0.0), Some(PathType::PERFECT_CURVE)),
                PathControlPoint::new(Vec2::new(0.0, 1.0), None),
                PathControlPoint::new(Vec2::new(-1.0, 0.0), None),
            ],
            None,
        );

        // The framework's circular-arc tolerance selects four points for this
        // radius, giving three 60-degree chords with total length 3.0.
        assert!((path.distance() - 3.0).abs() < 1e-4);
        assert!((path.position_at(0.5).y - 0.8660254).abs() < 1e-4);
    }

    #[test]
    fn geometry_matches_the_csharp_oztapm_assembly() {
        // Reference values printed from the built OZtapM osu.Game.dll using
        // SliderPath directly.
        let bezier = SliderPath::new(
            vec![
                PathControlPoint::new(Vec2::new(0.0, 0.0), Some(PathType::BEZIER)),
                PathControlPoint::new(Vec2::new(50.0, 100.0), None),
                PathControlPoint::new(Vec2::new(100.0, 0.0), None),
            ],
            None,
        );

        assert!((bezier.distance() - 147.8870062828064).abs() < 1e-9);
        assert_eq!(bezier.calculated_path().len(), 65);
        let p = bezier.position_at(0.5);
        assert!((p.x - 50.0).abs() < 1e-5);
        assert!((p.y - 50.0).abs() < 1e-5);

        let catmull = SliderPath::new(
            vec![
                PathControlPoint::new(Vec2::new(0.0, 0.0), Some(PathType::CATMULL)),
                PathControlPoint::new(Vec2::new(50.0, 100.0), None),
                PathControlPoint::new(Vec2::new(100.0, 0.0), None),
            ],
            None,
        );

        assert!((catmull.distance() - 227.80178713798523).abs() < 1e-9);
        assert_eq!(catmull.calculated_path().len(), 200);
        let p = catmull.position_at(0.5);
        assert!((p.x - 50.072792).abs() < 1e-4);
        assert!((p.y - 99.99423).abs() < 1e-4);
    }
}
