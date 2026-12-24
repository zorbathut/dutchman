//! Planes, axes, points and sketches of other components that a part's steps use.
//!
//! A step may use what another component or the design's root holds (designing in the context
//! of an assembly). The part takes it over as its own, moved from that component's coordinates
//! into the part's by where both components are when the step runs. A part never takes one
//! over at a position the design does not state.

use std::collections::{BTreeMap, BTreeSet};

use cadmpeg_ir::design::feature::Feature;
use cadmpeg_ir::CadIr;
use serde_json::Value;

use super::{definition_key, scope, strings, transform, MAX_DEPTH};
use crate::design_history::references::{self, Target};
use crate::design_history::ScopeHistory;
use crate::placement::{compose, inverse, rigid, Placement3x4, IDENTITY};

/// What the references of a design's steps are looked up in, read once for all its parts.
pub(super) struct Lookup {
    /// The sketch of every sketch curve and point.
    sketch_of: BTreeMap<String, String>,
    /// The datum features, and the sketch each sketch feature builds.
    datums: BTreeSet<String>,
    built: BTreeMap<String, String>,
    /// The steps that can move components, joints and captured positions, each with the group of
    /// occurrences it can move. `None` for a step that doesn't state which.
    movers: BTreeMap<String, Option<usize>>,
    /// The group of every occurrence a joint holds: joints carry a movement on to one another, so
    /// those that share an occurrence have one group.
    groups: BTreeMap<String, usize>,
    /// The occurrences the design states, whose identities the joints use.
    occurrences: BTreeSet<String>,
    /// The occurrences for which a stored state states another place than the design's own.
    posed: BTreeSet<String>,
}

/// The datums and sketches a step needs to be there.
#[derive(Default)]
pub(super) struct Needs {
    pub datums: BTreeSet<String>,
    pub sketches: BTreeSet<String>,
}

impl Lookup {
    pub fn new(ir: &CadIr) -> Result<Self, String> {
        let mut lookup = Self {
            sketch_of: ir
                .design
                .sketch_entities
                .iter()
                .map(|entity| {
                    (
                        entity.id.as_str().to_owned(),
                        entity.sketch.as_str().to_owned(),
                    )
                })
                .collect(),
            datums: BTreeSet::new(),
            built: BTreeMap::new(),
            movers: BTreeMap::new(),
            groups: BTreeMap::new(),
            occurrences: ir
                .model
                .occurrences
                .iter()
                .map(|row| row.id.as_str().to_owned())
                .collect(),
            posed: BTreeSet::new(),
        };
        let mut joints: Vec<(String, BTreeSet<String>)> = Vec::new();
        for feature in &ir.design.features {
            let id = feature.id.as_str().to_owned();
            let row = serde_json::to_value(&feature.definition).map_err(|err| err.to_string())?;
            let text = |path: &str| row.pointer(path).and_then(Value::as_str);
            match text("/operation/kind") {
                Some("datum") => {
                    lookup.datums.insert(id);
                }
                Some("sketch") => {
                    if let Some(sketch) = text("/operation/value") {
                        lookup.built.insert(id, sketch.to_owned());
                    }
                }
                Some("joint") => {
                    let mut named = Vec::new();
                    strings(&row, &mut named);
                    let mut held: BTreeSet<String> = named
                        .into_iter()
                        .filter(|name| lookup.occurrences.contains(*name))
                        .map(str::to_owned)
                        .collect();
                    // The other side is the design's root, or was not read.
                    if held.len() < 2 {
                        held.insert(UNREAD.to_owned());
                    }
                    joints.push((id, held));
                }
                Some("native") if text("/operation/value/kind") == Some("f3d:Position") => {
                    lookup.movers.insert(id, None);
                }
                Some("unresolved") if text("/operation/value/family") == Some("joint") => {
                    lookup.movers.insert(id, None);
                }
                _ => {}
            }
        }
        lookup.join(&joints);
        let evaluated = ir
            .design
            .evaluations
            .iter()
            .filter_map(|evaluation| evaluation.content.as_ref())
            .flat_map(|content| content.delta.poses.keys());
        let current = ir
            .design
            .scopes
            .iter()
            .flat_map(|scope| &scope.current)
            .flat_map(|state| state.poses.keys());
        for path in evaluated.chain(current) {
            let path = serde_json::to_value(path).map_err(|err| err.to_string())?;
            let mut ids = Vec::new();
            strings(&path, &mut ids);
            lookup.posed.extend(ids.into_iter().map(str::to_owned));
        }
        Ok(lookup)
    }

    /// Groups the occurrences that `joints` hold together, directly or through one another.
    fn join(&mut self, joints: &[(String, BTreeSet<String>)]) {
        let mut holding: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (at, (_, held)) in joints.iter().enumerate() {
            for id in held {
                holding.entry(id.as_str()).or_default().push(at);
            }
        }
        for (first, (_, held)) in joints.iter().enumerate() {
            let mut pending: Vec<&str> = held.iter().map(String::as_str).collect();
            while let Some(id) = pending.pop() {
                if self.groups.contains_key(id) {
                    continue;
                }
                self.groups.insert(id.to_owned(), first);
                let others = holding.get(id).into_iter().flatten();
                pending.extend(
                    others
                        .filter_map(|at| joints.get(*at))
                        .flat_map(|(_, held)| held.iter().map(String::as_str)),
                );
            }
        }
        for (step, held) in joints {
            let group = held.first().and_then(|id| self.groups.get(id)).copied();
            self.movers.insert(step.clone(), group);
        }
    }

    /// Whether the step `id` can move one of the occurrences `chain`.
    fn can_move(&self, id: &str, chain: &BTreeSet<&str>) -> bool {
        match self.movers.get(id) {
            None => false,
            Some(None) => true,
            Some(group) => {
                // An occurrence known by another identity can be any of those the joints hold.
                chain.iter().any(|held| !self.occurrences.contains(*held))
                    || std::iter::once(&UNREAD)
                        .chain(chain)
                        .any(|held| self.groups.get(*held) == group.as_ref())
            }
        }
    }

    /// The datums and sketches the step `feature` needs. What a step states the solved result of
    /// (an extrude's end plane, a sketch's plane, a projected curve) it does not need.
    pub fn needs(&self, ir: &CadIr, feature: &Feature) -> Result<Needs, String> {
        let row = serde_json::to_value(feature).map_err(|err| err.to_string())?;
        let own = self.built.get(feature.id.as_str());
        let sketch = own
            .and_then(|id| ir.design.sketches.iter().find(|s| s.id.as_str() == id))
            .map(serde_json::to_value)
            .transpose()
            .map_err(|err| err.to_string())?;
        // Only an unsolved projection needs its source, and a curve without a solved form is
        // not drawn, so the sketch's curves add nothing here.
        let mut needs = Needs::default();
        for reference in references::of(&row, sketch.as_ref(), std::iter::empty::<&Value>()) {
            if reference.solved {
                continue;
            }
            match reference.target {
                Target::Feature(id) if self.datums.contains(&id) => {
                    needs.datums.insert(id);
                }
                Target::Feature(id) => {
                    needs.sketches.extend(self.built.get(&id).cloned());
                }
                Target::Sketch(id) | Target::SketchPart(id) => {
                    needs.sketches.insert(id);
                }
                Target::SketchEntity(id) => {
                    needs.sketches.extend(self.sketch_of.get(&id).cloned());
                }
            }
        }
        if let Some(own) = own {
            needs.sketches.remove(own);
        }
        Ok(needs)
    }

    /// The sketch the sketch feature `id` builds.
    pub fn sketch_of_step(&self, id: &str) -> Option<&str> {
        self.built.get(id).map(String::as_str)
    }

    /// Whether components can have been somewhere else when `step` ran than they are at the end:
    /// a joint or a captured position that can move one of the occurrences `chain` follows it, or
    /// stands in the other history that holds `datum`, whose order against this one is not
    /// stated, or a stored state states another place for one of them.
    fn moved_since(
        &self,
        histories: &[ScopeHistory],
        (step, datum): (&str, &str),
        chain: &BTreeSet<&str>,
    ) -> bool {
        if chain.iter().any(|id| self.posed.contains(*id)) {
            return true;
        }
        let holds = |history: &&ScopeHistory, id: &str| history.members.iter().any(|m| m == id);
        let own = histories.iter().find(|history| holds(history, step));
        let after = own.is_none_or(|history| {
            history
                .members
                .iter()
                .skip_while(|id| *id != step)
                .any(|id| self.can_move(id, chain))
        });
        let other = histories
            .iter()
            .filter(|history| own.is_none_or(|own| own.definition != history.definition))
            .find(|history| holds(history, datum));
        after
            || other
                .is_some_and(|history| history.members.iter().any(|id| self.can_move(id, chain)))
    }

    /// How a datum of the component `there` moves into the coordinates of `here`, for `step`.
    pub fn movement(
        &self,
        histories: &[ScopeHistory],
        occurrences: &[Value],
        (step, datum): (&str, &str),
        here: (Option<&str>, Option<Placement3x4>),
        there: (Option<&str>, Option<Placement3x4>),
    ) -> Result<Placement3x4, String> {
        let from = placed_once(occurrences, there, OWNER)?;
        let to = placed_once(occurrences, here, PART)?;
        if super::poses::close(&from, &to) {
            return Ok(IDENTITY);
        }
        let chain = chains(occurrences, [here.0, there.0]);
        if self.moved_since(histories, (step, datum), &chain) {
            return Err(MOVED.to_owned());
        }
        between(&to, &from).ok_or_else(|| SCALED.to_owned())
    }

    /// Whether the components can have been apart when `step` ran, though they are at one place
    /// now and [`Self::movement`] takes them as such.
    pub fn met_since(
        &self,
        histories: &[ScopeHistory],
        occurrences: &[Value],
        (step, datum): (&str, &str),
        components: [Option<&str>; 2],
    ) -> bool {
        let chain = chains(occurrences, components);
        self.moved_since(histories, (step, datum), &chain)
    }

    /// Every way a solved plane of the component `there` can move into the coordinates of `here`
    /// for `step`, by the places the two have now, and whether that settles it.
    pub fn places(
        &self,
        histories: &[ScopeHistory],
        occurrences: &[Value],
        (step, datum): (&str, &str),
        here: (Option<&str>, Option<Placement3x4>),
        there: (Option<&str>, Option<Placement3x4>),
    ) -> Places {
        let chain = chains(occurrences, [here.0, there.0]);
        let moved = self.moved_since(histories, (step, datum), &chain);
        let all = |(id, one): (Option<&str>, Option<Placement3x4>)| match (one, id) {
            (Some(one), _) => Some(vec![one]),
            (None, Some(id)) => worlds(occurrences, id),
            (None, None) => None,
        };
        let why = placed_once(occurrences, there, OWNER)
            .and_then(|_| placed_once(occurrences, here, PART))
            .err();
        let mut now: Vec<Placement3x4> = Vec::new();
        if let (Some(from), Some(to)) = (all(there), all(here)) {
            if from.len().saturating_mul(to.len()) <= MAX_PLACES {
                for to in &to {
                    for from in &from {
                        let Some(by) = between(to, from) else {
                            return Places::unknown(SCALED.to_owned());
                        };
                        if !now.iter().any(|held| super::poses::close(held, &by)) {
                            now.push(by);
                        }
                    }
                }
            }
        }
        if now.is_empty() {
            return Places::unknown(why.unwrap_or_else(|| MOVED.to_owned()));
        }
        Places {
            now,
            settled: !moved,
            why: if moved { Some(MOVED.to_owned()) } else { why },
        }
    }
}

const SCALED: &str = "one of the components is scaled or mirrored where it is placed";
const MOVED: &str =
    "the components can have moved after this step, and the design doesn't state where they were";
const OWNER: &str = "the component it belongs to";
const PART: &str = "this part's component";

/// Stands for the side of a joint that names no occurrence.
const UNREAD: &str = "";

/// The most ways two repeated components can lie to each other that are looked at.
const MAX_PLACES: usize = 1_000;

/// The ways a component can lie to another.
pub(super) struct Places {
    /// By where both are now, each way once. Empty when that isn't known.
    pub now: Vec<Placement3x4>,
    /// Whether they were at one of these when the step ran.
    pub settled: bool,
    /// Why one way isn't certain, when it isn't.
    pub why: Option<String>,
}

impl Places {
    /// The one certain way.
    pub fn sure(by: Placement3x4) -> Self {
        Self {
            now: vec![by],
            settled: true,
            why: None,
        }
    }

    fn unknown(why: String) -> Self {
        Self {
            now: Vec::new(),
            settled: false,
            why: Some(why),
        }
    }
}

/// The movement from the coordinates of a component at `from` into those of one at `to`. `None`
/// when it isn't rigid.
fn between(to: &Placement3x4, from: &Placement3x4) -> Option<Placement3x4> {
    if super::poses::close(from, to) {
        return Some(IDENTITY);
    }
    // A placement that scales or mirrors has no inverse this reads.
    let (_, mirrored) = rigid(to).ok()?;
    match rigid(&compose(&inverse(to), from)) {
        Ok((movement, false)) if !mirrored => Some(movement),
        _ => None,
    }
}

/// The one place of a component, or why it has none. `whose` says which component it is.
fn placed_once(
    occurrences: &[Value],
    (id, world): (Option<&str>, Option<Placement3x4>),
    whose: &str,
) -> Result<Placement3x4, String> {
    world.ok_or_else(|| {
        let chain = id.map_or_else(Vec::new, |id| chain(occurrences, id));
        let placed = occurrences
            .iter()
            .filter(|row| scope(row) == Some("local") && definition_key(row) == id)
            .count();
        if placed == 0 {
            format!("the design doesn't state where {whose} is")
        } else if chain.iter().any(|row| transform(row).is_err()) {
            SCALED.to_owned()
        } else {
            format!("{whose}, or one that holds it, is placed more than once")
        }
    })
}

/// Every place of the component `definition`. `None` when one can't be read, or when a component
/// that holds it is placed where the occurrences don't list it.
fn worlds(occurrences: &[Value], definition: &str) -> Option<Vec<Placement3x4>> {
    let local = |id: &str| {
        occurrences
            .iter()
            .filter(|row| scope(row) == Some("local") && definition_key(row) == Some(id))
            .collect::<Vec<_>>()
    };
    let mut found = Vec::new();
    let mut holders: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for row in local(definition) {
        found.push(super::sketch_instance::world(occurrences, row)?);
        for above in upwards(occurrences, row).into_iter().skip(1) {
            if let (Some(key), Some(id)) = (
                definition_key(above),
                above.get("id").and_then(Value::as_str),
            ) {
                holders.entry(key).or_default().insert(id);
            }
        }
    }
    let listed = holders
        .iter()
        .all(|(id, rows)| local(id).len() <= rows.len());
    (listed && !found.is_empty()).then_some(found)
}

/// The occurrences that place the components `definitions`, and those around them.
fn chains<'a>(occurrences: &'a [Value], definitions: [Option<&str>; 2]) -> BTreeSet<&'a str> {
    occurrences
        .iter()
        .filter(|row| definition_key(row).is_some_and(|key| definitions.contains(&Some(key))))
        .flat_map(|row| upwards(occurrences, row))
        .filter_map(|row| row.get("id").and_then(Value::as_str))
        .collect()
}

/// The occurrence that places component `definition`, and those around it.
fn chain<'a>(occurrences: &'a [Value], definition: &str) -> Vec<&'a Value> {
    occurrences
        .iter()
        .find(|row| definition_key(row) == Some(definition))
        .map_or_else(Vec::new, |row| upwards(occurrences, row))
}

/// The occurrence `row` and those around it.
fn upwards<'a>(occurrences: &'a [Value], row: &'a Value) -> Vec<&'a Value> {
    let mut found = Vec::new();
    let mut row = Some(row);
    while let Some(current) = row.filter(|_| found.len() < MAX_DEPTH) {
        found.push(current);
        row = current
            .pointer("/parent/occurrence")
            .and_then(Value::as_str)
            .and_then(|parent| {
                occurrences
                    .iter()
                    .find(|row| row.get("id").and_then(Value::as_str) == Some(parent))
            });
    }
    found
}

/// Whether the constraints and dimensions of `sketch` use its own curves only, none of them
/// taken from other geometry. Then they hold in any part the sketch is taken over into.
pub(super) fn dimensions_stand_alone(ir: &CadIr, sketch: &str) -> Result<bool, String> {
    let mut own: BTreeSet<&str> = BTreeSet::new();
    for entity in &ir.design.sketch_entities {
        if entity.sketch.as_str() != sketch {
            continue;
        }
        own.insert(entity.id.as_str());
        let row = serde_json::to_value(&entity.definition).map_err(|err| err.to_string())?;
        if row.pointer("/value/form/kind").and_then(Value::as_str) == Some("derived") {
            return Ok(false);
        }
    }
    let elsewhere: BTreeSet<&str> = ir
        .design
        .sketch_entities
        .iter()
        .map(|entity| entity.id.as_str())
        .chain(ir.design.features.iter().map(|feature| feature.id.as_str()))
        .chain(ir.design.sketches.iter().map(|row| row.id.as_str()))
        .filter(|id| !own.contains(id) && *id != sketch)
        .collect();
    for constraint in &ir.design.sketch_constraints {
        if constraint.sketch.as_str() != sketch {
            continue;
        }
        let row = serde_json::to_value(constraint).map_err(|err| err.to_string())?;
        // An operand that is no curve of the sketch picks other geometry.
        let mut ids = Vec::new();
        strings(row.get("relation").unwrap_or(&Value::Null), &mut ids);
        if ids.iter().any(|id| elsewhere.contains(id)) || picks(&row) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether a pick of other geometry is anywhere in `value`.
fn picks(value: &Value) -> bool {
    match value {
        Value::Array(values) => values.iter().any(picks),
        Value::Object(fields) => fields.contains_key("picks") || fields.values().any(picks),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn lookup(joints: &[(&str, &[&str])]) -> Lookup {
        let mut lookup = Lookup {
            sketch_of: BTreeMap::new(),
            datums: BTreeSet::new(),
            built: BTreeMap::new(),
            movers: BTreeMap::from([("capture".to_owned(), None)]),
            groups: BTreeMap::new(),
            occurrences: ["block", "arm", "hand", "left", "right"]
                .map(str::to_owned)
                .into(),
            posed: BTreeSet::new(),
        };
        let joints: Vec<_> = joints
            .iter()
            .map(|(id, held)| {
                let held = held.iter().map(|id| (*id).to_owned()).collect();
                ((*id).to_owned(), held)
            })
            .collect();
        lookup.join(&joints);
        lookup
    }

    #[test]
    fn a_joint_moves_only_what_joints_connect_to_it() {
        let lookup = lookup(&[
            ("near", &["block", "arm"]),
            ("far", &["arm", "hand"]),
            ("apart", &["left", "right"]),
        ]);
        let block = BTreeSet::from(["block"]);
        assert!(lookup.can_move("near", &block));
        // The hand moves the arm, and the arm the block.
        assert!(lookup.can_move("far", &block));
        assert!(!lookup.can_move("apart", &block));
        assert!(lookup.can_move("apart", &BTreeSet::from(["right"])));
        assert!(lookup.can_move("apart", &BTreeSet::from(["renamed"])));
        // A captured position doesn't say what it holds, and a sketch moves nothing.
        assert!(lookup.can_move("capture", &block));
        assert!(!lookup.can_move("sketch", &block));
    }

    #[test]
    fn a_joint_with_an_unread_side_can_move_anything() {
        let lookup = lookup(&[("open", &["left", UNREAD]), ("on", &["left", "right"])]);
        let block = BTreeSet::from(["block"]);
        assert!(lookup.can_move("open", &block));
        assert!(lookup.can_move("on", &block));
    }

    #[test]
    fn a_repeated_component_has_every_place_it_is_put_at() {
        let row = |id: &str, definition: &str, parent: Option<&str>, x: f64| {
            json!({"id": id, "prototype": {"kind": "local", "definition": definition},
                "parent": parent.map_or(json!({"kind": "root"}),
                    |id| json!({"kind": "occurrence", "occurrence": id})),
                "transform": [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]})
        };
        let mut rows = vec![
            row("block-1", "block", None, 0.0),
            row("block-2", "block", None, 40.0),
            row("holder-1", "holder", None, 5.0),
            row("inner", "inner", Some("holder-1"), 1.0),
        ];
        let x = |found: Option<Vec<Placement3x4>>| {
            found.map(|rows| rows.iter().map(|[[.., x], ..]| *x).collect::<Vec<_>>())
        };
        assert_eq!(x(worlds(&rows, "block")), Some(vec![0.0, 40.0]));
        assert_eq!(x(worlds(&rows, "inner")), Some(vec![6.0]));
        // A second holder whose content isn't listed leaves the places open.
        rows.push(row("holder-2", "holder", None, 90.0));
        assert_eq!(x(worlds(&rows, "inner")), None);
        assert_eq!(x(worlds(&rows, "nothing")), None);
    }
}
