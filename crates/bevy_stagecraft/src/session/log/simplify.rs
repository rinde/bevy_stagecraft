//! Ramer-Douglas-Peucker simplification of a recorded path.

use bevy::math::Vec2;

pub(super) fn simplify(points: &[Vec2], tolerance: f32) -> Vec<usize> {
    let indexed: Vec<(usize, Vec2)> = points.iter().copied().enumerate().collect();
    let mut kept = Vec::new();
    if let Some((first, _)) = indexed.first() {
        kept.push(*first);
    }
    simplify_from(&indexed, tolerance, &mut kept);
    kept
}

fn simplify_from(points: &[(usize, Vec2)], tolerance: f32, kept: &mut Vec<usize>) {
    let (Some(&(_, start)), Some(&(last_index, end))) = (points.first(), points.last()) else {
        return;
    };
    if points.len() < 2 {
        return;
    }
    let farthest = points
        .iter()
        .enumerate()
        .skip(1)
        .take(points.len().saturating_sub(2))
        .map(|(at, (_, point))| (at, distance_to_segment(*point, start, end)))
        .max_by(|(_, a), (_, b)| a.total_cmp(b));
    match farthest {
        Some((at, distance)) if distance > tolerance => {
            simplify_from(points.get(..=at).unwrap_or_default(), tolerance, kept);
            simplify_from(points.get(at..).unwrap_or_default(), tolerance, kept);
        }
        _ => kept.push(last_index),
    }
}

fn distance_to_segment(point: Vec2, start: Vec2, end: Vec2) -> f32 {
    let along = end - start;
    let length_squared = along.length_squared();
    if length_squared <= f32::EPSILON {
        return point.distance(start);
    }
    let t = ((point - start).dot(along) / length_squared).clamp(0.0, 1.0);
    point.distance(start + along * t)
}
