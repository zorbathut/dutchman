//! The round section a sweep states by its diameter alone, as a helper sketch.
//!
//! The source draws no profile: its section is a circle centered on the path and square to
//! it. SolidCraft's sweep takes a sketch profile, so one circle of the stated diameter is
//! drawn on the plane through a free end of the path. An open path has two free ends; in a
//! plain sweep, or one with a twist, a round section swept from either fills the same tube, so
//! the choice between them states nothing the source leaves open. The twist changes nothing
//! either, and is not written. With a fixed direction, an end scale or a guide rail the shape
//! depends on the end it starts at, so the sweep mapping refuses those. A closed path has no
//! free end, and is refused.

use serde_json::{json, Value};

use super::sketch::{cross, dot, number, synthesized, unit, V3};
use super::{name, Context};

/// How far apart (mm) the ends of two path curves may be and still meet, as SolidCraft joins
/// the curves of a path.
const MEET: f64 = 1e-3;

/// The most curves one path is searched for its free ends.
const MAX_CURVES: usize = 2048;

/// One end of a path curve: where it is, and the direction the curve runs there (of either
/// sense), when the curve states it exactly.
#[derive(Clone, Copy, Debug)]
pub(super) struct End {
    pub(super) at: V3,
    pub(super) along: Option<V3>,
}

/// A circular section placed on its path, ready to draw.
#[derive(Debug)]
pub(super) struct Section {
    diameter: f64,
    center: V3,
    normal: V3,
}

/// Places the circular section `section` states at a free end of `path`.
pub(super) fn place(section: &Value, path: &Value, ctx: &Context) -> Result<Section, String> {
    let diameter = number(section.pointer("/value/diameter"))
        .filter(|diameter| diameter.is_finite() && *diameter > 0.0)
        .ok_or("the diameter of its circular section is not stated")?;
    let start = free_end(&ends(path, ctx)?)?;
    let normal = start
        .along
        .and_then(unit)
        .ok_or("its path has no line or arc at either end to square its circular section to")?;
    Ok(Section {
        diameter,
        center: start.at,
        normal,
    })
}

impl Section {
    /// Draws the section in a sketch of its own before `feature`, and returns the sketch's
    /// feature id with the profile it holds.
    pub(super) fn draw(self, feature: &Value, ctx: &mut Context) -> Result<(u64, Value), String> {
        let helper = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
            .into_iter()
            .min_by(|a, b| {
                dot(*a, self.normal)
                    .abs()
                    .total_cmp(&dot(*b, self.normal).abs())
            })
            .ok_or("its path has no direction where it starts")?;
        let x =
            unit(cross(helper, self.normal)).ok_or("its path has no direction where it starts")?;
        let y = unit(cross(self.normal, x)).ok_or("its path has no direction where it starts")?;
        let entity = json!({"id": "section", "construction": false, "geometry": {
            "kind": "circle", "center": {"u": 0.0, "v": 0.0}, "radius": self.diameter / 2.0}});
        let id = ctx.id();
        let title = format!("{} section", name(feature).unwrap_or("Sweep"));
        let (mut sketch, mapped) = synthesized(id, &title, (self.center, x, y), &[entity])?;
        let circle = mapped
            .curve("section")
            .ok_or("its circular section could not be drawn")?;
        // The one size the source states stays a dimension to edit.
        if let Some(fields) = sketch.get_mut("sketch").and_then(Value::as_object_mut) {
            fields.insert(
                "constraints".to_owned(),
                json!([{"id": "k1", "type": "diameter", "c": circle.index, "value": self.diameter}]),
            );
        }
        let profiles = json!({"type": "curves", "loops": [circle.ids()]});
        ctx.extra.push(sketch);
        Ok((id, profiles))
    }
}

/// The two ends of every curve of `path`, in model space.
fn ends(path: &Value, ctx: &Context) -> Result<Vec<[End; 2]>, String> {
    let closed = || {
        "a circular section along a closed path is not mapped yet: the source does not state \
         where the section starts"
            .to_owned()
    };
    let missing = || "its path uses a curve the sketch does not carry".to_owned();
    let sketch = path
        .pointer("/value/sketch")
        .or_else(|| path.get("value"))
        .and_then(Value::as_str)
        .ok_or("its path sketch is not resolved")?;
    let spatial = path.get("kind").and_then(Value::as_str) == Some("spatial_sketch_curves");
    let curves: Vec<&str> = if path.get("kind").and_then(Value::as_str) == Some("sketch") {
        vec![super::sweep::only_curve(sketch, ctx, "path")?]
    } else {
        path.pointer("/value/curves")
            .and_then(Value::as_array)
            .ok_or("its path is malformed")?
            .iter()
            .map(|curve| {
                curve
                    .as_str()
                    .ok_or_else(|| "its path is malformed".to_owned())
            })
            .collect::<Result<_, _>>()?
    };
    if curves.len() > MAX_CURVES {
        return Err("its path has more curves than are searched for its start".to_owned());
    }
    curves
        .into_iter()
        .map(|curve| {
            if spatial {
                let geometry = ctx
                    .row("spatial_sketch_entities", curve)
                    .and_then(|row| row.get("geometry"))
                    .ok_or_else(missing)?;
                return super::spatial::ends(geometry)?.ok_or_else(closed);
            }
            let mapped = ctx.sketches.get(sketch).ok_or_else(missing)?;
            let drawn = mapped.curve(curve).ok_or_else(missing)?;
            let at = |index: Option<usize>| {
                index
                    .and_then(|index| mapped.points.get(index))
                    .map(|(_, at)| mapped.world(*at))
            };
            let (Some(start), Some(end)) = (at(drawn.start), at(drawn.end)) else {
                return Err(closed());
            };
            let sub = |[a0, a1, a2]: V3, [b0, b1, b2]: V3| [a0 - b0, a1 - b1, a2 - b2];
            let along = |p: V3| match (drawn.kind, drawn.pieces.is_empty()) {
                ("line", true) => Some(sub(end, start)),
                ("arc", true) => {
                    at(drawn.center).map(|center| cross(mapped.normal, sub(p, center)))
                }
                _ => None,
            };
            Ok([start, end].map(|p| End {
                at: p,
                along: along(p),
            }))
        })
        .collect()
}

/// A free end of the one open chain `curves` form, whatever order they are listed in: the
/// first listed that states its direction, or either when none does.
fn free_end(curves: &[[End; 2]]) -> Result<End, String> {
    let meet = |[a0, a1, a2]: V3, [b0, b1, b2]: V3| {
        ((a0 - b0).powi(2) + (a1 - b1).powi(2) + (a2 - b2).powi(2)).sqrt() <= MEET
    };
    let chain = || "its path is not one open chain of curves".to_owned();
    // The curves another end of which lies on the end `at` of curve `own`.
    let neighbors = |own: usize, at: V3| -> Vec<usize> {
        curves
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != own)
            .flat_map(|(index, ends)| {
                ends.iter()
                    .filter(|end| meet(end.at, at))
                    .map(move |_| index)
            })
            .collect()
    };
    let mut free: Vec<(usize, End)> = Vec::new();
    let mut next: Vec<Vec<usize>> = Vec::new();
    for (index, ends) in curves.iter().enumerate() {
        let [a, b] = ends;
        if meet(a.at, b.at) {
            return Err(
                "a circular section along a closed path is not mapped yet: the source does \
                 not state where the section starts"
                    .to_owned(),
            );
        }
        let mut touching = Vec::new();
        for end in ends {
            let met = neighbors(index, end.at);
            match met.as_slice() {
                [] => free.push((index, *end)),
                [other] => touching.push(*other),
                _ => return Err(chain()),
            }
        }
        next.push(touching);
    }
    if free.is_empty() && !curves.is_empty() {
        return Err(
            "a circular section along a closed path is not mapped yet: the source does not \
             state where the section starts"
                .to_owned(),
        );
    }
    let [(first, _), _] = free.as_slice() else {
        return Err(chain());
    };
    // Two free ends could still leave a separate ring: the walk from one must pass every curve.
    let (mut previous, mut current, mut passed) = (None, *first, 1usize);
    while let Some(onward) = next.get(current).and_then(|touching| {
        touching
            .iter()
            .copied()
            .find(|other| Some(*other) != previous)
    }) {
        if passed >= curves.len() {
            break;
        }
        previous = Some(current);
        current = onward;
        passed = passed.saturating_add(1);
    }
    if passed != curves.len() {
        return Err(chain());
    }
    free.iter()
        .find(|(_, end)| end.along.is_some())
        .or_else(|| free.first())
        .map(|(_, end)| *end)
        .ok_or_else(chain)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn line(a: V3, b: V3) -> [End; 2] {
        let along = Some([b[0] - a[0], b[1] - a[1], b[2] - a[2]]);
        [End { at: a, along }, End { at: b, along }]
    }

    fn bare(a: V3, b: V3) -> [End; 2] {
        line(a, b).map(|end| End { along: None, ..end })
    }

    const A: V3 = [0.0, 0.0, 0.0];
    const B: V3 = [10.0, 0.0, 0.0];
    const C: V3 = [10.0, 10.0, 0.0];
    const D: V3 = [10.0, 10.0, 10.0];

    #[test]
    fn a_free_end_is_found_in_any_order_and_sense() {
        for curves in [
            vec![line(A, B), line(B, C), line(C, D)],
            vec![line(C, B), line(D, C), line(A, B)],
        ] {
            let end = free_end(&curves).unwrap();
            assert!(end.at == A || end.at == D, "{end:?}");
        }
        assert_eq!(free_end(&[line(B, A)]).unwrap().at, B);
    }

    #[test]
    fn a_free_end_without_a_direction_yields_to_the_other() {
        let end = free_end(&[bare(A, B), line(B, C)]).unwrap();
        assert_eq!(end.at, C);
        assert!(free_end(&[bare(A, B)]).unwrap().along.is_none());
    }

    #[test]
    fn closed_branched_and_broken_paths_have_no_start() {
        for closed in [
            vec![line(A, B), line(B, C), line(C, A)],
            vec![bare(A, A)],
            vec![bare(A, B), bare(B, A)],
        ] {
            assert!(free_end(&closed).unwrap_err().contains("closed path"));
        }
        let far = [50.0, 0.0, 0.0];
        for broken in [
            vec![],
            vec![line(A, B), line(C, D)],
            vec![line(A, B), line(B, C), line(B, far)],
            // One open curve beside a separate ring.
            vec![line(A, far), line(B, C), line(C, D), line(D, B)],
        ] {
            assert!(free_end(&broken).unwrap_err().contains("one open chain"));
        }
    }
}
