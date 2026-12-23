//! Whether the written geometry holds everything the source does.
//!
//! The result decides, not the losses on the way: a part is incomplete when it opens with
//! fewer faces or bodies than the source holds, or when a source solid opens as an open
//! surface or without a volume. Faces that SolidCraft merges are not missing, and neither are
//! cavities too small to make or to see, which it leaves out. A solid shows that nothing else
//! is gone by closing; a surface body can't, so the surface bodies may together open with no
//! fewer faces than merging explains.

use std::collections::{HashMap, HashSet};

use cadmpeg_ir::declared_measures::{DeclaredQuantity, DeclaredTarget};
use cadmpeg_ir::document::Topology;
use cadmpeg_ir::geometry::{SolvedCurveGeometry, SolvedSurfaceGeometry, SurfaceGeometry};
use cadmpeg_ir::ids::ShellId;
use cadmpeg_ir::math::{Point3, Vector3};
use cadmpeg_ir::topology::{BodyKind, Face};
use dutchman_core::{MissingBody, MissingGeometry, MissingReason, Model, Report, Severity, Stage};

use crate::{
    edge_gaps::solid_label,
    tolerances::{FACE_DIRECTION, FACE_POSITION_MM, NO_CAVITY_MM},
    verify::Opened,
    GEOMETRY,
};

/// The loss code for a part with surface bodies whose faces could not be compared.
const FACES_NOT_COMPARED: &str = "geometry/faces-not-compared";

/// The loss code for an assembly that lacks surface faces no part lacks on its own.
const ASSEMBLY_FACES_MISSING: &str = "geometry/assembly-faces-missing";

/// The surface faces an opened assembly lacks beyond what merging explains.
#[derive(Debug)]
pub(crate) struct SurfaceShortage {
    /// The distinct parts with a surface body: the sum can't tell which one lacks faces.
    pub parts: Vec<bool>,
    /// The surface faces the assembly has fewer than its placed parts.
    pub gone: u64,
    /// How many of those merging can explain at most.
    pub merged: u64,
    /// SolidCraft shows more closed bodies than the parts have solids, or a closed one without
    /// a volume, so a surface body may be among them with its faces.
    pub closed: bool,
}

/// What the source holds of one part.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Source {
    name: String,
    source_file: Option<String>,
    faces: u64,
    /// The faces among them that belong to surface bodies.
    sheet_faces: u64,
    unread_faces: u64,
    unread_edges: u64,
    solids: u64,
    bodies: u64,
    /// The volume of its solids together, when the source states it, and how far its rounding
    /// may be from the real one.
    volume: Option<(f64, f64)>,
}

impl Source {
    pub(crate) fn of(model: &Model) -> Self {
        let geometry = &model.ir.geometry;
        let unread_surfaces: HashSet<_> = geometry
            .surfaces
            .iter()
            .filter(|surface| {
                matches!(
                    surface.geometry.solved(),
                    Some(SolvedSurfaceGeometry::Unknown { .. })
                )
            })
            .map(|surface| &surface.id)
            .collect();
        let unread_curves: HashSet<_> = geometry
            .curves
            .iter()
            .filter(|curve| {
                matches!(
                    curve.geometry.solved(),
                    Some(SolvedCurveGeometry::Unknown { .. })
                )
            })
            .map(|curve| &curve.id)
            .collect();
        // The source's own bodies. A solid made of several regions may open as one body (built
        // from history) or as one per region (imported); both are whole.
        // A body without faces (a profile) has nothing SolidCraft could open.
        let shells: HashMap<_, _> = geometry
            .shells
            .iter()
            .map(|shell| (&shell.id, &shell.region))
            .collect();
        let regions: HashMap<_, _> = geometry
            .regions
            .iter()
            .map(|region| (&region.id, &region.body))
            .collect();
        let with_faces: HashSet<_> = geometry
            .faces
            .iter()
            .filter_map(|face| {
                shells
                    .get(&face.shell)
                    .and_then(|region| regions.get(region))
            })
            .collect();
        let solids = geometry
            .bodies
            .iter()
            .filter(|body| body.kind == BodyKind::Solid && with_faces.contains(&&body.id))
            .count();
        let sheets = geometry
            .bodies
            .iter()
            .filter(|body| {
                matches!(body.kind, BodyKind::Sheet | BodyKind::General)
                    && with_faces.contains(&&body.id)
            })
            .count();
        let specks = specks(geometry);
        Self {
            name: model.name.clone(),
            source_file: model.source_file.clone(),
            faces: geometry
                .faces
                .iter()
                .filter(|face| !specks.contains(&face.shell))
                .count() as u64,
            sheet_faces: sheet_faces(geometry),
            unread_faces: geometry
                .faces
                .iter()
                .filter(|face| unread_surfaces.contains(&face.surface))
                .count() as u64,
            unread_edges: geometry
                .edges
                .iter()
                .filter(|edge| {
                    edge.curve()
                        .is_some_and(|curve| unread_curves.contains(curve))
                })
                .count() as u64,
            solids: solids as u64,
            bodies: solids.saturating_add(sheets) as u64,
            volume: stated_volume(model),
        }
    }

    /// A record of this part with nothing missing yet.
    fn record(&self) -> MissingGeometry {
        MissingGeometry {
            name: self.name.clone(),
            source_file: self.source_file.clone(),
            faces: self.faces,
            solids: self.solids,
            bodies: self.bodies,
            ..MissingGeometry::default()
        }
    }
}

/// How many faces the surface bodies hold. Geometry without one costs a look at its bodies.
fn sheet_faces(geometry: &Topology) -> u64 {
    let any = geometry
        .bodies
        .iter()
        .any(|body| matches!(body.kind, BodyKind::Sheet | BodyKind::General));
    if !any {
        return 0;
    }
    let shells = sheet_shells(geometry, &specks(geometry));
    geometry
        .faces
        .iter()
        .filter(|face| shells.contains(&face.shell))
        .count() as u64
}

/// The shells of the surface bodies, without the `specks`.
fn sheet_shells<'a>(geometry: &'a Topology, specks: &HashSet<&ShellId>) -> HashSet<&'a ShellId> {
    let sheets: HashSet<_> = geometry
        .bodies
        .iter()
        .filter(|body| matches!(body.kind, BodyKind::Sheet | BodyKind::General))
        .map(|body| &body.id)
        .collect();
    let regions: HashSet<_> = geometry
        .regions
        .iter()
        .filter(|region| sheets.contains(&region.body))
        .map(|region| &region.id)
        .collect();
    geometry
        .shells
        .iter()
        .filter(|shell| regions.contains(&shell.region) && !specks.contains(&shell.id))
        .map(|shell| &shell.id)
        .collect()
}

/// How many faces of the surface bodies SolidCraft can merge away: those faces less the groups
/// they form, where two faces join when they share an edge and lie on the same surface. Faces
/// that are not written (unread, or a cavity too small to make) take no part. `None` when a
/// face's surface or edges can't be followed.
fn mergeable_faces(geometry: &Topology) -> Option<u64> {
    let surfaces: HashMap<_, _> = geometry
        .surfaces
        .iter()
        .map(|row| (&row.id, &row.geometry))
        .collect();
    let loops: HashMap<_, _> = geometry.loops.iter().map(|row| (&row.id, row)).collect();
    let coedges: HashMap<_, _> = geometry.coedges.iter().map(|row| (&row.id, row)).collect();
    let sheet_shells = sheet_shells(geometry, &specks(geometry));
    // Each face's group, as the index of another face of it; a group's root names itself.
    let mut groups: Vec<usize> = (0..geometry.faces.len()).collect();
    // For each edge, the first face found there on each surface.
    let mut at_edge: HashMap<_, Vec<(usize, _, &SurfaceGeometry)>> = HashMap::new();
    let mut merged = 0u64;
    for (index, face) in geometry.faces.iter().enumerate() {
        if !sheet_shells.contains(&face.shell) {
            continue;
        }
        let surface = *surfaces.get(&face.surface)?;
        if matches!(
            surface.solved(),
            Some(SolvedSurfaceGeometry::Unknown { .. })
        ) {
            continue;
        }
        for id in face.loops.stated() {
            for coedge in loops.get(id)?.coedges() {
                let edge = &coedges.get(coedge)?.edge;
                let there = at_edge.entry(edge).or_default();
                let beside = there
                    .iter()
                    .find(|(_, id, other)| *id == &face.surface || same_surface(surface, other));
                let Some(&(other, _, _)) = beside else {
                    there.push((index, &face.surface, surface));
                    continue;
                };
                let (one, another) = (root(&mut groups, index)?, root(&mut groups, other)?);
                if one != another {
                    *groups.get_mut(one)? = another;
                    merged = merged.saturating_add(1);
                }
            }
        }
    }
    Some(merged)
}

/// The root of the group of `index`, shortening the way there.
fn root(groups: &mut [usize], mut index: usize) -> Option<usize> {
    loop {
        let parent = *groups.get(index)?;
        let above = *groups.get(parent)?;
        if above == parent {
            return Some(parent);
        }
        *groups.get_mut(index)? = above;
        index = above;
    }
}

/// Whether two faces' surfaces are one surface: stated identically, or the same plane,
/// cylinder, cone, sphere, or torus stated from another place or with a turned axis.
fn same_surface(first: &SurfaceGeometry, second: &SurfaceGeometry) -> bool {
    use SolvedSurfaceGeometry::{Cone, Cylinder, Plane, Sphere, Torus};
    if first == second {
        return true;
    }
    let (Some(first), Some(second)) = (first.solved(), second.solved()) else {
        return false;
    };
    let near = |a: f64, b: f64| (a - b).abs() <= FACE_POSITION_MM;
    match (first, second) {
        (Plane(a), Plane(b)) => {
            let normal = a.frame().axis().as_raw();
            parallel(normal, b.frame().axis().as_raw())
                && along(a.origin().get(), b.origin().get(), normal).abs() <= FACE_POSITION_MM
        }
        (Cylinder(a), Cylinder(b)) => {
            let axis = a.frame().axis().as_raw();
            parallel(axis, b.frame().axis().as_raw())
                && near(a.radius().get(), b.radius().get())
                && off_axis(a.origin().get(), b.origin().get(), axis) <= FACE_POSITION_MM
        }
        (Cone(a), Cone(b)) => {
            let (axis, other) = (a.frame().axis().as_raw(), b.frame().axis().as_raw());
            if !parallel(axis, other)
                || off_axis(a.origin().get(), b.origin().get(), axis) > FACE_POSITION_MM
            {
                return false;
            }
            // How the radius grows along the first axis, by each statement.
            let slope = a.half_angle().get().tan();
            let turned = if axis.x * other.x + axis.y * other.y + axis.z * other.z < 0.0 {
                -b.half_angle().get().tan()
            } else {
                b.half_angle().get().tan()
            };
            let height = along(a.origin().get(), b.origin().get(), axis);
            let round = |ratio: f64| (ratio - 1.0).abs() <= FACE_DIRECTION;
            (slope - turned).abs() <= FACE_DIRECTION
                && near(a.radius().get() + height * slope, b.radius().get())
                && (a.ratio().get() - b.ratio().get()).abs() <= FACE_DIRECTION
                && (round(a.ratio().get())
                    || parallel(
                        a.frame().reference().as_raw(),
                        b.frame().reference().as_raw(),
                    ))
        }
        (Sphere(a), Sphere(b)) => {
            let (from, to) = (a.center().get(), b.center().get());
            near(from.x, to.x)
                && near(from.y, to.y)
                && near(from.z, to.z)
                && near(a.radius().get().abs(), b.radius().get().abs())
        }
        (Torus(a), Torus(b)) => {
            let (from, to) = (a.center().get(), b.center().get());
            let major = a.major_radius().get();
            let (tube, other) = (a.minor_radius().get(), b.minor_radius().get());
            // The sign of a tube that crosses the axis picks which part of it is meant.
            let tubes = if tube.abs() < major {
                near(tube.abs(), other.abs())
            } else {
                near(tube, other)
            };
            near(from.x, to.x)
                && near(from.y, to.y)
                && near(from.z, to.z)
                && near(major, b.major_radius().get())
                && tubes
                && parallel(a.frame().axis().as_raw(), b.frame().axis().as_raw())
        }
        _ => false,
    }
}

/// Whether two unit directions lie on one line, in either sense.
fn parallel(a: &Vector3, b: &Vector3) -> bool {
    [
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x,
    ]
    .iter()
    .all(|part| part.abs() <= FACE_DIRECTION)
}

/// How far `to` lies from `from` along the unit `direction`.
fn along(from: Point3, to: Point3, direction: &Vector3) -> f64 {
    (to.x - from.x) * direction.x + (to.y - from.y) * direction.y + (to.z - from.z) * direction.z
}

/// How far `to` lies from the line through `from` along the unit `axis`.
fn off_axis(from: Point3, to: Point3, axis: &Vector3) -> f64 {
    let height = along(from, to, axis);
    let x = to.x - from.x - height * axis.x;
    let y = to.y - from.y - height * axis.y;
    let z = to.z - from.z - height * axis.z;
    (x * x + y * y + z * z).sqrt()
}

/// The shells smaller than [`NO_CAVITY_MM`] in a body that has a larger one: cavities SolidCraft
/// leaves out. Only a shell of flat faces and straight edges counts, because its corners bound it.
fn specks(geometry: &Topology) -> HashSet<&ShellId> {
    let loops: HashMap<_, _> = geometry.loops.iter().map(|row| (&row.id, row)).collect();
    let coedges: HashMap<_, _> = geometry.coedges.iter().map(|row| (&row.id, row)).collect();
    let edges: HashMap<_, _> = geometry.edges.iter().map(|row| (&row.id, row)).collect();
    let vertices: HashMap<_, _> = geometry.vertices.iter().map(|row| (&row.id, row)).collect();
    let points: HashMap<_, _> = geometry.points.iter().map(|row| (&row.id, row)).collect();
    let flat: HashSet<_> = geometry
        .surfaces
        .iter()
        .filter(|row| matches!(row.geometry.solved(), Some(SolvedSurfaceGeometry::Plane(_))))
        .map(|row| &row.id)
        .collect();
    let straight: HashSet<_> = geometry
        .curves
        .iter()
        .filter(|row| matches!(row.geometry.solved(), Some(SolvedCurveGeometry::Line(_))))
        .map(|row| &row.id)
        .collect();
    let corners = |face: &Face| -> Option<Vec<[f64; 3]>> {
        if !flat.contains(&face.surface) {
            return None;
        }
        let mut found = Vec::new();
        for id in face.loops.stated() {
            let ring = loops.get(id)?.coedges();
            if ring.is_empty() {
                return None;
            }
            for coedge in ring {
                let edge = edges.get(&coedges.get(coedge)?.edge)?;
                if !edge.curve().is_some_and(|curve| straight.contains(curve)) {
                    return None;
                }
                for end in [edge.start()?, edge.end()?] {
                    let at = points.get(&vertices.get(end)?.point)?.position().get();
                    found.push([at.x, at.y, at.z]);
                }
            }
        }
        (!found.is_empty()).then_some(found)
    };
    // The box around each shell's corners; none when something else bounds it.
    let mut boxes: HashMap<&ShellId, Option<[[f64; 3]; 2]>> = HashMap::new();
    for face in &geometry.faces {
        let known = boxes
            .entry(&face.shell)
            .or_insert(Some([[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]]));
        let (Some([low, high]), Some(found)) = (known.as_mut(), corners(face)) else {
            *known = None;
            continue;
        };
        for at in found {
            for ((low, high), at) in low.iter_mut().zip(high.iter_mut()).zip(at) {
                *low = low.min(at);
                *high = high.max(at);
            }
        }
    }
    let small: HashSet<_> = boxes
        .iter()
        .filter(|(_, bounds)| {
            bounds.is_some_and(|[low, high]| {
                low.iter()
                    .zip(high)
                    .all(|(low, high)| high - low < NO_CAVITY_MM)
            })
        })
        .map(|(shell, _)| *shell)
        .collect();
    let regions: HashMap<_, _> = geometry
        .regions
        .iter()
        .map(|region| (&region.id, &region.body))
        .collect();
    let bodies: HashMap<_, _> = geometry
        .shells
        .iter()
        .filter_map(|shell| Some((&shell.id, *regions.get(&shell.region)?)))
        .collect();
    let larger: HashSet<_> = boxes
        .keys()
        .filter(|shell| !small.contains(*shell))
        .filter_map(|shell| bodies.get(*shell))
        .collect();
    small
        .into_iter()
        .filter(|shell| bodies.get(shell).is_some_and(|body| larger.contains(body)))
        .collect()
}

/// The volume the source states for all its solids together, and how far its rounding may be
/// from the real one. Any other statement (of some bodies, or of an earlier state) is not
/// comparable.
fn stated_volume(model: &Model) -> Option<(f64, f64)> {
    let mut volumes = model
        .ir
        .model
        .declared_measures
        .iter()
        .filter_map(|measure| {
            let DeclaredQuantity::Volume { value } = &measure.quantity else {
                return None;
            };
            let whole = match &measure.target {
                DeclaredTarget::Bodies { bodies } => model
                    .ir
                    .geometry
                    .bodies
                    .iter()
                    .filter(|body| body.kind == BodyKind::Solid)
                    .all(|body| bodies.contains(&body.id)),
                DeclaredTarget::Definition { .. } => model.ir.model.product_definitions.len() == 1,
                _ => false,
            };
            let rounding = measure.precision.map_or(0.0, |precision| precision.get());
            whole.then(|| (value.get(), rounding))
        });
    let volume = volumes.next()?;
    (volumes.next().is_none() && volume.0 > 0.0).then_some(volume)
}

/// Records what is already known to be missing when the part is written: faces whose surface
/// was not read, and `open` solids written as open surfaces. SolidCraft's own measure
/// replaces this when it opens the part.
pub(crate) fn written(model: &Model, open: usize, report: &mut Report) {
    let source = Source::of(model);
    let count = |n: u64, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    if source.unread_faces > 0 {
        report.push_coded_at(
            Stage::Write,
            Severity::Degraded,
            GEOMETRY,
            "geometry/faces-not-read",
            format!(
                "{} of \"{}\" could not be read yet and {} left out",
                count(source.unread_faces, "face", "faces"),
                source.name,
                if source.unread_faces == 1 {
                    "is"
                } else {
                    "are"
                },
            ),
        );
    }
    if source.unread_edges > 0 {
        report.push_coded_at(
            Stage::Write,
            Severity::Degraded,
            GEOMETRY,
            "geometry/edges-not-read",
            format!(
                "{} of \"{}\" could not be read yet",
                count(
                    source.unread_edges,
                    "edge has a curve that",
                    "edges have a curve that"
                ),
                source.name,
            ),
        );
    }
    if source.unread_faces > 0 || open > 0 {
        report.record_missing_geometry(MissingGeometry {
            faces_missing: source.unread_faces,
            open_solids: open as u64,
            ..source.record()
        });
    }
}

/// Records the part as SolidCraft opens it: what is missing, or that nothing is.
pub(crate) fn opened(model: &Model, opened: &Opened, report: &mut Report) {
    let (found, not_compared) = check(model, opened);
    if let Some(why) = not_compared {
        report.push_coded_at(
            Stage::SolidCraft,
            Severity::Info,
            GEOMETRY,
            FACES_NOT_COMPARED,
            format!(
                "the faces of \"{}\" could not be compared with the source file, so a missing \
                 surface face may go unnoticed: {why}",
                model.name
            ),
        );
    }
    report.record_missing_geometry(crate::preview::compare(model, opened, found));
}

/// Whether `opened` holds everything `model` does.
pub(crate) fn whole(model: &Model, opened: &Opened) -> bool {
    check(model, opened).0.is_none()
}

/// What `opened` lacks of `model`, and why the faces of its surface bodies could not be
/// compared, when they couldn't.
fn check(model: &Model, opened: &Opened) -> (MissingGeometry, Option<&'static str>) {
    let source = Source::of(model);
    let (lost, not_compared) = match lost_sheet_faces(model, &source, opened) {
        Ok(lost) => (lost, None),
        Err(why) => (0, Some(why)),
    };
    (judge(&source, opened, lost), not_compared)
}

/// The faces of the surface bodies that are gone beyond what merging explains, or why that
/// can't be told. The surface bodies are compared on their own, by the faces of the opened
/// bodies that are open surfaces: a solid shows by closing that nothing of it is gone, however
/// its faces were merged. With a body missing or a solid not whole, nothing is said here; that
/// makes the part incomplete anyway, and an open solid would count among the surfaces.
///
/// It can't see a lost surface face while SolidCraft leaves as many mergeable surface faces
/// unmerged.
fn lost_sheet_faces(model: &Model, source: &Source, opened: &Opened) -> Result<u64, &'static str> {
    let whole = opened.bodies >= source.bodies && opened.with_volume >= source.solids;
    if source.sheet_faces == 0 || !whole {
        return Ok(0);
    }
    let open = opened.open_faces.ok_or("SolidCraft didn't count them")?;
    let gone = source.sheet_faces.saturating_sub(open);
    if gone == 0 {
        return Ok(0);
    }
    // More closed bodies than the source has solids: a surface body may be among them.
    if opened.with_volume > source.solids || opened.closed_without_volume > 0 {
        return Err("SolidCraft's closed bodies can't be told apart from them");
    }
    let merged = mergeable_faces(&model.ir.geometry)
        .ok_or("the edges between them could not be followed")?;
    Ok(gone.saturating_sub(merged))
}

/// Whether the opened assembly's surfaces hold fewer faces than the surface bodies of all placed
/// parts, beyond what merging explains, or why that can't be told. `parts` are the distinct
/// parts, `placed` says how often each is written, and `opened` is the whole assembly.
///
/// Hidden bodies count, as SolidCraft opens them too. Unlike [`lost_sheet_faces`], it asks
/// nothing of the solids first: every part it marks is opened and judged by itself.
pub(crate) fn surface_shortage(
    parts: &[&Model],
    placed: &[usize],
    opened: &Opened,
) -> Result<Option<SurfaceShortage>, &'static str> {
    let faces: Vec<u64> = parts
        .iter()
        .zip(placed)
        .map(|(part, &times)| match times {
            0 => 0,
            _ => sheet_faces(&part.ir.geometry),
        })
        .collect();
    let all_placed = |each: u64, times: usize| each.saturating_mul(times as u64);
    let held = faces
        .iter()
        .zip(placed)
        .fold(0u64, |total, (&faces, &times)| {
            total.saturating_add(all_placed(faces, times))
        });
    if held == 0 {
        return Ok(None);
    }
    let open = opened.open_faces.ok_or("SolidCraft didn't count them")?;
    let gone = held.saturating_sub(open);
    if gone == 0 {
        return Ok(None);
    }
    let mut merged = 0u64;
    for ((part, &faces), &times) in parts.iter().zip(&faces).zip(placed) {
        if faces > 0 {
            let each = mergeable_faces(&part.ir.geometry)
                .ok_or("the edges between them could not be followed")?;
            merged = merged.saturating_add(all_placed(each, times));
        }
    }
    if gone <= merged {
        return Ok(None);
    }
    let solids = parts
        .iter()
        .zip(placed)
        .fold(0u64, |total, (part, &times)| {
            total.saturating_add(all_placed(Source::of(part).solids, times))
        });
    Ok(Some(SurfaceShortage {
        parts: faces.iter().map(|&faces| faces > 0).collect(),
        gone,
        merged,
        closed: opened.with_volume > solids || opened.closed_without_volume > 0,
    }))
}

/// Whether the report says that the faces of `part`, by itself, were not compared.
pub(crate) fn not_compared(part: &Model, report: &Report) -> bool {
    let said = format!("the faces of \"{}\" could not", part.name);
    report.losses().iter().any(|loss| {
        loss.code.as_deref() == Some(FACES_NOT_COMPARED) && loss.detail.starts_with(&said)
    })
}

/// Records what is left of a shortage when every part with surfaces was opened by itself and
/// none lacks anything: the assembly lacks the faces, unless closed bodies may hold them.
pub(crate) fn only_in_assembly(report: &mut Report, short: &SurfaceShortage) {
    if short.closed {
        surfaces_not_compared(
            report,
            "SolidCraft's closed bodies can't be told apart from them",
        );
        return;
    }
    report.push_coded_at(
        Stage::SolidCraft,
        Severity::Degraded,
        GEOMETRY,
        ASSEMBLY_FACES_MISSING,
        format!(
            "the assembly opens with {} fewer surface face{} than its parts hold together, and \
             merging explains at most {}; each part is whole on its own, so check the assembly",
            short.gone,
            if short.gone == 1 { "" } else { "s" },
            short.merged
        ),
    );
}

/// Records, for the assembly as a whole, that the faces of surface bodies were not compared.
pub(crate) fn surfaces_not_compared(report: &mut Report, why: &str) {
    report.push_coded_at(
        Stage::SolidCraft,
        Severity::Info,
        GEOMETRY,
        FACES_NOT_COMPARED,
        format!(
            "the faces of the assembly's surface bodies could not be compared with the source \
             files, so a missing surface face may go unnoticed: {why}"
        ),
    );
}

/// A record of `model` with nothing missing.
pub(crate) fn record(model: &Model) -> MissingGeometry {
    Source::of(model).record()
}

/// Records that SolidCraft did not open the part, so what was read is all there is to go by.
pub(crate) fn unchecked(model: &Model, report: &mut Report) {
    let source = Source::of(model);
    let record = source.record();
    let known = report
        .missing_geometry()
        .find(|known| known.same_part(&record))
        .cloned();
    if known.is_none() && source.unread_faces == 0 && source.unread_edges == 0 {
        return;
    }
    let known = known.unwrap_or(record);
    report.record_missing_geometry(MissingGeometry {
        faces_missing: known.faces_missing.max(source.unread_faces),
        edges_unread: source.unread_edges,
        unchecked: true,
        ..known
    });
}

/// Records a part that is left out of its assembly with all its bodies.
pub(crate) fn left_out(part: &Model, report: &mut Report) {
    let source = Source::of(part);
    // A part with no faces (a sketch or profile only) has no geometry to miss.
    if source.bodies == 0 && source.faces == 0 {
        return;
    }
    report.record_missing_geometry(MissingGeometry {
        bodies_missing: source.bodies.max(1),
        bodies: source.bodies.max(1),
        ..source.record()
    });
}

/// Whether an assembly's parts need a look one by one: something is known to be missing, or
/// the opened design has a body without a volume that is not one of its `sheets`, or fewer
/// bodies than its distinct `parts` hold, or a part's display mesh shows more than was read.
pub(crate) fn parts_in_doubt(
    parts: &[&Model],
    sheets: usize,
    opened: &Opened,
    report: &Report,
) -> bool {
    let bodies = parts.iter().fold(0u64, |total, part| {
        let expected = crate::expected_bodies(part);
        total.saturating_add(expected.solids.saturating_add(expected.sheets) as u64)
    });
    report.missing_geometry().next().is_some()
        || opened.omitted
        || opened.bodies.saturating_sub(opened.with_volume) > sheets as u64
        || opened.bodies < bodies
        || parts.iter().any(|part| crate::preview::in_doubt(part))
}

/// `lost_sheet_faces` is what [`lost_sheet_faces`] found; a matching volume of the solids says
/// nothing of them.
fn judge(source: &Source, opened: &Opened, lost_sheet_faces: u64) -> MissingGeometry {
    let bodies_missing = source.bodies.saturating_sub(opened.bodies);
    let without_volume = source
        .solids
        .saturating_sub(opened.with_volume)
        // A body that is missing has no volume either; it is counted once.
        .saturating_sub(bodies_missing);
    let no_volume = opened.closed_without_volume.min(without_volume);
    let short = opened
        .faces
        .map_or(0, |faces| source.faces.saturating_sub(faces));
    let solids_whole = bodies_missing == 0 && without_volume == 0;
    let volume_matches = source.volume.and_then(|(stated, rounding)| {
        let apart = (opened.volume - stated).abs();
        let allowed = crate::VOLUME_TOLERANCE * stated.max(opened.volume);
        if apart <= allowed {
            Some(true)
        } else {
            // A coarsely rounded value that the difference stays within proves neither.
            (apart > allowed + rounding).then_some(false)
        }
    });
    let complete = solids_whole
        && (volume_matches == Some(true)
            // Every face was read and every solid closes: SolidCraft merged faces that share
            // a surface.
            || (volume_matches.is_none() && source.unread_faces == 0 && !opened.omitted)
            || (opened.faces.is_some() && short == 0));
    if complete && lost_sheet_faces == 0 {
        return source.record();
    }
    MissingGeometry {
        // With nothing else wrong, only the lost surface faces are missing.
        faces_missing: if complete {
            lost_sheet_faces
        } else {
            short.max(source.unread_faces)
        },
        open_solids: without_volume.saturating_sub(no_volume),
        no_volume,
        bodies_missing,
        missing_bodies: named(&opened.refused, bodies_missing),
        ..source.record()
    }
}

/// The solids that `warning` says SolidCraft did not import, where it names them clearly.
pub(crate) fn refused_solids(warning: &str) -> Vec<MissingBody> {
    const REFUSED: &str = "': not imported: ";
    warning
        .match_indices(REFUSED)
        .filter_map(|(at, _)| {
            let name = solid_label(warning.get(..at)?)?;
            // A name with what separates notes may be two notes read as one.
            if name.trim().is_empty() || name.contains("': ") || name.contains("; ") {
                return None;
            }
            let why = warning.get(at.checked_add(REFUSED.len())?..)?;
            let mut pieces = why.split("; ");
            let first = pieces.next().unwrap_or(why);
            Some(MissingBody {
                name: name.to_owned(),
                reason: reason(first, pieces.next()),
            })
        })
        .collect()
}

/// `next` is the piece after `why`. When faces failed it can hold what is wrong with the first
/// of them; failed faces alone have other causes too, so they give no reason.
fn reason(why: &str, next: Option<&str>) -> Option<MissingReason> {
    let says = |words: &[&str]| words.iter().any(|word| why.contains(word));
    let edge_off_its_face = why.starts_with("pcurves failed on")
        && next.is_some_and(|next| {
            next.starts_with("first: ") && next.contains("off the face's surface")
        });
    if edge_off_its_face || says(&["fit together"]) {
        Some(MissingReason::FacesDoNotFit)
    } else if says(&["not closed", "do not close", "don't close"]) {
        Some(MissingReason::NotClosed)
    } else {
        None
    }
}

/// One entry per name. More names than missing bodies says that they are not the missing
/// ones alone, so none is given.
fn named(refused: &[MissingBody], missing: u64) -> Vec<MissingBody> {
    let mut found: Vec<MissingBody> = Vec::new();
    for body in refused {
        match found.iter_mut().find(|known| known.name == body.name) {
            Some(known) if known.reason != body.reason => known.reason = None,
            Some(_) => {}
            None => found.push(body.clone()),
        }
    }
    if found.len() as u64 > missing {
        found.clear();
    }
    found
}

#[cfg(test)]
mod tests {
    use cadmpeg_ir::geometry::analytic::{ConeSurface, CylinderSurface, PlaneSurface};
    use serde_json::{json, Value};

    use super::*;

    fn source() -> Source {
        Source {
            name: "Cover".to_owned(),
            faces: 27,
            solids: 1,
            bodies: 1,
            ..Source::default()
        }
    }

    fn solid(faces: u64) -> Opened {
        Opened {
            bodies: 1,
            with_volume: 1,
            closed_without_volume: 0,
            faces: Some(faces),
            open_faces: Some(0),
            volume: 1000.0,
            size: None,
            area: None,
            omitted: false,
            empty: 0,
            solids: Vec::new(),
            refused: Vec::new(),
        }
    }

    fn message(source: &Source, opened: &Opened) -> Option<String> {
        let found = judge(source, opened, 0);
        (!found.is_none()).then(|| found.message())
    }

    #[test]
    fn a_solid_that_opens_as_a_surface_names_its_missing_faces() {
        let source = Source {
            unread_faces: 4,
            ..source()
        };
        let opened = Opened {
            with_volume: 0,
            volume: 0.0,
            ..solid(22)
        };
        assert_eq!(
            message(&source, &opened).as_deref(),
            Some("5 of 27 faces are missing from \"Cover\"; it opens as an open surface, not a solid.")
        );
    }

    #[test]
    fn an_open_solid_with_every_face_is_still_incomplete() {
        let opened = Opened {
            with_volume: 0,
            ..solid(27)
        };
        assert_eq!(
            message(&source(), &opened).as_deref(),
            Some("\"Cover\" opens as an open surface, not a solid.")
        );
    }

    #[test]
    fn a_closed_solid_without_a_volume_is_incomplete() {
        let opened = Opened {
            with_volume: 0,
            closed_without_volume: 1,
            ..solid(27)
        };
        assert_eq!(
            message(&source(), &opened).as_deref(),
            Some("SolidCraft can't measure a volume for \"Cover\", so it isn't a complete solid.")
        );
    }

    #[test]
    fn a_missing_body_is_incomplete() {
        let source = Source {
            solids: 3,
            bodies: 3,
            ..source()
        };
        let opened = Opened {
            bodies: 2,
            with_volume: 2,
            ..solid(27)
        };
        assert_eq!(
            message(&source, &opened).as_deref(),
            Some("1 of 3 bodies is missing from \"Cover\".")
        );
    }

    /// Three bodies, of which SolidCraft opens `opens` and says `warning`.
    fn refusing(opens: u64, warning: &str) -> Option<String> {
        let source = Source {
            solids: 3,
            bodies: 3,
            ..source()
        };
        let opened = Opened {
            bodies: opens,
            with_volume: opens,
            refused: refused_solids(warning),
            ..solid(27)
        };
        message(&source, &opened)
    }

    #[test]
    fn a_missing_body_is_named_with_the_reason_solidcraft_gives() {
        let warning = "solid 'Rib': not imported: its faces don't fit together";
        assert_eq!(
            refusing(2, warning).as_deref(),
            Some(
                "1 of 3 bodies is missing from \"Cover\": \"Rib\" (its faces don't fit together)."
            )
        );
    }

    #[test]
    fn a_face_that_failed_gives_a_reason_only_when_an_edge_lies_off_it() {
        let failed = "solid 'Rib': not imported: pcurves failed on 2 of 9 faces (face #4, face #7)";
        let why = |rest: &str| {
            let found = refused_solids(&format!("{failed}{rest}"));
            assert_eq!(found.len(), 1);
            found.first().and_then(|body| body.reason)
        };
        let off = "first: face #4: SMLib pcurves: an edge lies 0.5 mm off the face's surface";
        assert_eq!(why(&format!("; {off}")), Some(MissingReason::FacesDoNotFit));
        assert_eq!(
            why(&format!("; {off}; solid 'Boss': moved")),
            Some(MissingReason::FacesDoNotFit)
        );
        assert_eq!(why(""), None);
        assert_eq!(why("; first: face #4: SMLib pcurves: no loop"), None);
        assert_eq!(
            why("; solid 'Boss': an edge lies 0.5 mm off the face's surface"),
            None
        );
    }

    #[test]
    fn several_missing_bodies_are_named_and_the_rest_counted() {
        let warning = "solid 'Rib': not imported: the outer shell is not closed; \
                       solid 'Boss': not imported: pcurves failed on 1 of 241 faces";
        assert_eq!(
            refusing(1, warning).as_deref(),
            Some(
                "2 of 3 bodies are missing from \"Cover\": \"Rib\" (it isn't closed) and \"Boss\"."
            )
        );
        assert_eq!(
            refusing(0, warning).as_deref(),
            Some("3 of 3 bodies are missing from \"Cover\": \"Rib\" (it isn't closed), \"Boss\", and 1 more.")
        );
        let record = MissingGeometry {
            bodies_missing: 5,
            bodies: 6,
            missing_bodies: ["A", "B", "C", "D"]
                .map(|name| MissingBody {
                    name: name.to_owned(),
                    reason: None,
                })
                .to_vec(),
            ..source().record()
        };
        assert_eq!(
            record.message(),
            "5 of 6 bodies are missing from \"Cover\": \"A\", \"B\", \"C\", and 2 more."
        );
    }

    #[test]
    fn a_body_name_may_hold_apostrophes_and_colons() {
        let found = refused_solids("a note; solid 'Kim's rib: left': not imported: no faces");
        assert_eq!(found.len(), 1);
        assert!(found.iter().all(|body| body.name == "Kim's rib: left"));
    }

    #[test]
    fn an_unclear_line_names_no_body() {
        for warning in [
            "solid #12: not imported: the outer shell is not closed",
            "solid 'A': moved; solid #12: not imported: x",
            "the solid 'A': not imported: x",
            "solid 'A'; B': not imported: x",
            "solid 'A': not imported: x; solid 'B': not imported: x",
        ] {
            assert_eq!(
                refusing(2, warning).as_deref(),
                Some("1 of 3 bodies is missing from \"Cover\"."),
                "{warning}"
            );
        }
    }

    #[test]
    fn a_part_recorded_again_under_its_file_stays_one_entry() {
        let part = |file: &str, faces_missing| MissingGeometry {
            faces_missing,
            open_solids: 1,
            source_file: Some(file.to_owned()),
            ..source().record()
        };
        // Written first, appended under the file's name, then measured.
        let mut own = Report::default();
        own.record_missing_geometry(part("Cover.par", 0));
        let mut report = Report::default();
        report.append_prefixed(own, "Cover.par");
        report.record_missing_geometry(part("Cover.par", 5));
        let found: Vec<_> = report.missing_geometry().collect();
        assert_eq!(found.len(), 1);
        assert!(found.iter().all(|part| part.faces_missing == 5));
        // Recorded without the prefix before the part's own report is appended.
        let mut own = Report::default();
        own.record_missing_geometry(part("Cover.par", 5));
        let mut report = Report::default();
        report.record_missing_geometry(part("Cover.par", 0));
        report.append_prefixed(own, "Cover.par");
        let found: Vec<_> = report.missing_geometry().collect();
        assert_eq!(found.len(), 1);
        assert!(found.iter().all(|part| part.faces_missing == 5));
    }

    #[test]
    fn two_parts_that_share_a_name_stay_two_entries() {
        let part = |file: &str| MissingGeometry {
            faces_missing: 2,
            source_file: Some(file.to_owned()),
            ..source().record()
        };
        let mut own = Report::default();
        own.record_missing_geometry(part("a/Cover.par"));
        let mut report = Report::default();
        report.append_prefixed(own, "a/Cover.par");
        report.record_missing_geometry(part("b/Cover.par"));
        assert_eq!(report.missing_geometry().count(), 2);
    }

    #[test]
    fn merged_faces_of_a_closed_solid_are_not_missing() {
        assert_eq!(message(&source(), &solid(20)), None);
        // Even with a face that was not read, when the volume is the one the source states.
        let stated = Source {
            unread_faces: 1,
            volume: Some((1000.0, 0.0)),
            ..source()
        };
        assert_eq!(message(&stated, &solid(26)), None);
    }

    #[test]
    fn fewer_faces_without_a_matching_volume_are_missing() {
        let unread = Source {
            unread_faces: 2,
            ..source()
        };
        let expected = Some("2 of 27 faces are missing from \"Cover\".");
        assert_eq!(message(&unread, &solid(25)).as_deref(), expected);
        let stated = Source {
            volume: Some((1200.0, 0.0)),
            ..source()
        };
        assert_eq!(message(&stated, &solid(25)).as_deref(), expected);
    }

    #[test]
    fn a_coarsely_rounded_volume_proves_neither() {
        let rounded = |volume| Source {
            volume: Some((volume, 50.0)),
            ..source()
        };
        // 1000 is within the rounding of 1040, not of 1200.
        assert_eq!(message(&rounded(1040.0), &solid(25)), None);
        let missing = Some("2 of 27 faces are missing from \"Cover\".");
        assert_eq!(message(&rounded(1200.0), &solid(25)).as_deref(), missing);
        let omitted = Opened {
            omitted: true,
            ..solid(25)
        };
        assert_eq!(message(&rounded(1040.0), &omitted).as_deref(), missing);
        let unread = Source {
            unread_faces: 2,
            ..rounded(1040.0)
        };
        assert_eq!(message(&unread, &solid(25)).as_deref(), missing);
    }

    /// The 10 mm cube with a cavity inside it: the same cube, `scale` times as large.
    fn hollow(scale: f64) -> Model {
        let mut model = crate::testing::cube();
        let mut wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
        let geometry = wire["geometry"].as_object_mut().unwrap();
        let shell = geometry["shells"][0]["id"].as_str().unwrap().to_owned();
        let region = geometry["regions"][0]["id"].as_str().unwrap().to_owned();
        let body = geometry["bodies"][0]["id"].as_str().unwrap().to_owned();
        for (arena, rows) in geometry.iter_mut() {
            if matches!(arena.as_str(), "bodies" | "regions") {
                continue;
            }
            let Some(rows) = rows.as_array_mut() else {
                continue;
            };
            let kept = |text: &str| text == region || text == body;
            let mut inside = rows.clone();
            for row in &mut inside {
                inner(row, scale, &kept);
            }
            rows.append(&mut inside);
        }
        geometry["regions"][0]["shells"]
            .as_array_mut()
            .unwrap()
            .push(json!(format!("{shell}99")));
        *model.ir = dutchman_core::ir_wire::from_str(&wire.to_string()).unwrap();
        model
    }

    /// Renames every record of the copy and shrinks its positions.
    fn inner(value: &mut Value, scale: f64, kept: &impl Fn(&str) -> bool) {
        match value {
            Value::String(text) if text.contains('#') && !kept(text) => text.push_str("99"),
            Value::Array(items) => items.iter_mut().for_each(|item| inner(item, scale, kept)),
            Value::Object(fields) => {
                for (key, item) in fields.iter_mut() {
                    if matches!(key.as_str(), "position" | "origin") {
                        for axis in ["x", "y", "z"] {
                            item[axis] = json!(4.0 + scale * item[axis].as_f64().unwrap());
                        }
                    } else {
                        inner(item, scale, kept);
                    }
                }
            }
            _ => {}
        }
    }

    #[test]
    fn a_cavity_too_small_to_make_is_not_missing() {
        let speck = Source::of(&hollow(1e-5));
        assert_eq!((speck.faces, speck.bodies), (6, 1));
        let omitted = |faces| Opened {
            omitted: true,
            ..solid(faces)
        };
        assert_eq!(message(&speck, &omitted(6)), None);
        // One a person can see is.
        let cavity = Source::of(&hollow(0.1));
        assert_eq!(cavity.faces, 12);
        assert!(message(&cavity, &omitted(6)).is_some_and(|found| found.contains("6 of 12 faces")));
        // So is a tiny body on its own.
        let mut alone = hollow(1e-5);
        let mut wire = dutchman_core::ir_wire::to_value(&alone.ir).unwrap();
        for point in wire["geometry"]["points"].as_array_mut().unwrap() {
            for axis in ["x", "y", "z"] {
                let at = point["position"][axis].as_f64().unwrap();
                point["position"][axis] = json!(at * 1e-5);
            }
        }
        *alone.ir = dutchman_core::ir_wire::from_str(&wire.to_string()).unwrap();
        assert_eq!(Source::of(&alone).faces, 12);
    }

    #[test]
    fn faces_that_solidcraft_leaves_out_are_missing_however_the_rest_closes() {
        let opened = Opened {
            omitted: true,
            ..solid(25)
        };
        assert_eq!(
            message(&source(), &opened).as_deref(),
            Some("2 of 27 faces are missing from \"Cover\".")
        );
    }

    #[test]
    fn unread_geometry_that_nothing_checked_is_incomplete() {
        let record = MissingGeometry {
            edges_unread: 2,
            unchecked: true,
            ..source().record()
        };
        assert_eq!(
            record.message(),
            "2 edges of \"Cover\" are incomplete: we can't read their curves yet; SolidCraft didn't check the result."
        );
    }

    #[test]
    fn surfaces_need_no_volume() {
        let sheets = Source {
            solids: 0,
            ..source()
        };
        let opened = Opened {
            with_volume: 0,
            volume: 0.0,
            ..solid(27)
        };
        assert_eq!(message(&sheets, &opened), None);
    }

    #[test]
    fn several_solids_count_the_open_ones() {
        let source = Source {
            solids: 3,
            bodies: 3,
            faces: 135,
            unread_faces: 47,
            ..source()
        };
        let opened = Opened {
            bodies: 2,
            with_volume: 0,
            faces: Some(74),
            volume: 0.0,
            ..solid(74)
        };
        assert_eq!(
            message(&source, &opened).as_deref(),
            Some("1 of 3 bodies is missing from \"Cover\"; 61 of 135 faces are missing; 2 of its 3 solids open as open surfaces.")
        );
    }

    #[test]
    fn the_check_replaces_what_was_known_while_writing() {
        let mut report = Report::default();
        let known = |faces_missing, unchecked| MissingGeometry {
            faces_missing,
            unchecked,
            ..source().record()
        };
        report.record_missing_geometry(known(4, false));
        assert_eq!(report.missing_geometry().count(), 1);
        // No check adds its note and keeps what was known.
        report.record_missing_geometry(known(4, true));
        assert_eq!(
            report.missing_geometry_message().as_deref(),
            Some("4 of 27 faces are missing from \"Cover\"; SolidCraft didn't check the result.")
        );
        report.record_missing_geometry(source().record());
        assert_eq!(report.missing_geometry_message(), None);
        assert_eq!(report.incomplete_message(), None);
    }

    /// The cube as one surface body, or left a solid.
    fn cube_as(kind: BodyKind) -> Model {
        let mut model = crate::testing::cube();
        model.name = "Cover".to_owned();
        model.preview = None;
        model.ir.model.declared_measures.clear();
        for body in &mut model.ir.geometry.bodies {
            body.kind = kind;
        }
        model
    }

    /// Puts a neighbor of the first face on the same plane, stated from another origin with
    /// the normal turned over.
    fn flatten_a_neighbor(model: &mut Model) {
        let geometry = &mut model.ir.geometry;
        let first = geometry.faces.first().unwrap().clone();
        let edges = |face: &Face| -> HashSet<_> {
            geometry
                .loops
                .iter()
                .filter(|ring| ring.face == face.id)
                .flat_map(|ring| ring.coedges())
                .filter_map(|id| geometry.coedges.iter().find(|row| &row.id == id))
                .map(|coedge| coedge.edge.clone())
                .collect()
        };
        let shared = edges(&first);
        let beside = geometry
            .faces
            .iter()
            .find(|face| face.id != first.id && !edges(face).is_disjoint(&shared))
            .unwrap()
            .surface
            .clone();
        let plane = geometry
            .surfaces
            .iter()
            .find(|surface| surface.id == first.surface)
            .and_then(|surface| match surface.geometry.solved() {
                Some(SolvedSurfaceGeometry::Plane(plane)) => Some(*plane),
                _ => None,
            })
            .unwrap();
        let origin = plane.origin().get();
        let normal = *plane.frame().axis().as_raw();
        let reference = *plane.frame().reference().as_raw();
        let turned = PlaneSurface::try_new(
            Point3::new(
                origin.x + 3.0 * reference.x,
                origin.y + 3.0 * reference.y,
                origin.z + 3.0 * reference.z,
            ),
            Vector3::new(-normal.x, -normal.y, -normal.z),
            reference,
        )
        .unwrap();
        for surface in &mut geometry.surfaces {
            if surface.id == beside {
                surface.geometry = SurfaceGeometry::Solved(SolvedSurfaceGeometry::Plane(turned));
            }
        }
    }

    /// What the report says of `model` as `found`, and whether it says that faces could not
    /// be compared.
    fn reported(model: &Model, found: &Opened) -> (Option<String>, bool) {
        let mut report = Report::default();
        opened(model, found, &mut report);
        let noted = report
            .losses()
            .iter()
            .any(|loss| loss.code.as_deref() == Some(FACES_NOT_COMPARED));
        (report.missing_geometry_message(), noted)
    }

    /// One open surface body with `faces` faces.
    fn surface(faces: Option<u64>) -> Opened {
        Opened {
            with_volume: 0,
            volume: 0.0,
            faces,
            open_faces: faces,
            ..solid(0)
        }
    }

    /// A solid cube and a second cube as a surface body.
    fn mixed() -> Model {
        let mut model = cube_as(BodyKind::Solid);
        let mut wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
        for rows in wire["geometry"].as_object_mut().unwrap().values_mut() {
            let Some(rows) = rows.as_array_mut() else {
                continue;
            };
            let mut copy = rows.clone();
            for row in &mut copy {
                inner(row, 1.0, &|_: &str| false);
            }
            rows.append(&mut copy);
        }
        *model.ir = dutchman_core::ir_wire::from_str(&wire.to_string()).unwrap();
        model.ir.geometry.bodies.last_mut().unwrap().kind = BodyKind::Sheet;
        model
    }

    /// The solid cube with `solid_faces` faces and the surface body with `sheet_faces`.
    fn both(solid_faces: u64, sheet_faces: u64) -> Opened {
        Opened {
            bodies: 2,
            open_faces: Some(sheet_faces),
            ..solid(solid_faces + sheet_faces)
        }
    }

    #[test]
    fn merged_neighbors_of_a_surface_are_not_missing() {
        let mut sheet = cube_as(BodyKind::Sheet);
        flatten_a_neighbor(&mut sheet);
        assert_eq!(reported(&sheet, &surface(Some(5))), (None, false));
        assert!(whole(&sheet, &surface(Some(5))));
        // Only a part that today's verdict would pass states the lost faces alone.
        let one = Some("1 of 6 faces is missing from \"Cover\".".to_owned());
        assert_eq!(reported(&sheet, &surface(Some(4))), (one, false));
    }

    #[test]
    fn a_surface_face_that_nothing_merges_is_missing() {
        let one = Some("1 of 6 faces is missing from \"Cover\".".to_owned());
        let sheet = cube_as(BodyKind::Sheet);
        assert_eq!(reported(&sheet, &surface(Some(5))), (one, false));
    }

    #[test]
    fn a_solid_that_closes_with_fewer_faces_is_complete() {
        let cube = cube_as(BodyKind::Solid);
        assert_eq!(reported(&cube, &solid(5)), (None, false));
        let uncounted = Opened {
            faces: None,
            open_faces: None,
            ..solid(5)
        };
        assert_eq!(reported(&cube, &uncounted), (None, false));
    }

    #[test]
    fn a_solid_beside_a_whole_surface_may_open_with_fewer_faces() {
        let model = mixed();
        let source = Source::of(&model);
        assert_eq!(
            (
                source.faces,
                source.sheet_faces,
                source.solids,
                source.bodies
            ),
            (12, 6, 1, 2)
        );
        // Nothing here explains how the solid's faces were merged, and nothing has to.
        assert_eq!(reported(&model, &both(4, 6)), (None, false));
    }

    #[test]
    fn a_surface_face_lost_beside_a_solid_is_missing() {
        let model = mixed();
        let one = Some("1 of 12 faces is missing from \"Cover\".".to_owned());
        assert_eq!(reported(&model, &both(4, 5)), (one.clone(), false));
        // The solid having the source's volume says nothing of the surface.
        let stated = Source {
            volume: Some((1000.0, 0.0)),
            ..Source::of(&model)
        };
        assert_eq!(Some(judge(&stated, &both(6, 5), 1).message()), one);
    }

    #[test]
    fn surface_faces_that_cannot_be_compared_are_said_to_be() {
        let mut sheet = cube_as(BodyKind::Sheet);
        assert_eq!(reported(&sheet, &surface(None)), (None, true));
        // A surface body that opens closed can't be told from a solid.
        let closed = Opened {
            open_faces: Some(0),
            ..solid(5)
        };
        assert_eq!(reported(&sheet, &closed), (None, true));
        sheet.ir.geometry.coedges.clear();
        assert_eq!(reported(&sheet, &surface(Some(5))), (None, true));
        assert_eq!(reported(&sheet, &surface(Some(6))), (None, false));
    }

    #[test]
    fn a_surface_stated_another_way_is_the_same_surface() {
        let solved = SurfaceGeometry::Solved;
        let z = Vector3::new(0.0, 0.0, 1.0);
        let down = Vector3::new(0.0, 0.0, -1.0);
        let x = Vector3::new(1.0, 0.0, 0.0);
        let at = |z| Point3::new(0.0, 0.0, z);
        let cylinder = |origin, axis, radius| {
            solved(SolvedSurfaceGeometry::Cylinder(
                CylinderSurface::try_new(origin, axis, x, radius).unwrap(),
            ))
        };
        let first = cylinder(at(0.0), z, 2.0);
        assert!(same_surface(&first, &cylinder(at(5.0), down, 2.0)));
        assert!(!same_surface(&first, &cylinder(at(0.0), z, 2.1)));
        assert!(!same_surface(
            &first,
            &cylinder(Point3::new(0.1, 0.0, 0.0), z, 2.0)
        ));
        let angle = std::f64::consts::FRAC_PI_4;
        let cone = |origin, axis, radius, angle| {
            solved(SolvedSurfaceGeometry::Cone(
                ConeSurface::try_new(origin, axis, x, radius, 1.0, angle).unwrap(),
            ))
        };
        let first = cone(at(0.0), z, 2.0, angle);
        assert!(same_surface(&first, &cone(at(1.0), z, 3.0, angle)));
        assert!(same_surface(&first, &cone(at(1.0), down, 3.0, -angle)));
        assert!(!same_surface(&first, &cone(at(1.0), down, 3.0, angle)));
    }

    /// An assembly that places each of `parts` as often as `times` says.
    fn assembly_of(parts: Vec<(Model, usize)>) -> dutchman_core::Assembly {
        let placements = parts
            .iter()
            .enumerate()
            .flat_map(|(part, (_, times))| vec![part; *times])
            .enumerate()
            .map(|(index, part)| dutchman_core::Placement {
                unproven: false,
                hidden: false,
                name: None,
                part,
                transform: [
                    [1.0, 0.0, 0.0, 20.0 * index as f64],
                    [0.0, 1.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, 0.0],
                ],
            })
            .collect();
        let parts: Vec<Model> = parts.into_iter().map(|(part, _)| part).collect();
        dutchman_core::Assembly {
            own_part: None,
            parts: parts.into(),
            definitions: Vec::new(),
            identities: Vec::new(),
            placements,
            joints: Vec::new(),
            left_out: Vec::new(),
            held: Vec::new(),
            joint_notes: Vec::new(),
            stored_placements: Vec::new(),
        }
    }

    /// A SolidCraft that opens every part by itself as one surface body of `faces` faces.
    #[derive(Debug)]
    struct Alone {
        faces: u64,
        closed: bool,
        designs: std::sync::Mutex<HashSet<Vec<u8>>>,
    }

    impl crate::SolidCraftEvaluator for Alone {
        fn evaluate(
            &self,
            design: &[u8],
            _: std::time::Duration,
            _: &str,
        ) -> Result<Value, String> {
            self.designs.lock().unwrap().insert(design.to_vec());
            Ok(json!({"bodies": [{
                "name": "Body", "volume_mm3": 0.0, "area_mm2": 500.0, "closed": self.closed,
                "faces": self.faces, "bbox": {"min": [0.0, 0.0, 0.0], "max": [10.0, 10.0, 10.0]},
            }], "timeline": []}))
        }

        fn run(
            &self,
            _: &[u8],
            _: &[Value],
            _: std::time::Duration,
            _: &str,
        ) -> Result<Vec<Value>, String> {
            Err("No commands expected".to_owned())
        }
    }

    /// Checks the parts of `assembly`, opened whole as `found`, within `budget`, where a part
    /// by itself opens with five open faces: the report, how many notes say that faces were not
    /// compared, and how many parts were opened.
    fn parts_checked(
        assembly: &dutchman_core::Assembly,
        found: &Opened,
        budget: std::time::Duration,
    ) -> (Report, usize, usize) {
        parts_opening(assembly, found, budget, (5, false))
    }

    /// [`parts_checked`], where a part by itself opens with `alone`'s faces, closed or not.
    fn parts_opening(
        assembly: &dutchman_core::Assembly,
        found: &Opened,
        budget: std::time::Duration,
        alone: (u64, bool),
    ) -> (Report, usize, usize) {
        let host = std::sync::Arc::new(Alone {
            faces: alone.0,
            closed: alone.1,
            designs: Default::default(),
        });
        let cli: std::sync::Arc<dyn crate::SolidCraftEvaluator> = host.clone();
        let writer = crate::SolidCraftWriter::new()
            .import_only(true)
            .target_version(Some(crate::SolidCraftVersion::default()))
            .opening_timeout(budget);
        let mut report = Report::default();
        writer.check_parts(assembly, Some(found), &mut report, Some(&cli));
        let notes = report
            .losses()
            .iter()
            .filter(|loss| loss.code.as_deref() == Some(FACES_NOT_COMPARED))
            .count();
        let opened = host.designs.lock().unwrap().len();
        (report, notes, opened)
    }

    const MINUTE: std::time::Duration = std::time::Duration::from_secs(60);

    /// An assembly as SolidCraft opens it: `solids` closed bodies and `sheets` open ones,
    /// which hold `open_faces` faces together.
    fn whole_assembly(solids: u64, sheets: u64, open_faces: Option<u64>) -> Opened {
        Opened {
            bodies: solids + sheets,
            with_volume: solids,
            faces: open_faces.map(|faces| faces + 6 * solids),
            open_faces,
            volume: 1000.0 * solids as f64,
            ..Opened::default()
        }
    }

    #[test]
    fn a_whole_surface_part_placed_twice_is_not_opened() {
        let assembly = assembly_of(vec![(cube_as(BodyKind::Sheet), 2)]);
        let (report, notes, opened) =
            parts_checked(&assembly, &whole_assembly(0, 2, Some(12)), MINUTE);
        assert_eq!((notes, opened), (0, 0));
        assert_eq!(report.missing_geometry_message(), None);
    }

    #[test]
    fn merged_faces_of_a_placed_surface_raise_no_doubt() {
        let mut sheet = cube_as(BodyKind::Sheet);
        flatten_a_neighbor(&mut sheet);
        let assembly = assembly_of(vec![(sheet, 2)]);
        let (report, notes, opened) =
            parts_checked(&assembly, &whole_assembly(0, 2, Some(10)), MINUTE);
        assert_eq!((notes, opened), (0, 0));
        assert_eq!(report.missing_geometry_message(), None);
    }

    #[test]
    fn a_surface_part_that_lost_a_face_in_an_assembly_is_named() {
        let mut block = cube_as(BodyKind::Solid);
        block.name = "Block".to_owned();
        let assembly = assembly_of(vec![(cube_as(BodyKind::Sheet), 2), (block, 1)]);
        let found = whole_assembly(1, 2, Some(10));
        let (report, notes, opened) = parts_checked(&assembly, &found, MINUTE);
        // The solid part is not opened for it.
        assert_eq!((notes, opened), (0, 1));
        assert_eq!(
            report.missing_geometry_message().as_deref(),
            Some("1 of 6 faces is missing from \"Cover\".")
        );
        // The part says it; the assembly doesn't say it again.
        assert_eq!(assembly_losses(&report), []);
    }

    /// What the report says the assembly alone lacks, and how severe each is.
    fn assembly_losses(report: &Report) -> Vec<(Severity, String)> {
        report
            .losses()
            .iter()
            .filter(|loss| loss.code.as_deref() == Some(ASSEMBLY_FACES_MISSING))
            .map(|loss| (loss.severity, loss.detail.clone()))
            .collect()
    }

    #[test]
    fn a_loss_only_the_assembly_shows_is_reported_once() {
        let mut other = cube_as(BodyKind::Sheet);
        other.name = "Hood".to_owned();
        let assembly = assembly_of(vec![(cube_as(BodyKind::Sheet), 2), (other, 1)]);
        let found = whole_assembly(0, 3, Some(16));
        let (report, notes, opened) = parts_opening(&assembly, &found, MINUTE, (6, false));
        assert_eq!((notes, opened), (0, 2));
        assert_eq!(report.missing_geometry_message(), None);
        let said = "the assembly opens with 2 fewer surface faces than its parts hold together, \
                    and merging explains at most 0; each part is whole on its own, so check the \
                    assembly";
        assert_eq!(
            assembly_losses(&report),
            [(Severity::Degraded, said.to_owned())]
        );
    }

    #[test]
    fn a_surface_that_opens_closed_in_an_assembly_is_not_called_missing() {
        let assembly = assembly_of(vec![(cube_as(BodyKind::Sheet), 2)]);
        let found = Opened {
            closed_without_volume: 1,
            ..whole_assembly(0, 2, Some(6))
        };
        // Closed by itself too: the part says that it can't be compared.
        // Open and whole by itself: the assembly says so.
        for alone in [(6, true), (6, false)] {
            let (report, notes, opened) = parts_opening(&assembly, &found, MINUTE, alone);
            assert_eq!((notes, opened), (1, 1));
            assert_eq!(report.missing_geometry_message(), None);
            assert_eq!(assembly_losses(&report), []);
        }
    }

    #[test]
    fn solids_whose_faces_merge_are_left_alone() {
        let assembly = assembly_of(vec![(cube_as(BodyKind::Solid), 2)]);
        let merged = Opened {
            faces: Some(10),
            ..whole_assembly(2, 0, Some(0))
        };
        let uncounted = Opened {
            faces: None,
            ..whole_assembly(2, 0, None)
        };
        for found in [merged, uncounted] {
            let (report, notes, opened) = parts_checked(&assembly, &found, MINUTE);
            assert_eq!((notes, opened), (0, 0));
            assert_eq!(report.missing_geometry_message(), None);
        }
    }

    #[test]
    fn surface_faces_of_an_assembly_that_cannot_be_compared_are_said_once() {
        let mut other = cube_as(BodyKind::Sheet);
        other.name = "Hood".to_owned();
        let mut assembly = assembly_of(vec![(cube_as(BodyKind::Sheet), 2), (other, 1)]);
        let (_, notes, opened) = parts_checked(&assembly, &whole_assembly(0, 3, None), MINUTE);
        assert_eq!((notes, opened), (1, 0));
        // Short of faces, with no time left to tell which part lacks them.
        let short = whole_assembly(0, 3, Some(17));
        let (_, notes, opened) = parts_checked(&assembly, &short, std::time::Duration::ZERO);
        assert_eq!((notes, opened), (1, 0));
        // Short of faces, with no edges to tell how many may have merged.
        assembly = assembly_of(vec![(cube_as(BodyKind::Sheet), 2)]);
        for part in assembly.parts.iter_mut() {
            part.ir.geometry.coedges.clear();
        }
        let (_, notes, opened) = parts_checked(&assembly, &whole_assembly(0, 2, Some(10)), MINUTE);
        assert_eq!((notes, opened), (1, 0));
    }
}
