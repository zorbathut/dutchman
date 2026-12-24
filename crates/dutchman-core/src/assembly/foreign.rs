//! Planes, axes, points and sketches of other components that a part's steps use.
//!
//! A step may use what another component or the design's root holds (designing in the context
//! of an assembly). The part takes it over as its own, moved from that component's coordinates
//! into the part's by where both components are when the step runs. A part never takes one
//! over at a position the design does not state.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use cadmpeg_ir::design::feature::{Feature, FeatureDefinition};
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
    /// The group of every occurrence that a joint or a rigid group holds: they carry a movement on
    /// to one another, so those that share an occurrence have one group.
    groups: BTreeMap<String, usize>,
    /// Whether a joint or a rigid group was not read at all: it can connect any two occurrences.
    open: bool,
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
            open: false,
            occurrences: ir
                .model
                .occurrences
                .iter()
                .map(|row| row.id.as_str().to_owned())
                .collect(),
            posed: BTreeSet::new(),
        };
        let mut placed: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for row in &ir.model.occurrences {
            placed
                .entry(row.prototype.as_str())
                .or_default()
                .push(row.id.as_str());
        }
        let mut joints: Vec<BTreeSet<String>> = Vec::new();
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
                Some("joint" | "rigid_group" | "unresolved") => {
                    let own = feature
                        .component
                        .as_ref()
                        .and_then(|component| placed.get(component.as_str()))
                        .map_or(&[][..], Vec::as_slice);
                    joints.extend(lookup.hold(&id, &row, own));
                }
                Some("native") if text("/operation/value/kind") == Some("f3d:Position") => {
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

    /// What the joint or rigid group `id`, stated as `definition`, holds together. `own` are the
    /// occurrences of the component that owns it. A joint can also move it, a group only holds.
    fn hold(&mut self, id: &str, definition: &Value, own: &[&str]) -> Option<BTreeSet<String>> {
        let operation = definition.get("operation")?;
        let value = operation.get("value")?;
        let kind = operation.get("kind").and_then(Value::as_str);
        if kind == Some("unresolved") {
            let family = value.get("family").and_then(Value::as_str);
            if family == Some("joint") {
                self.movers.insert(id.to_owned(), None);
            }
            self.open |= matches!(family, Some("joint" | "rigid_group"));
            return None;
        }
        // Couplings name the joints whose motions they tie, so a joint stands for itself too.
        let mut held = BTreeSet::from([id.to_owned()]);
        let mut sides: Vec<Option<BTreeSet<String>>> = Vec::new();
        if kind == Some("joint") {
            self.movers.insert(id.to_owned(), None);
            let connectors = value.get("connectors").and_then(Value::as_array);
            sides.extend(
                connectors
                    .into_iter()
                    .flatten()
                    .map(|connector| self.side(connector)),
            );
            if sides.len() != 2 {
                sides.push(None);
            }
            let mut tied = Vec::new();
            picks_in(value.get("kind").unwrap_or(&Value::Null), &mut tied);
            held.extend(
                tied.into_iter()
                    .filter(|pick| {
                        pick.pointer("/target/kind").and_then(Value::as_str) == Some("feature")
                    })
                    .filter_map(|pick| pick.pointer("/target/value")?.as_str())
                    .map(str::to_owned),
            );
        } else {
            let members = value.get("members").and_then(Value::as_array);
            sides.extend(
                members
                    .into_iter()
                    .flatten()
                    .map(|member| self.path(member)),
            );
            let lost = value
                .get("native_options")
                .and_then(Value::as_object)
                .is_some_and(|options| options.keys().any(|key| key.contains("unresolved_member")));
            if lost || sides.is_empty() {
                sides.push(None);
            }
        }
        for side in sides {
            match side {
                // The origin of the component that owns it. The design's root never moves.
                Some(ids) if ids.is_empty() => held.extend(own.iter().map(|id| (*id).to_owned())),
                Some(ids) => held.extend(ids),
                None => {
                    held.insert(UNREAD.to_owned());
                }
            }
        }
        Some(held)
    }

    /// The occurrences the connector of a joint lies in, none for the owner's own geometry.
    /// `None` when it doesn't state them.
    fn side(&self, connector: &Value) -> Option<BTreeSet<String>> {
        let mut picks = Vec::new();
        picks_in(connector, &mut picks);
        if picks.is_empty() {
            return None;
        }
        // A pick that names no place lies in the owner when its position or its datum is known.
        let placed = connector.get("resolved").is_some_and(|at| !at.is_null());
        let mut held = BTreeSet::new();
        for pick in picks {
            let context = pick.get("context").filter(|context| !context.is_null());
            let Some(context) = context else {
                let datum = pick.pointer("/target/kind").and_then(Value::as_str) == Some("datum");
                if placed || datum {
                    continue;
                }
                return None;
            };
            match context.get("kind")?.as_str()? {
                "occurrence" => held.extend(self.path(context.get("value")?)?),
                "in_context" => {
                    let target = context.pointer("/value/target");
                    if let Some(target) = target.filter(|path| !path.is_null()) {
                        held.extend(self.path(target)?);
                    }
                }
                _ => return None,
            }
        }
        Some(held)
    }

    /// The occurrences on a path. One that ends below what the document holds has those it goes
    /// through.
    fn path(&self, path: &Value) -> Option<BTreeSet<String>> {
        let mut held = BTreeSet::new();
        for step in path.as_array()? {
            let occurrence = step.get("occurrence")?;
            let known = occurrence
                .get("value")
                .and_then(Value::as_str)
                .filter(|_| occurrence.get("kind").and_then(Value::as_str) == Some("occurrence"))
                .filter(|id| self.occurrences.contains(*id));
            match known {
                Some(id) => {
                    held.insert(id.to_owned());
                }
                None if held.is_empty() => return None,
                None => break,
            }
        }
        Some(held)
    }

    /// Groups the occurrences that `joints` hold together, directly or through one another.
    fn join(&mut self, joints: &[BTreeSet<String>]) {
        let mut holding: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (at, held) in joints.iter().enumerate() {
            for id in held {
                holding.entry(id.as_str()).or_default().push(at);
            }
        }
        for (first, held) in joints.iter().enumerate() {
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
                        .flat_map(|held| held.iter().map(String::as_str)),
                );
            }
        }
        for (step, group) in &mut self.movers {
            *group = self.groups.get(step).copied();
        }
    }

    /// Whether the step `id` can move one of the occurrences `chain`.
    fn can_move(&self, id: &str, chain: &BTreeSet<&str>) -> bool {
        let Some(group) = self.movers.get(id) else {
            return false;
        };
        // What was not read can hold any occurrence, and connect the groups it touches to it.
        let unread = self.groups.get(UNREAD);
        if group.is_none() || self.open || (unread.is_some() && group.as_ref() == unread) {
            return true;
        }
        chain.iter().any(|held| {
            // An occurrence known by another identity can be any of those the joints hold.
            !self.occurrences.contains(*held)
                || self
                    .groups
                    .get(*held)
                    .is_some_and(|held| Some(held) == group.as_ref() || Some(held) == unread)
        })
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
                .any(|id| self.moves_in(history, id, chain))
        });
        let other = histories
            .iter()
            .filter(|history| own.is_none_or(|own| own.definition != history.definition))
            .find(|history| holds(history, datum));
        after
            || other.is_some_and(|history| {
                let mut members = history.members.iter();
                members.any(|id| self.moves_in(history, id, chain))
            })
    }

    /// [`Self::can_move`] for a step of `history`. The positions the design has now are those
    /// before the steps it is rolled back by.
    fn moves_in(&self, history: &ScopeHistory, id: &str, chain: &BTreeSet<&str>) -> bool {
        !history.rolled_back.contains(id) && self.can_move(id, chain)
    }

    /// How a datum of the component `there` moves into the coordinates of `here`, for `step`.
    pub fn movement(
        &self,
        histories: &[ScopeHistory],
        tree: &Tree<'_>,
        (step, datum): (&str, &str),
        here: (Option<&str>, Option<Placement3x4>),
        there: (Option<&str>, Option<Placement3x4>),
    ) -> Result<Placement3x4, String> {
        let from = placed_once(tree, there, OWNER)?;
        let to = placed_once(tree, here, PART)?;
        if super::poses::close(&from, &to) {
            return Ok(IDENTITY);
        }
        let chain = tree.chains([here.0, there.0]);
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
        tree: &Tree<'_>,
        (step, datum): (&str, &str),
        components: [Option<&str>; 2],
    ) -> bool {
        let chain = tree.chains(components);
        self.moved_since(histories, (step, datum), &chain)
    }

    /// Whether one of the steps `shown` runs before or after `step` with nothing between the two
    /// that can move one of the `components`, so that they were at one place for both.
    pub fn still_with(
        &self,
        histories: &[ScopeHistory],
        tree: &Tree<'_>,
        (step, datum): (&str, &str),
        components: [Option<&str>; 2],
        shown: &BTreeSet<&str>,
    ) -> bool {
        if shown.is_empty() {
            return false;
        }
        let Some((history, at)) = histories.iter().find_map(|history| {
            let at = history.members.iter().position(|id| id == step)?;
            Some((history, at))
        }) else {
            return false;
        };
        let chain = tree.chains(components);
        // What another history moves has no stated order against these steps.
        let elsewhere = histories.iter().any(|other| {
            other.definition != history.definition
                && other.members.iter().any(|id| id == datum)
                && other
                    .members
                    .iter()
                    .any(|id| self.moves_in(other, id, &chain))
        });
        let reaches = |ids: &mut dyn Iterator<Item = &String>| {
            for id in ids {
                if shown.contains(id.as_str()) {
                    return true;
                }
                if self.moves_in(history, id, &chain) {
                    return false;
                }
            }
            false
        };
        !elsewhere
            && (reaches(&mut history.members.iter().take(at).rev())
                || reaches(&mut history.members.iter().skip(at.saturating_add(1))))
    }

    /// Every way a solved plane of the component `there` can move into the coordinates of `here`
    /// for `step`, by the places the two have now, and whether that settles it.
    pub fn places(
        &self,
        histories: &[ScopeHistory],
        tree: &Tree<'_>,
        (step, datum): (&str, &str),
        here: (Option<&str>, Option<Placement3x4>),
        there: (Option<&str>, Option<Placement3x4>),
    ) -> Places {
        let chain = tree.chains([here.0, there.0]);
        let moved = self.moved_since(histories, (step, datum), &chain);
        let all = |(id, one): (Option<&str>, Option<Placement3x4>)| match (one, id) {
            (Some(one), _) => Some(vec![one]),
            (None, Some(id)) => tree.worlds(id),
            (None, None) => None,
        };
        let why = placed_once(tree, there, OWNER)
            .and_then(|_| placed_once(tree, here, PART))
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
            follows: false,
        }
    }
}

const SCALED: &str = "one of the components is scaled or mirrored where it is placed";
pub(super) const MOVED: &str =
    "the components can have moved after this step, and the design doesn't state where they were";
/// Why a plane beside a sketch the part holds unmoved isn't certain.
pub(super) const UNMOVED: &str =
    "the part holds the step's sketch at its own coordinates, though the two components aren't at one place";
/// Why a sketch isn't certain that the part holds where another step used it.
pub(super) const KEPT: &str =
    "another step shows the sketch there, and the components moved between the two steps";
/// Why a sketch isn't certain that some faces of the stored result fit, but not all it needs.
pub(super) const FITTED: &str =
    "the stored result of the step fits it, but doesn't rule out another place";
/// Why a sketch isn't certain that the step's own result shows at another place.
pub(super) const OTHERWISE: &str = "the stored result of the step shows another place";
const OWNER: &str = "the component it belongs to";
const PART: &str = "this part's component";

/// Stands for the side of a joint that was not read.
const UNREAD: &str = "";

/// Whether a step can move components: a joint or a captured position.
pub(super) fn moves_components(definition: &FeatureDefinition) -> bool {
    let row = serde_json::to_value(definition).unwrap_or(Value::Null);
    let text = |path: &str| row.pointer(path).and_then(Value::as_str);
    match text("/operation/kind") {
        Some("joint") => true,
        Some("native") => text("/operation/value/kind") == Some("f3d:Position"),
        Some("unresolved") => text("/operation/value/family") == Some("joint"),
        _ => false,
    }
}

/// What a step uses of other components at a place that isn't certain.
#[derive(Clone, Debug, Default)]
pub(super) struct Doubt {
    /// Where the part holds a sketch, and why that isn't certain.
    pub sketch: Option<(&'static str, &'static str)>,
    /// Where a plane is that the step states solved, and why that isn't certain.
    pub plane: Option<(&'static str, String)>,
    /// Whether a plane, axis, or point was brought in from a component that is at the part's place
    /// now and can have been elsewhere.
    pub datum: bool,
}

impl Doubt {
    /// What the report says of it: one note, however much of the step it is about.
    pub fn note(&self, part: &str, step: &str) -> String {
        match (&self.sketch, &self.plane, self.datum) {
            (None, None, _) => format!(
                "{part}: {step} uses a plane, axis, or point of another component at the place it has now; a later step can have moved the components, so check where the step is"
            ),
            (Some((at, why)), None, false) => format!(
                "{part}: {step} uses a sketch of another component {at}, which isn't certain to be its place in this part: {why}; check where the step is"
            ),
            (None, Some((at, why)), false) => format!(
                "{part}: {step} uses a plane of another component {at}, which isn't certain to be its place in this part: {why}; check where the step is"
            ),
            (sketch, plane, datum) => {
                let mut used = Vec::new();
                let mut reasons: Vec<&str> = Vec::new();
                if let Some((at, why)) = sketch {
                    used.push(format!("a sketch {at}"));
                    reasons.push(why);
                }
                if let Some((at, why)) = plane {
                    used.push(format!("a plane {at}"));
                    if !reasons.contains(&why.as_str()) {
                        reasons.push(why);
                    }
                }
                if datum {
                    used.push("a plane, axis, or point at the place it has now".to_owned());
                    if !reasons.contains(&MOVED) {
                        reasons.push(MOVED);
                    }
                }
                format!(
                    "{part}: {step} uses geometry of other components: {}. These places aren't certain to be right in this part: {}; check where the step is",
                    used.join(", and "),
                    reasons.join("; ")
                )
            }
        }
    }
}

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
    /// Whether the step also uses a sketch of the component, which the part has moved this way.
    pub follows: bool,
}

impl Places {
    /// The one certain way.
    pub fn sure(by: Placement3x4) -> Self {
        Self {
            now: vec![by],
            settled: true,
            why: None,
            follows: false,
        }
    }

    /// The way the part has moved a sketch of the component that the step uses too, and why that
    /// isn't certain, when it isn't.
    pub fn with_sketch(by: Placement3x4, why: Option<&str>) -> Self {
        Self {
            now: vec![by],
            settled: why.is_none(),
            why: why.map(str::to_owned),
            follows: true,
        }
    }

    fn unknown(why: String) -> Self {
        Self {
            now: Vec::new(),
            settled: false,
            why: Some(why),
            follows: false,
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
    tree: &Tree<'_>,
    (id, world): (Option<&str>, Option<Placement3x4>),
    whose: &str,
) -> Result<Placement3x4, String> {
    world.ok_or_else(|| {
        let rows = id.map_or(&[][..], |id| tree.of(id));
        if !rows.iter().any(|row| scope(row) == Some("local")) {
            return format!("the design doesn't state where {whose} is");
        }
        let chain = rows.first().map_or_else(Vec::new, |row| tree.upwards(*row));
        if chain.iter().any(|row| transform(row).is_err()) {
            SCALED.to_owned()
        } else {
            format!("{whose}, or one that holds it, is placed more than once")
        }
    })
}

/// The occurrences of a design by their identity and by the component they place.
pub(super) struct Tree<'a> {
    by_id: HashMap<&'a str, &'a Value>,
    by_component: HashMap<&'a str, Vec<&'a Value>>,
}

impl<'a> Tree<'a> {
    pub fn new(occurrences: &'a [Value]) -> Self {
        let mut tree = Self {
            by_id: HashMap::new(),
            by_component: HashMap::new(),
        };
        for row in occurrences {
            if let Some(id) = row.get("id").and_then(Value::as_str) {
                tree.by_id.entry(id).or_insert(row);
            }
            if let Some(component) = definition_key(row) {
                tree.by_component.entry(component).or_default().push(row);
            }
        }
        tree
    }

    fn of(&self, component: &str) -> &[&'a Value] {
        self.by_component
            .get(component)
            .map_or(&[][..], Vec::as_slice)
    }

    /// The occurrence `row` and those around it.
    fn upwards(&self, row: &'a Value) -> Vec<&'a Value> {
        let mut found = Vec::new();
        let mut row = Some(row);
        while let Some(current) = row.filter(|_| found.len() < MAX_DEPTH) {
            found.push(current);
            row = current
                .pointer("/parent/occurrence")
                .and_then(Value::as_str)
                .and_then(|parent| self.by_id.get(parent).copied());
        }
        found
    }

    /// The occurrences that place `components`, and those around them.
    fn chains(&self, components: [Option<&str>; 2]) -> BTreeSet<&'a str> {
        let mut found = BTreeSet::new();
        let rows = components
            .into_iter()
            .flatten()
            .flat_map(|id| self.of(id).iter().copied());
        for row in rows {
            for above in self.upwards(row) {
                let Some(id) = above.get("id").and_then(Value::as_str) else {
                    continue;
                };
                // Those around it are there already.
                if !found.insert(id) {
                    break;
                }
            }
        }
        found
    }

    /// Every place of `component`. `None` when there are more than [`MAX_PLACES`], when one can't
    /// be read, or when a component that holds it is placed where no occurrence of it is listed.
    fn worlds(&self, component: &str) -> Option<Vec<Placement3x4>> {
        let local = |id: &str| {
            self.of(id)
                .iter()
                .copied()
                .filter(|row| scope(row) == Some("local"))
        };
        if local(component).nth(MAX_PLACES).is_some() {
            return None;
        }
        let mut found = Vec::new();
        let mut holders: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for row in local(component) {
            let chain = self.upwards(row);
            if chain.len() >= MAX_DEPTH {
                return None;
            }
            let mut world = transform(row).ok()?;
            for above in chain.into_iter().skip(1) {
                world = compose(&transform(above).ok()?, &world);
                if let (Some(key), Some(id)) = (
                    definition_key(above),
                    above.get("id").and_then(Value::as_str),
                ) {
                    holders.entry(key).or_default().insert(id);
                }
            }
            found.push(world);
        }
        let listed = holders
            .iter()
            .all(|(id, rows)| local(id).nth(rows.len()).is_none());
        (listed && !found.is_empty()).then_some(found)
    }
}

/// Every pick in `value`.
fn picks_in<'v>(value: &'v Value, found: &mut Vec<&'v Value>) {
    match value {
        Value::Array(values) => values.iter().for_each(|value| picks_in(value, found)),
        Value::Object(fields) if fields.contains_key("target") => found.push(value),
        Value::Object(fields) => fields.values().for_each(|value| picks_in(value, found)),
        _ => {}
    }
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

    /// A path from the design's root, through occurrences and, after `!`, native keys.
    fn path(steps: &[&str]) -> Value {
        let step = |id: &&str| match id.strip_prefix('!') {
            Some(key) => json!({"kind": "native", "value": {"codec": "f3d",
                "value": {"kind": "text", "value": key}}}),
            None => json!({"kind": "occurrence", "value": id}),
        };
        json!(steps
            .iter()
            .map(|id| json!({"occurrence": step(id)}))
            .collect::<Vec<_>>())
    }

    fn at(steps: &[&str]) -> Value {
        json!({"kind": "frame", "after": [], "resolved_in": {}, "inputs": [{"reference":
            {"kind": "picks", "value": {"at": {"kind": "current"}, "picks": {"kind": "named",
                "value": [{"target": {"kind": "component"},
                    "context": {"kind": "occurrence", "value": path(steps)}}]}}}}]})
    }

    /// A connector that names no occurrence, with a known position or without one.
    fn bare(resolved: bool) -> Value {
        let mut side = at(&[]);
        let pick = &mut side["inputs"][0]["reference"]["value"]["picks"]["value"][0];
        *pick = json!({"target": {"kind": "native", "value": {}}});
        if resolved {
            side["resolved"] = json!({"origin": {"x": 0.0, "y": 0.0, "z": 0.0}});
        }
        side
    }

    fn joint(first: Value, second: Value) -> Value {
        json!({"operation": {"kind": "joint", "value": {
            "connectors": [first, second], "kind": {"kind": "parallel"}}}})
    }

    fn group(members: &[&[&str]]) -> Value {
        let members: Vec<Value> = members.iter().map(|steps| path(steps)).collect();
        json!({"operation": {"kind": "rigid_group", "value": {"members": members,
            "native_options": {}}}})
    }

    fn unread(family: &str) -> Value {
        json!({"operation": {"kind": "unresolved", "value": {"family": family}}})
    }

    fn lookup(steps: &[(&str, Value)]) -> Lookup {
        let mut lookup = Lookup {
            sketch_of: BTreeMap::new(),
            datums: BTreeSet::new(),
            built: BTreeMap::new(),
            movers: BTreeMap::from([("capture".to_owned(), None)]),
            groups: BTreeMap::new(),
            open: false,
            occurrences: ["block", "arm", "hand", "holder", "left", "right"]
                .map(str::to_owned)
                .into(),
            posed: BTreeSet::new(),
        };
        let mut joints = Vec::new();
        for (id, definition) in steps {
            joints.extend(lookup.hold(id, definition, &["holder"]));
        }
        lookup.join(&joints);
        lookup
    }

    fn moves_block(lookup: &Lookup, step: &str) -> bool {
        lookup.can_move(step, &BTreeSet::from(["block"]))
    }

    #[test]
    fn a_joint_moves_only_what_joints_and_groups_connect_to_it() {
        let lookup = lookup(&[
            ("near", joint(at(&["block"]), at(&["arm"]))),
            ("far", joint(at(&["arm"]), at(&["hand"]))),
            ("apart", joint(at(&["left"]), at(&["right"]))),
        ]);
        assert!(moves_block(&lookup, "near"));
        // The hand moves the arm, and the arm the block.
        assert!(moves_block(&lookup, "far"));
        assert!(!moves_block(&lookup, "apart"));
        assert!(lookup.can_move("apart", &BTreeSet::from(["right"])));
        assert!(lookup.can_move("apart", &BTreeSet::from(["renamed"])));
        // A captured position doesn't say what it holds, and a sketch moves nothing.
        assert!(moves_block(&lookup, "capture"));
        assert!(!moves_block(&lookup, "sketch"));
    }

    #[test]
    fn a_rigid_group_carries_a_joint_on_but_moves_nothing() {
        let grouped = lookup(&[
            ("group", group(&[&["block"], &["arm"]])),
            ("joint", joint(at(&["arm"]), at(&["hand"]))),
            ("apart", joint(at(&["left"]), at(&["right"]))),
        ]);
        assert!(moves_block(&grouped, "joint"));
        assert!(!moves_block(&grouped, "apart"));
        assert!(!moves_block(&grouped, "group"));
        // A member that wasn't read can be the block.
        let mut lost = group(&[&["left"], &["arm"]]);
        lost["operation"]["value"]["native_options"]["f3d:unresolved_member.2"] = json!({});
        let lost = lookup(&[
            ("group", lost),
            ("joint", joint(at(&["arm"]), at(&["hand"]))),
        ]);
        assert!(moves_block(&lost, "joint"));
    }

    #[test]
    fn a_side_that_was_not_read_can_be_any_occurrence() {
        // A nested side names two occurrences, but the other side names none.
        for open in [bare(false), at(&["!key"])] {
            let nested = lookup(&[("joint", joint(at(&["holder", "arm"]), open))]);
            assert!(moves_block(&nested, "joint"));
        }
        // An unread side connects the block to what a later joint moves.
        let before = lookup(&[
            ("half", joint(at(&["block"]), bare(false))),
            ("later", joint(at(&["arm"]), at(&["hand"]))),
        ]);
        assert!(moves_block(&before, "later"));
        for family in ["joint", "rigid_group"] {
            let before = lookup(&[
                ("lost", unread(family)),
                ("later", joint(at(&["arm"]), at(&["hand"]))),
            ]);
            assert!(moves_block(&before, "later"), "{family}");
        }
    }

    #[test]
    fn a_joint_to_the_design_itself_moves_only_the_other_side() {
        for root in [bare(true), at(&[])] {
            let mut lookup = Lookup {
                movers: BTreeMap::new(),
                groups: BTreeMap::new(),
                ..lookup(&[])
            };
            let step = joint(root, at(&["arm", "!key"]));
            let held = lookup.hold("joint", &step, &[]).unwrap();
            lookup.join(&[held]);
            assert!(!moves_block(&lookup, "joint"));
            assert!(lookup.can_move("joint", &BTreeSet::from(["arm"])));
        }
        // In a component's own joint, the component's origin is one of the two.
        let own = lookup(&[("joint", joint(bare(true), at(&["arm"])))]);
        assert!(own.can_move("joint", &BTreeSet::from(["holder"])));
        assert!(!moves_block(&own, "joint"));
    }

    #[test]
    fn a_coupling_ties_the_joints_it_names() {
        let mut gear = joint(at(&["left"]), at(&["right"]));
        gear["operation"]["value"]["kind"] = json!({"kind": "coupling", "value": {"joints":
            {"picks": {"kind": "named", "value": [
                {"target": {"kind": "feature", "value": "near"}},
                {"target": {"kind": "feature", "value": "far"}}]}}}});
        let steps = [
            ("near", joint(at(&["block"]), at(&["holder"]))),
            ("far", joint(at(&["arm"]), at(&["hand"]))),
        ];
        assert!(!moves_block(&lookup(&steps), "far"));
        let [near, far] = steps;
        assert!(moves_block(&lookup(&[near, far, ("gear", gear)]), "far"));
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
        let tree = Tree::new(&rows);
        assert_eq!(x(tree.worlds("block")), Some(vec![0.0, 40.0]));
        assert_eq!(x(tree.worlds("inner")), Some(vec![6.0]));
        assert_eq!(
            tree.chains([Some("inner"), Some("block")]),
            BTreeSet::from(["block-1", "block-2", "holder-1", "inner"])
        );
        // A second holder whose content isn't listed leaves the places open.
        rows.push(row("holder-2", "holder", None, 90.0));
        let tree = Tree::new(&rows);
        assert_eq!(x(tree.worlds("inner")), None);
        assert_eq!(x(tree.worlds("nothing")), None);
    }
}
