//! Whether the stored shapes on the two sides of a move are one shape, moved as the step states.

use std::collections::BTreeMap;

use cadmpeg_ir::document::Topology;

use super::{body_records, StateIndex, Touched};

/// How far a stored point may lie from where the motion takes it, in millimetres.
const NEAR: f64 = 1e-4;
/// The most points of one side that are compared.
const POINTS: usize = 20_000;
/// A direction shorter than one, so that two points are never further apart along it than they
/// are. It is askew to the model axes, where many points share a coordinate.
const ALONG: [f64; 3] = [0.67, 0.54, 0.41];

impl StateIndex<'_> {
    /// Checks that the points of the bodies `touched` lists lie after `feature` where `motion`
    /// takes them from before it. The error says what is missing or different.
    pub(in crate::design_history) fn shows_motion(
        &self,
        feature: &str,
        touched: &Touched,
        motion: &[[f64; 4]; 3],
    ) -> Result<(), String> {
        const UNREAD: &str = "the points of the bodies this step changed are not stored";
        let place = self.outputs.places.get(feature).ok_or(UNREAD)?;
        let before = self.step_state(place, false)?;
        let after = self.step_state(place, true)?;
        let old = positions(
            before.records(),
            touched.changed.iter().chain(&touched.gone),
        );
        let new = positions(after.records(), touched.changed.iter().chain(&touched.made));
        let (old, new) = old.zip(new).ok_or(UNREAD)?;
        if old.len() > POINTS || new.len() > POINTS {
            return Err("the bodies this step changed have too many points to compare".into());
        }
        let moved: Vec<[f64; 3]> = old.iter().map(|point| placed(motion, point)).collect();
        if covers(&moved, &new) && covers(&new, &moved) {
            Ok(())
        } else {
            Err("the stored shape this step changed is not its earlier shape moved as the step states".into())
        }
    }
}

/// The points of the bodies `ids` where each body is placed. `None` when one of them has none.
fn positions<'i>(
    records: &Topology,
    ids: impl Iterator<Item = &'i String>,
) -> Option<Vec<[f64; 3]>> {
    let reached = body_records(records)?;
    let points: BTreeMap<&str, _> = records
        .points
        .iter()
        .map(|point| (point.id.as_str(), point))
        .collect();
    let mut found = Vec::new();
    for id in ids {
        let transform = records
            .bodies
            .iter()
            .find(|body| body.id.as_str() == id)?
            .transform;
        let known = found.len();
        for row in reached.get(id)?.keys() {
            let Some(point) = points.get(row.as_str()) else {
                continue;
            };
            let at = point.position().get();
            let at = match transform {
                Some(transform) => transform.apply_point(at)?.get(),
                None => at,
            };
            found.push([at.x, at.y, at.z]);
        }
        if found.len() == known {
            return None;
        }
    }
    Some(found)
}

fn placed(motion: &[[f64; 4]; 3], point: &[f64; 3]) -> [f64; 3] {
    let [x, y, z] = *point;
    motion.map(|[a, b, c, d]| a * x + b * y + c * z + d)
}

fn along(point: &[f64; 3]) -> f64 {
    point.iter().zip(ALONG).map(|(n, d)| n * d).sum()
}

/// Whether each of `points` has one of `others` near it.
fn covers(others: &[[f64; 3]], points: &[[f64; 3]]) -> bool {
    let mut others: Vec<(f64, &[f64; 3])> =
        others.iter().map(|other| (along(other), other)).collect();
    others.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    points.iter().all(|point| {
        let at = along(point);
        // Rounding of the sum must not leave out a point at the limit.
        let first = others.partition_point(|(other, _)| *other < at - 2.0 * NEAR);
        others
            .iter()
            .skip(first)
            .take_while(|(other, _)| *other <= at + 2.0 * NEAR)
            .any(|(_, other)| {
                let [dx, dy, dz] = [0, 1, 2].map(|axis: usize| {
                    other
                        .get(axis)
                        .zip(point.get(axis))
                        .map_or(f64::NAN, |(a, b)| a - b)
                });
                dx.hypot(dy).hypot(dz) <= NEAR
            })
    })
}
