//! Soft edge costs: crossing a connector is preferable to crossing a node,
//! but shared/near-parallel runs should find separate lanes where possible.
use super::{Point, Route, geometry};

pub(super) fn plan_score(
    routes: &[Route],
    boxes: &[crate::geometry::BoxNode],
) -> (usize, usize, u64) {
    let hits = routes
        .iter()
        .filter(|r| !geometry::route_is_clear(&r.points, boxes, &[]))
        .count();
    let mut crossings = 0;
    let mut length = 0.0;
    for (i, r) in routes.iter().enumerate() {
        for p in r.points.windows(2) {
            length += (p[1].x - p[0].x).hypot(p[1].y - p[0].y);
            crossings += routes[..i]
                .iter()
                .flat_map(|s| s.points.windows(2))
                .filter(|q| geometry::crosses(p[0], p[1], q[0], q[1]))
                .count();
        }
    }
    (hits, crossings, length.round() as u64)
}

pub(super) fn penalty(a: Point, b: Point, previous: &[Route]) -> f64 {
    previous
        .iter()
        .flat_map(|r| r.points.windows(2))
        .map(|q| segment_penalty(a, b, q))
        .sum()
}

fn segment_penalty(a: Point, b: Point, q: &[Point]) -> f64 {
    if a.x.min(b.x) > q[0].x.max(q[1].x) + 8.0
        || a.x.max(b.x) < q[0].x.min(q[1].x) - 8.0
        || a.y.min(b.y) > q[0].y.max(q[1].y) + 8.0
        || a.y.max(b.y) < q[0].y.min(q[1].y) - 8.0
    {
        return 0.0;
    }
    let overlap =
        |a: f64, b: f64, c: f64, d: f64| (a.max(b).min(c.max(d)) - a.min(b).max(c.min(d))).max(0.0);
    let horizontal = (a.y - b.y).abs() < 1e-6 && (q[0].y - q[1].y).abs() < 1e-6;
    let vertical = (a.x - b.x).abs() < 1e-6 && (q[0].x - q[1].x).abs() < 1e-6;
    let shared = if horizontal && (a.y - q[0].y).abs() < 8.0 {
        overlap(a.x, b.x, q[0].x, q[1].x)
    } else if vertical && (a.x - q[0].x).abs() < 8.0 {
        overlap(a.y, b.y, q[0].y, q[1].y)
    } else {
        0.0
    };
    if shared > 0.0 {
        shared * 8.0
    } else if geometry::crosses(a, b, q[0], q[1]) {
        160.0
    } else {
        0.0
    }
}

pub(super) struct Indexed {
    segments: Vec<[Point; 2]>,
    index: super::spatial::Index,
}
impl Indexed {
    pub fn new(previous: &[Route]) -> Self {
        let segments: Vec<_> = previous
            .iter()
            .flat_map(|r| r.points.windows(2))
            .map(|p| [p[0], p[1]])
            .collect();
        let index = super::spatial::Index::new(segments.iter().map(|p| {
            (
                p[0].x.min(p[1].x) - 8.0,
                p[0].y.min(p[1].y) - 8.0,
                p[0].x.max(p[1].x) + 8.0,
                p[0].y.max(p[1].y) + 8.0,
            )
        }));
        Self { segments, index }
    }
    pub fn penalty(&self, a: Point, b: Point) -> f64 {
        let mut ids: Vec<_> = self
            .index
            .query(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter()
            .map(|i| segment_penalty(a, b, &self.segments[i]))
            .sum()
    }
    pub fn score(&self, points: &[Point]) -> f64 {
        points
            .windows(2)
            .map(|p| (p[1].x - p[0].x).hypot(p[1].y - p[0].y) + self.penalty(p[0], p[1]))
            .sum::<f64>()
            + points.len().saturating_sub(2) as f64 * 24.0
    }
}

/// Separate long shared runs without moving their docks or crossing obstacles.
pub(super) fn separate(
    mut points: Vec<Point>,
    boxes: &[crate::geometry::BoxNode],
    from: usize,
    to: usize,
    previous: &[Route],
) -> Vec<Point> {
    if points.len() < 4 || !super::orthogonal::axis_aligned(&points) {
        return points;
    }
    let check = super::obstacles::Obstacles::new(boxes, from, to).indexed();
    if !check.clear_segments(&points, &[]) {
        return points;
    }
    let costs = Indexed::new(previous);
    for _ in 0..2 {
        for i in 1..points.len() - 2 {
            let horizontal = (points[i].y - points[i + 1].y).abs() < 1e-6;
            let mut best = costs.score(&points);
            let original = points.clone();
            for delta in [
                -8.0, 8.0, -16.0, 16.0, -24.0, 24.0, -32.0, 32.0, -48.0, 48.0,
            ] {
                let mut candidate = original.clone();
                for p in &mut candidate[i..=i + 1] {
                    if horizontal {
                        p.y += delta;
                    } else {
                        p.x += delta;
                    }
                }
                let cost = costs.score(&candidate);
                if cost + 1e-6 < best
                    && super::corridor::simple(&candidate)
                    && check.clear_segments(&candidate, &[])
                {
                    points = candidate;
                    best = cost;
                }
            }
        }
    }
    points
}

/// When diagonals are allowed, pull a safe graph path taut through free space.
/// This removes grid zigzags and shared tracks without cutting through nodes.
pub(super) fn shortcuts(
    mut points: Vec<Point>,
    boxes: &[crate::geometry::BoxNode],
    from: usize,
    to: usize,
    previous: &[Route],
    fixed_ends: [bool; 2],
) -> Vec<Point> {
    let check = super::obstacles::Obstacles::new(boxes, from, to).indexed();
    if !check.clear_segments(&points, &[]) {
        return points;
    }
    let costs = Indexed::new(previous);
    let mut i = usize::from(fixed_ends[0]);
    while i + 2 < points.len() {
        let last = points.len() - usize::from(fixed_ends[1]);
        let current = costs.score(&points);
        for j in (i + 2..last).rev() {
            if !check.clear_segments(&[points[i], points[j]], &[]) {
                continue;
            }
            let candidate: Vec<_> = points[..=i].iter().chain(&points[j..]).copied().collect();
            if costs.score(&candidate) + 1e-6 < current && super::corridor::simple(&candidate) {
                points = candidate;
                break;
            }
        }
        i += 1;
    }
    points
}

pub(super) fn score(points: &[Point], previous: &[Route]) -> f64 {
    points
        .windows(2)
        .map(|p| (p[1].x - p[0].x).hypot(p[1].y - p[0].y) + penalty(p[0], p[1], previous))
        .sum::<f64>()
        + points.len().saturating_sub(2) as f64 * 24.0
}
