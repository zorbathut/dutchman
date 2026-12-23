//! Which shell of a hollow solid encloses the others.
//!
//! CADIR states the exterior of a region first and its cavities after it, and the STEP writer
//! relies on that: it writes the first shell as the solid's outer boundary and turns the faces
//! of the others over. A source that doesn't rank its shells is read in the order it stores
//! them, which can put a small cavity first. Written that way the solid is inside out, and
//! SolidCraft opens it as surfaces without a volume.
//!
//! A cavity lies within the exterior, so the exterior reaches at least as far as every other
//! shell in all six directions. A shell that provably does not is a cavity. Only when that
//! leaves exactly one shell is it moved to the front; otherwise the order stays as it was read.

use std::collections::{HashMap, HashSet};

use cadmpeg_ir::document::Topology;
use cadmpeg_ir::geometry::{SolvedCurveGeometry as Curve, SolvedSurfaceGeometry as Surface};
use cadmpeg_ir::ids::ShellId;
use cadmpeg_ir::math::{Point3, Vector3};
use cadmpeg_ir::topology::{BodyKind, Edge, Face};
use cadmpeg_ir::CadIr;

/// How much farther, in millimeters, another shell must reach before a shell is a cavity.
const FARTHER_MM: f64 = 1e-3;

/// A box, by its lowest and highest coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    low: [f64; 3],
    high: [f64; 3],
}

impl Span {
    fn at(point: Point3) -> Self {
        let point = [point.x, point.y, point.z];
        Self {
            low: point,
            high: point,
        }
    }

    /// The box reaching `half` to both sides of `center` on each axis.
    fn about(center: Point3, half: [f64; 3]) -> Self {
        let [x, y, z] = [center.x, center.y, center.z];
        let [a, b, c] = half;
        Self {
            low: [x - a, y - b, z - c],
            high: [x + a, y + b, z + c],
        }
    }

    fn join(&mut self, other: Self) {
        for (low, next) in self.low.iter_mut().zip(other.low) {
            *low = low.min(next);
        }
        for (high, next) in self.high.iter_mut().zip(other.high) {
            *high = high.max(next);
        }
    }

    /// Whether this box reaches farther than `other` in some direction.
    fn passes(&self, other: &Self) -> bool {
        self.low
            .iter()
            .zip(other.low)
            .any(|(low, other)| *low < other - FARTHER_MM)
            || self
                .high
                .iter()
                .zip(other.high)
                .any(|(high, other)| *high > other + FARTHER_MM)
    }
}

fn widen(span: &mut Option<Span>, by: Span) {
    match span {
        Some(span) => span.join(by),
        None => *span = Some(by),
    }
}

/// How far a shell reaches.
#[derive(Clone, Copy, Debug, Default)]
struct Extent {
    /// Coordinates that points of the shell have.
    reached: Option<Span>,
    /// A box that holds all of the shell.
    within: Option<Span>,
    /// Some of it has no box, so `within` says nothing.
    unbounded: bool,
}

impl Extent {
    /// Points that belong to the shell.
    fn reach(&mut self, span: Span) {
        widen(&mut self.reached, span);
        widen(&mut self.within, span);
    }
}

/// The document with the exterior of each hollow solid first, or `None` when every one already
/// has it there, or it can't be told.
pub(super) fn first(ir: &CadIr) -> Option<CadIr> {
    let moved = misplaced(&ir.geometry);
    if moved.is_empty() {
        return None;
    }
    let mut ir = ir.clone();
    for (at, shells) in moved {
        ir.geometry.regions.get_mut(at)?.set_shells(shells);
    }
    Some(ir)
}

/// The regions whose exterior is not their first shell, by position, with the shells in the
/// order they should have. The cavities keep theirs.
fn misplaced(geometry: &Topology) -> Vec<(usize, Vec<ShellId>)> {
    let solids: HashSet<_> = geometry
        .bodies
        .iter()
        .filter(|body| body.kind == BodyKind::Solid)
        .map(|body| &body.id)
        .collect();
    let hollow: Vec<(usize, Vec<&ShellId>)> = geometry
        .regions
        .iter()
        .enumerate()
        .filter(|(_, region)| region.unstated.is_none() && solids.contains(&region.body))
        .map(|(at, region)| (at, region.stated_shells().collect::<Vec<_>>()))
        .filter(|(_, shells)| shells.len() > 1)
        .collect();
    if hollow.is_empty() {
        return Vec::new();
    }
    let extents = extents(
        geometry,
        hollow.iter().flat_map(|(_, shells)| shells).copied(),
    );
    hollow
        .into_iter()
        .filter_map(|(at, shells)| {
            let known = shells
                .iter()
                .map(|shell| extents.get(shell).copied())
                .collect::<Option<Vec<_>>>()?;
            let exterior = exterior(&known)?;
            if exterior == 0 {
                return None;
            }
            let mut order: Vec<ShellId> = shells.into_iter().cloned().collect();
            order.get_mut(..=exterior)?.rotate_right(1);
            Some((at, order))
        })
        .collect()
}

/// The one shell that no other is known to pass.
fn exterior(shells: &[Extent]) -> Option<usize> {
    let mut all: Option<Span> = None;
    for shell in shells {
        if let Some(reached) = shell.reached {
            widen(&mut all, reached);
        }
    }
    let all = all?;
    let mut left = None;
    for (at, shell) in shells.iter().enumerate() {
        let within = shell.within.filter(|_| !shell.unbounded)?;
        // What a shell reaches is within its own box, so only another one can pass it.
        if !all.passes(&within) && left.replace(at).is_some() {
            return None;
        }
    }
    left
}

/// How far each of `shells` reaches.
fn extents<'a>(
    geometry: &'a Topology,
    shells: impl Iterator<Item = &'a ShellId>,
) -> HashMap<&'a ShellId, Extent> {
    let mut extents: HashMap<_, _> = shells.map(|shell| (shell, Extent::default())).collect();
    for shell in &geometry.shells {
        if let Some(extent) = extents.get_mut(&shell.id) {
            // Loose edges and points belong to no closed shell.
            extent.unbounded |= shell.unstated.is_some() || !shell.members.is_empty();
        }
    }
    let faces: HashMap<_, _> = geometry
        .faces
        .iter()
        .filter(|face| extents.contains_key(&face.shell))
        .map(|face| (&face.id, &face.shell))
        .collect();
    let loops: HashMap<_, _> = geometry
        .loops
        .iter()
        .filter(|row| faces.contains_key(&row.face))
        .map(|row| (&row.id, &row.face))
        .collect();
    let edges: HashMap<_, _> = geometry.edges.iter().map(|edge| (&edge.id, edge)).collect();
    let curves: HashMap<_, _> = geometry
        .curves
        .iter()
        .map(|curve| (&curve.id, &curve.geometry))
        .collect();
    let surfaces: HashMap<_, _> = geometry
        .surfaces
        .iter()
        .map(|surface| (&surface.id, &surface.geometry))
        .collect();
    let points: HashMap<_, _> = geometry
        .points
        .iter()
        .map(|point| (&point.id, point.position().get()))
        .collect();
    let vertices: HashMap<_, _> = geometry
        .vertices
        .iter()
        .filter_map(|vertex| Some((&vertex.id, *points.get(&vertex.point)?)))
        .collect();
    let mut bordered = HashSet::new();
    for coedge in &geometry.coedges {
        let Some(face) = loops.get(&coedge.owner_loop).copied() else {
            continue;
        };
        let Some(extent) = faces.get(face).and_then(|shell| extents.get_mut(*shell)) else {
            continue;
        };
        bordered.insert(face);
        let Some(edge) = edges.get(&coedge.edge).copied() else {
            extent.unbounded = true;
            continue;
        };
        for vertex in edge.vertices() {
            match vertices.get(vertex) {
                Some(point) => extent.reach(Span::at(*point)),
                None => extent.unbounded = true,
            }
        }
        // A curve of this use alone can run beside the edge's own.
        extent.unbounded |= coedge.use_curve.is_some();
        if let Some(curve) = edge.curve() {
            match curves.get(curve).and_then(|curve| curve.solved()) {
                Some(curve) => add_curve(extent, edge, curve),
                None => extent.unbounded = true,
            }
        }
    }
    for face in &geometry.faces {
        if let Some(extent) = extents.get_mut(&face.shell) {
            match surfaces
                .get(&face.surface)
                .and_then(|surface| surface.solved())
            {
                Some(surface) => add_face(extent, face, surface, bordered.contains(&face.id)),
                None => extent.unbounded = true,
            }
        }
    }
    extents
}

fn add_curve(extent: &mut Extent, edge: &Edge, curve: &Curve) {
    match curve {
        // Between its vertices, which are counted.
        Curve::Line(_) | Curve::Degenerate(_) => {}
        Curve::Circle(circle) => {
            let span = ring(
                circle.center().get(),
                circle.frame().axis().as_raw(),
                circle.radius().get(),
                0.0,
            );
            // Without two different ends the edge is the whole circle.
            if edge.start() == edge.end() {
                extent.reach(span);
            } else {
                widen(&mut extent.within, span);
            }
        }
        Curve::Ellipse(ellipse) => widen(
            &mut extent.within,
            ring(
                ellipse.center().get(),
                ellipse.frame().axis().as_raw(),
                ellipse.major_radius().get(),
                0.0,
            ),
        ),
        Curve::Nurbs(curve) => {
            // With positive weights a spline stays within its control points.
            extent.unbounded |= curve
                .weights()
                .is_some_and(|weights| weights.iter().any(|weight| weight.get() <= 0.0));
            for point in curve.control_points() {
                widen(&mut extent.within, Span::at(point.get()));
            }
        }
        _ => extent.unbounded = true,
    }
}

/// Adds a face on `surface`; `bordered` when edges bound it.
fn add_face(extent: &mut Extent, face: &Face, surface: &Surface, bordered: bool) {
    // A face with a boundary that is not stated in full can be larger than its edges show.
    if face.loops.boundary().is_none() {
        extent.unbounded = true;
        return;
    }
    match surface {
        // Each point of these lies on a straight line of the surface that ends at the face's
        // edges on both sides, or at the tip of a cone: edges and tip hold all of it.
        Surface::Plane(_) | Surface::Cylinder(_) if bordered => {}
        Surface::Cone(cone) if bordered => {
            let origin = cone.origin().get();
            let axis = *cone.frame().axis().as_raw();
            let down = cone.radius().get() / cone.half_angle().get().tan();
            if down.is_finite() {
                widen(
                    &mut extent.within,
                    Span::at(Point3::new(
                        origin.x - axis.x * down,
                        origin.y - axis.y * down,
                        origin.z - axis.z * down,
                    )),
                );
            } else {
                extent.unbounded = true;
            }
        }
        Surface::Sphere(sphere) => {
            let span = Span::about(sphere.center().get(), [sphere.radius().get().abs(); 3]);
            if bordered {
                widen(&mut extent.within, span);
            } else {
                extent.reach(span);
            }
        }
        Surface::Torus(torus) => {
            let (major, minor) = (torus.major_radius().get(), torus.minor_radius().get().abs());
            let span = ring(
                torus.center().get(),
                torus.frame().axis().as_raw(),
                major,
                minor,
            );
            // A torus that crosses its own axis can be only a part of itself.
            if bordered || minor >= major {
                widen(&mut extent.within, span);
            } else {
                extent.reach(span);
            }
        }
        Surface::Nurbs(surface) => {
            extent.unbounded |= surface
                .pole_weights()
                .is_some_and(|weights| weights.iter().any(|weight| weight.get() <= 0.0));
            for point in surface.poles() {
                widen(&mut extent.within, Span::at(point.get()));
            }
        }
        _ => extent.unbounded = true,
    }
}

/// The box of a circle around `axis`, thickened by `tube` on all sides: exact for a circle and
/// for a torus.
fn ring(center: Point3, axis: &Vector3, radius: f64, tube: f64) -> Span {
    Span::about(
        center,
        [axis.x, axis.y, axis.z].map(|n| radius * (1.0 - n * n).max(0.0).sqrt() + tube),
    )
}

#[cfg(test)]
mod tests;
