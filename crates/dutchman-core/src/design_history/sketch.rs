//! Planar sketches: the placement frame and the free curves a sketch states.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

#[path = "fragments.rs"]
mod fragments;
pub(super) use fragments::cells;

#[path = "native_regions.rs"]
mod native_regions;

#[path = "sketch_loci.rs"]
mod loci;

#[path = "sketch_blocks.rs"]
mod blocks;
#[path = "text_outline.rs"]
mod text_outline;

#[path = "sketch_text.rs"]
mod letters;

use super::json::{kind, payload, rows, text, vector, xyz};
use fragments::Loops;
pub(super) use letters::Fate;

/// Two rings closer than this, in millimeters, may be joined into one when they are built.
const RING_GAP: f64 = 1e-3;

/// Decode one percent-encoding layer. Do not strip occurrence paths or native suffixes:
/// those distinguish geometry that must never be joined merely by its display name.
pub(super) fn normalized(id: &str) -> String {
    let mut bytes = id.bytes();
    let mut out = Vec::with_capacity(id.len());
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let a = bytes.next();
            let b = bytes.next();
            let hex = |v: u8| (v as char).to_digit(16).and_then(|n| u8::try_from(n).ok());
            if let (Some(hi), Some(lo)) = (a.and_then(hex), b.and_then(hex)) {
                out.push(hi * 16 + lo);
            } else {
                out.push(byte);
                out.extend(a);
                out.extend(b);
            }
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| id.to_owned())
}

/// Identities indexed by exact, decoded and unqualified spelling. A spelling that two
/// identities share names neither of them.
#[derive(Default)]
struct Ids<'a> {
    exact: BTreeSet<&'a str>,
    decoded: BTreeMap<String, Option<&'a str>>,
    local: BTreeMap<String, Option<&'a str>>,
}

impl<'a> Ids<'a> {
    fn new(ids: impl Iterator<Item = &'a str>) -> Self {
        let mut out = Self::default();
        for id in ids {
            if !out.exact.insert(id) {
                continue;
            }
            let decoded = normalized(id);
            let local = super::parameters::unqualified(&decoded).into_owned();
            out.decoded
                .entry(decoded)
                .and_modify(|found| *found = None)
                .or_insert(Some(id));
            out.local
                .entry(local)
                .and_modify(|found| *found = None)
                .or_insert(Some(id));
        }
        out
    }

    /// With `one_member`, two identities that state different members never match.
    fn find(&self, id: &str, one_member: bool) -> Option<&'a str> {
        if let Some(exact) = self.exact.get(id) {
            return Some(*exact);
        }
        let wanted = normalized(id);
        if let Some(found) = self.decoded.get(&wanted) {
            return *found;
        }
        let local = super::parameters::unqualified(&wanted);
        let found = (*self.local.get(local.as_ref())?)?;
        let decoded = normalized(found);
        let other_member = local.as_ref() != wanted
            && super::parameters::unqualified(&decoded).as_ref() != decoded;
        (!one_member || !other_member).then_some(found)
    }
}

/// The planar sketches of a design, projected on demand.
pub(super) struct Sketches<'a> {
    design: &'a Value,
    planes: BTreeMap<&'a str, Value>,
    sketches: BTreeMap<&'a str, &'a Value>,
    regions: BTreeMap<&'a str, Vec<&'a Value>>,
    entities: BTreeMap<&'a str, Vec<&'a Value>>,
    /// `None` for an identity two entities state.
    entity_by_id: BTreeMap<&'a str, Option<&'a Value>>,
    sketch_ids: Ids<'a>,
    entity_ids: Ids<'a>,
    /// The numbers of the design's parameters, for a text whose height is bound to one.
    numbers: BTreeMap<&'a str, Option<f64>>,
}

/// The sketch row, its entity rows, and whether the design left construction unstated for
/// any entity.
type Built = (Value, Vec<Value>, bool);

/// Every loop of a sketch as its table lists it, as an outline, and as a hole.
type LoopTable = Vec<(Value, Option<Value>, Option<Value>)>;

impl<'a> Sketches<'a> {
    pub(super) fn new(design: &'a Value) -> Self {
        Self::with_linked_planes(design, &BTreeMap::new())
    }

    /// The sketches of `design`. `linked` holds, by its place in the design's feature list, each
    /// datum feature to read a plane from in place of the design's own row.
    pub(super) fn with_linked_planes(design: &'a Value, linked: &BTreeMap<usize, Value>) -> Self {
        let sketches: BTreeMap<&str, &Value> = rows(design, "sketches")
            .filter_map(|sketch| Some((text(sketch, "id")?, sketch)))
            .collect();
        let sketch_ids = Ids::new(sketches.keys().copied());
        let mut entities: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
        let mut entity_by_id: BTreeMap<&str, Option<&Value>> = BTreeMap::new();
        for entity in rows(design, "sketch_entities") {
            if let Some(id) = text(entity, "id") {
                entity_by_id
                    .entry(id)
                    .and_modify(|found| *found = None)
                    .or_insert(Some(entity));
            }
            if let Some(sketch) = text(entity, "sketch") {
                let canonical = sketch_ids.find(sketch, true).unwrap_or(sketch);
                entities.entry(canonical).or_default().push(entity);
            }
        }
        let mut regions: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
        let taken_whole = taken_whole(design, &sketch_ids);
        for feature in rows(design, "features") {
            let operation = feature
                .pointer("/definition/operation/value")
                .unwrap_or(&Value::Null);
            let selections = operation
                .get("profile")
                .into_iter()
                .chain(operation.pointer("/kind/value/profile"))
                .chain(rows(operation, "sections").filter_map(|section| section.get("form")))
                .map(|selection| (selection, false));
            // A sweep's own section, and a coil's.
            let section = operation
                .get("section")
                .filter(|_| {
                    matches!(
                        feature.pointer("/definition/operation").and_then(kind),
                        Some("sweep" | "helical_sweep")
                    )
                })
                .map(|section| (section.get("value").unwrap_or(section), true));
            for (selection, swept) in selections.chain(section) {
                for pick in rows(selection.get("picks").unwrap_or(&Value::Null), "value") {
                    let target = pick.get("target").unwrap_or(&Value::Null);
                    if kind(target) == Some("sketch_region") {
                        if let (Some(sketch), Some(region)) = (
                            text(payload(target), "sketch"),
                            payload(target).get("region"),
                        ) {
                            let canonical = sketch_ids.find(sketch, true).unwrap_or(sketch);
                            // A feature that takes the whole sketch takes every listed loop,
                            // so a section adds no loop to that sketch's list.
                            if swept && taken_whole.contains(canonical) {
                                continue;
                            }
                            let list = regions.entry(canonical).or_default();
                            if !list.contains(&region) {
                                list.push(region);
                            }
                        }
                    }
                }
            }
        }
        let planes = rows(design, "features")
            .enumerate()
            .filter_map(|(index, row)| {
                let feature = linked.get(&index).unwrap_or(row);
                let construction = feature.pointer("/definition/operation/value/element")?;
                if kind(construction)? != "plane" {
                    return None;
                }
                // Only principal datums take this fallback; arbitrary plane coincidence
                // does not establish a sketch's in-plane origin and axes.
                super::datum::principal_frame(payload(construction))?;
                let projected = super::datum::project(feature).ok()?;
                Some((text(row, "id")?, projected.pointer("/value/frame")?.clone()))
            })
            .collect();
        Self {
            design,
            planes,
            sketches,
            entities,
            regions,
            entity_ids: Ids::new(entity_by_id.keys().copied()),
            entity_by_id,
            sketch_ids,
            numbers: letters::numbers(design),
        }
    }

    fn placement(&self, sketch: &Value) -> Value {
        let placed = placement(sketch);
        if placed.get("kind").and_then(Value::as_str) == Some("resolved") {
            return placed;
        }
        let fallback = || {
            let plane = sketch.get("plane")?;
            if kind(plane)? != "placed" || plane.get("resolved").is_some_and(|v| !v.is_null()) {
                return None;
            }
            let target = super::datum::coincident_target(plane)?;
            if kind(target)? != "datum" {
                return None;
            }
            let target = payload(target);
            if target.get("part").is_some_and(|v| !v.is_null()) {
                return None;
            }
            self.planes.get(text(target, "feature")?).cloned()
        };
        match fallback() {
            Some(frame) => json!({"kind":"resolved", "frame":frame}),
            None => placed,
        }
    }

    /// The same resolved normal used by the projected sketch placement.
    pub(super) fn normal(&self, id: &str) -> Option<[f64; 3]> {
        let sketch = self.sketches.get(id)?;
        vector(self.placement(sketch).pointer("/frame/normal")?)
    }

    /// Resolve a member-qualified sketch only when its local identity is unique.
    pub(super) fn resolve(&self, id: &str) -> Option<&'a str> {
        self.sketch_ids.find(id, true)
    }

    /// The origin, first axis and normal of a sketch's plane.
    pub(super) fn frame(&self, id: &str) -> Option<[[f64; 3]; 3]> {
        let placed = self.placement(self.sketches.get(id)?);
        let axis = |key: &str| vector(placed.get("frame")?.get(key)?);
        Some([axis("origin")?, axis("u_axis")?, axis("normal")?])
    }

    /// The curves of a sketch that can bound a region, by id, or `None` when one is not read.
    pub(super) fn solid_curves(&self, sketch: &str) -> Option<BTreeMap<String, Value>> {
        let mut out = BTreeMap::new();
        for entity in self.entities.get(sketch)? {
            if entity.get("construction").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let row = entity_row(entity, sketch).ok()??;
            let geometry = row.get("geometry")?;
            if kind(geometry) != Some("point")
                && out
                    .insert(text(entity, "id")?.to_owned(), geometry.clone())
                    .is_some()
            {
                return None;
            }
        }
        Some(out)
    }

    pub(super) fn origin(&self, id: &str) -> Option<[f64; 3]> {
        let sketch = self.sketches.get(id)?;
        vector(self.placement(sketch).pointer("/frame/origin")?)
    }

    /// Where a sketch point, or the center of a circle or arc, lies in the model.
    pub(super) fn point_in_model(&self, entity: &str) -> Option<[f64; 3]> {
        let row = self.entity(entity)?;
        let definition = row.get("definition")?;
        let curve = match kind(definition)? {
            "free" => payload(definition),
            "defined" => payload(definition).get("solved")?,
            _ => return None,
        };
        let at = match kind(curve)? {
            "point" => payload(curve),
            "circle" | "arc" => payload(curve).get("center")?,
            _ => return None,
        };
        let (u, v) = (at.get("u")?.as_f64()?, at.get("v")?.as_f64()?);
        let placed = self.placement(self.sketches.get(self.sketch_of(entity)?)?);
        let axis = |key: &str| vector(placed.get("frame")?.get(key)?);
        let [ox, oy, oz] = axis("origin")?;
        let [ux, uy, uz] = axis("u_axis")?;
        let [nx, ny, nz] = axis("normal")?;
        let [vx, vy, vz] = [ny * uz - nz * uy, nz * ux - nx * uz, nx * uy - ny * ux];
        Some([
            ox + u * ux + v * vx,
            oy + u * uy + v * vy,
            oz + u * uz + v * vz,
        ])
    }

    /// The sketch a sketch entity belongs to.
    pub(super) fn sketch_of(&self, entity: &str) -> Option<&'a str> {
        let row = self.entity(entity)?;
        let sketch = text(row, "sketch")?;
        // An entity can name a sketch the design states no row for; keep its own spelling.
        Some(self.resolve(sketch).unwrap_or(sketch))
    }

    /// Exact identities win; a member qualifier may be omitted only for a unique match.
    fn entity(&self, id: &str) -> Option<&'a Value> {
        let key = self.entity_ids.find(id, false)?;
        self.entity_by_id.get(key).copied().flatten()
    }

    /// Points bound no region, regardless of their position or endpoint roles.
    /// Preserve curve operands so the existing region proof checks them unchanged.
    fn curve_boundary(&self, sketch: &str, boundary: &Value) -> Result<Value, String> {
        let edges = boundary
            .as_array()
            .ok_or("the selected boundary is not stated")?;
        if edges.iter().any(|edge| {
            text(edge, "entity")
                .and_then(|id| self.entity(id))
                .is_some_and(letters::is_text)
        }) {
            return Err(
                "its picked boundary names a sketch text, whose letters are not supported there yet"
                    .into(),
            );
        }
        let is_point = |edge: &Value| {
            text(edge, "entity")
                .and_then(|id| self.entity(id))
                .filter(|entity| {
                    text(entity, "sketch").map(|s| self.resolve(s).unwrap_or(s)) == Some(sketch)
                })
                .and_then(|entity| entity.get("definition"))
                .is_some_and(|definition| match kind(definition) {
                    Some("free") => kind(payload(definition)) == Some("point"),
                    Some("defined") => {
                        payload(definition).get("solved").and_then(kind) == Some("point")
                    }
                    _ => false,
                })
        };
        // Do not add a new gate to profiles that contain only curves.
        if !edges.iter().any(is_point) {
            return Ok(boundary.clone());
        }
        Ok(json!(edges
            .iter()
            .filter(|edge| !is_point(edge))
            .collect::<Vec<_>>()))
    }

    fn loop_region(&self, target: &Value) -> Result<Value, String> {
        let value = payload(target);
        let sketch = text(value, "sketch").ok_or("a loop region has no sketch")?;
        let sketch = self.resolve(sketch).unwrap_or(sketch);
        let source = self
            .sketches
            .get(sketch)
            .ok_or("a loop region's sketch is absent")?;
        let ring = |index: &Value| -> Result<Value, String> {
            let index = index
                .as_u64()
                .and_then(|i| usize::try_from(i).ok())
                .ok_or("a loop region index is not stated")?;
            let entry = source
                .get("loops")
                .and_then(|loops| loops.get(index))
                .ok_or("it selects a sketch profile that does not exist")?;
            if kind(entry) != Some("boundary") {
                return Err("its selected sketch loop boundary is not read yet".into());
            }
            Ok(payload(entry).clone())
        };
        let outer = ring(value.get("outer").unwrap_or(&Value::Null))?;
        let holes = rows(value, "holes")
            .map(ring)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(json!({"outer":outer,"holes":holes}))
    }

    pub(super) fn profile_selection(
        &self,
        selection: &Value,
        sketch: &str,
    ) -> Result<Value, String> {
        let mut selected = selection.clone();
        let Some(picks) = selected
            .pointer_mut("/picks/value")
            .and_then(Value::as_array_mut)
        else {
            return Ok(selected);
        };
        let entity_picks = picks
            .iter()
            .all(|p| p.pointer("/target/kind").and_then(Value::as_str) == Some("sketch_entity"));
        // Picks of every drawn letter are a pick of the whole sketch.
        let letters = entity_picks && self.picks_all_letters(sketch, picks)?;
        if letters {
            *picks = vec![json!({"target":{"kind":"sketch","value":sketch}})];
        }
        let whole =
            |pick: &Value| pick.pointer("/target/kind").and_then(Value::as_str) == Some("sketch");
        if !picks.is_empty() && picks.iter().all(whole) {
            if let Some(regions) = self.text_regions(sketch) {
                *picks = regions?
                    .into_iter()
                    .map(|region| {
                        json!({"target":{"kind":"sketch_region",
                            "value":{"sketch":sketch,"region":region}}})
                    })
                    .collect();
                return Ok(selected);
            }
        }
        if letters {
            return Ok(selected);
        }
        if entity_picks && !picks.is_empty() {
            let boundary = json!(picks
                .iter()
                .map(|p| json!({"entity":p.pointer("/target/value")}))
                .collect::<Vec<_>>());
            let filtered = self.curve_boundary(sketch, &boundary)?;
            if filtered.as_array().map(Vec::len) != Some(picks.len()) {
                self.prove_curve_boundary(sketch, &filtered)?;
                picks.retain(|pick| {
                    filtered
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|edge| edge.get("entity") == pick.pointer("/target/value"))
                });
            }
        }
        for pick in picks {
            // The caller has proved that this producer carries exactly this sketch.
            if pick.pointer("/target/kind").and_then(Value::as_str) == Some("feature_result") {
                *pick = json!({"target":{"kind":"sketch","value":sketch}});
            }
            if pick.pointer("/target/kind").and_then(Value::as_str) == Some("sketch_loop_region") {
                let target = pick.get("target").ok_or("a loop region has no target")?;
                let region = self.loop_region(target)?;
                *pick = json!({"target":{"kind":"sketch_region","value":{"sketch":sketch,"region":region}}});
            }
            if let Some(region) = pick.pointer_mut("/target/value/region") {
                self.clean_region(sketch, region)?;
            } else if pick.pointer("/target/kind").and_then(Value::as_str) == Some("sketch") {
                if self.takes_letters(sketch)? {
                    continue;
                }
                let boundary = self.solid_boundary(sketch);
                // Only exact native helper forms may be omitted from a whole-sketch
                // pick. An explicit entity pick must retain its stated operand.
                let curves = self.without_helpers(sketch, &boundary);
                let filtered = self.curve_boundary(sketch, &curves)?;
                if filtered.as_array().into_iter().flatten().any(|edge| {
                    text(edge, "entity")
                        .and_then(|id| self.entity(id))
                        .is_some_and(unsolved)
                }) {
                    return Err("a boundary curve has no solved geometry".into());
                }
                if filtered.as_array().map(Vec::len) != boundary.as_array().map(Vec::len) {
                    // Only points or helpers are left: no loop was asked for by number,
                    // so say what the sketch lacks.
                    if filtered.as_array().is_some_and(Vec::is_empty) {
                        return Err("its sketch has no curve that can bound a profile".into());
                    }
                    // Before point filtering, whole-sketch picks reached the writer
                    // unchanged. That stays right for a divided outline and for
                    // separate rings, whose whole area the sketch shows.
                    match self.prove_curve_boundary(sketch, &filtered) {
                        Ok(Loops::Several(_))
                            if self
                                .require_rings_or_dividers(sketch, &filtered, String::new())
                                .is_ok() =>
                        {
                            continue;
                        }
                        // Outlines side by side may each have holes. An outline inside
                        // another one is nesting that the whole sketch does not settle.
                        Ok(Loops::Regions(regions)) => {
                            let outlines = json!(regions
                                .iter()
                                .flat_map(|(outer, _)| outer.as_array().into_iter().flatten())
                                .map(|edge| json!({"entity": edge.get("entity")}))
                                .collect::<Vec<_>>());
                            if !matches!(
                                self.prove_curve_boundary(sketch, &outlines),
                                Ok(Loops::Several(_))
                            ) {
                                return Err("its sketch has loops nested inside holes; this is not supported yet".into());
                            }
                        }
                        Ok(_) => {}
                        Err(reason) => {
                            if let Err(reason) =
                                self.require_rings_or_dividers(sketch, &filtered, reason)
                            {
                                self.require_every_region(sketch, &filtered, reason)?;
                            }
                            continue;
                        }
                    }
                    *pick = json!({"target":{"kind":"sketch_region","value":{"sketch":sketch,
                        "region":{"outer":filtered,"holes":[]}}}});
                }
            }
        }
        Ok(selected)
    }

    /// The regions of a whole sketch that holds text outlines: the letters with the sketch's
    /// other closed curves. `None` for a sketch without a text outline.
    fn text_regions(&self, sketch: &str) -> Option<Result<Vec<Value>, String>> {
        let profile = match self.text_profile(sketch)? {
            Ok(profile) => profile,
            Err(reason) => return Some(Err(reason)),
        };
        let table = self.boundaries(sketch);
        // The sketch's table can list a loop from another start; name the loop as it does.
        let ring = |index: &usize| {
            let (ring, _) = profile.rings.get(*index)?;
            table
                .iter()
                .find(|stated| same_curves(stated, ring))
                .cloned()
        };
        Some(
            profile
                .regions
                .iter()
                .map(|(outer, holes)| {
                    Some(json!({"outer": ring(outer)?,
                        "holes": holes.iter().map(ring).collect::<Option<Vec<_>>>()?}))
                })
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| {
                    "a closed loop of its sketch with text has no direction that is proved; this is not supported yet"
                        .to_owned()
                }),
        )
    }

    /// How messages name the texts of a sketch that are kept as the curves of their outline.
    pub(super) fn texts_kept_as_outlines(&self, sketch: &str) -> Vec<String> {
        self.outlined_texts(sketch).into_values().collect()
    }

    /// A resolved region stays as stated when the sketch's profile list holds every ring.
    /// Otherwise each ring states the full range of its curves, so that no entry is added
    /// to the list, which whole-sketch consumers take in full.
    pub(super) fn bounded_region(&self, sketch: &str, region: &Value) -> Result<Value, String> {
        let mut region = region.clone();
        self.clean_region(sketch, &mut region)?;
        let outer = region.get("outer").cloned().unwrap_or(Value::Null);
        let holes: Vec<Value> = rows(&region, "holes").cloned().collect();
        let rings =
            || std::iter::once((&outer, false)).chain(holes.iter().map(|ring| (ring, true)));
        let cut = rings()
            .flat_map(|(ring, _)| ring.as_array().into_iter().flatten())
            .any(|edge| edge.get("interval").is_some() || edge.get("fragment").is_some());
        let listed = self.boundaries(sketch);
        if cut
            || rings().all(|(ring, hole)| self.profile_index(sketch, &listed, ring, hole).is_some())
        {
            return Ok(region);
        }
        let bounded = rings()
            .map(|(ring, hole)| self.full_range_ring(sketch, ring, hole))
            .collect::<Result<Vec<_>, _>>()?;
        let mut bounded = bounded.into_iter();
        let object = region.as_object_mut().ok_or("the region is not stated")?;
        object.insert("outer".into(), bounded.next().unwrap_or(Value::Null));
        object.insert("holes".into(), json!(bounded.collect::<Vec<_>>()));
        Ok(region)
    }

    fn full_range_ring(&self, sketch: &str, boundary: &Value, hole: bool) -> Result<Value, String> {
        let edges = boundary
            .as_array()
            .filter(|edges| !edges.is_empty() && edges.len() <= 4096)
            .ok_or("the selected boundary is not stated")?;
        let geometries = self.boundary_geometries(sketch, boundary)?;
        for edge in edges {
            let stated = text(edge, "entity")
                .and_then(|id| self.entity(id))
                .and_then(|entity| text(entity, "sketch"));
            if stated.map(|s| self.resolve(s).unwrap_or(s)) != Some(sketch) {
                return Err(
                    "its resolved boundary names a curve of another sketch; this is not supported yet"
                        .into(),
                );
            }
        }
        let mut ring = fragments::ring(boundary, &geometries)?;
        if ring.as_array().map(Vec::len) != Some(edges.len()) {
            return Err("its resolved boundary repeats a curve, which is not supported yet".into());
        }
        // A single closed hole has no endpoint to give its direction.
        let closed = |g: &Value| {
            kind(g) == Some("circle") || (kind(g) == Some("ellipse") && g.get("bounds").is_none())
        };
        if hole && edges.len() == 1 && geometries.values().all(closed) {
            for edge in ring.as_array_mut().into_iter().flatten() {
                if let Some(fields) = edge.as_object_mut() {
                    fields.insert("reversed".into(), json!(true));
                }
            }
        }
        Ok(ring)
    }

    fn profile_index(
        &self,
        sketch: &str,
        boundaries: &[Value],
        ring: &Value,
        hole: bool,
    ) -> Option<usize> {
        let value = self.whole_boundary(sketch, ring, hole)?;
        boundaries.iter().position(|candidate| {
            *candidate == value
                || self
                    .whole_boundary(sketch, candidate, hole)
                    .or_else(|| {
                        (!hole)
                            .then(|| self.retraced_outline(sketch, candidate))
                            .flatten()
                    })
                    .is_some_and(|candidate| candidate == value)
        })
    }

    /// The regions a boundary of whole curves states. Whether a feature takes more than one is
    /// decided where its selection is resolved.
    fn prove_curve_boundary(&self, sketch: &str, boundary: &Value) -> Result<Loops, String> {
        let geometries = self.boundary_geometries(sketch, boundary)?;
        fragments::meets_only_at_ends(&geometries)?;
        fragments::whole_loops(boundary, &geometries, false)
    }

    /// Whether a whole-sketch pick of rings that cross each other stays the whole sketch: the
    /// rings are proved to fill one outline, and the source takes every region between the
    /// crossings. Onshape's whole-sketch query does. Another program may leave out the area
    /// where two rings overlap, and the design does not say which it means. Any other
    /// arrangement keeps the `reason` of its refusal.
    fn require_every_region(
        &self,
        sketch: &str,
        boundary: &Value,
        reason: String,
    ) -> Result<(), String> {
        let crossed = boundary.as_array().is_some_and(|edges| edges.len() <= 1024)
            && self
                .boundary_geometries(sketch, boundary)
                .and_then(|geometries| fragments::crossed_outline(boundary, &geometries))
                .is_ok();
        if !crossed {
            return Err(reason);
        }
        if sketch.starts_with("onshape:") {
            return Ok(());
        }
        Err("the outlines of its sketch cross, and the design does not say which of the regions between the crossings it takes; this is not supported yet".into())
    }

    fn boundary_geometries(
        &self,
        sketch: &str,
        boundary: &Value,
    ) -> Result<BTreeMap<String, Value>, String> {
        let mut geometries = BTreeMap::new();
        for edge in boundary.as_array().into_iter().flatten() {
            let id = text(edge, "entity").ok_or("a boundary entity is not stated")?;
            let row = entity_row(
                self.entity(id).ok_or("a boundary curve is missing")?,
                sketch,
            )?
            .ok_or("a boundary curve has no solved geometry")?;
            geometries.insert(
                id.to_owned(),
                row.get("geometry")
                    .cloned()
                    .ok_or("a boundary curve has no geometry")?,
            );
        }
        Ok(geometries)
    }

    /// Remove only native helpers whose identity and roles prove they bound no area.
    fn without_helpers(&self, sketch: &str, boundary: &Value) -> Value {
        let keep = |edge: &&Value| {
            let Some(entity) = text(edge, "entity").and_then(|id| self.entity(id)) else {
                return true;
            };
            let Some(definition) = entity.get("definition") else {
                return true;
            };
            if !unsolved(entity) {
                return true;
            }
            match form_name(definition) {
                "creo:saved_dummy" => false,
                "creo:point" => {
                    let harmless = match entity.get("roles") {
                        None => true,
                        Some(Value::Array(roles)) => roles.iter().all(|role| {
                            matches!(role.get("role").and_then(kind), Some("start" | "end"))
                                && text(role, "of").and_then(|id| self.entity(id)).is_some_and(
                                    |owner| {
                                        text(owner, "sketch") == Some(sketch)
                                            && owner.get("construction").and_then(Value::as_bool)
                                                == Some(true)
                                    },
                                )
                        }),
                        _ => false,
                    };
                    !harmless
                }
                _ => true,
            }
        };
        json!(boundary
            .as_array()
            .into_iter()
            .flatten()
            .filter(keep)
            .collect::<Vec<_>>())
    }

    /// Whether whole lines and circles that are not one ring still enclose exactly what the
    /// whole sketch shows: separate rings, each proved alone and clear of the others, where a
    /// ring may also be a convex outline divided by lines between its own corners. Any other
    /// arrangement (crossed, doubled, touching, nested) keeps the `reason` of its refusal.
    fn require_rings_or_dividers(
        &self,
        sketch: &str,
        filtered: &Value,
        reason: String,
    ) -> Result<(), String> {
        let edges = filtered
            .as_array()
            .filter(|edges| (1..=1024).contains(&edges.len()));
        let Some(edges) = edges else {
            return Err(reason);
        };
        let uv = |point: Option<&Value>| -> Option<[f64; 2]> {
            Some([
                point?.get("u").and_then(Value::as_f64)?,
                point?.get("v").and_then(Value::as_f64)?,
            ])
        };
        // Lines that share an end point belong to one part. A circle is a part of its own.
        // A source can state one corner twice with a last-digit difference.
        let mut corners = fragments::Corners::default();
        let mut lines: Vec<(&Value, usize, usize)> = Vec::new();
        let mut boxes: Vec<[f64; 4]> = Vec::new();
        for edge in edges {
            let row = text(edge, "entity")
                .and_then(|id| self.entity(id))
                .ok_or("a boundary curve is missing")?;
            let row = entity_row(row, sketch)?.ok_or("a boundary curve has no solved geometry")?;
            let geometry = row.get("geometry").unwrap_or(&Value::Null);
            match text(geometry, "kind") {
                Some("circle") => {
                    let center = uv(geometry.get("center"));
                    let radius = geometry.get("radius").and_then(Value::as_f64);
                    let (Some([u, v]), Some(radius)) = (center, radius.filter(|r| *r > 0.0)) else {
                        return Err(reason);
                    };
                    boxes.push([u - radius, v - radius, u + radius, v + radius]);
                }
                Some("line") => {
                    let mut ends = [0; 2];
                    for (end, key) in ends.iter_mut().zip(["start", "end"]) {
                        let Some(point) = uv(geometry.get(key)) else {
                            return Err(reason);
                        };
                        *end = corners.number(point);
                    }
                    lines.push((edge, ends[0].min(ends[1]), ends[0].max(ends[1])));
                }
                _ => return Err(reason),
            }
        }
        let mut stated = std::collections::BTreeSet::new();
        if lines
            .iter()
            .any(|(_, low, high)| low == high || !stated.insert((*low, *high)))
        {
            return Err(reason);
        }
        let points = corners.points();
        for part in connected_parts(points.len(), &lines) {
            let ring: Vec<&Value> = part.iter().map(|(edge, ..)| *edge).collect();
            if !divided_convex_outline(points, &part)
                && !matches!(
                    self.prove_curve_boundary(sketch, &json!(ring)),
                    Ok(Loops::One(_))
                )
            {
                return Err(reason);
            }
            let mut bounds = [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ];
            for point in part
                .iter()
                .flat_map(|(_, low, high)| [low, high])
                .filter_map(|corner| points.get(*corner))
            {
                bounds = [
                    bounds[0].min(point[0]),
                    bounds[1].min(point[1]),
                    bounds[2].max(point[0]),
                    bounds[3].max(point[1]),
                ];
            }
            boxes.push(bounds);
        }
        let clear = |a: &[f64; 4], b: &[f64; 4]| {
            b[0] - a[2] > RING_GAP
                || a[0] - b[2] > RING_GAP
                || b[1] - a[3] > RING_GAP
                || a[1] - b[3] > RING_GAP
        };
        let apart = boxes.iter().enumerate().all(|(index, a)| {
            a.iter().all(|value| value.is_finite())
                && boxes.iter().skip(index + 1).all(|b| clear(a, b))
        });
        if apart {
            Ok(())
        } else {
            Err(reason)
        }
    }

    /// Whether the sketch holds exactly one closed region, so that any pick of a part of it
    /// can only be that region.
    pub(super) fn has_one_region(&self, sketch: &str) -> bool {
        let Some(record) = self.sketches.get(sketch) else {
            return false;
        };
        let loops = rows(record, "loops")
            .filter(|entry| kind(entry) == Some("boundary"))
            .count();
        let mut curves = Vec::new();
        for entity in self.entities.get(sketch).into_iter().flatten() {
            if entity.get("construction").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            // A curve the design does not solve could bound a further region.
            let Ok(Some(row)) = entity_row(entity, sketch) else {
                return false;
            };
            let Some(geometry) = row.get("geometry") else {
                return false;
            };
            if kind(geometry) != Some("point") {
                curves.push(geometry.clone());
            }
        }
        loops <= 1 && fragments::one_region(&curves.iter().collect::<Vec<_>>())
    }

    /// Whether the sketch curve `entity` is a straight line that lies on the model-space line
    /// through `origin` along `direction`.
    pub(super) fn curve_on_line(
        &self,
        entity: &str,
        origin: [f64; 3],
        direction: [f64; 3],
    ) -> bool {
        self.curve_line(entity).is_some_and(|points| {
            let length = direction.iter().map(|c| c * c).sum::<f64>().sqrt();
            length > 0.0
                && points.iter().all(|point| {
                    let offset = [
                        point[0] - origin[0],
                        point[1] - origin[1],
                        point[2] - origin[2],
                    ];
                    let along = offset
                        .iter()
                        .zip(&direction)
                        .map(|(o, d)| o * d)
                        .sum::<f64>()
                        / length;
                    let away = offset
                        .iter()
                        .zip(&direction)
                        .map(|(o, d)| (o - along * d / length).powi(2))
                        .sum::<f64>()
                        .sqrt();
                    away <= 1e-6
                })
        })
    }

    /// Two model-space points of a straight sketch curve.
    fn curve_line(&self, entity: &str) -> Option<[[f64; 3]; 2]> {
        let entity = self.entity(entity)?;
        let sketch = text(entity, "sketch")?;
        let placed = self.placement(self.sketches.get(sketch)?);
        let frame = placed.get("frame")?;
        let origin = vector(frame.get("origin")?)?;
        let u = vector(frame.get("u_axis")?)?;
        let n = vector(frame.get("normal")?)?;
        let v = [
            n[1] * u[2] - n[2] * u[1],
            n[2] * u[0] - n[0] * u[2],
            n[0] * u[1] - n[1] * u[0],
        ];
        let row = entity_row(entity, sketch).ok()??;
        let geometry = row.get("geometry")?;
        let pair = |p: &Value| Some((p.get("u")?.as_f64()?, p.get("v")?.as_f64()?));
        let (a, b) = match kind(geometry)? {
            "line" => (pair(geometry.get("start")?)?, pair(geometry.get("end")?)?),
            "reference_line" => {
                let through = pair(geometry.get("origin")?)?;
                let along = pair(geometry.get("direction")?)?;
                (through, (through.0 + along.0, through.1 + along.1))
            }
            _ => return None,
        };
        let model = |(x, y): (f64, f64)| {
            [
                origin[0] + x * u[0] + y * v[0],
                origin[1] + x * u[1] + y * v[1],
                origin[2] + x * u[2] + y * v[2],
            ]
        };
        Some([model(a), model(b)])
    }

    fn solid_boundary(&self, sketch: &str) -> Value {
        json!(self
            .entities
            .get(sketch)
            .into_iter()
            .flatten()
            .filter(|e| e.get("construction").and_then(Value::as_bool) != Some(true))
            .take(4097)
            .map(|e| json!({"entity":e.get("id")}))
            .collect::<Vec<_>>())
    }

    fn clean_region(&self, sketch: &str, region: &mut Value) -> Result<(), String> {
        if let Some(outer) = region.get_mut("outer") {
            *outer = self.curve_boundary(sketch, outer)?;
        }
        if let Some(holes) = region.get_mut("holes").and_then(Value::as_array_mut) {
            for hole in holes {
                *hole = self.curve_boundary(sketch, hole)?;
            }
        }
        Ok(())
    }

    /// Whether the design holds a sketch with this id.
    pub(super) fn stated(&self, sketch: &str) -> bool {
        self.sketches.contains_key(sketch)
    }

    /// The name the design gives a sketch.
    pub(super) fn name(&self, sketch: &str) -> Option<&'a str> {
        text(self.sketches.get(sketch)?, "name")
    }

    /// Prove that the picked straight carrier and resolved directed axis share a line.
    pub(super) fn check_axis(
        &self,
        sketch: &str,
        entity: &str,
        origin: [f64; 3],
        direction: [f64; 3],
    ) -> Result<(), String> {
        let (row, curves, _) = self.build(sketch)?;
        let geometry = curves
            .iter()
            .find(|row| text(row, "id") == Some(entity))
            .and_then(|row| row.get("geometry"))
            .filter(|g| kind(g) == Some("line"))
            .ok_or("its revolve axis must be a straight line")?;
        let frame = row
            .pointer("/placement/frame")
            .ok_or("its revolve axis sketch frame is not resolved")?;
        let o = frame
            .get("origin")
            .and_then(vector)
            .ok_or("its axis frame has no origin")?;
        let u = frame
            .get("u_axis")
            .and_then(vector)
            .ok_or("its axis frame has no horizontal direction")?;
        let n = frame
            .get("normal")
            .and_then(vector)
            .ok_or("its axis frame has no normal")?;
        let cross = |[a, b, c]: [f64; 3], [d, e, f]: [f64; 3]| {
            [b * f - c * e, c * d - a * f, a * e - b * d]
        };
        let norm = |v: [f64; 3]| v.into_iter().map(|x| x * x).sum::<f64>().sqrt();
        let sub = |[a, b, c]: [f64; 3], [d, e, f]: [f64; 3]| [a - d, b - e, c - f];
        let v = cross(n, u);
        let world = |key| -> Result<[f64; 3], String> {
            let p = geometry
                .get(key)
                .ok_or("its axis line endpoint is missing")?;
            let x = scalar(p, "u")?;
            let y = scalar(p, "v")?;
            let [ox, oy, oz] = o;
            let [ux, uy, uz] = u;
            let [vx, vy, vz] = v;
            Ok([
                ox + x * ux + y * vx,
                oy + x * uy + y * vy,
                oz + x * uz + y * vz,
            ])
        };
        let start = world("start")?;
        let line = sub(world("end")?, start);
        let length = norm(line);
        let magnitude = norm(direction);
        if !start
            .into_iter()
            .chain(origin)
            .chain(direction)
            .chain(line)
            .all(f64::is_finite)
            || !length.is_finite()
            || !magnitude.is_finite()
            || length <= 1e-12
            || magnitude <= 1e-12
            || norm(cross(line, direction)) > 1e-8 * length * magnitude
            || norm(cross(sub(origin, start), direction)) > 1e-7 * magnitude
        {
            return Err("its resolved revolve axis contradicts the picked straight line".into());
        }
        Ok(())
    }

    /// The `model.sketches` row and `model.sketch_entities` rows of a sketch.
    pub(super) fn build(&self, sketch: &str) -> Result<Built, String> {
        let sketch = self
            .resolve(sketch)
            .ok_or("reading this sketch reference is not supported yet")?;
        let record = self
            .sketches
            .get(sketch)
            .ok_or_else(|| "reading an unstated sketch is not supported yet".to_owned())?;
        let mut rows = Vec::new();
        let mut unstated = false;
        let outlined = self.outlined_texts(sketch);
        for entity in self.entities.get(sketch).into_iter().flatten() {
            // Its outline is in the sketch as curves. Beside them the text would be a second
            // solid profile.
            if text(entity, "id").is_some_and(|id| outlined.contains_key(id)) {
                continue;
            }
            unstated |= entity
                .get("construction")
                .and_then(Value::as_bool)
                .is_none();
            if blocks::is_instance(entity) {
                let (expanded, _) = blocks::expand(self, self.design, entity, sketch, 0)?;
                if rows.len().saturating_add(expanded.len()) > 100_000 {
                    return Err("sketch block expansion exceeds 100000 entities".into());
                }
                rows.extend(expanded);
            } else if entity
                .pointer("/definition/value/form/kind")
                .and_then(Value::as_str)
                == Some("instanced")
            {
                // The instance expansion emits these members using their existing IDs.
                let instance = entity
                    .pointer("/definition/value/form/value/instance")
                    .and_then(Value::as_str);
                if !self
                    .entities
                    .get(sketch)
                    .into_iter()
                    .flatten()
                    .any(|candidate| {
                        text(candidate, "id") == instance && blocks::is_instance(candidate)
                    })
                {
                    return Err("an instanced sketch member has no block instance; expansion is not supported yet".into());
                }
                continue;
            } else if letters::is_text(entity) {
                rows.extend(self.text_row(entity, sketch));
                continue;
            } else if let Some(row) = entity_row(entity, sketch)? {
                rows.push(row);
            }
        }
        let mut ids = std::collections::BTreeSet::new();
        if rows
            .iter()
            .filter_map(|r| text(r, "id"))
            .any(|id| !ids.insert(id))
        {
            return Err("block expansion produces repeated entity identities; expansion is not supported yet".into());
        }
        loci::bindings(
            self.entities.get(sketch).map_or(&[][..], Vec::as_slice),
            &mut rows,
        );
        let mut row = json!({"id": sketch, "placement": self.placement(record), "profiles": self.boundaries(sketch)});
        if self
            .entities
            .get(sketch)
            .into_iter()
            .flatten()
            .any(|e| blocks::is_instance(e))
        {
            if let Some(object) = row.as_object_mut() {
                object.insert("block_expansion_note".into(), json!("Block instances were expanded into editable sketch entities; SolidCraft stores the expanded entities without a reusable block."));
            }
        }
        if let (Some(name), Some(object)) = (text(record, "name"), row.as_object_mut()) {
            object.insert("name".to_owned(), json!(name));
        }
        // The profile table holds every loop of the drawn letters, and nothing else is drawn.
        let letters = self.letter_loops(sketch).map(|loops| json!(loops));
        if letters.is_some() && letters.as_ref() == row.get("profiles") {
            if let Some(object) = row.as_object_mut() {
                object.insert("letter_loops".to_owned(), json!(true));
            }
        }
        Ok((row, rows, unstated))
    }
}

/// The lines grouped by shared corners, each group in the order its lines are stored.
fn connected_parts<'e>(
    corners: usize,
    lines: &[(&'e Value, usize, usize)],
) -> Vec<Vec<(&'e Value, usize, usize)>> {
    let mut neighbors = vec![Vec::new(); corners];
    for (_, low, high) in lines {
        for (from, to) in [(low, high), (high, low)] {
            if let Some(row) = neighbors.get_mut(*from) {
                row.push(*to);
            }
        }
    }
    let mut part_of = vec![usize::MAX; corners];
    let mut parts = 0;
    for start in 0..corners {
        let mut open = vec![start];
        let mut grew = false;
        while let Some(corner) = open.pop() {
            let Some(part) = part_of.get_mut(corner).filter(|part| **part == usize::MAX) else {
                continue;
            };
            *part = parts;
            grew = true;
            open.extend(neighbors.get(corner).into_iter().flatten());
        }
        parts += usize::from(grew);
    }
    let mut grouped = vec![Vec::new(); parts];
    for line in lines {
        if let Some(group) = part_of.get(line.1).and_then(|part| grouped.get_mut(*part)) {
            group.push(*line);
        }
    }
    grouped
}

/// Whether the lines of one part are a strictly convex outline, every side of it one whole
/// line, plus lines between its corners. Those run inside it, so the areas they divide it into
/// make up the outline. Two crossed sides leave the outline without two of its sides.
fn divided_convex_outline(points: &[[f64; 2]], part: &[(&Value, usize, usize)]) -> bool {
    let corners: std::collections::BTreeSet<usize> = part
        .iter()
        .flat_map(|(_, low, high)| [*low, *high])
        .collect();
    let mut around: Vec<(usize, [f64; 2])> = corners
        .iter()
        .filter_map(|corner| Some((*corner, *points.get(*corner)?)))
        .collect();
    if around.len() < 4 {
        return false;
    }
    let count = around.len() as f64;
    let center = around.iter().fold([0.0, 0.0], |sum, (_, point)| {
        [sum[0] + point[0] / count, sum[1] + point[1] / count]
    });
    let angle = |point: &[f64; 2]| (point[1] - center[1]).atan2(point[0] - center[0]);
    around.sort_by(|a, b| angle(&a.1).total_cmp(&angle(&b.1)));
    let stated: std::collections::BTreeSet<(usize, usize)> =
        part.iter().map(|(_, low, high)| (*low, *high)).collect();
    let next = around.iter().cycle().skip(1);
    let after = around.iter().cycle().skip(2);
    around.iter().zip(next).zip(after).all(|((a, b), c)| {
        let first = [b.1[0] - a.1[0], b.1[1] - a.1[1]];
        let second = [c.1[0] - b.1[0], c.1[1] - b.1[1]];
        let turn = first[0] * second[1] - first[1] * second[0];
        let scale = first[0].hypot(first[1]) * second[0].hypot(second[1]);
        turn > scale * 1e-9 && stated.contains(&(a.0.min(b.0), a.0.max(b.0)))
    })
}

/// The resolved frame of a placed sketch. A plane the design does not resolve stays
/// unresolved, and the mapper refuses it with its own reason.
fn placement(sketch: &Value) -> Value {
    let unresolved = json!({"kind": "unresolved"});
    let Some(plane) = sketch.get("plane").filter(|p| kind(p) == Some("placed")) else {
        return unresolved;
    };
    let Some(frame) = plane.get("resolved") else {
        return unresolved;
    };
    let axes = (
        frame.get("origin").and_then(vector),
        frame.get("x_axis").and_then(vector),
        frame.get("z_axis").and_then(vector),
    );
    let (Some(origin), Some(u_axis), Some(normal)) = axes else {
        return unresolved;
    };
    json!({"kind": "resolved", "frame": {
        "origin": xyz(origin), "normal": xyz(normal), "u_axis": xyz(u_axis),
    }})
}

/// What a defined entity's form is, for the reason it carries no row.
fn form_name(definition: &Value) -> &str {
    let form = payload(definition).get("form").unwrap_or(&Value::Null);
    match kind(form) {
        Some("native") => payload(form).as_str().unwrap_or("native"),
        Some(other) => other,
        None => "unstated",
    }
}

/// Whether an entity is defined by a form that states no solved curve. Such an entity (a
/// datum or saved entity of a native form, as the Creo decoder states them) carries no
/// geometry a later feature could read: it has no model row, and the mappers see only what
/// stays.
fn unsolved(entity: &Value) -> bool {
    let definition = entity.get("definition").unwrap_or(&Value::Null);
    kind(definition) == Some("defined")
        && payload(definition).get("solved").is_none_or(Value::is_null)
}

/// The entities of a sketch that carry no geometry, with the form that defines each.
pub(super) fn unsolved_entities<'a>(sketches: &Sketches<'a>, sketch: &str) -> Vec<String> {
    sketches
        .entities
        .get(sketch)
        .into_iter()
        .flatten()
        // A text is reported by what becomes of its letters.
        .filter(|entity| {
            unsolved(entity) && !blocks::is_instance(entity) && !letters::is_text(entity)
        })
        .filter_map(|entity| {
            let definition = entity.get("definition")?;
            Some(format!(
                "{} ({})",
                text(entity, "id")?,
                form_name(definition)
            ))
        })
        .collect()
}

fn entity_row(entity: &Value, sketch: &str) -> Result<Option<Value>, String> {
    let id = text(entity, "id").ok_or("a sketch entity has no id")?;
    let definition = entity.get("definition").unwrap_or(&Value::Null);
    let geometry = match kind(definition) {
        Some("free") => curve(payload(definition)),
        Some("defined") => {
            let body = payload(definition);
            let form = body.get("form").unwrap_or(&Value::Null);
            // A block instance puts more than a curve on the sketch.
            if kind(form) == Some("block_instance") {
                return Err(format!(
                    "a sketch entity is defined by a {}, which is not supported yet",
                    kind(form).unwrap_or("form")
                ));
            }
            // A text is no curve: `build` gives it its own row.
            if letters::is_text(entity) {
                return Ok(None);
            }
            // A defined entity without a solved curve carries no geometry.
            if unsolved(entity) {
                return Ok(None);
            }
            // The solved curve is already in the sketch's coordinates.
            curve(body.get("solved").unwrap_or(&Value::Null))
        }
        _ => {
            return Err("reading a sketch entity without a definition is not supported yet".into())
        }
    };
    let mut row = json!({
        "id": id,
        "sketch": sketch,
        "endpoint_refs": [],
        "geometry": geometry.map_err(|reason| format!("reading a sketch entity is not supported yet: {reason}"))?,
    });
    // The model row cannot leave construction unstated; a design that does not state it
    // states an ordinary entity.
    let construction = entity
        .get("construction")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if let Some(object) = row.as_object_mut() {
        object.insert("construction".to_owned(), json!(construction));
    }
    Ok(Some(row))
}

fn point(value: &Value) -> Result<Value, String> {
    let u = value.get("u").and_then(Value::as_f64);
    let v = value.get("v").and_then(Value::as_f64);
    match (u, v) {
        (Some(u), Some(v)) => Ok(json!({"u": u, "v": v})),
        _ => Err("a point is malformed".to_owned()),
    }
}

fn pair(value: Option<&Value>) -> Option<[f64; 2]> {
    let list = value?.as_array()?;
    let [a, b] = list.as_slice() else {
        return None;
    };
    Some([a.as_f64()?, b.as_f64()?])
}

fn field<'a>(value: &'a Value, key: &str) -> Result<&'a Value, String> {
    value
        .get(key)
        .ok_or_else(|| format!("a curve has no {key}"))
}

fn scalar(value: &Value, key: &str) -> Result<f64, String> {
    field(value, key)?
        .as_f64()
        .ok_or_else(|| format!("the curve's {key} is malformed"))
}

/// A source loop that names one carrier twice, as stated with its directions. `None` for a loop
/// that follows each carrier once.
fn retraced_loop(boundary: &Value) -> Option<Value> {
    let edges = boundary.as_array().filter(|edges| edges.len() <= 4096)?;
    let mut seen = std::collections::BTreeSet::new();
    let mut retraced = false;
    for edge in edges {
        retraced |= !seen.insert(text(edge, "entity")?);
    }
    retraced.then(|| {
        json!(edges
            .iter()
            .map(|edge| json!({"entity": edge.get("entity"),
                "reversed": edge.get("reversed").and_then(Value::as_bool).unwrap_or(false)}))
            .collect::<Vec<_>>())
    })
}

/// Whether a projected spline starts and ends at its end poles, up to rounding of its end knots.
fn clamped_ends(geometry: &Value) -> bool {
    let knots: Option<Vec<f64>> = geometry
        .pointer("/curve/knots")
        .and_then(Value::as_array)
        .and_then(|knots| knots.iter().map(Value::as_f64).collect());
    let order = geometry
        .pointer("/curve/degree")
        .and_then(Value::as_u64)
        .and_then(|degree| usize::try_from(degree).ok()?.checked_add(1));
    let (Some(knots), Some(order)) = (knots, order) else {
        return false;
    };
    let (Some(first), Some(last)) = (knots.first(), knots.last()) else {
        return false;
    };
    let near = 1e-9 * (last - first);
    knots.iter().take(order).all(|k| (k - first).abs() <= near)
        && knots
            .iter()
            .rev()
            .take(order)
            .all(|k| (k - last).abs() <= near)
}

/// Whether two loops name the same curves, in any order.
fn same_curves(a: &Value, b: &Value) -> bool {
    let names = |ring: &Value| {
        let mut names: Vec<String> = ring
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|edge| text(edge, "entity"))
            .map(str::to_owned)
            .collect();
        names.sort_unstable();
        names
    };
    names(a) == names(b)
}

/// Whether one projected curve closes on itself.
fn closed_carrier(geometry: &Value) -> bool {
    match kind(geometry) {
        Some("circle") => true,
        Some("nurbs") => {
            geometry.pointer("/curve/periodic").and_then(Value::as_bool) == Some(true)
                || (clamped_ends(geometry)
                    && geometry
                        .pointer("/curve/poles/points")
                        .and_then(Value::as_array)
                        .is_some_and(|poles| poles.len() > 2 && poles.first() == poles.last()))
        }
        _ => false,
    }
}

fn curve(curve: &Value) -> Result<Value, String> {
    let body = payload(curve);
    match kind(curve) {
        Some("point") => Ok(json!({"kind": "point", "position": point(body)?})),
        Some("line") => Ok(json!({
            "kind": "line",
            "start": point(field(body, "start")?)?,
            "end": point(field(body, "end")?)?,
        })),
        Some("infinite_line") => {
            let [u, v] = pair(body.get("direction")).ok_or("the line's direction is malformed")?;
            Ok(json!({
                "kind": "reference_line",
                "origin": point(field(body, "through")?)?,
                "direction": {"u": u, "v": v},
            }))
        }
        Some("circle") => Ok(json!({
            "kind": "circle",
            "center": point(field(body, "center")?)?,
            "radius": scalar(body, "radius")?,
        })),
        Some("arc") => Ok(json!({
            "kind": "arc",
            "center": point(field(body, "center")?)?,
            "radius": scalar(body, "radius")?,
            "start_angle": scalar(body, "start")?,
            "end_angle": scalar(body, "end")?,
        })),
        Some("ellipse") => {
            let [x, y] = pair(body.get("major")).ok_or("the ellipse's major axis is malformed")?;
            let [major, minor] =
                pair(body.get("radii")).ok_or("the ellipse's radii are malformed")?;
            let mut row = json!({
                "kind": "ellipse",
                "center": point(field(body, "center")?)?,
                "major_angle": y.atan2(x),
                "major_radius": major,
                "minor_radius": minor,
            });
            if let (Some(bounds), Some(object)) = (body.get("range"), row.as_object_mut()) {
                let [start, end] = pair(Some(bounds)).ok_or("the ellipse's range is malformed")?;
                object.insert("bounds".to_owned(), json!([start, end]));
            }
            Ok(row)
        }
        Some("parabola") => {
            let [x, y] = pair(body.get("axis")).ok_or("the parabola's axis is malformed")?;
            let [start, end] =
                pair(body.get("range")).ok_or("the parabola's range is malformed")?;
            Ok(
                json!({"kind":"parabola", "vertex":point(field(body,"vertex")?)?,
                "axis_angle":y.atan2(x), "focal_length":scalar(body,"focal")?,
                "bounds":[start,end]}),
            )
        }
        Some("hyperbola") => {
            let [x, y] = pair(body.get("major")).ok_or("the hyperbola's axis is malformed")?;
            let [major, minor] =
                pair(body.get("radii")).ok_or("the hyperbola's radii are malformed")?;
            let [start, end] =
                pair(body.get("range")).ok_or("the hyperbola's range is malformed")?;
            Ok(
                json!({"kind":"hyperbola", "center":point(field(body,"center")?)?,
                "major_angle":y.atan2(x), "major_radius":major, "minor_radius":minor,
                "bounds":[start,end]}),
            )
        }
        Some("nurbs") => {
            let curve: cadmpeg_ir::geometry::pcurve::PcurveNurbs =
                serde_json::from_value(body.clone())
                    .map_err(|e| format!("the spline is not completely readable: {e}"))?;
            let mut curve = serde_json::to_value(curve).map_err(|e| e.to_string())?;
            // A curve that can't be clamped stays as stated: the writer says what it can't use.
            if let Ok(Some(clamped)) = crate::spline::clamped(&curve) {
                curve = clamped;
            }
            Ok(json!({"kind":"nurbs","curve":curve}))
        }
        Some("spatial") => {
            let family = kind(body).unwrap_or("unstated");
            let carrier = if family == "bounded" {
                kind(body.pointer("/value/carrier").unwrap_or(&Value::Null)).unwrap_or("unstated")
            } else {
                family
            };
            Err(format!(
                "a spatial {carrier} curve in a planar sketch is not projected yet"
            ))
        }
        Some(other) => Err(format!("a {other} curve is not projected yet")),
        None => Err("a curve is malformed".to_owned()),
    }
}

impl Sketches<'_> {
    #[cfg(test)]
    fn resolve_region(&self, sketch: &str, region: &Value) -> Result<Value, String> {
        let mut regions = self.resolve_regions(sketch, region, false)?;
        regions.pop().ok_or_else(|| "no region".to_owned())
    }

    /// The regions a stated region means: one, unless its outer boundary is several loops side
    /// by side and the feature takes `several` regions.
    fn resolve_regions(
        &self,
        sketch: &str,
        region: &Value,
        several: bool,
    ) -> Result<Vec<Value>, String> {
        let mut cleaned = region.clone();
        self.clean_region(sketch, &mut cleaned)?;
        let region = &cleaned;
        let fragmented = region
            .get("outer")
            .into_iter()
            .chain(rows(region, "holes"))
            .flat_map(|r| r.as_array().into_iter().flatten())
            .any(|e| e.get("fragment").is_some());
        let entities = self
            .entities
            .get(sketch)
            .ok_or("the region sketch has no curves")?;
        // Whole boundaries carry their complete operands. Only fragment numbering
        // depends on intersections with the rest of the sketch arrangement.
        let selected: std::collections::BTreeSet<&str> = region
            .get("outer")
            .into_iter()
            .chain(rows(region, "holes"))
            .flat_map(|ring| ring.as_array().into_iter().flatten())
            .filter_map(|edge| text(edge, "entity"))
            .collect();
        let mut curves = BTreeMap::new();
        for entity in entities {
            if !fragmented && !text(entity, "id").is_some_and(|id| selected.contains(id)) {
                continue;
            }
            // Construction geometry does not partition a sketch's profile arrangement.
            if entity.get("construction").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            if blocks::is_instance(entity) {
                let (expanded, _) = blocks::expand(self, self.design, entity, sketch, 0)?;
                for row in expanded {
                    if row.get("construction").and_then(Value::as_bool) == Some(true) {
                        continue;
                    }
                    if let (Some(id), Some(g)) = (text(&row, "id"), row.get("geometry")) {
                        if kind(g) != Some("point") {
                            curves.insert(id.to_owned(), g.clone());
                        }
                    }
                }
                continue;
            }
            if let Some(row) = entity_row(entity, sketch)? {
                if let (Some(id), Some(g)) = (text(entity, "id"), row.get("geometry")) {
                    // A point has no parameter interval and cannot partition a region.
                    if text(g, "kind") == Some("point") {
                        continue;
                    }
                    curves.insert(id.to_owned(), g.clone());
                }
            }
        }
        if !region.is_object() {
            return Err("the region is not stated".into());
        }
        let labels = entities
            .iter()
            .enumerate()
            .filter_map(|(index, entity)| {
                Some((
                    text(entity, "id")?.to_owned(),
                    format!("curve {}", index + 1),
                ))
            })
            .collect();
        let resolve = |boundary: &Value, hole| {
            let resolved = if fragmented {
                fragments::region_loops(boundary, &curves, &labels, hole)
            } else if boundary
                .as_array()
                .is_some_and(|edges| edges.iter().any(|edge| edge.get("interval").is_some()))
            {
                Ok((Loops::One(boundary.clone()), false))
            } else {
                fragments::whole_loops(boundary, &curves, hole).map(|loops| (loops, false))
            };
            resolved.map_err(|reason| {
                format!(
                    "Sketch \"{}\": {reason}",
                    self.name(sketch).unwrap_or("Unnamed sketch")
                )
            })
        };
        // A hole that touches the outline from inside is part of the stated outer boundary, and
        // holes that touch each other are one stated hole. Neither leaves a doubt about the rest.
        let (outer, touched) = resolve(region.get("outer").unwrap_or(&Value::Null), false)?;
        let stated: Vec<Value> = rows(region, "holes")
            .map(|hole| match resolve(hole, true)? {
                (Loops::One(ring), _) => Ok(vec![ring]),
                (Loops::Several(rings), true) => Ok(rings),
                _ => Err(
                    "one of its stated holes is several separate closed loops; this is not supported yet"
                        .to_owned(),
                ),
            })
            .collect::<Result<Vec<_>, String>>()?
            .into_iter()
            .flatten()
            .collect();
        if !stated.is_empty() && !touched && !matches!(outer, Loops::One(_)) {
            return Err("its outer boundary is several separate closed loops and it also states holes; this is not supported yet".into());
        }
        let with = |outer: Value, holes: Vec<Value>| {
            let mut result = region.clone();
            if let Some(fields) = result.as_object_mut() {
                fields.insert("outer".into(), outer);
                fields.insert("holes".into(), json!(holes));
            }
            result
        };
        Ok(match outer {
            Loops::One(ring) => vec![with(ring, stated)],
            Loops::Holed { outer, mut holes } => {
                holes.extend(stated);
                vec![with(outer, holes)]
            }
            Loops::Regions(regions) if several => {
                regions.into_iter().map(|(outer, holes)| with(outer, holes)).collect()
            }
            Loops::Regions(_) => {
                return Err("its boundary has several outlines with holes, but this feature takes one region; this is not supported yet".into());
            }
            Loops::Several(rings) if several => {
                rings.into_iter().map(|ring| with(ring, vec![])).collect()
            }
            Loops::Several(rings) => {
                return Err(format!(
                    "its boundary is {} separate closed loops side by side, but this feature takes one region; this is not supported yet",
                    rings.len()
                ))
            }
        })
    }

    // A retraced straight cut inside a convex outline changes the arrangement,
    // but not the selected material. Match that outline to the original loop so
    // the history writer still splits it at the retained interior cuts.
    fn retraced_outline(&self, sketch: &str, ring: &Value) -> Option<Value> {
        let edges = ring.as_array().filter(|edges| edges.len() <= 128)?;
        let mut counts = BTreeMap::new();
        for edge in edges {
            *counts.entry(text(edge, "entity")?).or_insert(0usize) += 1;
        }
        if !counts.values().any(|count| *count == 2) || counts.values().any(|count| *count > 2) {
            return None;
        }
        let outline = json!(edges
            .iter()
            .filter(|edge| text(edge, "entity").and_then(|id| counts.get(id)) == Some(&1))
            .collect::<Vec<_>>());
        let outline = self.whole_boundary(sketch, &outline, false)?;
        let point = |v: &Value| Some((v.get("u")?.as_f64()?, v.get("v")?.as_f64()?));
        let line = |id: &str| {
            let row = entity_row(self.entity(id)?, sketch).ok()??;
            let g = row.get("geometry")?;
            (kind(g) == Some("line")).then_some((point(g.get("start")?)?, point(g.get("end")?)?))
        };
        let segments = outline
            .as_array()?
            .iter()
            .map(|edge| {
                let (a, b) = line(text(edge, "entity")?)?;
                Some(
                    if edge.get("reversed").and_then(Value::as_bool) == Some(true) {
                        (b, a)
                    } else {
                        (a, b)
                    },
                )
            })
            .collect::<Option<Vec<_>>>()?;
        if segments.len() < 3 {
            return None;
        }
        let cross = |a: (f64, f64), b: (f64, f64), p: (f64, f64)| {
            (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
        };
        let area: f64 = segments.iter().map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum();
        if !area.is_finite() || area == 0.0 {
            return None;
        }
        let inside = |p| {
            segments.iter().all(|(a, b)| {
                let side = cross(*a, *b, p);
                side.is_finite() && side * area.signum() >= 0.0
            })
        };
        if !segments.iter().all(|(a, _)| inside(*a)) {
            return None;
        }
        for (id, count) in counts {
            if count == 2 {
                let (a, b) = line(id)?;
                if !inside(a) || !inside(b) {
                    return None;
                }
            }
        }
        Some(outline)
    }

    // Design boundaries name carriers; traversal is recovered from connected
    // geometry rather than an unsupported direction field on the design record.
    fn whole_boundary(&self, sketch: &str, ring: &Value, hole: bool) -> Option<Value> {
        let edges = ring.as_array()?;
        if edges.is_empty() || edges.len() > 4096 {
            return None;
        }
        let requested: std::collections::BTreeSet<&str> = edges
            .iter()
            .filter_map(|edge| text(edge, "entity"))
            .collect();
        let mut curves = BTreeMap::new();
        for id in requested {
            let entity = self.entity_by_id.get(id).copied().flatten()?;
            let stated = text(entity, "sketch")?;
            if self.resolve(stated).unwrap_or(stated) != sketch {
                return None;
            }
            let row = entity_row(entity, sketch).ok()??;
            let id = text(&row, "id")?;
            let geometry = row.get("geometry")?;
            if kind(geometry) != Some("point") {
                curves.insert(id.to_owned(), geometry.clone());
            }
        }
        // A closed spline is its own loop; the fragment reader only orders analytic curves.
        if let ([_], Some((id, geometry))) = (edges.as_slice(), curves.first_key_value()) {
            if kind(geometry) == Some("nurbs") && closed_carrier(geometry) {
                return Some(json!([{"entity":id,"reversed":hole}]));
            }
        }
        let ordered = fragments::whole_ring(ring, &curves, hole).ok()?;
        let edges = ordered.as_array()?;
        Some(json!(edges
            .iter()
            .map(|edge| json!({
                "entity":edge.get("entity"),
                "reversed":if hole && edges.len() == 1 { true } else {
                    edge.get("reversed").and_then(Value::as_bool).unwrap_or(false)
                }
            }))
            .collect::<Vec<_>>()))
    }

    fn boundaries(&self, sketch: &str) -> Vec<Value> {
        let mut boundaries = Vec::new();
        // Source loop positions are identities, including loops no consumer uses.
        // Keep unread entries in place rather than renumbering later selections.
        if let Some(source) = self.sketches.get(sketch) {
            for entry in rows(source, "loops").take(4096) {
                let boundary = (kind(entry) == Some("boundary"))
                    .then(|| {
                        // A loop that follows a carrier twice retraces it; chaining the
                        // carriers once would drop the retrace the loop is split by.
                        retraced_loop(payload(entry))
                            .or_else(|| self.whole_boundary(sketch, payload(entry), false))
                    })
                    .flatten()
                    .unwrap_or_else(|| json!([]));
                boundaries.push(boundary);
            }
        }
        // The table lists every loop; the consumer decides whether it takes several regions.
        let mut stated = Vec::new();
        for region in self.regions.get(sketch).into_iter().flatten() {
            stated.extend(
                self.resolve_regions(sketch, region, true)
                    .unwrap_or_default(),
            );
        }
        for region in &stated {
            for (index, ring) in region
                .get("outer")
                .into_iter()
                .chain(
                    region
                        .get("holes")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten(),
                )
                .enumerate()
            {
                // A trimmed ring is a boundary of an arrangement region, not a
                // loop of whole carrier curves. Keep it on the consumer only.
                if ring.as_array().is_some_and(|edges| {
                    edges.iter().any(|edge| {
                        edge.get("interval").is_some() || edge.get("fragment").is_some()
                    })
                }) {
                    continue;
                }
                let Some(boundary) = self.whole_boundary(sketch, ring, index > 0) else {
                    continue;
                };
                if !boundaries.contains(&boundary) {
                    boundaries.push(boundary);
                }
            }
        }
        if let Some(Ok(profile)) = self.text_profile(sketch) {
            for (ring, hole) in &profile.rings {
                if boundaries.iter().any(|stated| same_curves(stated, ring)) {
                    continue;
                }
                boundaries.extend(self.whole_boundary(sketch, ring, *hole));
            }
            return boundaries;
        }
        if boundaries.is_empty() {
            if let Some(loops) = self.letter_loops(sketch) {
                return loops;
            }
            let boundary = self.solid_boundary(sketch);
            let helpers_removed = self.without_helpers(sketch, &boundary);
            let Ok(filtered) = self.curve_boundary(sketch, &helpers_removed) else {
                return boundaries;
            };
            // Only a sketch that lost points or helpers here states its loops this way. For any
            // other sketch without a stated profile, the writer infers one and checks the body.
            if filtered.as_array().map(Vec::len) != boundary.as_array().map(Vec::len) {
                let rings = match self.prove_curve_boundary(sketch, &filtered) {
                    Ok(Loops::One(_)) => vec![(filtered, false)],
                    Ok(Loops::Holed { outer, holes }) => std::iter::once((outer, false))
                        .chain(holes.into_iter().map(|hole| (hole, true)))
                        .collect(),
                    Ok(Loops::Regions(regions)) => regions
                        .into_iter()
                        .flat_map(|(outer, holes)| {
                            std::iter::once((outer, false))
                                .chain(holes.into_iter().map(|hole| (hole, true)))
                        })
                        .collect(),
                    Ok(Loops::Several(rings)) => {
                        rings.into_iter().map(|ring| (ring, false)).collect()
                    }
                    Err(_) => vec![],
                };
                boundaries.extend(
                    rings
                        .iter()
                        .filter_map(|(ring, hole)| self.whole_boundary(sketch, ring, *hole)),
                );
                return boundaries;
            }
        }
        // A closed curve supplies its own whole boundary even when no consumer
        // has a resolved region. The writer still proves nesting and uniqueness
        // before interpreting a native selection as an even-odd region.
        if boundaries.is_empty() {
            let entities = self.entities.get(sketch).map_or(&[][..], Vec::as_slice);
            if entities.len() > 2048 {
                return boundaries;
            }
            for entity in entities {
                if entity.get("construction").and_then(Value::as_bool) == Some(true) {
                    continue;
                }
                if entity_row(entity, sketch)
                    .ok()
                    .flatten()
                    .is_some_and(|row| row.get("geometry").is_some_and(closed_carrier))
                {
                    boundaries.push(json!([{"entity":entity.get("id"),"reversed":false}]));
                } else {
                    return Vec::new();
                }
            }
        }
        boundaries
    }

    /// Whether a selected profile is proved to be one face: one stated region or loop, or
    /// lines, arcs, circles and ellipses that close into one outline, with any holes in it.
    pub(super) fn one_face(&self, selected: &Value) -> bool {
        let value = payload(selected);
        let count = |key: &str| value.get(key).and_then(Value::as_array).map(Vec::len);
        let (sketch, boundary) = match kind(selected) {
            Some("sketch_profiles") => return count("profiles") == Some(1),
            Some("sketch_regions") => return count("regions") == Some(1),
            Some("sketch") => {
                let Some(sketch) = value.as_str() else {
                    return false;
                };
                let boundary = self.solid_boundary(sketch);
                (sketch, self.without_helpers(sketch, &boundary))
            }
            Some("sketch_entities") => {
                let Some(sketch) = text(value, "sketch") else {
                    return false;
                };
                let entities: Vec<Value> = rows(value, "entities")
                    .map(|entity| json!({"entity": entity}))
                    .collect();
                (sketch, json!(entities))
            }
            _ => return false,
        };
        // Other curve families pass the loop proof unread, so they prove nothing here.
        let readable = boundary.as_array().is_some_and(|edges| {
            !edges.is_empty()
                && edges.len() <= 4096
                && edges.iter().all(|edge| {
                    text(edge, "entity")
                        .and_then(|id| self.entity(id))
                        .and_then(|entity| entity_row(entity, sketch).ok().flatten())
                        .is_some_and(|row| {
                            matches!(
                                row.pointer("/geometry/kind").and_then(Value::as_str),
                                Some("line" | "arc" | "circle" | "ellipse")
                            )
                        })
                })
        });
        readable
            && matches!(
                self.prove_curve_boundary(sketch, &boundary),
                Ok(Loops::One(_) | Loops::Holed { .. })
            )
    }

    /// A coil currently consumes a whole sketch, so a narrower operand must prove
    /// exactly the same loops. Never broaden a trimmed or partial selection.
    pub(super) fn require_complete_profile(
        &self,
        selected: &Value,
        sketch: &str,
    ) -> Result<(), String> {
        let boundaries = self.boundaries(sketch);
        let failure = "the pick does not identify exactly all loops of one mapped sketch";
        if boundaries.is_empty() {
            return Err(failure.into());
        }
        let mut indices = Vec::new();
        match kind(selected) {
            Some("sketch_profiles") => {
                for index in rows(payload(selected), "profiles") {
                    indices.push(index.as_u64().ok_or(failure)?);
                }
            }
            Some("sketch_regions") => {
                for region in rows(payload(selected), "regions") {
                    if kind(region) != Some("loops") {
                        return Err(failure.into());
                    }
                    indices.push(region.get("outer").and_then(Value::as_u64).ok_or(failure)?);
                    for hole in rows(region, "holes") {
                        indices.push(hole.as_u64().ok_or(failure)?);
                    }
                }
            }
            Some("sketch_entities") => {
                let entities: Vec<_> = rows(payload(selected), "entities").collect();
                if let (Some(entity), Some(boundary)) = (entities.first(), boundaries.first()) {
                    if entities.len() == 1
                        && boundaries.len() == 1
                        && boundary.as_array().is_some_and(|edges| edges.len() == 1)
                        && boundary.pointer("/0/entity") == Some(*entity)
                    {
                        return self.require_no_other_curve(sketch, &boundaries);
                    }
                }
                return Err(failure.into());
            }
            _ => return Err(failure.into()),
        }
        indices.sort_unstable();
        if indices.len() != boundaries.len()
            || indices.iter().copied().ne(0..boundaries.len() as u64)
        {
            return Err(failure.into());
        }
        self.require_no_other_curve(sketch, &boundaries)
    }

    /// The loop table can list only what a feature picked, so a coil also proves that the
    /// sketch has no curve outside it. A second copy of a picked line or circle adds nothing.
    fn require_no_other_curve(&self, sketch: &str, boundaries: &[Value]) -> Result<(), String> {
        let used: std::collections::BTreeSet<&str> = boundaries
            .iter()
            .flat_map(|ring| ring.as_array().into_iter().flatten())
            .filter_map(|edge| text(edge, "entity"))
            .collect();
        let entities = self.entities.get(sketch).map_or(&[][..], Vec::as_slice);
        if entities.len() > 2048 {
            return Err("its sketch exceeds the supported size".into());
        }
        let geometry = |entity: &Value| {
            entity_row(entity, sketch)
                .ok()
                .flatten()
                .and_then(|row| row.get("geometry").cloned())
        };
        let picked: Vec<Value> = entities
            .iter()
            .filter(|entity| text(entity, "id").is_some_and(|id| used.contains(id)))
            .filter_map(|entity| geometry(entity))
            .collect();
        let bounding = self.without_helpers(sketch, &self.solid_boundary(sketch));
        let bounding: std::collections::BTreeSet<&str> = bounding
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|edge| text(edge, "entity"))
            .collect();
        let outside: Vec<String> = entities
            .iter()
            .enumerate()
            .filter_map(|(index, entity)| {
                let id = text(entity, "id")?;
                if used.contains(id) || !bounding.contains(id) {
                    return None;
                }
                let curve = geometry(entity);
                let name = curve.as_ref().and_then(kind).unwrap_or("curve");
                let spare = name == "point"
                    || curve
                        .as_ref()
                        .is_some_and(|curve| picked.iter().any(|other| same_curve(curve, other)));
                (!spare).then(|| format!("{name} {}", index.saturating_add(1)))
            })
            .take(8)
            .collect();
        if outside.is_empty() {
            return Ok(());
        }
        Err(format!(
            "a coil takes the whole sketch, and this one also has {} outside the picked profile",
            outside.join(", ")
        ))
    }

    /// The sketch operands a selection names, for a feature that takes one region for each
    /// region it states.
    pub(super) fn selected(&self, selection: &Value, sketch: &str) -> Value {
        self.selected_regions(selection, sketch, false)
    }

    /// [`Self::selected`], where `several` says that the feature takes a stated region that
    /// turns out to be several regions side by side.
    pub(super) fn selected_regions(&self, selection: &Value, sketch: &str, several: bool) -> Value {
        let expanded;
        let selection = if selection
            .pointer("/picks/value")
            .and_then(Value::as_array)
            .is_some_and(|picks| {
                picks.iter().any(|p| {
                    p.pointer("/target/kind").and_then(Value::as_str) == Some("sketch_loop_region")
                })
            }) {
            match self.profile_selection(selection, sketch) {
                Ok(value) => {
                    expanded = value;
                    &expanded
                }
                Err(reason) => {
                    return json!({"kind":"sketch_regions","value":{"sketch":sketch,
                    "regions":[{"kind":"unresolved","reason":reason}]}})
                }
            }
        } else {
            selection
        };
        let native: Vec<&str> = selection
            .pointer("/picks/value")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(super::json::native_pick_text)
            .collect();
        if !native.is_empty() {
            if let Some(reason) = self.unwritten_letters(sketch) {
                return json!({"kind":"sketch_regions","value":{"sketch":sketch,
                    "regions":[{"kind":"unresolved","reason":reason}]}});
            }
            return json!({"kind":"sketch_selection","value":{"sketch":sketch,"selections":native}});
        }
        let entities: Vec<&str> = selection
            .pointer("/picks/value")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|pick| {
                let target = pick.get("target")?;
                if kind(target) != Some("sketch_entity") {
                    return None;
                }
                text(self.entity(payload(target).as_str()?)?, "id")
            })
            .collect();
        if !entities.is_empty() {
            return json!({"kind":"sketch_entities","value":{"sketch":sketch,"entities":entities}});
        }
        // One stated region can be many, so the sketch's table is read once for all of them.
        let table = std::cell::OnceCell::new();
        let regions: Vec<Value> = selection
            .pointer("/picks/value")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|pick| pick.pointer("/target/value/region"))
            .enumerate()
            .flat_map(|(region_index, region)| {
                match self.resolve_regions(sketch, region, several) {
                    Ok(regions) => regions.iter().map(|region| self.region_row(sketch, region_index, region, &table)).collect(),
                    Err(reason) => {
                        if std::env::var_os("DUTCHMAN_REGION_COUNTS").is_some() {
                            let curve_kind = ["point", "reference_line", "ellipse", "elliptical_arc", "nurbs"]
                                .into_iter().find(|kind| reason.contains(&format!("intersections with {kind} "))).unwrap_or("other");
                            let check = if reason.contains("the source divides this curve") { "cut_count" }
                                else if reason.contains("not uniquely closed") && !reason.contains("unmatched ends=0 ") { "open_chain" }
                                else if reason.contains("not uniquely closed") { "ambiguous_chain" }
                                else if reason.contains("separate closed loops") { "separate_loops" }
                                else if reason.contains("intersections with") { "curve_kind" }
                                else if reason.contains("coincident") { "coincident_carriers" }
                                else { "missing_or_unsupported_data" };
                            let edges: Vec<_> = region.get("outer").into_iter().chain(rows(region, "holes"))
                                .flat_map(|r| r.as_array().into_iter().flatten()).collect();
                            eprintln!("REGION_COUNTS region={} rejected={} curve_kind={} edges={} fragments={}", region_index, check, curve_kind, edges.len(),
                                edges.iter().filter(|e| e.get("fragment").is_some()).count());
                        }
                        vec![json!({"kind":"unresolved", "reason":reason})]
                    }
                }
            })
            .collect();
        if regions.is_empty() {
            json!({"kind": "sketch", "value": sketch})
        } else {
            json!({"kind": "sketch_regions", "value": {"sketch": sketch, "regions": regions}})
        }
    }

    /// How many loops the sketch's profile list holds.
    #[cfg(test)]
    pub(super) fn listed_loops(&self, sketch: &str) -> usize {
        self.boundaries(sketch).len()
    }

    fn loop_table(&self, sketch: &str) -> LoopTable {
        self.boundaries(sketch)
            .into_iter()
            .map(|stated| {
                let outer = self
                    .whole_boundary(sketch, &stated, false)
                    .or_else(|| self.retraced_outline(sketch, &stated));
                let inner = self.whole_boundary(sketch, &stated, true);
                (stated, outer, inner)
            })
            .collect()
    }

    /// The row of one resolved region: its loops in the sketch's table, or its own trimmed
    /// boundaries.
    fn region_row(
        &self,
        sketch: &str,
        region_index: usize,
        region: &Value,
        table: &std::cell::OnceCell<LoopTable>,
    ) -> Value {
        if std::env::var_os("DUTCHMAN_REGION_COUNTS").is_some() {
            let edges: Vec<_> = region
                .get("outer")
                .into_iter()
                .chain(
                    region
                        .get("holes")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten(),
                )
                .filter_map(Value::as_array)
                .flatten()
                .collect();
            eprintln!(
                "REGION_COUNTS region={} design_edges={} fragments={} intervals={} directions={}",
                region_index,
                edges.len(),
                edges.iter().filter(|e| e.get("fragment").is_some()).count(),
                edges.iter().filter(|e| e.get("interval").is_some()).count(),
                edges.iter().filter(|e| e.get("reversed").is_some()).count()
            );
        }
        // Keep each consumer's boundaries local to its selection. A different
        // consumer may select a trimmed portion of the same sketch.
        let ring = |boundary: &Value| {
            json!(boundary
                .as_array()
                .into_iter()
                .flatten()
                .map(|edge| {
                    let mut row = json!({"entity": edge.get("entity"),
                    "reversed": edge.get("reversed").and_then(Value::as_bool).unwrap_or(false)});
                    if let Some(range) = edge.get("interval") {
                        if let Some(fields) = row.as_object_mut() {
                            fields.insert("parameter_range".into(), range.clone());
                        }
                    }
                    row
                })
                .collect::<Vec<_>>())
        };
        let whole = region
            .get("outer")
            .into_iter()
            .chain(
                region
                    .get("holes")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten(),
            )
            .flat_map(|ring| ring.as_array().into_iter().flatten())
            .all(|edge| edge.get("interval").is_none());
        if whole {
            let table = table.get_or_init(|| self.loop_table(sketch));
            let index = |ring: &Value, hole: bool| {
                let value = self.whole_boundary(sketch, ring, hole)?;
                table.iter().position(|(stated, outer, inner)| {
                    *stated == value || (if hole { inner } else { outer }).as_ref() == Some(&value)
                })
            };
            return json!({"kind":"loops", "outer":region.get("outer").and_then(|ring| index(ring, false)),
                "holes":region.get("holes").and_then(Value::as_array).into_iter().flatten()
                    .map(|ring| index(ring, true)).collect::<Vec<_>>()});
        }
        let outer = ring(region.get("outer").unwrap_or(&Value::Null));
        let holes: Vec<Value> = region
            .get("holes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(ring)
            .collect();
        json!({"kind":"trimmed", "outer_boundary":outer, "hole_boundaries":holes})
    }
}

/// The sketches that a feature names whole, directly or by the sketch's own feature.
fn taken_whole<'a>(design: &'a Value, sketch_ids: &Ids<'a>) -> std::collections::BTreeSet<&'a str> {
    let owners: BTreeMap<&str, &str> = rows(design, "sketches")
        .filter_map(|sketch| Some((text(sketch, "owner")?, text(sketch, "id")?)))
        .collect();
    let mut whole = std::collections::BTreeSet::new();
    let mut pending: Vec<&Value> = rows(design, "features")
        .filter_map(|feature| feature.get("definition"))
        .collect();
    while let Some(value) = pending.pop() {
        match value {
            Value::Array(values) => pending.extend(values),
            Value::Object(fields) => {
                // A pick's anchor names a history state, not geometry it takes.
                pending.extend(
                    fields
                        .iter()
                        .filter(|(key, _)| key.as_str() != "at")
                        .map(|(_, value)| value),
                );
                let Some(id) = text(value, "value") else {
                    continue;
                };
                let sketch = match kind(value) {
                    Some("sketch") => Some(id),
                    Some("feature" | "feature_result") => owners.get(id).copied(),
                    _ => None,
                };
                if let Some(sketch) = sketch {
                    whole.insert(sketch_ids.find(sketch, true).unwrap_or(sketch));
                }
            }
            _ => {}
        }
    }
    whole
}

/// Whether two lines or two circles are the same curve. Other curve families must match as
/// stated.
fn same_curve(a: &Value, b: &Value) -> bool {
    let number = |v: &Value, path: &str| v.pointer(path).and_then(Value::as_f64);
    let near = |x: &str, y: &str| {
        number(a, x)
            .zip(number(b, y))
            .is_some_and(|(p, q)| (p - q).abs() <= 1e-9)
    };
    let at = |x: &str, y: &str| {
        near(&format!("/{x}/u"), &format!("/{y}/u")) && near(&format!("/{x}/v"), &format!("/{y}/v"))
    };
    if kind(a) != kind(b) {
        return false;
    }
    match kind(a) {
        Some("line") => {
            (at("start", "start") && at("end", "end")) || (at("start", "end") && at("end", "start"))
        }
        Some("circle") => at("center", "center") && near("/radius", "/radius"),
        _ => a == b,
    }
}

/// Profile consumers keep the mapper's profile indices for whole, hole-free loops.
/// Shared selection projection retains regions, including holes and trimmed boundaries.
pub(super) fn whole_loops_as_profiles(selected: Value) -> Value {
    let Some(sketch) = selected.pointer("/value/sketch").cloned() else {
        return selected;
    };
    let profiles = selected
        .pointer("/value/regions")
        .and_then(Value::as_array)
        .filter(|regions| !regions.is_empty())
        .and_then(|regions| {
            regions
                .iter()
                .map(|region| {
                    (kind(region) == Some("loops")
                        && region
                            .get("holes")
                            .and_then(Value::as_array)
                            .is_some_and(Vec::is_empty))
                    .then(|| region.get("outer").and_then(Value::as_u64))
                    .flatten()
                })
                .collect::<Option<Vec<_>>>()
        });
    match profiles {
        Some(profiles)
            if selected.get("kind").and_then(Value::as_str) == Some("sketch_regions") =>
        {
            json!({"kind": "sketch_profiles", "value": {"sketch": sketch, "profiles": profiles}})
        }
        _ => selected,
    }
}

/// Relations whose operands have a direct counterpart in the mapper's planar rows.
pub(super) fn constraints(design: &Value, sketches: &[Value]) -> Vec<Value> {
    let mut result = constraints_base(design, sketches);
    let index = Sketches::new(design);
    for sketch in sketches {
        let Some(id) = text(sketch, "id") else {
            continue;
        };
        for entity in index
            .entities
            .get(id)
            .into_iter()
            .flatten()
            .filter(|e| blocks::is_instance(e))
        {
            if let Ok((_, constraints)) = blocks::expand(&index, design, entity, id, 0) {
                result.extend(constraints);
            }
        }
    }
    result
}

/// The parameter `quantity` binds, when it is stated once and its cached value is usable.
fn bound<'a>(design: &Value, quantity: &'a Value) -> Option<&'a str> {
    let id = payload(quantity).as_str()?;
    let mut matches = rows(design, "parameters").filter(|p| text(p, "id") == Some(id));
    let parameter = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    // A binding does not require a cached number. The writer can use the solved geometry
    // while retaining the source expression's identity.
    parameter
        .get("value")
        .is_none_or(|value| {
            kind(value) == Some("number") && payload(value).as_f64().is_some_and(f64::is_finite)
        })
        .then_some(id)
}

fn constraints_base(design: &Value, sketches: &[Value]) -> Vec<Value> {
    let roles = loci::Roles::new(design);
    let mut projected_rows: Vec<Value> = rows(design, "sketch_constraints").filter_map(|row| {
        let sketch = text(row, "sketch")?;
        if !sketches.iter().any(|s| text(s, "id") == Some(sketch)) { return None; }
        let relation = row.get("relation")?;
        let v = payload(relation);
        let entity = |key: &str| v.get(key).and_then(|o| payload(o).as_str());
        let parameter = || {
            bound(design, v.get("value").filter(|quantity| kind(quantity) == Some("parameter"))?)
        };
        let locus = |key: &str| {
            let operand = v.get(key)?;
            if kind(operand) != Some("entity") { return None; }
            roles.locus(sketch, payload(operand).as_str()?)
        };
        let dimension_locus = |key: &str| {
            let operand = v.get(key)?;
            if kind(operand) == Some("frame") && payload(operand).as_str() == Some("origin") {
                Some(json!({"kind":"origin"}))
            } else {
                locus(key)
            }
        };
        let is_line = |id: &str| {
            let curve = roles.entity(sketch, id).and_then(|entity| {
                match entity.pointer("/definition/kind").and_then(Value::as_str) {
                    Some("free") => entity.pointer("/definition/value"),
                    Some("defined") => entity.pointer("/definition/value/solved"),
                    _ => None,
                }
            });
            curve.and_then(kind) == Some("line")
        };
        let stated = || -> Option<Value> { Some(match kind(relation)? {
            // A mirror about a default plane names model geometry the writer can still state.
            "symmetric" if mirror_axis(v).is_some()
                && ["a", "b"].iter().all(|key| v.get(*key).and_then(kind) == Some("entity")) =>
                json!({"kind":"symmetric", "first":locus("a")?, "second":locus("b")?,
                    "axis":mirror_axis(v)?}),
            _ if outside_operand(v).is_some() => {
                let relation = match text(v, "kind").filter(|_| kind(relation) == Some("native")) {
                    Some(native) => native,
                    None => kind(relation)?,
                };
                json!({"kind":"native",
                    "native_kind": format!("{relation} to {}", outside_operand(v)?),
                    "entities":[], "operands":[], "native_properties":{}, "outside":true})
            }
            "length" | "distance" | "radial" | "angle" if parameter().is_none() =>
                json!({"kind":"native", "native_kind":"dimension with unresolved parameter",
                    "entities":[], "operands":[], "native_properties":{}}),
            "coincident" if v.get("contact").is_none_or(Value::is_null)
                && (locus("a").is_some() || locus("b").is_some())
                && ((v.pointer("/a/kind").and_then(Value::as_str) == Some("frame")
                    && v.pointer("/a/value").and_then(Value::as_str) == Some("origin"))
                    || (v.pointer("/b/kind").and_then(Value::as_str) == Some("frame")
                        && v.pointer("/b/value").and_then(Value::as_str) == Some("origin"))) => {
                let point = locus("a").or_else(|| locus("b"))?;
                json!({"kind":"point_coordinate_values", "point":point,
                    "values":[0.0,0.0]})
            }
            "coincident" if locus("a").is_some() && locus("b").is_some()
                && v.get("contact").is_none_or(Value::is_null) =>
                json!({"kind":"coincident_loci", "loci":[locus("a")?, locus("b")?]}),
            // Two points at one height or one above the other.
            k @ ("horizontal" | "vertical") if v.get("b").is_some_and(|b| !b.is_null()) => {
                let point = |key: &str| -> Option<Value> {
                    let operand = v.get(key)?;
                    match kind(operand)? {
                        "frame" if is_origin(operand) => Some(json!({"kind":"origin"})),
                        "entity" => locus(key),
                        role @ ("start" | "end" | "center") => {
                            Some(json!({"kind": role, "value": payload(operand)}))
                        }
                        _ => None,
                    }
                };
                json!({"kind":"same_coordinate","relation":{
                    "axis": if k == "vertical" { "u" } else { "v" },
                    "first": point("a")?, "second": point("b")?}})
            }
            k @ ("horizontal" | "vertical") => json!({"kind": k, "entity": entity("a")?}),
            "tangent" if v.get("contact").is_some() => {
                match roles.contact(sketch, v) {
                    Some((first,second)) => json!({"kind":"tangent_loci","first":first,"second":second}),
                    None => json!({"kind":"native","native_kind":"tangent with unresolved contact",
                        "entities":[],"operands":[],"native_properties":{}}),
                }
            }
            // A circle concentric with the origin has its center on SolidCraft's origin point.
            "concentric" if v.get("a").is_some_and(is_origin) || v.get("b").is_some_and(is_origin) => {
                let curve = entity(if v.get("a").is_some_and(is_origin) { "b" } else { "a" })?;
                json!({"kind":"point_coordinate_values",
                    "point":{"kind":"center","value":curve}, "values":[0.0,0.0]})
            }
            "offset" => {
                let distance = v.get("distance")?;
                let parameter = match kind(distance)? {
                    "parameter" | "negated" => match bound(design, distance) {
                        Some(id) => Value::from(id),
                        None => return Some(json!({"kind":"native",
                            "native_kind":"dimension with unresolved parameter",
                            "entities":[], "operands":[], "native_properties":{}})),
                    },
                    // A plain number stays stated, so the writer can hold the pairs to it.
                    _ => {
                        let stated = super::json::number(distance).ok()?;
                        return Some(json!({"kind":"offset", "pairs":v.get("pairs")?,
                            "parameter":null, "distance":stated}));
                    }
                };
                json!({"kind":"offset", "pairs":v.get("pairs")?, "parameter":parameter})
            }
            "pattern" => pattern(v).unwrap_or_else(|| {
                let layout = v.get("layout").and_then(kind).unwrap_or("unstated");
                json!({"kind":"native", "native_kind":format!("{layout} sketch pattern"),
                    "entities":[], "operands":[], "native_properties":{}})
            }),
            k @ ("parallel" | "perpendicular" | "concentric" | "collinear" | "tangent" | "curvature") =>
                json!({"kind": k, "first": entity("a")?, "second": entity("b")?}),
            "midpoint" if entity("of").is_some() => {
                let point = v.get("point").and_then(Value::as_str)?;
                json!({"kind": "midpoint", "point": roles.locus(sketch, point)?, "entity": entity("of")?})
            }
            "fixed" => json!({"kind": "fixed", "entity": entity("of")?}),
            "equal" => {
                let members = v.get("members")?.as_array()?;
                let [a, b] = members.as_slice() else { return None };
                json!({"kind": "equal", "first": payload(a), "second": payload(b)})
            }
            "distance" if v.get("doubled").and_then(Value::as_bool) != Some(true) => {
                let first = dimension_locus("a")?;
                let second = dimension_locus("b")?;
                // Onshape's LENGTH reads as the distance between a line's ends. Keep it as the
                // line's length; an arc's ends are its chord, not its length.
                if sketch.starts_with("onshape:")
                    && v.get("along").is_none_or(Value::is_null)
                    && payload(&first).as_str().is_some_and(is_line)
                    && first.get("value") == second.get("value")
                    && matches!((kind(&first), kind(&second)),
                        (Some("start"), Some("end")) | (Some("end"), Some("start")))
                {
                    json!({"kind":"distance", "entities":[payload(&first)], "parameter":parameter()?})
                } else {
                let axis = match v.get("along").and_then(kind) {
                    None | Some("aligned") => "distance_loci",
                    Some("horizontal") => "horizontal_distance",
                    Some("vertical") => "vertical_distance",
                    _ => return None,
                };
                json!({"kind":axis, "first":first, "second":second,
                    "parameter":parameter()?})
                }
            }
            // A doubled distance is Inventor's dimension to an axis line: its parameter is twice
            // the distance between a point and the axis, or between two parallel lines. The
            // writer keeps it only when the solved sketch shows exactly half the value.
            "distance"
                if v.get("along").and_then(kind).is_none_or(|along| along == "aligned") =>
            {
                let operand = |key: &str| {
                    let operand = v.get(key)?;
                    (kind(operand) == Some("entity")).then(|| payload(operand).as_str()).flatten()
                };
                match (operand("a"), operand("b"), parameter()) {
                    (Some(a), Some(b), Some(parameter)) => {
                        json!({"kind":"native", "native_kind":"axis_distance_dimension",
                            "entities":[a, b], "operands":[], "native_properties":{},
                            "parameter":parameter})
                    }
                    _ => json!({"kind":"native", "native_kind":"design relation",
                        "entities":[], "operands":[], "native_properties":{}}),
                }
            }
            "length" => json!({"kind": "distance", "entities": v.get("of")?, "parameter": parameter()?}),
            "radial" => json!({"kind": text(v, "measure")?, "entity": v.get("of")?, "parameter": parameter()?}),
            "angle" => {
                let operands = v.pointer("/between/value")?.as_array()?;
                let [a, b] = operands.as_slice() else { return None };
                json!({"kind": "angle", "first": payload(a), "second": payload(b), "parameter": parameter()?})
            }
            "native" if text(v, "kind") == Some("polygon") => {
                let operands = v.get("operands")?.as_array().filter(|rows| rows.len() <= 10_000)?.iter()
                    .map(|operand| (kind(operand) == Some("entity")).then(|| payload(operand).as_str()).flatten())
                    .collect::<Option<Vec<_>>>()?;
                if operands.len() > 10_000 || !v.get("values")?.as_array()?.is_empty() { return None; }
                json!({"kind":"polygon","polygon":{"entities":operands}})
            }
            "native" if matches!(text(v, "kind"), Some("arc_angle" | "polar_distance" | "equal_distance" | "midpoint_coordinate" | "parallel_line_set_distance")) => {
                let operands = v.get("operands")?.as_array().filter(|rows| rows.len() <= 10_000)?;
                let values = v.get("values")?.as_array()?;
                let point = |index: usize| {
                    let operand = operands.get(index)?;
                    (kind(operand) == Some("entity")).then_some(())?;
                    roles.locus(sketch, payload(operand).as_str()?)
                };
                let number = |index: usize| {
                    let value = super::json::literal(payload(values.get(index)?))?.as_f64()?;
                    value.is_finite().then_some(value)
                };
                let parameter = |index: usize| {
                    let value = payload(values.get(index)?);
                    (kind(value) == Some("parameter")).then_some(())?;
                    payload(value).as_str()
                };
                match text(v, "kind")? {
                    "arc_angle" if operands.len() == 1 && values.len() == 1 => json!({"kind":"arc_angle","entity":payload(operands.first()?),"angle":number(0)?}),
                    "polar_distance" if operands.len() == 2 && values.len() == 3 => json!({"kind":"polar_distance","first":point(0)?,"second":point(1)?,"distance":number(0)?,"angle":number(1)?,"distance_parameter":parameter(2)?}),
                    "equal_distance" if operands.len() == 4 && values.is_empty() => json!({"kind":"equal_distance","first":{"first":point(0)?,"second":point(1)?},"second":{"first":point(2)?,"second":point(3)?}}),
                    "midpoint_coordinate" if operands.len() == 2 && values.len() == 2 => {
                        let axis = match number(0)? { 0.0 => "u", 1.0 => "v", _ => return None };
                        json!({"kind":"midpoint_coordinate","first":point(0)?,"second":point(1)?,"axis":axis,"value":number(1)?})
                    }
                    "parallel_line_set_distance" if values.len() == 2 => {
                        let split = number(0)?;
                        if split < 1.0 || split.fract() != 0.0 || split >= operands.len() as f64 { return None; }
                        let ids = operands.iter().map(|operand| {
                            (kind(operand) == Some("entity")).then(|| payload(operand).as_str()).flatten()
                        }).collect::<Option<Vec<_>>>()?;
                        let (first, second) = ids.split_at(split as usize);
                        json!({"kind":"parallel_line_set_distance","first":first,"second":second,"parameter":parameter(1)?})
                    }
                    _ => return None,
                }
            }
            "native" if text(v, "kind") == Some("disabled") => json!({"kind":"disabled"}),
            "native" => {
                // Preserve only a complete list of neutral entity identities. Dropping
                // an unresolved operand could turn a different relation into a pair.
                let entities = v.get("operands").and_then(Value::as_array)
                    .filter(|operands| operands.len() <= 10_000)
                    .and_then(|operands| operands.iter().map(|operand| {
                        (kind(operand) == Some("entity")).then(|| payload(operand).as_str()).flatten()
                    }).collect::<Option<Vec<_>>>())
                    .filter(|_| v.get("values").and_then(Value::as_array).is_some_and(Vec::is_empty))
                    .unwrap_or_default();
                json!({"kind":"native", "native_kind":text(v,"kind").unwrap_or("design relation"),
                    "entities":entities, "operands":[], "native_properties":{}})
            }
            other => json!({"kind": "native", "native_kind": text(v, "kind").unwrap_or(other),
                "entities": [], "operands": [], "native_properties": {}}),
        }) };
        // A relation with no projected form is still named, so the writer reports it.
        let definition = stated().unwrap_or_else(|| {
            json!({"kind":"native", "native_kind":kind(relation).unwrap_or("design relation"),
                "entities":[], "operands":[], "native_properties":{}})
        });
        let mut projected = json!({"id": row.get("id")?, "sketch": sketch, "definition": definition});
        // A dimension whose parameter geometry determines is a reference dimension: it reports
        // the value the sketch has and drives nothing.
        let reference = v
            .get("value")
            .or_else(|| v.get("distance"))
            .filter(|quantity| matches!(kind(quantity), Some("parameter" | "negated")))
            .and_then(|quantity| payload(quantity).as_str())
            .and_then(|id| rows(design, "parameters").find(|p| text(p, "id") == Some(id)))
            .is_some_and(|parameter| {
                parameter.pointer("/definition/kind").and_then(Value::as_str) == Some("driven")
            });
        if let (true, Some(fields)) = (reference, projected.as_object_mut()) {
            fields.insert("driving".into(), json!(false));
        }
        // A retained virtual-space relation is counted as a refusal, never
        // interpreted as a relation on ordinary sketch coordinates.
        if kind(relation) == Some("native") && text(v, "kind") == Some("virtual_space") {
            if let Some(fields) = projected.as_object_mut() {
                fields.insert("virtual_space".into(), json!(true));
            }
        }
        if let Some(active) = row.get("active") {
            if kind(active) == Some("literal") && payload(active).is_boolean() {
                if let Some(fields) = projected.as_object_mut() {
                    fields.insert("active".into(), payload(active).clone());
                }
            } else {
                // Unresolved activity must not turn a constraint on by default.
                if let Some(fields) = projected.as_object_mut() {
                    fields.insert(
                        "definition".into(),
                        json!({"kind":"native",
                        "native_kind":"constraint with unresolved activity",
                        "entities":[], "operands":[], "native_properties":{}}),
                    );
                }
            }
        }
        Some(projected)
    }).collect();
    // A same-plane, whole-curve derivation whose exact solved geometry agrees
    // is the editable projected-copy relation the sketch writer can retain.
    for entity in rows(design, "sketch_entities") {
        let Some(sketch) = text(entity, "sketch") else {
            continue;
        };
        if !sketches.iter().any(|s| text(s, "id") == Some(sketch)) {
            continue;
        }
        let Some(body) = entity.pointer("/definition/value") else {
            continue;
        };
        let Some(form) = body
            .get("form")
            .filter(|form| kind(form) == Some("derived"))
        else {
            continue;
        };
        let derivation = payload(form);
        if !matches!(
            derivation.get("mode").and_then(kind),
            Some("project" | "include")
        ) || derivation.get("piece").is_some()
            || derivation.get("link").is_some()
            || derivation.pointer("/source/native").is_some()
            || derivation
                .pointer("/source/picks/kind")
                .and_then(Value::as_str)
                != Some("named")
            || derivation
                .pointer("/source/at/kind")
                .and_then(Value::as_str)
                != Some("input")
        {
            continue;
        }
        let Some(picks) = derivation
            .pointer("/source/picks/value")
            .and_then(Value::as_array)
        else {
            continue;
        };
        let [pick] = picks.as_slice() else { continue };
        if pick.as_object().is_none_or(|o| o.len() != 1)
            || pick.pointer("/target/kind").and_then(Value::as_str) != Some("sketch_entity")
        {
            continue;
        }
        let Some(source) = pick
            .pointer("/target/value")
            .and_then(Value::as_str)
            .and_then(|id| roles.entity(sketch, id))
        else {
            continue;
        };
        let source_curve = match source.pointer("/definition/kind").and_then(Value::as_str) {
            Some("free") => source.pointer("/definition/value"),
            Some("defined") => source.pointer("/definition/value/solved"),
            _ => None,
        };
        if source_curve.is_none() || source_curve != body.get("solved") {
            continue;
        }
        let Some(id) = text(entity, "id") else {
            continue;
        };
        projected_rows.push(json!({"id":format!("design:derived:sketch-constraint#{}",id.replace('#',"_")),
            "sketch":sketch,"definition":{"kind":"projected_copy","source":source.get("id"),"result":id}}));
    }
    projected_rows
}

fn is_origin(operand: &Value) -> bool {
    kind(operand) == Some("frame") && payload(operand).as_str() == Some("origin")
}

/// What the first operand of a relation that lies outside the sketch names. SolidCraft holds no
/// link to it from here, so the relation is reported under that name.
fn outside_operand(relation: &Value) -> Option<&'static str> {
    let list = |pointer: &str| {
        relation
            .pointer(pointer)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
    };
    let operand = [
        "/a",
        "/b",
        "/about",
        "/layout/value/center",
        "/layout/value/directions/0/direction/value/line",
    ]
    .iter()
    .filter_map(|pointer| relation.pointer(pointer))
    .chain(list("/members"))
    .chain(list("/between/value"))
    .chain(list("/operands"))
    .find(|operand| kind(operand) == Some("model"))?;
    Some(
        match operand
            .pointer("/value/picks/value/0/target")
            .and_then(kind)
        {
            Some("sketch_entity") => "an entity of another sketch",
            Some("feature") => "a construction plane",
            Some("principal") => "a default plane, axis, or the model origin",
            Some("native") => "a face, edge, or vertex of the model",
            _ => "geometry outside the sketch",
        },
    )
}

/// The line a symmetric relation mirrors about, where the writer can state it: a line of the
/// sketch, one of the sketch's own axes, or a default plane.
fn mirror_axis(relation: &Value) -> Option<Value> {
    let about = relation.get("about")?;
    let (form, name) = match kind(about)? {
        // A line of the sketch is named by its id alone.
        "entity" => return payload(about).as_str().map(|line| json!(line)),
        "frame" => ("sketch_axis", payload(about).as_str()?),
        "model" => {
            let target = about.pointer("/value/picks/value/0/target")?;
            if kind(target) != Some("principal") || payload(target).get("container").is_some() {
                return None;
            }
            ("principal", text(payload(target), "entity")?)
        }
        _ => return None,
    };
    let stated = match form {
        "sketch_axis" => matches!(name, "x_axis" | "y_axis"),
        _ => matches!(name, "xy_plane" | "xz_plane" | "yz_plane"),
    };
    stated.then(|| json!({"kind":form, "value":name}))
}

/// A sketch pattern the writer can state: a full turn, or equal steps along one line, with a
/// literal count and every instance present.
fn pattern(relation: &Value) -> Option<Value> {
    let seeds = relation.get("seeds")?.as_array()?;
    let (layout, shape) = (
        relation.get("layout").and_then(kind)?,
        relation.pointer("/layout/value")?,
    );
    let literal =
        |quantity: &Value| (kind(quantity) == Some("literal")).then(|| payload(quantity).clone());
    let (spacing, axis) = match layout {
        "circular" if shape.get("sides").is_none() => (shape.get("spacing")?, None),
        "linear" => {
            let [axis] = shape.get("directions")?.as_array()?.as_slice() else {
                return None;
            };
            if axis.get("sides").is_some() {
                return None;
            }
            (axis.get("spacing")?, Some(axis))
        }
        _ => return None,
    };
    if kind(spacing) != Some(if axis.is_some() { "pitch" } else { "fit" }) {
        return None;
    }
    let count = literal(spacing.pointer("/value/count")?)?.as_u64()?;
    let instances = relation.get("instances")?.as_array()?;
    if !(2..=500).contains(&count) || u64::try_from(instances.len()).ok()? != count - 1 {
        return None;
    }
    let mut indices = BTreeSet::new();
    let mut placed = Vec::new();
    for instance in instances {
        let [index] = instance.get("index")?.as_array()?.as_slice() else {
            return None;
        };
        let index = index.as_u64().filter(|i| (1..count).contains(i))?;
        let entities = instance.get("entities")?;
        if !indices.insert(index)
            || instance.get("suppressed").and_then(Value::as_bool) == Some(true)
            || entities.as_array()?.len() != seeds.len()
        {
            return None;
        }
        placed.push((index, entities));
    }
    let Some(axis) = axis else {
        let center = shape.get("center")?;
        let center = match kind(center)? {
            "entity" => payload(center).clone(),
            "frame" if is_origin(center) => json!({"kind":"origin"}),
            _ => return None,
        };
        let step = std::f64::consts::TAU / f64::from(u32::try_from(count).ok()?);
        let instances = placed
            .iter()
            .map(|(index, entities)| {
                let turns = f64::from(u32::try_from(*index).ok()?);
                Some(json!({"angle": step * turns, "entities": entities}))
            })
            .collect::<Option<Vec<_>>>()?;
        return Some(json!({"kind":"circular_pattern",
            "pattern":{"center":center, "seed":seeds, "instances":instances}}));
    };
    let direction = axis.get("direction")?;
    let line = direction.pointer("/value/line")?;
    if kind(direction) != Some("along") || kind(line) != Some("entity") {
        return None;
    }
    let pitch = literal(spacing.pointer("/value/pitch")?)?.as_f64()?;
    let instances: Vec<Value> = placed
        .iter()
        .map(|(index, entities)| json!({"index":index, "entities":entities}))
        .collect();
    Some(json!({"kind":"linear_pattern", "line":payload(line),
        "reversed": direction.pointer("/value/reversed").and_then(Value::as_bool) == Some(true),
        "pitch":pitch, "seed":seeds, "instances":instances}))
}

#[cfg(test)]
mod curve_tests {
    #[test]
    fn encoded_sketch_and_entity_references_keep_native_suffix_identity() {
        let design = json!({"sketches":[{"id":"f3d:model:sketch#f3d%3ASynthetic/path@7"}],
            "sketch_entities":[{"id":"f3d:model:sketch-entity#f3d%3ASynthetic/path@8",
                "sketch":"f3d:model:sketch#f3d:Synthetic/path@7"}]});
        let sketches = Sketches::new(&design);
        assert_eq!(
            sketches.resolve("f3d:model:sketch#f3d:Synthetic/path@7"),
            Some("f3d:model:sketch#f3d%3ASynthetic/path@7")
        );
        assert_eq!(
            sketches.sketch_of("f3d:model:sketch-entity#f3d:Synthetic/path@8"),
            Some("f3d:model:sketch#f3d%3ASynthetic/path@7")
        );
        assert!(sketches
            .resolve("f3d:model:sketch#f3d:Synthetic/path@9")
            .is_none());
        assert_eq!(normalized("x%253Ay"), "x%3Ay");
        assert_eq!(normalized("x%Q0%"), "x%Q0%");
    }

    #[test]
    fn normalized_collisions_are_ambiguous_but_exact_ids_win() {
        let design = json!({"sketches":[{"id":"x:sketch#A%3aB"}, {"id":"x:sketch#A:B"}]});
        let sketches = Sketches::new(&design);
        assert!(sketches.resolve("x:sketch#A%3AB").is_none());
        assert_eq!(sketches.resolve("x:sketch#A:B"), Some("x:sketch#A:B"));
    }

    #[test]
    fn a_reference_to_one_member_never_reads_another_members_sketch() {
        let design = json!({"sketches":[{"id":"f3d:a.f3d@model:sketch#1"}],
            "sketch_entities":[{"id":"e","sketch":"f3d:b.f3d@model:sketch#1"}]});
        let sketches = Sketches::new(&design);
        assert_eq!(sketches.resolve("f3d:b.f3d@model:sketch#1"), None);
        assert!(!sketches.entities.contains_key("f3d:a.f3d@model:sketch#1"));
        assert_eq!(
            sketches.resolve("f3d:model:sketch#1"),
            Some("f3d:a.f3d@model:sketch#1")
        );
    }

    #[test]
    fn two_entities_of_one_identity_name_neither() {
        let design = json!({"sketches":[{"id":"a"},{"id":"b"}],
            "sketch_entities":[{"id":"e","sketch":"a"},{"id":"e","sketch":"b"}]});
        assert_eq!(Sketches::new(&design).sketch_of("e"), None);
    }

    #[test]
    fn an_encoded_loop_region_reads_its_sketch() {
        let design = json!({"sketches":[{"id":"x:sketch#A:B","loops":[{"kind":"boundary",
            "value":[{"entity":"c"}]}]}]});
        let target = json!({"kind":"sketch_loop_region",
            "value":{"sketch":"x:sketch#A%3AB","outer":0,"holes":[]}});
        assert!(Sketches::new(&design).loop_region(&target).is_ok());
    }

    #[test]
    fn a_point_under_an_encoded_sketch_identity_bounds_no_region() {
        let design = json!({"sketches":[{"id":"x:sketch#A:B"}],
            "sketch_entities":[{"id":"p","sketch":"x:sketch#A%3AB","definition":{"kind":"free",
                "value":{"kind":"point","value":{"u":0.0,"v":0.0}}}}]});
        let kept = Sketches::new(&design)
            .curve_boundary("x:sketch#A:B", &json!([{"entity":"p"}]))
            .unwrap();
        assert_eq!(kept, json!([]));
    }

    #[test]
    fn a_bounded_hole_is_reversed_and_stays_in_its_sketch() {
        let circle = |id: &str, sketch: &str, radius: f64| {
            json!({"id":id,"sketch":sketch,"definition":{"kind":"free","value":{"kind":"circle",
                "value":{"center":{"u":0.0,"v":0.0},"radius":radius}}}})
        };
        let design = json!({"sketches":[{"id":"s"},{"id":"t"}],
            "sketch_entities":[circle("hole", "s", 1.0), circle("far", "t", 1.0)]});
        let sketches = Sketches::new(&design);
        let ring = sketches
            .full_range_ring("s", &json!([{"entity":"hole"}]), true)
            .unwrap();
        assert_eq!(ring[0]["reversed"], true);
        assert!(sketches
            .full_range_ring("s", &json!([{"entity":"far"}]), false)
            .unwrap_err()
            .contains("another sketch"));
    }

    #[test]
    fn sketch_lookup_requires_a_unique_member_identity() {
        let mut design = json!({"sketches":[{"id":"f3d:model:sketch#1"}]});
        assert_eq!(
            Sketches::new(&design).resolve("f3d:member.f3d@model:sketch#1"),
            Some("f3d:model:sketch#1")
        );
        design["sketches"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"f3d:other.f3d@model:sketch#1"}));
        assert_eq!(
            Sketches::new(&design).resolve("f3d:member.f3d@model:sketch#1"),
            None
        );
        assert_eq!(
            Sketches::new(&design).resolve("f3d:model:sketch#1"),
            Some("f3d:model:sketch#1")
        );
    }

    use super::*;
    #[test]
    fn dimensions_keep_expression_bindings_without_numeric_caches() {
        for (relation, expected) in [
            (
                json!({"kind":"length","value":{"of":["line"],"value":{"kind":"parameter","value":"d"}}}),
                "distance",
            ),
            (
                json!({"kind":"radial","value":{"measure":"diameter","of":"circle","value":{"kind":"parameter","value":"d"}}}),
                "diameter",
            ),
        ] {
            let mut design = json!({"parameters":[{"id":"d","definition":{"kind":"expression","value":{"kind":"neutral","value":{"text":"6[mm]","refs":[],"measures":[]}}}}],
                "sketch_constraints":[{"id":"c","sketch":"s","relation":relation}]});
            let sketches = [json!({"id":"s"})];
            assert_eq!(
                constraints(&design, &sketches)[0]["definition"]["kind"],
                expected
            );
            design["parameters"][0]["value"] = json!({"kind":"number","value":null});
            assert_eq!(
                constraints(&design, &sketches)[0]["definition"]["kind"],
                "native"
            );
            design["parameters"] = json!([]);
            assert_eq!(
                constraints(&design, &sketches)[0]["definition"]["kind"],
                "native"
            );
        }
    }

    #[test]
    fn onshape_port_dimension_binding_requires_unique_parameter_and_finite_cache() {
        let mut design = json!({"parameters":[{"id":"d"}],
            "sketch_constraints":[{"id":"c","sketch":"s","relation":{
                "kind":"length","value":{"of":["line"],"value":{"kind":"parameter","value":"d"}}}}]});
        let sketches = [json!({"id":"s"})];
        for cache in [
            json!({"kind":"number","value":2.0}),
            json!({"kind":"text","value":"2"}),
            json!(null),
        ] {
            design["parameters"][0]["value"] = cache.clone();
            let expected = if cache["kind"] == "number" {
                "distance"
            } else {
                "native"
            };
            assert_eq!(
                constraints(&design, &sketches)[0]["definition"]["kind"],
                expected
            );
        }
        design["parameters"] = json!([{"id":"d"},{"id":"d"}]);
        assert_eq!(
            constraints(&design, &sketches)[0]["definition"]["kind"],
            "native"
        );
    }

    #[test]
    fn point_coincidences_use_the_writers_locus_list() {
        let design = json!({"sketch_constraints":[{"id":"c","sketch":"s",
            "relation":{"kind":"coincident","value":{
                "a":{"kind":"entity","value":"p"},"b":{"kind":"entity","value":"q"}}}}]});
        let projected = constraints(&design, &[json!({"id":"s"})]);
        assert_eq!(
            projected[0]["definition"],
            json!({"kind":"coincident_loci","loci":[
            {"kind":"entity","value":"p"},{"kind":"entity","value":"q"}]})
        );
    }

    #[test]
    fn unresolved_coincidence_operands_keep_the_native_fallback() {
        for operand in [
            json!({"kind":"datum","value":"outside"}),
            json!({"kind":"entity","value":{}}),
        ] {
            let design = json!({"sketch_constraints":[{"id":"c","sketch":"s",
                "relation":{"kind":"coincident","value":{
                    "a":{"kind":"entity","value":"point"},"b":operand}}}]});
            let projected = constraints(&design, &[json!({"id":"s"})]);
            assert_eq!(projected.len(), 1);
            assert_eq!(projected[0]["id"], "c");
            assert_eq!(projected[0]["definition"]["kind"], "native");
        }
    }
    #[test]
    fn point_distances_keep_the_axis_and_parameter() {
        for (axis, expected) in [
            ("aligned", "distance_loci"),
            ("horizontal", "horizontal_distance"),
            ("vertical", "vertical_distance"),
        ] {
            let design = json!({"parameters":[{"id":"d","value":{"kind":"number","value":1.0}}],
                "sketch_constraints":[{"id":"c", "sketch":"s",
                "relation":{"kind":"distance", "value":{
                    "a":{"kind":"entity","value":"p"},
                    "b":{"kind":"entity","value":"q"},
                    "along":{"kind":axis}, "value":{"kind":"parameter","value":"d"}}}}]});
            let projected = constraints(&design, &[json!({"id":"s"})]);
            assert_eq!(
                projected,
                vec![json!({"id":"c", "sketch":"s", "definition":{
                "kind":expected, "first":{"kind":"entity","value":"p"},
                "second":{"kind":"entity","value":"q"}, "parameter":"d"}})]
            );
        }
    }

    #[test]
    fn doubled_distances_become_axis_distance_dimensions() {
        let project = |along: Option<&str>, b: Value| {
            let mut relation = json!({"kind":"distance", "value":{"doubled":true,
                "a":{"kind":"entity","value":"p"}, "b":b,
                "value":{"kind":"parameter","value":"d"}}});
            if let Some(along) = along {
                relation["value"]["along"] = json!({"kind":along});
            }
            constraints(
                &json!({"parameters":[{"id":"d","value":{"kind":"number","value":4.0}}],
                    "sketch_constraints":[{"id":"c","sketch":"s","relation":relation}]}),
                &[json!({"id":"s"})],
            )
        };
        let axis = json!({"kind":"entity","value":"axis"});
        for along in [None, Some("aligned")] {
            assert_eq!(
                project(along, axis.clone()),
                vec![json!({"id":"c", "sketch":"s", "definition":{
                    "kind":"native", "native_kind":"axis_distance_dimension",
                    "entities":["p", "axis"], "operands":[], "native_properties":{},
                    "parameter":"d"}})]
            );
        }
        // A doubled distance along an axis, or to a curve's end, is not an axis dimension.
        let horizontal = project(Some("horizontal"), axis);
        assert_eq!(horizontal[0]["definition"]["kind"], "native");
        assert_ne!(
            horizontal[0]["definition"]["native_kind"],
            "axis_distance_dimension"
        );
        let to_an_end = project(None, json!({"kind":"end","value":"axis"}));
        assert_eq!(to_an_end.len(), 1);
        assert_eq!(to_an_end[0]["definition"]["native_kind"], "design relation");
    }

    fn relate(relation: Value) -> Value {
        let projected = constraints(
            &json!({"parameters":[{"id":"d","value":{"kind":"number","value":2.0}}],
                "sketch_constraints":[{"id":"c","sketch":"s","relation":relation}]}),
            &[json!({"id":"s"})],
        );
        assert_eq!(projected.len(), 1, "{projected:?}");
        projected[0]["definition"].clone()
    }

    fn entity_operand(id: &str) -> Value {
        json!({"kind":"entity","value":id})
    }

    #[test]
    fn a_relation_to_outside_geometry_is_named_and_never_lost() {
        for (target, named) in [
            ("sketch_entity", "an entity of another sketch"),
            ("feature", "a construction plane"),
            ("native", "a face, edge, or vertex of the model"),
            ("principal", "a default plane, axis, or the model origin"),
        ] {
            let outside = json!({"kind":"model","value":{"at":{"kind":"input"},
                "picks":{"kind":"named","value":[{"target":{"kind":target,"value":"x"}}]}}});
            let here = entity_operand("line");
            for (kind, value) in [
                ("coincident", json!({"a":here, "b":outside})),
                ("tangent", json!({"a":here, "b":outside})),
                ("concentric", json!({"a":here, "b":outside})),
                ("collinear", json!({"a":here, "b":outside})),
                ("horizontal", json!({"a":here, "b":outside})),
                ("equal", json!({"members":[here, outside]})),
                (
                    "distance",
                    json!({"a":here, "b":outside, "value":{"kind":"parameter","value":"d"}}),
                ),
                (
                    "angle",
                    json!({"between":{"kind":"between","value":[here, outside]},
                    "value":{"kind":"parameter","value":"d"}}),
                ),
            ] {
                let definition = relate(json!({"kind":kind,"value":value}));
                assert_eq!(definition["kind"], "native", "{kind} {target}");
                assert_eq!(definition["native_kind"], format!("{kind} to {named}"));
                assert_eq!(definition["outside"], true);
            }
        }
    }

    #[test]
    fn origin_operands_reach_the_origin_point() {
        let origin = json!({"kind":"frame","value":"origin"});
        assert_eq!(
            relate(json!({"kind":"concentric","value":{"a":entity_operand("ring"),"b":origin}})),
            json!({"kind":"point_coordinate_values",
                "point":{"kind":"center","value":"ring"},"values":[0.0,0.0]})
        );
        assert_eq!(
            relate(json!({"kind":"horizontal","value":{"a":entity_operand("p"),"b":origin}})),
            json!({"kind":"same_coordinate","relation":{"axis":"v",
                "first":{"kind":"entity","value":"p"},"second":{"kind":"origin"}}})
        );
    }

    #[test]
    fn offsets_keep_their_pairs_and_the_parameter_of_either_sign() {
        for sign in ["parameter", "negated"] {
            assert_eq!(
                relate(json!({"kind":"offset","value":{"pairs":[["a","b"]],
                    "distance":{"kind":sign,"value":"d"}}})),
                json!({"kind":"offset","pairs":[["a","b"]],"parameter":"d"})
            );
        }
        assert_eq!(
            relate(json!({"kind":"offset","value":{"pairs":[["a","b"]],
                "distance":{"kind":"literal","value":-2.5}}})),
            json!({"kind":"offset","pairs":[["a","b"]],"parameter":null,"distance":-2.5})
        );
        assert_eq!(
            relate(json!({"kind":"offset","value":{"pairs":[["a","b"]],
                "distance":{"kind":"parameter","value":"missing"}}}))["native_kind"],
            "dimension with unresolved parameter"
        );
    }

    #[test]
    fn mirrors_about_a_line_a_sketch_axis_or_a_default_plane_are_stated() {
        let principal = |name: &str| {
            json!({"kind":"model","value":{"at":{"kind":"input"},"picks":{"kind":"named",
                "value":[{"target":{"kind":"principal","value":{"entity":name}}}]}}})
        };
        let mirrored = |about: Value| {
            relate(json!({"kind":"symmetric","value":{"a":entity_operand("p"),
                "b":entity_operand("q"),"about":about}}))
        };
        for (about, axis) in [
            (entity_operand("rail"), json!("rail")),
            (
                json!({"kind":"frame","value":"y_axis"}),
                json!({"kind":"sketch_axis","value":"y_axis"}),
            ),
            (
                principal("yz_plane"),
                json!({"kind":"principal","value":"yz_plane"}),
            ),
        ] {
            assert_eq!(
                mirrored(about),
                json!({"kind":"symmetric","first":{"kind":"entity","value":"p"},
                    "second":{"kind":"entity","value":"q"},"axis":axis})
            );
        }
        let elsewhere = json!({"kind":"model","value":{"at":{"kind":"input"},"picks":{
            "kind":"named","value":[{"target":{"kind":"sketch_entity","value":"x"}}]}}});
        assert_eq!(
            mirrored(elsewhere)["native_kind"],
            "symmetric to an entity of another sketch"
        );
        assert_eq!(
            mirrored(json!({"kind":"frame","value":"origin"}))["native_kind"],
            "symmetric"
        );
    }

    #[test]
    fn full_turns_and_equal_steps_become_patterns_and_the_rest_are_named() {
        let count = |n: u32| json!({"kind":"literal","value":n});
        let instances = |n: u32| -> Value {
            (1..n)
                .map(|i| json!({"index":[i],"entities":[format!("copy{i}")]}))
                .collect()
        };
        let circular = |center: Value, spacing: Value, copies: Value| {
            relate(json!({"kind":"pattern","value":{"seeds":["seed"],
                "layout":{"kind":"circular","value":{"center":center,"spacing":spacing}},
                "instances":copies}}))
        };
        let fit = json!({"kind":"fit","value":{"count":count(4)}});
        let projected = circular(entity_operand("hub"), fit.clone(), instances(4));
        assert_eq!(projected["kind"], "circular_pattern");
        assert_eq!(projected["pattern"]["center"], "hub");
        assert_eq!(
            projected["pattern"]["instances"][1],
            json!({"angle":std::f64::consts::PI,"entities":["copy2"]})
        );
        let origin = json!({"kind":"frame","value":"origin"});
        assert_eq!(
            circular(origin, fit.clone(), instances(4))["pattern"]["center"],
            json!({"kind":"origin"})
        );
        let driven = json!({"kind":"fit","value":{"count":{"kind":"parameter","value":"d"}}});
        for refused in [
            circular(entity_operand("hub"), driven, instances(4)),
            circular(entity_operand("hub"), fit.clone(), instances(3)),
        ] {
            assert_eq!(refused["native_kind"], "circular sketch pattern");
        }

        let linear = |spacing: Value, directions: usize| {
            let axis = json!({"direction":{"kind":"along",
                "value":{"line":entity_operand("rail"),"reversed":true}},"spacing":spacing});
            relate(json!({"kind":"pattern","value":{"seeds":["seed"],
                "layout":{"kind":"linear","value":{"directions":vec![axis; directions]}},
                "instances":instances(3)}}))
        };
        let pitch = json!({"kind":"pitch","value":{"count":count(3),
            "pitch":{"kind":"literal","value":20.0}}});
        assert_eq!(
            linear(pitch.clone(), 1),
            json!({"kind":"linear_pattern","line":"rail","reversed":true,"pitch":20.0,
                "seed":["seed"],"instances":[
                    {"index":1,"entities":["copy1"]},{"index":2,"entities":["copy2"]}]})
        );
        assert_eq!(linear(pitch, 2)["native_kind"], "linear sketch pattern");
    }

    #[test]
    fn native_relations_keep_complete_entity_pairs_only() {
        let relation = json!({"kind":"native","value":{"kind":"circle_center_alignment",
            "operands":[{"kind":"entity","value":"circle"},{"kind":"entity","value":"center"}],"values":[]}});
        let project = |relation: Value| {
            constraints(
                &json!({"sketch_constraints":[{
            "id":"c","sketch":"s","relation":relation}]}),
                &[json!({"id":"s"})],
            )
        };
        assert_eq!(
            project(relation.clone())[0]["definition"]["entities"],
            json!(["circle", "center"])
        );
        let mut unresolved = relation.clone();
        unresolved["value"]["operands"]
            .as_array_mut()
            .unwrap()
            .push(json!({"kind":"unread"}));
        assert_eq!(project(unresolved)[0]["definition"]["entities"], json!([]));
        let mut dimensioned = relation;
        dimensioned["value"]["values"] = json!([{"kind":"parameter","value":"d"}]);
        assert_eq!(project(dimensioned)[0]["definition"]["entities"], json!([]));
    }

    #[test]
    fn planar_constraints_preserve_activity_without_guessing_parameter_values() {
        let relation = json!({"kind":"horizontal","value":{"a":{"kind":"entity","value":"line"}}});
        let project = |active: Option<Value>| {
            let mut row = json!({"id":"c","sketch":"s","relation":relation});
            if let Some(active) = active {
                row["active"] = active;
            }
            constraints(&json!({"sketch_constraints":[row]}), &[json!({"id":"s"})])
        };
        for active in [false, true] {
            let projected = project(Some(json!({"kind":"literal","value":active})));
            assert_eq!(projected[0]["active"], active);
            assert_eq!(projected[0]["definition"]["kind"], "horizontal");
        }
        assert!(project(None)[0].get("active").is_none());
        let unresolved = project(Some(json!({"kind":"parameter","value":"enabled"})));
        assert_eq!(unresolved[0]["definition"]["kind"], "native");
        assert_eq!(
            unresolved[0]["definition"]["native_kind"],
            "constraint with unresolved activity"
        );
    }

    #[test]
    fn whole_spline_boundaries_keep_every_carrier() {
        let spline = json!({"degree":2,"knots":[0.,0.,0.,1.,1.,1.],
            "poles":{"kind":"polynomial","points":[
                {"u":0.,"v":0.},{"u":1.,"v":2.},{"u":2.,"v":0.}]},"periodic":false});
        let design = json!({"sketch_entities":[
            {"id":"a","sketch":"s","definition":{"kind":"free","value":{"kind":"nurbs","value":spline}}},
            {"id":"b","sketch":"s","definition":{"kind":"free","value":{"kind":"line","value":{
                "start":{"u":2.,"v":0.},"end":{"u":0.,"v":0.}}}}}
        ]});
        let sketches = Sketches::new(&design);
        let boundary = json!([{"entity":"a"},{"entity":"b"}]);
        assert_eq!(
            sketches.whole_boundary("s", &boundary, false),
            Some(json!([{"entity":"a","reversed":false},{"entity":"b","reversed":false}]))
        );
    }

    #[test]
    fn a_spline_closes_at_its_end_poles_only_when_it_reaches_them() {
        let spline = |knots: Value, periodic: bool| {
            json!({"kind":"nurbs","curve":{"degree":2,"knots":knots,"periodic":periodic,
            "poles":{"kind":"polynomial","points":[
                {"u":0.,"v":0.},{"u":4.,"v":0.},{"u":4.,"v":4.},{"u":0.,"v":0.}]}}})
        };
        assert!(closed_carrier(&spline(
            json!([0., 0., 0., 1., 2., 2., 2.]),
            false
        )));
        assert!(closed_carrier(&spline(
            json!([0., 0., 1e-13, 1., 2., 2., 2.]),
            false
        )));
        // An unclamped spline stops short of its end poles, so equal ones close nothing.
        let uniform = json!([0., 1., 2., 3., 4., 5., 6.]);
        assert!(!closed_carrier(&spline(uniform.clone(), false)));
        assert!(closed_carrier(&spline(uniform, true)));
    }

    #[test]
    fn spline_projection_validates_and_preserves_the_curve() {
        let value = json!({"degree":2,"knots":[0.,0.,0.,1.,1.,1.],"poles":{"kind":"polynomial","points":[{"u":0.,"v":0.},{"u":1.,"v":2.},{"u":2.,"v":0.}]},"periodic":false});
        assert_eq!(
            curve(&json!({"kind":"nurbs","value":value})).unwrap()["curve"],
            value
        );
        assert!(curve(&json!({"kind":"nurbs","value":{}})).is_err());
    }
    #[test]
    fn bounded_conics_keep_their_axes_dimensions_and_parameter_ranges() {
        let parabola = curve(&json!({"kind":"parabola","value":{
            "vertex":{"u":1.,"v":2.},"axis":[0.,1.],"focal":3.,"range":[-2.,4.]}}))
        .unwrap();
        assert_eq!(parabola["axis_angle"], json!(std::f64::consts::FRAC_PI_2));
        assert_eq!(parabola["focal_length"], 3.);
        assert_eq!(parabola["bounds"], json!([-2., 4.]));
        let hyperbola = curve(&json!({"kind":"hyperbola","value":{
            "center":{"u":1.,"v":2.},"major":[1.,0.],"radii":[4.,2.],"range":[-0.5,0.5]}}))
        .unwrap();
        assert_eq!(hyperbola["major_radius"], 4.);
        assert_eq!(hyperbola["minor_radius"], 2.);
        assert_eq!(hyperbola["bounds"], json!([-0.5, 0.5]));
        assert!(curve(&json!({"kind":"parabola","value":{}})).is_err());
        assert!(curve(&json!({"kind":"hyperbola","value":{}})).is_err());
    }
}

#[cfg(test)]
mod selection_tests {
    #[test]
    fn entity_lookup_preserves_stream_and_path_identity() {
        for local in [
            "model:sketch-entity#52:f3d%3ASynthetic/Design1/BulkStream.dat123",
            "model:sketch-entity#52:f3d%3ASynthetic[path]@17",
        ] {
            let id = format!("f3d:{local}");
            let qualified = format!("f3d:member.f3d@{local}");
            let mut design = json!({"sketch_entities":[{"id":id,"sketch":"s"}]});
            let sketches = Sketches::new(&design);
            assert_eq!(sketches.sketch_of(&qualified), Some("s"));
            let selection =
                json!({"picks":{"value":[{"target":{"kind":"sketch_entity","value":qualified}}]}});
            assert_eq!(
                sketches.selected(&selection, "s")["value"]["entities"],
                json!([id])
            );
            design["sketch_entities"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id":format!("f3d:other.f3d@{local}"),"sketch":"other"}));
            // Exact matches still win even when a second member has the same local identity.
            assert_eq!(Sketches::new(&design).sketch_of(&id), Some("s"));
            assert_eq!(Sketches::new(&design).sketch_of(&qualified), None);
            assert_eq!(Sketches::new(&design).sketch_of(&format!("{id}9")), None);
        }
    }

    use super::*;

    #[test]
    fn source_loop_inventory_keeps_unused_and_unread_positions() {
        let circle = |id: &str, radius: f64| {
            json!({"id":id,"sketch":"s",
            "definition":{"kind":"free","value":{"kind":"circle","value":{
                "center":{"u":0.,"v":0.},"radius":radius}}}})
        };
        let design = json!({"sketches":[{"id":"s","loops":[
            {"kind":"unread"},
            {"kind":"boundary","value":[{"entity":"a"}]},
            {"kind":"boundary","value":[{"entity":"b"}]}]}],
            "sketch_entities":[circle("a",10.),circle("b",2.)]});
        let sketches = Sketches::new(&design);
        assert_eq!(
            sketches.boundaries("s"),
            json!([
                [],[{"entity":"a","reversed":false}],[{"entity":"b","reversed":false}]
            ])
            .as_array()
            .unwrap()
            .clone()
        );
        let selection = |outer: u32, holes: Vec<u32>| {
            json!({"picks":{"kind":"named","value":[
            {"target":{"kind":"sketch_loop_region","value":{"sketch":"s","outer":outer,"holes":holes}}}]}})
        };
        let selected = sketches.selected(&selection(1, vec![2]), "s");
        assert_eq!(
            selected["value"]["regions"],
            json!([{"kind":"loops","outer":1,"holes":[2]}])
        );
        assert!(sketches
            .profile_selection(&selection(0, vec![]), "s")
            .unwrap_err()
            .contains("not read yet"));
        assert!(sketches
            .profile_selection(&selection(3, vec![]), "s")
            .unwrap_err()
            .contains("does not exist"));
    }

    #[test]
    fn whole_regions_do_not_read_unselected_unsupported_curves() {
        let mut design = json!({"sketch_entities":[
            {"id":"round","sketch":"s","construction":false,
             "definition":{"kind":"free","value":{"kind":"circle","value":{
                 "center":{"u":0.,"v":0.},"radius":2.}}}}
        ]});
        let region = json!({"outer":[{"entity":"round"}],"holes":[]});
        let expected = Sketches::new(&design).resolve_region("s", &region).unwrap();
        design["sketch_entities"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "id":"other","sketch":"s","construction":false,
                "definition":{"kind":"free","value":{"kind":"unsupported_test_curve","value":{}}}
            }));
        let sketches = Sketches::new(&design);
        assert_eq!(sketches.resolve_region("s", &region).unwrap(), expected);
        // A named unsupported operand must still decline.
        assert!(sketches
            .resolve_region("s", &json!({"outer":[{"entity":"other"}],"holes":[]}))
            .is_err());
        // Fragments still need the entire arrangement to prove their cut count.
        assert!(sketches
            .resolve_region(
                "s",
                &json!({"outer":[{
            "entity":"round","fragment":{"index":0,"count":1}
        }],"holes":[]})
            )
            .is_err());
        assert!(sketches
            .resolve_region("s", &json!({"outer":[{"entity":"missing"}],"holes":[]}))
            .is_err());
    }

    #[test]
    fn a_duplicated_outer_stretch_keeps_both_holes() {
        let row = |id: &str, kind: &str, value: Value| {
            json!({"id":id,"sketch":"s","construction":false,
                "definition":{"kind":"free","value":{"kind":kind,"value":value}}})
        };
        let line = |id: &str, a: (f64, f64), b: (f64, f64)| {
            row(
                id,
                "line",
                json!({"start":{"u":a.0,"v":a.1},"end":{"u":b.0,"v":b.1}}),
            )
        };
        let circle =
            |id: &str, u: f64| row(id, "circle", json!({"center":{"u":u,"v":5.},"radius":1.}));
        let design = json!({"sketch_entities":[
            line("bottom", (0., 0.), (10., 0.)),
            line("extra", (4., 0.), (14., 0.)),
            line("right", (10., 0.), (10., 10.)),
            line("top", (10., 10.), (0., 10.)),
            line("left", (0., 10.), (0., 0.)),
            circle("hole_a", 3.),
            circle("hole_b", 7.),
        ]});
        let piece =
            |id: &str, k: u64, n: u64| json!({"entity":id,"fragment":{"index":k,"count":n}});
        let region = json!({
            "outer":[
                piece("bottom", 0, 2), piece("bottom", 1, 2), piece("extra", 0, 2),
                piece("right", 0, 1), piece("top", 0, 1), piece("left", 0, 1)],
            "holes":[[{"entity":"hole_a"}],[{"entity":"hole_b"}]]});
        let resolved = Sketches::new(&design).resolve_region("s", &region).unwrap();
        assert_eq!(
            resolved["outer"],
            json!([
                {"entity":"bottom","interval":[0.,0.4]},
                {"entity":"bottom","interval":[0.4,1.],"reversed":false},
                {"entity":"right","interval":[0.,1.],"reversed":false},
                {"entity":"top","interval":[0.,1.],"reversed":false},
                {"entity":"left","interval":[0.,1.],"reversed":false}
            ])
        );
        assert_eq!(
            resolved["holes"],
            json!([
                [{"entity":"hole_a","interval":[0.,std::f64::consts::TAU]}],
                [{"entity":"hole_b","interval":[0.,std::f64::consts::TAU]}]
            ])
        );
    }

    #[test]
    fn construction_curves_do_not_split_profile_fragments() {
        let circle = |id: &str, x: f64, construction: bool| {
            json!({
            "id":id,"sketch":"s","construction":construction,
            "definition":{"kind":"free","value":{"kind":"circle","value":{
                "center":{"u":x,"v":0.},"radius":1.}}}})
        };
        let region = json!({"outer":[
            {"entity":"a","fragment":{"index":1,"count":2}},
            {"entity":"b","fragment":{"index":0,"count":2}}],"holes":[]});
        let mut design = json!({"sketch_entities":[circle("a",0.,false),circle("b",1.,false)]});
        let expected = Sketches::new(&design).resolve_region("s", &region).unwrap();
        design["sketch_entities"]
            .as_array_mut()
            .unwrap()
            .push(json!({
            "id":"point","sketch":"s","construction":false,
            "definition":{"kind":"free","value":{"kind":"point","value":{"u":0.,"v":0.}}}}));
        assert_eq!(
            Sketches::new(&design).resolve_region("s", &region).unwrap(),
            expected
        );
        design["sketch_entities"].as_array_mut().unwrap().pop();

        design["sketch_entities"]
            .as_array_mut()
            .unwrap()
            .push(circle("guide", -1., true));
        assert_eq!(
            Sketches::new(&design).resolve_region("s", &region).unwrap(),
            expected
        );
        design["sketch_entities"][2]["construction"] = json!(false);
        assert!(Sketches::new(&design).resolve_region("s", &region).is_err());
    }

    #[test]
    fn selected_regions_keep_holes_and_consumer_identity() {
        let region = json!({"outer":[{"entity":"test:design:sketch-entity#outer"}],"holes":[[{"entity":"test:design:sketch-entity#inner"}]]});
        let other = json!({"outer":[{"entity":"test:design:sketch-entity#other"}],"holes":[]});
        let selection = |region: Value| {
            json!({"picks":{"kind":"named","value":[
            {"target":{"kind":"sketch_region","value":{"sketch":"test:design:sketch#1","region":region}}}]}})
        };
        let carriers: Vec<_> = [("outer", 0., 10.), ("inner", 0., 5.), ("other", 30., 2.)]
            .into_iter()
            .map(|(name, x, r)| {
                crate::design_history::tests::typed_region_carrier(
                    "test:design:sketch#1",
                    &format!("test:design:sketch-entity#{name}"),
                    "circle",
                    json!({"center":{"u":x,"v":0.},"radius":r}),
                )
            })
            .collect();
        let design = json!({"sketch_entities":carriers,"features":[
            {"definition":{"operation":{"value":{"profile":selection(region.clone())}}}},
            {"definition":{"operation":{"value":{"profile":selection(other.clone())}}}}
        ]});
        let sketches = Sketches::new(&design);
        assert_eq!(
            sketches.selected(&selection(region), "test:design:sketch#1"),
            json!({"kind":"sketch_regions",
            "value":{"sketch":"test:design:sketch#1","regions":[{"kind":"loops","outer":0,"holes":[1]}]}})
        );
        assert_eq!(
            sketches.selected(&selection(other), "test:design:sketch#1")["value"]["regions"][0]
                ["outer"],
            2
        );
        assert_eq!(sketches.boundaries("test:design:sketch#1").len(), 3);
        assert_eq!(
            sketches.selected(
                &json!({"picks":{"kind":"named","value":[
            {"target":{"kind":"sketch","value":"test:design:sketch#1"}}]}}),
                "test:design:sketch#1"
            ),
            json!({"kind":"sketch","value":"test:design:sketch#1"})
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod separate_loop_tests {
    use super::*;

    fn round(id: &str, u: f64, radius: f64) -> Value {
        json!({"id":id,"sketch":"s","construction":false,"definition":{"kind":"free","value":{
            "kind":"circle","value":{"center":{"u":u,"v":0.},"radius":radius}}}})
    }
    fn design(entities: Vec<Value>, region: Value) -> (Value, Value) {
        let selection = json!({"picks":{"kind":"named","value":[
            {"target":{"kind":"sketch_region","value":{"sketch":"s","region":region}}}]}});
        let design = json!({"sketches":[{"id":"s"}],"sketch_entities":entities,
            "features":[{"definition":{"operation":{"value":{"profile":selection}}}}]});
        (design, selection)
    }
    fn edges(ids: &[&str]) -> Value {
        json!(ids
            .iter()
            .map(|id| json!({"entity":id}))
            .collect::<Vec<_>>())
    }

    #[test]
    fn a_loop_inside_another_becomes_its_hole_for_every_feature() {
        let (design, selection) = design(
            vec![round("in", 0., 1.), round("out", 0., 5.)],
            json!({"outer":edges(&["in","out"]),"holes":[]}),
        );
        let sketches = Sketches::new(&design);
        for several in [false, true] {
            assert_eq!(
                sketches.selected_regions(&selection, "s", several)["value"]["regions"],
                json!([{"kind":"loops","outer":0,"holes":[1]}])
            );
        }
        assert_eq!(
            sketches.boundaries("s"),
            [
                json!([{"entity":"out","reversed":false}]),
                json!([{"entity":"in","reversed":true}])
            ]
        );
    }

    #[test]
    fn disjoint_loops_need_a_feature_that_takes_several_regions() {
        let (design, selection) = design(
            vec![round("a", 0., 1.), round("b", 4., 1.)],
            json!({"outer":edges(&["a","b"]),"holes":[]}),
        );
        let sketches = Sketches::new(&design);
        let several = sketches.selected_regions(&selection, "s", true);
        assert_eq!(
            whole_loops_as_profiles(several),
            json!({"kind":"sketch_profiles","value":{"sketch":"s","profiles":[0,1]}})
        );
        let one = sketches.selected(&selection, "s");
        assert_eq!(one["value"]["regions"].as_array().unwrap().len(), 1);
        assert_eq!(one["value"]["regions"][0]["kind"], "unresolved");
        assert!(one["value"]["regions"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("2 separate closed loops side by side, but this feature takes one region"));
    }

    #[test]
    fn separate_loops_regions_with_holes_reach_one_selection() {
        for both in [false, true] {
            let mut entities = vec![round("a", 0., 4.), round("ah", 0., 1.), round("b", 12., 4.)];
            let mut ids = vec!["a", "ah", "b"];
            if both {
                entities.push(round("bh", 12., 1.));
                ids.push("bh");
            }
            let (design, selection) = design(entities, json!({"outer":edges(&ids),"holes":[]}));
            let sketches = Sketches::new(&design);
            let selected = sketches.selected_regions(&selection, "s", true);
            let regions = selected["value"]["regions"].as_array().unwrap();
            assert_eq!(regions.len(), 2, "{selected}");
            assert!(regions.iter().all(|region| region["kind"] != "unresolved"));
            assert_eq!(regions[0]["holes"].as_array().unwrap().len(), 1);
            assert_eq!(
                regions[1]["holes"].as_array().unwrap().len(),
                usize::from(both)
            );
            let one = sketches.selected(&selection, "s");
            assert_eq!(one["value"]["regions"][0]["kind"], "unresolved");
        }
    }

    #[test]
    fn named_profile_pick_keeps_two_separate_loops() {
        let (mut design, mut selection) = design(
            vec![round("a", 0., 1.), round("b", 4., 1.)],
            json!({"outer":edges(&["a","b"]),"holes":[]}),
        );
        selection["picks"]["value"][0]["native"] =
            json!({"codec":"test","value":{"kind":"text","value":"profile"}});
        selection["picks"]["value"][0]["witness"] = json!({});
        design["features"][0]["definition"]["operation"]["value"]["profile"] = selection.clone();
        let sketches = Sketches::new(&design);
        let selection = sketches.profile_selection(&selection, "s").unwrap();
        assert_eq!(
            sketches.selected_regions(&selection, "s", true)["value"]["regions"],
            json!([
                {"kind":"loops","outer":0,"holes":[]},
                {"kind":"loops","outer":1,"holes":[]}
            ])
        );
    }

    #[test]
    fn fragment_loops_stay_with_their_consumer() {
        let whole = |id: &str| json!({"entity":id,"fragment":{"index":0,"count":1}});
        let (design, selection) = design(
            vec![round("in", 0., 1.), round("out", 0., 5.)],
            json!({"outer":[whole("in"),whole("out")],"holes":[]}),
        );
        let sketches = Sketches::new(&design);
        let selected = sketches.selected(&selection, "s");
        let region = &selected["value"]["regions"][0];
        assert_eq!(region["kind"], "trimmed");
        assert_eq!(region["outer_boundary"][0]["entity"], "out");
        assert_eq!(region["outer_boundary"][0]["reversed"], false);
        assert_eq!(region["hole_boundaries"][0][0]["entity"], "in");
        assert_eq!(region["hole_boundaries"][0][0]["reversed"], true);
    }

    /// One picked cell of an outline that four lines divide into five cells.
    #[test]
    fn one_picked_cell_of_five_selects_only_that_cell() {
        let line = |id: &str, start: [f64; 2], end: [f64; 2]| {
            json!({"id":id,"sketch":"s","construction":false,"definition":{"kind":"free","value":{
                "kind":"line","value":{"start":{"u":start[0],"v":start[1]},
                    "end":{"u":end[0],"v":end[1]}}}}})
        };
        let entities = || {
            vec![
                line("bottom", [0., 0.], [50., 0.]),
                line("right", [50., 0.], [50., 20.]),
                line("top", [50., 20.], [0., 20.]),
                line("left", [0., 20.], [0., 0.]),
                line("d1", [10., 0.], [10., 20.]),
                line("d2", [20., 0.], [20., 20.]),
                line("d3", [30., 0.], [30., 20.]),
                line("d4", [40., 0.], [40., 20.]),
            ]
        };
        let piece = |id: &str, count: u64, ends: Option<[[f64; 2]; 2]>| {
            let mut fragment = json!({"index":2,"count":count});
            if let Some([a, b]) = ends {
                fragment["ends"] = json!([{"u":a[0],"v":a[1]},{"u":b[0],"v":b[1]}]);
            }
            json!({"entity":id,"fragment":fragment})
        };
        let stated = |count| {
            [
                piece("bottom", count, Some([[20., 0.], [30., 0.]])),
                piece("top", count, Some([[30., 20.], [20., 20.]])),
            ]
        };
        let counted = |count| [piece("bottom", count, None), piece("top", count, None)];
        let regions = |[bottom, top]: [Value; 2]| {
            let region = json!({"outer":[bottom,{"entity":"d3"},top,{"entity":"d2"}],"holes":[]});
            let (design, selection) = design(entities(), region);
            let sketches = Sketches::new(&design);
            let selected =
                whole_loops_as_profiles(sketches.selected_regions(&selection, "s", true));
            selected["value"]["regions"].as_array().unwrap().clone()
        };
        // The stated ends decide the piece, also when the file counts pieces differently.
        for picks in [stated(5), stated(7), counted(5)] {
            let regions = regions(picks);
            assert_eq!(regions.len(), 1, "{regions:?}");
            assert_eq!(regions[0]["kind"], "trimmed");
            assert_eq!(regions[0]["hole_boundaries"], json!([]));
            let outer = regions[0]["outer_boundary"].as_array().unwrap();
            let expected = [
                ("bottom", [0.4, 0.6]),
                ("d3", [0., 1.]),
                ("top", [0.4, 0.6]),
                ("d2", [0., 1.]),
            ];
            assert_eq!(outer.len(), expected.len());
            for (edge, (id, range)) in outer.iter().zip(expected) {
                assert_eq!(edge["entity"], id);
                for (at, want) in range.into_iter().enumerate() {
                    let got = edge["parameter_range"][at].as_f64().unwrap();
                    assert!((got - want).abs() < 1e-9, "{id}: {got} is not {want}");
                }
            }
        }
        // Without ends, a count the sketch does not give is refused, never widened.
        let refused = regions(counted(7));
        assert_eq!(refused.len(), 1);
        assert_eq!(refused[0]["kind"], "unresolved");
        assert!(refused[0]["reason"]
            .as_str()
            .unwrap()
            .contains("cut count mismatch"));
    }

    #[test]
    fn stated_holes_are_not_mixed_with_loops_found_in_a_boundary() {
        let entities = || vec![round("a", 0., 9.), round("b", -4., 1.), round("c", 4., 1.)];
        for (region, why) in [
            (
                json!({"outer":edges(&["a","b"]),"holes":[edges(&["c"])]}),
                "it also states holes",
            ),
            (
                json!({"outer":edges(&["a"]),"holes":[edges(&["b","c"])]}),
                "one of its stated holes is several separate closed loops",
            ),
        ] {
            let (design, _) = design(entities(), region.clone());
            let error = Sketches::new(&design)
                .resolve_regions("s", &region, true)
                .unwrap_err();
            assert!(error.contains(why), "{error}");
        }
    }

    #[test]
    fn a_hole_that_touches_the_outline_joins_the_stated_holes_of_its_region() {
        let line = |id: &str, a: [f64; 2], b: [f64; 2]| {
            json!({"id":id,"sketch":"s","construction":false,"definition":{"kind":"free","value":{
                "kind":"line","value":{"start":{"u":a[0],"v":a[1]},"end":{"u":b[0],"v":b[1]}}}}})
        };
        let part = |id: &str, a: [f64; 2], b: [f64; 2], reversed: bool| {
            json!({"entity":id,"reversed":reversed,"fragment":{"index":0,"count":2,
                "ends":[{"u":a[0],"v":a[1]},{"u":b[0],"v":b[1]}]}})
        };
        let whole = |id: &str| json!({"entity":id,"reversed":false});
        // The circle touches the bottom side at (0, -5).
        let entities = vec![
            line("bottom", [-10., -5.], [30., -5.]),
            line("right", [30., -5.], [30., 20.]),
            line("top", [30., 20.], [-10., 20.]),
            line("left", [-10., 20.], [-10., -5.]),
            round("touching", 0., 5.),
            round("free", 15., 2.),
        ];
        let region = json!({"outer":[
                part("bottom", [-10., -5.], [0., -5.], false),
                part("touching", [0., 5.], [0., -5.], true),
                part("touching", [0., -5.], [0., 5.], true),
                part("bottom", [0., -5.], [30., -5.], false),
                whole("right"), whole("top"), whole("left")],
            "holes":[[{"entity":"free","reversed":true}]]});
        let (design, selection) = design(entities, region);
        for several in [false, true] {
            let selected = Sketches::new(&design).selected_regions(&selection, "s", several);
            let regions = selected["value"]["regions"].as_array().unwrap();
            assert_eq!(regions.len(), 1, "{regions:?}");
            assert_eq!(regions[0]["kind"], "trimmed", "{regions:?}");
            // The touching circle is stated as a hole, so no step can take the region for one
            // without holes.
            let names = |ring: &Value| -> Vec<String> {
                let edges = ring.as_array().unwrap().iter();
                edges
                    .map(|edge| edge["entity"].as_str().unwrap().to_owned())
                    .collect()
            };
            let mut outer = names(&regions[0]["outer_boundary"]);
            outer.sort();
            assert_eq!(outer, ["bottom", "bottom", "left", "right", "top"]);
            let holes = regions[0]["hole_boundaries"].as_array().unwrap();
            assert_eq!(holes.len(), 2);
            assert_eq!(names(&holes[0]), ["touching", "touching"]);
            assert!(rows(&regions[0], "hole_boundaries")
                .flat_map(|hole| hole.as_array().unwrap())
                .all(|edge| edge["reversed"] == true));
            assert_eq!(names(&holes[1]), ["free"]);
        }
    }

    #[test]
    fn a_whole_sketch_with_a_point_keeps_its_hole() {
        let mut entities = vec![round("out", 0., 5.), round("in", 0., 1.)];
        entities.push(
            json!({"id":"p","sketch":"s","construction":false,"definition":{"kind":"free",
            "value":{"kind":"point","value":{"u":2.,"v":0.}}}}),
        );
        let design = json!({"sketches":[{"id":"s"}],"sketch_entities":entities,"features":[]});
        let selection = json!({"picks":{"kind":"named","value":[
            {"target":{"kind":"sketch","value":"s"}}]}});
        let sketches = Sketches::new(&design);
        let selection = sketches.profile_selection(&selection, "s").unwrap();
        assert_eq!(
            sketches.selected(&selection, "s")["value"]["regions"],
            json!([{"kind":"loops","outer":0,"holes":[1]}])
        );
    }
}

#[cfg(test)]
mod trimmed_boundary_tests {
    use super::*;

    #[test]
    fn fragment_failure_names_the_sketch_and_curve_without_internal_paths() {
        let sketch = "test:design:sketch#archive-marker";
        let id = "test:design:sketch-entity#archive-marker";
        let carrier = crate::design_history::tests::typed_region_carrier(
            sketch,
            id,
            "circle",
            json!({"center":{"u":0.,"v":0.},"radius":2.}),
        );
        let diameter = crate::design_history::tests::typed_region_carrier(
            sketch,
            "test:design:sketch-entity#diameter-marker",
            "line",
            json!({"start":{"u":-3.,"v":0.},"end":{"u":3.,"v":0.}}),
        );
        let design = json!({"sketches":[{"id":sketch,"name":"Section"}],"sketch_entities":[carrier, diameter]});
        let sketches = Sketches::new(&design);
        let region = json!({"outer":[{"entity":id,"fragment":{"index":0,"count":3}}],"holes":[]});
        let reason = sketches.resolve_region(sketch, &region).unwrap_err();
        assert!(reason.contains("Sketch \"Section\": curve 1"));
        assert!(reason.contains("at 3 points, but 2 were found"));
        assert!(!reason.contains("test:design:"));
        assert!(!reason.contains("archive-marker"));
    }

    #[test]
    fn trimmed_region_carriers_are_not_whole_sketch_loops() {
        let region = json!({"outer":[{"entity":"test:design:sketch-entity#a","interval":[0.,0.5]},
            {"entity":"test:design:sketch-entity#b","interval":[0.5,1.]}],"holes":[]});
        let selection = json!({"picks":{"kind":"named","value":[{"target":{
            "kind":"sketch_region","value":{"sketch":"test:design:sketch#1","region":region}}}]}});
        let carriers: Vec<_> = [("a", 0., 10.), ("b", 10., 0.)]
            .into_iter()
            .map(|(name, start, end)| {
                crate::design_history::tests::typed_region_carrier(
                    "test:design:sketch#1",
                    &format!("test:design:sketch-entity#{name}"),
                    "line",
                    json!({"start":{"u":start,"v":0.},"end":{"u":end,"v":0.}}),
                )
            })
            .collect();
        let design = json!({"sketch_entities":carriers,"features":[{"definition":{"operation":{"value":{
            "profile":selection}}}}]});
        let sketches = Sketches::new(&design);
        assert!(sketches.boundaries("test:design:sketch#1").is_empty());
        assert_eq!(
            sketches
                .selected(&selection, "test:design:sketch#1")
                .pointer("/value/regions/0/kind"),
            Some(&json!("trimmed"))
        );
        let selected = sketches.selected(&selection, "test:design:sketch#1");
        let boundary = selected.pointer("/value/regions/0/outer_boundary").unwrap();
        assert_eq!(boundary[0]["parameter_range"], json!([0., 0.5]));
        assert_eq!(boundary[1]["parameter_range"], json!([0.5, 1.]));
    }
}

#[cfg(test)]
mod principal_placement_tests {
    use super::*;

    #[test]
    fn sketches_on_principal_datums_keep_the_datum_frame() {
        for entity in ["xy_plane", "xz_plane", "yz_plane"] {
            let datum = super::super::datum::tests::principal(entity);
            let expected = super::super::datum::project(&datum).unwrap()["value"]["frame"].clone();
            let design = json!({"features":[datum], "sketches":[{"id":"s", "plane":{
                "kind":"placed", "inputs":[{
                    "role":{"subject":"whole","relation":{"kind":"coincident"}},
                    "reference":{"kind":"picks","value":{"at":{"kind":"input"},
                        "picks":{"kind":"named","value":[{"target":{
                            "kind":"datum","value":{"feature":"p"}}}]}}}
                }], "after":[], "resolved_in":{}
            }}]});
            let (row, _, _) = Sketches::new(&design).build("s").unwrap();
            assert_eq!(
                row["placement"],
                json!({"kind":"resolved","frame":expected})
            );

            let mut unstated = design.clone();
            unstated["sketches"][0]["plane"]["inputs"] = json!([]);
            let (row, _, _) = Sketches::new(&unstated).build("s").unwrap();
            assert_eq!(row["placement"]["kind"], "unresolved");

            let mut transformed = design.clone();
            transformed["sketches"][0]["plane"]["resolved"] = json!({
                "origin":{"x":2.,"y":3.,"z":4.},
                "x_axis":{"x":1.,"y":0.,"z":0.},
                "y_axis":{"x":0.,"y":1.,"z":0.},
                "z_axis":{"x":0.,"y":0.,"z":1.}});
            let (row, _, _) = Sketches::new(&transformed).build("s").unwrap();
            assert_eq!(
                row["placement"]["frame"]["origin"],
                json!({"x":2.,"y":3.,"z":4.})
            );
        }
    }
}

#[cfg(test)]
mod legacy_loop_tests {
    use super::*;
    #[test]
    fn complete_loops_keep_indices_and_trimmed_or_holed_regions_stay_regions() {
        let selected = json!({"kind":"sketch_regions","value":{"sketch":"s","regions":[
            {"kind":"loops","outer":0,"holes":[]}, {"kind":"loops","outer":1,"holes":[]}]}});
        assert_eq!(
            whole_loops_as_profiles(selected.clone()),
            json!({"kind":"sketch_profiles","value":{"sketch":"s","profiles":[0,1]}})
        );
        let trimmed =
            json!({"kind":"sketch_regions","value":{"sketch":"s","regions":[{"kind":"trimmed"}]}});
        assert_eq!(whole_loops_as_profiles(trimmed.clone()), trimmed);
        let holed = json!({"kind":"sketch_regions","value":{"sketch":"s","regions":[{"kind":"loops","outer":0,"holes":[1]}]}});
        assert_eq!(whole_loops_as_profiles(holed.clone()), holed);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod endpoint_annotation_tests {
    use super::*;
    #[test]
    fn points_do_not_change_boundaries_regardless_of_position_or_roles() {
        let (sketch, entities) = super::super::tests::square_sketch(1, 1);
        let curve = entities.first().unwrap().get("id").unwrap().clone();
        let mut point = json!({"id":"test:design:sketch-entity#annotation",
            "sketch":super::super::tests::sketch_id(1),"construction":false,
            "definition":{"kind":"free","value":{"kind":"point","value":{"u":23.0,"v":19.0}}},"roles":[]});
        for linked in [false, true] {
            if linked {
                point["definition"]["value"]["value"] = json!({"u":41.0,"v":37.0});
                point["roles"] = json!([{"of":curve,"role":{"kind":"start"}}]);
            }
            let mut all = entities.clone();
            all.push(point.clone());
            let design = json!({"sketches":[sketch],"sketch_entities":all});
            let sketches = Sketches::new(&design);
            let boundary = sketches.solid_boundary(&super::super::tests::sketch_id(1));
            let expected = json!(entities
                .iter()
                .map(|e| json!({"entity":e["id"]}))
                .collect::<Vec<_>>());
            assert_eq!(
                sketches
                    .curve_boundary(&super::super::tests::sketch_id(1), &expected)
                    .unwrap(),
                expected
            );
            assert_eq!(
                sketches
                    .curve_boundary(&super::super::tests::sketch_id(1), &boundary)
                    .unwrap(),
                expected
            );

            assert_eq!(
                sketches
                    .curve_boundary(&super::super::tests::sketch_id(1), &boundary)
                    .unwrap()
                    .as_array()
                    .unwrap()
                    .len(),
                4
            );
        }
    }
}

#[cfg(test)]
mod curve_kind_audit_tests {
    use super::*;

    #[test]
    fn exact_planar_conics_keep_their_kind_and_interval() {
        for (family, body) in [
            (
                "ellipse",
                json!({"center":{"u":0.,"v":0.},"major":[1.,0.],"radii":[4.,2.],"range":[0.2,1.2]}),
            ),
            (
                "parabola",
                json!({"vertex":{"u":0.,"v":0.},"axis":[1.,0.],"focal":2.,"range":[0.2,1.2]}),
            ),
            (
                "hyperbola",
                json!({"center":{"u":0.,"v":0.},"major":[1.,0.],"radii":[4.,2.],"range":[0.2,1.2]}),
            ),
        ] {
            let entity = crate::design_history::tests::typed_region_carrier(
                "test:design:sketch#1",
                "test:design:sketch-entity#1",
                family,
                body,
            );
            let row = entity_row(&entity, "test:design:sketch#1")
                .unwrap()
                .unwrap();
            assert_eq!(row["geometry"]["kind"], family);
            assert_eq!(row["geometry"]["bounds"], json!([0.2, 1.2]));
        }
    }

    #[test]
    fn spatial_curves_in_planar_sketches_name_the_actual_carrier() {
        for family in ["ellipse", "nurbs", "parabola", "hyperbola"] {
            let source = json!({"kind":"spatial","value":{"kind":"bounded","value":{
                "carrier":{"kind":family},"range":[0.,1.]}}});
            let reason = curve(&source).unwrap_err();
            assert!(reason.contains(family), "{reason}");
        }
    }

    #[test]
    fn only_internal_straight_retraces_match_a_convex_outline() {
        for (end, accepted) in [([2., 2.], true), ([3., 2.], false)] {
            let segments = [
                ([0., 0.], [2., 0.]),
                ([2., 0.], [2., 2.]),
                ([2., 2.], [0., 2.]),
                ([0., 2.], [0., 0.]),
                ([0., 0.], end),
            ];
            let entities: Vec<_> = segments
                .iter()
                .enumerate()
                .map(|(i, (a, b))| {
                    json!({
                        "id":format!("e{i}"),"sketch":"s","construction":false,
                        "definition":{"kind":"free","value":{"kind":"line","value":{
                            "start":{"u":a[0],"v":a[1]},"end":{"u":b[0],"v":b[1]}}}}
                    })
                })
                .collect();
            let design = json!({"sketch_entities":entities});
            let sketches = Sketches::new(&design);
            let boundary = json!([{"entity":"e0"},{"entity":"e1"},{"entity":"e2"},
            {"entity":"e3"},{"entity":"e4"},{"entity":"e4"}]);
            assert_eq!(
                sketches.retraced_outline("s", &boundary).is_some(),
                accepted
            );
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod native_helper_tests {
    use super::*;

    fn pick(entities: Vec<Value>, target: Value) -> Result<Value, String> {
        let id = super::super::tests::sketch_id(1);
        let design = json!({"sketches":[{"id":id,"loops":[]}],"sketch_entities":entities});
        Sketches::new(&design).profile_selection(
            &json!({"picks":{"kind":"named","value":[{"target":target}]}}),
            &id,
        )
    }

    /// A square with one point on its first corner, so the whole-sketch pick is filtered.
    fn square_and_point() -> Vec<Value> {
        let (_, mut entities) = super::super::tests::square_sketch(1, 1);
        let mut point = entities[0].clone();
        point["id"] = json!("point");
        point["construction"] = Value::Null;
        point["definition"] =
            json!({"kind":"free","value":{"kind":"point","value":{"u":0.,"v":0.}}});
        entities.push(point);
        entities
    }

    #[test]
    fn a_sketch_of_construction_curves_and_points_says_it_has_no_bounding_curve() {
        let mut entities = square_and_point();
        for entity in entities.iter_mut().take(3) {
            entity["construction"] = json!(true);
        }
        entities[3]["construction"] = json!(true);
        entities[3]["definition"] = json!({"kind":"defined","value":{
            "form":{"kind":"native","value":"creo:line"},"solved":null}});
        let whole = json!({"kind":"sketch","value":super::super::tests::sketch_id(1)});
        assert_eq!(
            pick(entities, whole).unwrap_err(),
            "its sketch has no curve that can bound a profile"
        );
    }

    #[test]
    fn a_loop_the_sketch_lacks_is_refused() {
        let region = json!({"kind":"sketch_loop_region","value":{
            "sketch":super::super::tests::sketch_id(1),"outer":1,"holes":[]}});
        assert_eq!(
            pick(square_and_point(), region).unwrap_err(),
            "it selects a sketch profile that does not exist"
        );
    }

    #[test]
    fn an_outline_whose_sides_cross_is_refused() {
        let mut entities = square_and_point();
        for (entity, (start, end)) in entities.iter_mut().zip([
            ([0., 0.], [10., 10.]),
            ([10., 10.], [10., 0.]),
            ([10., 0.], [0., 10.]),
            ([0., 10.], [0., 0.]),
        ]) {
            entity["definition"]["value"]["value"] = json!({
                "start":{"u":start[0],"v":start[1]},"end":{"u":end[0],"v":end[1]}});
        }
        let whole = json!({"kind":"sketch","value":super::super::tests::sketch_id(1)});
        assert!(pick(entities, whole).is_err());
    }

    fn selected(mut entities: Vec<Value>, form: &str) -> Result<Value, String> {
        entities.push(
            json!({"id":"helper", "sketch":super::super::tests::sketch_id(1),
            "construction":false,"roles":[],"definition":{"kind":"defined","value":{
                "form":{"kind":"native","value":form},"solved":null}}}),
        );
        let design = json!({"sketch_entities":entities});
        Sketches::new(&design).profile_selection(
            &json!({"picks":{"kind":"named","value":[{"target":{"kind":"sketch",
                "value":super::super::tests::sketch_id(1)}}]}}),
            &super::super::tests::sketch_id(1),
        )
    }

    #[test]
    fn whole_sketch_helpers_require_a_closed_solved_outline() {
        let (_, rectangle) = super::super::tests::square_sketch(1, 1);
        let mut circle = rectangle[0].clone();
        circle["definition"] = json!({"kind":"free","value":{"kind":"circle","value":{
            "center":{"u":0.,"v":0.},"radius":3.}}});
        for helper in ["creo:saved_dummy", "creo:point"] {
            for outline in [rectangle.clone(), vec![circle.clone()]] {
                let selection = selected(outline, helper).unwrap();
                assert_eq!(
                    selection["picks"]["value"][0]["target"]["kind"],
                    "sketch_region"
                );
            }
            let mut unsolved = rectangle.clone();
            unsolved[0]["definition"] = json!({"kind":"defined","value":{
                "form":{"kind":"native","value":"creo:line"},"solved":null}});
            assert!(selected(unsolved, helper)
                .unwrap_err()
                .contains("no solved geometry"));
            assert!(selected(rectangle.iter().skip(1).cloned().collect(), helper).is_err());
        }
        assert!(selected(rectangle.clone(), "creo:unknown").is_err());
        // A point forces proof of the remaining unknown operand too.
        let mut with_point = rectangle.clone();
        let mut point = rectangle[0].clone();
        point["id"] = json!("point");
        point["definition"] = json!({"kind":"free","value":{
            "kind":"point","value":{"u":0.,"v":0.}}});
        with_point.push(point);
        assert!(selected(with_point.clone(), "creo:unknown")
            .unwrap_err()
            .contains("no solved geometry"));
        assert!(selected(with_point, "sldprt:text")
            .unwrap_err()
            .ends_with("which states no content"));
    }
    #[test]
    fn dividing_lines_and_separate_rings_keep_whole_sketch_selection() {
        let (_, rectangle) = super::super::tests::square_sketch(1, 1);
        let mut divided = rectangle.clone();
        for (id, start, end) in [("d1", (0., 0.), (10., 10.)), ("d2", (10., 0.), (0., 10.))] {
            let mut line = rectangle[0].clone();
            line["id"] = json!(id);
            line["construction"] = json!(false);
            line["definition"]["value"]["value"] = json!({
                "start":{"u":start.0,"v":start.1},"end":{"u":end.0,"v":end.1}});
            divided.push(line);
        }
        let original = super::super::tests::whole_sketch(1)["picks"].clone();
        assert_eq!(
            selected(divided.clone(), "creo:point").unwrap()["picks"],
            original
        );
        divided[0]["definition"] = json!({"kind":"defined","value":{
            "form":{"kind":"native","value":"creo:line"},"solved":null}});
        assert!(selected(divided, "creo:point").is_err());
        let mut separate = rectangle.clone();
        for (i, mut line) in rectangle.into_iter().enumerate() {
            line["id"] = json!(format!("other{i}"));
            for endpoint in ["start", "end"] {
                let u = line["definition"]["value"]["value"][endpoint]["u"]
                    .as_f64()
                    .unwrap();
                line["definition"]["value"]["value"][endpoint]["u"] = json!(u + 30.);
            }
            separate.push(line);
        }
        assert_eq!(selected(separate, "creo:point").unwrap()["picks"], original);
    }

    /// One ring of lines through `corners`. The last line ends `slip` to the right of the
    /// corner it closes on.
    fn outline(name: &str, corners: &[(f64, f64)], slip: f64) -> Vec<Value> {
        let (_, square) = super::super::tests::square_sketch(1, 1);
        let count = corners.len();
        corners
            .iter()
            .zip(corners.iter().cycle().skip(1))
            .enumerate()
            .map(|(index, (start, end))| {
                let mut line = square[0].clone();
                line["id"] = json!(format!("{name}{index}"));
                line["construction"] = json!(false);
                let end_u = if index + 1 == count {
                    end.0 + slip
                } else {
                    end.0
                };
                line["definition"]["value"]["value"] = json!({
                    "start":{"u":start.0,"v":start.1},"end":{"u":end_u,"v":end.1}});
                line
            })
            .collect()
    }

    /// The sketch with a point at a line end, as a constraint on that end states one.
    fn with_end_point(mut entities: Vec<Value>) -> Vec<Value> {
        let mut point = entities[0].clone();
        point["id"] = json!("end");
        point["definition"] = json!({"kind":"free","value":{
            "kind":"point","value":{"u":7.,"v":7.}}});
        entities.push(point);
        entities
    }

    #[test]
    fn a_last_digit_difference_at_a_corner_keeps_the_ring_closed() {
        let original = super::super::tests::whole_sketch(1)["picks"].clone();
        let first = outline("a", &[(7., 7.), (13., 7.), (13., 16.), (7., 16.)], 0.);
        let corners = [(41., 7.), (47., 7.), (44., 12.)];
        // 41 + 4e-14 differs from 41 only in its last digits.
        let second = outline("b", &corners, 4e-14);
        let both = with_end_point([first.clone(), second].concat());
        assert_eq!(selected(both, "creo:point").unwrap()["picks"], original);
        // A gap that the boundary tolerance does not cover is still a gap.
        let open = with_end_point([first, outline("b", &corners, 1e-5)].concat());
        assert!(selected(open, "creo:point").is_err());
    }

    #[test]
    fn arrangements_that_enclose_something_else_keep_their_refusal() {
        let (_, square) = super::super::tests::square_sketch(1, 1);
        let line = |id: &str, start: (f64, f64), end: (f64, f64)| {
            let mut line = square[0].clone();
            line["id"] = json!(id);
            line["construction"] = json!(false);
            line["definition"]["value"]["value"] = json!({
                "start":{"u":start.0,"v":start.1},"end":{"u":end.0,"v":end.1}});
            line
        };
        let ring = |name: &str, corners: &[(f64, f64)]| -> Vec<Value> {
            corners
                .iter()
                .zip(corners.iter().cycle().skip(1))
                .enumerate()
                .map(|(index, (start, end))| line(&format!("{name}{index}"), *start, *end))
                .collect()
        };
        let box_of = |name: &str, low: f64, high: f64| {
            ring(name, &[(low, low), (high, low), (high, high), (low, high)])
        };
        // Every end point of these is shared by two lines.
        let bow_tie = ring("t", &[(0., 0.), (10., 10.), (0., 10.), (10., 0.)]);
        let twice = vec![
            line("a", (0., 0.), (10., 0.)),
            line("b", (10., 0.), (0., 0.)),
        ];
        let point = vec![line("a", (1., 1.), (1., 1.))];
        let nested = [
            box_of("a", 0., 30.),
            box_of("b", 5., 25.),
            box_of("c", 10., 20.),
        ]
        .concat();
        let touching = [box_of("a", 0., 10.), box_of("b", 10., 20.)].concat();
        let mut doubled_side = box_of("a", 0., 10.);
        doubled_side.push(line("again", (10., 0.), (0., 0.)));
        let nearly_touching = [box_of("a", 0., 10.), box_of("b", 10. + 1e-9, 20.)].concat();
        // Its box would be inside out, and so clear of everything.
        let mut negative = square[0].clone();
        negative["id"] = json!("circle");
        negative["definition"] = json!({"kind":"free","value":{"kind":"circle","value":{
            "center":{"u":5.,"v":5.},"radius":-40.}}});
        let negative_circle = [box_of("a", 0., 10.), vec![negative]].concat();
        // Two dividers, but one side of the outline is missing.
        let mut open = box_of("a", 0., 10.);
        open.pop();
        open.push(line("d1", (0., 0.), (10., 10.)));
        open.push(line("d2", (10., 0.), (0., 10.)));
        for (outline, name) in [
            (bow_tie, "bow tie"),
            (twice, "one line twice"),
            (point, "no length"),
            (nested, "nested rings"),
            (touching, "touching rings"),
            (nearly_touching, "rings with no real gap"),
            (negative_circle, "negative radius"),
            (doubled_side, "doubled side"),
            (open, "missing side"),
        ] {
            let refused = selected(outline, "creo:point");
            assert!(refused.is_err(), "{name}");
            if name == "nested rings" {
                assert_eq!(
                    refused.unwrap_err(),
                    "its sketch has loops nested inside holes; this is not supported yet"
                );
            }
        }
        // A divided box beside a plain one: both are whole.
        let mut kept = [box_of("a", 0., 10.), box_of("b", 20., 30.)].concat();
        kept.push(line("d", (0., 0.), (10., 10.)));
        assert!(selected(kept, "creo:point").is_ok());
    }

    #[test]
    fn a_hole_and_separate_loops_stay_proved_beside_a_helper() {
        let (sketch, square) = super::super::tests::square_sketch(1, 1);
        let circle = |id: &str, u: f64, radius: f64| {
            let mut circle = square[0].clone();
            circle["id"] = json!(id);
            circle["definition"] = json!({"kind":"free","value":{"kind":"circle","value":{
                "center":{"u":u,"v":5.},"radius":radius}}});
            circle
        };
        let loops = |mut entities: Vec<Value>| {
            entities.push(
                json!({"id":"helper", "sketch":super::super::tests::sketch_id(1),
                "definition":{"kind":"defined","value":{
                    "form":{"kind":"native","value":"creo:point"}}},"roles":[]}),
            );
            let design = json!({"sketches":[sketch.clone()],"sketch_entities":entities});
            Sketches::new(&design)
                .boundaries(&super::super::tests::sketch_id(1))
                .len()
        };
        let holed = [square.clone(), vec![circle("hole", 5., 2.)]].concat();
        let picked = selected(holed.clone(), "creo:point").unwrap();
        assert_eq!(
            picked["picks"]["value"][0]["target"]["kind"],
            "sketch_region"
        );
        assert_eq!(loops(holed), 2);
        let apart = [square.clone(), vec![circle("beside", 30., 2.)]].concat();
        assert_eq!(
            selected(apart.clone(), "creo:point").unwrap()["picks"],
            super::super::tests::whole_sketch(1)["picks"]
        );
        assert_eq!(loops(apart), 2);
        // Two circles that cross prove no loop, and neither stands for the sketch alone.
        assert_eq!(loops(vec![circle("a", 0., 3.), circle("b", 4., 3.)]), 0);
    }

    #[test]
    fn native_points_must_only_reference_construction_endpoints() {
        let (_, mut entities) = super::super::tests::square_sketch(1, 1);
        let mut point = json!({"id":"point", "sketch":super::super::tests::sketch_id(1),
            "definition":{"kind":"defined","value":{"form":{"kind":"native",
                "value":"creo:point"},"solved":null}},
            "roles":[{"of":entities[0]["id"],"role":{"kind":"start"}}]});
        entities.push(point.clone());
        assert!(selected(entities.clone(), "creo:saved_dummy").is_err());
        let _ = entities.pop();
        let mut axis = entities[0].clone();
        axis["id"] = json!("axis");
        axis["construction"] = json!(true);
        axis["definition"] = json!({"kind":"defined","value":{
            "form":{"kind":"native","value":"creo:line"},"solved":null}});
        point["roles"][0]["of"] = json!("axis");
        entities.extend([axis, point]);
        assert!(selected(entities, "creo:saved_dummy").is_ok());
    }
    #[test]
    fn projected_loop_table_uses_the_same_helper_filter_as_selection() {
        let (sketch, rectangle) = super::super::tests::square_sketch(1, 1);
        let mut circle = rectangle[0].clone();
        circle["definition"] = json!({"kind":"free","value":{"kind":"circle","value":{
            "center":{"u":0.,"v":0.},"radius":3.}}});
        for mut entities in [rectangle, vec![circle]] {
            entities.push(
                json!({"id":"helper", "sketch":super::super::tests::sketch_id(1),
                "definition":{"kind":"defined","value":{
                    "form":{"kind":"native","value":"creo:point"}}},"roles":[]}),
            );
            let design = json!({"sketches":[sketch],"sketch_entities":entities});
            let sketches = Sketches::new(&design);
            assert_eq!(
                sketches
                    .boundaries(&super::super::tests::sketch_id(1))
                    .len(),
                1
            );
            let (row, _, _) = sketches.build(&super::super::tests::sketch_id(1)).unwrap();
            assert_eq!(row["profiles"].as_array().unwrap().len(), 1);
        }
    }
}

/// Sketches whose curves cross, as Onshape cuts them into regions.
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod crossed_sketch_tests {
    use super::*;
    use std::f64::consts::{PI, TAU};

    const ONSHAPE: &str = "onshape:model:sketch#s";

    fn entity(id: &str, geometry: Value) -> Value {
        json!({"id":id,"construction":false,"definition":{"kind":"free","value":geometry}})
    }

    fn line(id: &str, start: (f64, f64), end: (f64, f64)) -> Value {
        entity(
            id,
            json!({"kind":"line","value":{"start":{"u":start.0,"v":start.1},
                "end":{"u":end.0,"v":end.1}}}),
        )
    }

    fn circle(id: &str, u: f64, radius: f64) -> Value {
        entity(
            id,
            json!({"kind":"circle","value":{"center":{"u":u,"v":0.},"radius":radius}}),
        )
    }

    fn ring(name: &str, corners: &[(f64, f64)]) -> Vec<Value> {
        corners
            .iter()
            .zip(corners.iter().cycle().skip(1))
            .enumerate()
            .map(|(index, (start, end))| line(&format!("{name}{index}"), *start, *end))
            .collect()
    }

    fn rectangle(name: &str, low: (f64, f64), high: (f64, f64)) -> Vec<Value> {
        ring(name, &[low, (high.0, low.1), high, (low.0, high.1)])
    }

    /// A design of one sketch. Every Onshape sketch also states points.
    fn design(sketch: &str, mut entities: Vec<Value>) -> Value {
        entities.push(entity(
            "point",
            json!({"kind":"point","value":{"u":0.,"v":0.}}),
        ));
        for entity in &mut entities {
            entity["sketch"] = json!(sketch);
        }
        json!({"sketches":[{"id":sketch}],"sketch_entities":entities})
    }

    fn pick(target: Value) -> Value {
        json!({"picks":{"kind":"named","value":[{"target":target}]}})
    }

    fn whole(sketch: &str, entities: Vec<Value>) -> Result<Value, String> {
        let selection = pick(json!({"kind":"sketch","value":sketch}));
        let design = design(sketch, entities);
        let sketches = Sketches::new(&design);
        let selected = sketches.profile_selection(&selection, sketch)?;
        Ok(sketches.selected_regions(&selected, sketch, true))
    }

    /// The pieces of the one region picked, by curve, with their parameter ranges.
    fn region(entities: Vec<Value>, outer: &[(&str, u64, u64)]) -> BTreeMap<String, [f64; 2]> {
        let outer: Vec<Value> = outer
            .iter()
            .map(|(id, index, count)| json!({"entity":id,"fragment":{"index":index,"count":count}}))
            .collect();
        let selection = pick(json!({"kind":"sketch_region","value":{"sketch":ONSHAPE,
            "region":{"outer":outer,"holes":[]}}}));
        let design = design(ONSHAPE, entities);
        let sketches = Sketches::new(&design);
        let selected = sketches.profile_selection(&selection, ONSHAPE).unwrap();
        let selected = sketches.selected_regions(&selected, ONSHAPE, true);
        let regions = selected["value"]["regions"].as_array().unwrap();
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0]["kind"], "trimmed");
        assert_eq!(regions[0]["hole_boundaries"], json!([]));
        regions[0]["outer_boundary"]
            .as_array()
            .unwrap()
            .iter()
            .map(|piece| {
                let range = &piece["parameter_range"];
                (
                    piece["entity"].as_str().unwrap().to_owned(),
                    [range[0].as_f64().unwrap(), range[1].as_f64().unwrap()],
                )
            })
            .collect()
    }

    fn assert_pieces(found: &BTreeMap<String, [f64; 2]>, expected: &[(&str, [f64; 2])]) {
        assert_eq!(found.len(), expected.len());
        for (id, range) in expected {
            let piece = found[*id];
            assert!(
                (piece[0] - range[0]).abs() < 1e-9 && (piece[1] - range[1]).abs() < 1e-9,
                "{id}: {piece:?} is not {range:?}"
            );
        }
    }

    #[test]
    fn a_region_of_crossing_curves_is_bounded_by_pieces() {
        // Radius 5 and centers 6 apart: the circles cross at u = 3, v = 4 and -4.
        let circles = || vec![circle("a", 0., 5.), circle("b", 6., 5.)];
        let half = 4f64.atan2(3.);
        let near_side = ("b", [PI - half, PI + half]);
        assert_pieces(
            &region(circles(), &[("a", 1, 2), ("b", 0, 2)]),
            &[("a", [TAU - half, TAU + half]), near_side],
        );
        // The first circle without the lens.
        assert_pieces(
            &region(circles(), &[("a", 0, 2), ("b", 0, 2)]),
            &[("a", [half, TAU - half]), near_side],
        );
        // A 10 by 10 square cut at u = 4 by a line from v = -2 to 12, left part selected.
        let mut cut = rectangle("s", (0., 0.), (10., 10.));
        cut.push(line("cut", (4., -2.), (4., 12.)));
        assert_pieces(
            &region(
                cut,
                &[("s0", 0, 2), ("cut", 1, 3), ("s2", 1, 2), ("s3", 0, 1)],
            ),
            &[
                ("s0", [0., 0.4]),
                ("cut", [2. / 14., 12. / 14.]),
                ("s2", [0.6, 1.]),
                ("s3", [0., 1.]),
            ],
        );
    }

    #[test]
    fn crossing_outlines_stay_a_whole_sketch_pick() {
        let overlapping = || {
            [
                rectangle("a", (0., 0.), (12., 7.)),
                rectangle("b", (9., 3.), (17., 15.)),
            ]
            .concat()
        };
        let plus = [
            rectangle("a", (0., 4.), (10., 6.)),
            rectangle("b", (4., 0.), (6., 10.)),
        ]
        .concat();
        let mut round = rectangle("a", (0., -5.), (10., 5.));
        round.push(circle("b", 10., 3.));
        for (outlines, name) in [
            (overlapping(), "rectangles"),
            (plus, "plus"),
            (vec![circle("a", 0., 5.), circle("b", 6., 5.)], "circles"),
            (round, "rectangle and circle"),
        ] {
            assert_eq!(
                whole(ONSHAPE, outlines),
                Ok(json!({"kind":"sketch","value":ONSHAPE})),
                "{name}"
            );
        }
        // Only Onshape's whole-sketch query is known to take the overlap too.
        assert!(whole("test:design:sketch#1", overlapping())
            .unwrap_err()
            .contains("does not say which of the regions"));
    }

    #[test]
    fn crossings_that_prove_no_outline_keep_their_refusal() {
        let bow_tie = || ring("t", &[(0., 0.), (10., 10.), (0., 10.), (10., 0.)]);
        let bars = [
            rectangle("a", (0., 1.), (10., 2.)),
            rectangle("b", (0., 8.), (10., 9.)),
            rectangle("c", (1., 0.), (2., 10.)),
            rectangle("d", (8., 0.), (9., 10.)),
        ]
        .concat();
        let mut inside = [
            rectangle("a", (0., -7.), (22., 7.)),
            rectangle("b", (18., 1.), (33., 16.)),
        ]
        .concat();
        inside.push(circle("c", 8., 2.));
        for (outlines, name) in [
            (bow_tie(), "bow tie"),
            (
                [bow_tie(), rectangle("a", (5., 2.), (20., 4.))].concat(),
                "bow tie across a rectangle",
            ),
            (bars, "a gap between the bars"),
            (inside, "a circle inside"),
            (
                vec![circle("a", 0., 5.), circle("b", 10., 5.)],
                "circles that touch",
            ),
            (
                [
                    rectangle("a", (0., 0.), (10., 10.)),
                    rectangle("b", (5., 0.), (20., 5.)),
                ]
                .concat(),
                "sides along each other",
            ),
        ] {
            let reason = whole(ONSHAPE, outlines).unwrap_err();
            assert!(!reason.is_empty(), "{name}");
        }
        assert!(whole(ONSHAPE, bow_tie())
            .unwrap_err()
            .contains("two boundary curves cross or touch between their ends"));
    }
}
