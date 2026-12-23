//! Reads a saved SolidCraft design into the history rows that the rebuild writers use.
//!
//! The rows are the design's own `features`, so a writer sees what SolidCraft saved. Older
//! formats whose rows meant something else are brought up to today's meaning first.

mod container;
mod expr;
#[cfg(not(target_family = "wasm"))]
mod finished;
mod inputs;
mod upgrade;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dutchman_core::{Error, FeatureOutcome, FeatureOutput, FeatureStatus};
use serde_json::Value;

use crate::MappedHistory;
#[cfg(not(target_family = "wasm"))]
pub use finished::finished;
use inputs::{InputKind, Role};

/// The newest design format this reader was written against.
const KNOWN_FORMAT: u32 = 98;
const MAX_FEATURES: usize = 100_000;
const MAX_PARAMETERS: usize = 100_000;
const MAX_COMPONENTS: usize = 1000;
/// The most copies of sketches given to components other than their own.
const MAX_SHARED_SKETCHES: usize = 64;

/// A saved design, as far as the rebuild writers can use it.
#[derive(Clone, Debug)]
pub struct SavedDesign {
    pub name: String,
    pub format: u32,
    /// One per component with features.
    pub parts: Vec<SavedPart>,
    /// What was read but cannot be carried (joints, appearances, ...).
    pub notes: Vec<String>,
}

/// The history of one component.
#[derive(Clone, Debug)]
pub struct SavedPart {
    pub name: String,
    pub mapping: MappedHistory,
    /// Every parameter of the design, shared between its parts.
    pub parameters: Arc<[SavedParameter]>,
}

/// A user parameter, a sketch dimension, or a named feature input.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedParameter {
    pub name: String,
    pub expression: String,
    pub unit: String,
    /// Millimeters for a length, degrees for an angle, and the plain number otherwise. `None`
    /// when the expression could not be evaluated.
    pub value: Option<f64>,
    /// A dimension or feature input rather than a user parameter.
    pub model: bool,
}

/// The finished shape of a design, as SolidCraft built it.
///
/// Every measure is of its solid bodies; surface bodies are left out. SolidCraft 0.69.1
/// measures them with its modeling kernel: on our test designs, flat and curved volumes were
/// within 1e-15 of the exact values, relative. A version or body that SolidCraft measures from
/// a mesh can be off by about 1% on curved bodies, so compare with a tolerance.
#[derive(Clone, Debug, PartialEq)]
pub struct Finished {
    pub step: String,
    pub volume_mm3: f64,
    pub area_mm2: f64,
    pub bbox_mm: [[f64; 3]; 2],
    /// The center of mass of the solids together, weighted by volume.
    pub center_mm: [f64; 3],
    pub bodies: usize,
    pub faces: usize,
    /// The design after each step that is not suppressed or rolled back, in timeline order, so
    /// a script can name the first step that differs. Empty when SolidCraft could not measure
    /// them, and without a step where it could not measure every solid.
    pub steps: Vec<StepMeasure>,
}

/// The solids of a whole design, all components together, right after one step. Accurate as
/// [`Finished`] is. Before the first solid, the volume and the box are zero.
#[derive(Clone, Debug, PartialEq)]
pub struct StepMeasure {
    pub id: u64,
    pub name: String,
    pub bodies: usize,
    pub volume_mm3: f64,
    pub bbox_mm: [[f64; 3]; 2],
}

fn unreadable(why: impl Into<String>) -> Error {
    Error::Decode(why.into())
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn format_of(document: &Value) -> Result<u32, Error> {
    let not_a_design = || unreadable("this file is not a SolidCraft design");
    match document.get("format") {
        Some(format) => {
            let format = format.as_str().ok_or_else(not_a_design)?;
            format
                .strip_prefix("solidcraft/")
                .or_else(|| format.strip_prefix("solvecraft/"))
                .and_then(|number| number.parse::<u32>().ok())
                .filter(|number| *number > 0)
                .ok_or_else(not_a_design)
        }
        // The first designs carried no format.
        None if document.get("features").is_some_and(Value::is_array) => Ok(1),
        None => Err(not_a_design()),
    }
}

/// Whether a design has a step that splits faces and is not suppressed. A design that can't be
/// read has none.
pub(crate) fn splits_faces(bytes: &[u8]) -> bool {
    container::document(bytes).is_ok_and(|document| {
        list(&document, "features").iter().any(|row| {
            row.get("type").and_then(Value::as_str) == Some("split_face")
                && row.get("suppressed").and_then(Value::as_bool) != Some(true)
        })
    })
}

/// Reads a `.sc` container or a bare JSON design.
pub fn read(bytes: &[u8]) -> Result<SavedDesign, Error> {
    let mut document = container::document(bytes)?;
    let format = format_of(&document)?;
    let count = list(&document, "features").len();
    if document.get("features").and_then(Value::as_array).is_none() {
        return Err(unreadable("the design has no feature list"));
    }
    if count > MAX_FEATURES {
        return Err(unreadable(
            "designs with more than 100000 features are not supported yet",
        ));
    }
    let mut notes = Vec::new();
    if format > KNOWN_FORMAT {
        notes.push(format!(
            "a newer SolidCraft saved this design (format {format}); it was read as format {KNOWN_FORMAT}, so check the result"
        ));
    }
    let mut blocked = upgrade::apply(&mut document, format, &mut notes);
    check_identities(&document)?;
    let parameters = parameters(&mut document, &mut notes)?;
    carried(&document, &mut notes);

    let name = text(&document, "name").unwrap_or("Design").to_owned();
    let marker = document
        .get("marker")
        .and_then(Value::as_u64)
        .map(|marker| usize::try_from(marker).unwrap_or(usize::MAX));
    if list(&document, "components").len() > MAX_COMPONENTS {
        return Err(too_many_components());
    }
    let components: HashMap<u64, &Value> = list(&document, "components")
        .iter()
        .filter_map(|c| Some((c.get("id")?.as_u64()?, c)))
        .collect();
    let placements = Placements::of(&document);
    let Grouped {
        order,
        mut groups,
        unshared,
    } = group(list(&document, "features"))?;

    let parameters: Arc<[SavedParameter]> = parameters.into();
    let values: BTreeMap<String, String> = parameters.iter().filter_map(quantity).collect();
    let several = order.len() > 1;
    let mut parts = Vec::new();
    for component in order {
        let rows = groups.remove(&component).unwrap_or_default();
        let part_name = components
            .get(&component)
            .and_then(|c| text(c, "name"))
            .unwrap_or(&name)
            .to_owned();
        let mut features = Vec::new();
        let mut sketches = Vec::new();
        let mut outcomes = Vec::new();
        let mut reason = placements.moved(component);
        if unshared.contains(&component) {
            reason.get_or_insert_with(|| {
                "sketches shared by this many components are not supported yet".to_owned()
            });
        }
        let parameter_values = if several {
            read_by(&rows, &values)
        } else {
            values.clone()
        };
        for (index, row) in rows {
            let kind = text(row, "type").unwrap_or("unknown");
            let suppressed = row.get("suppressed").and_then(Value::as_bool) == Some(true);
            let left_out = if marker.is_some_and(|marker| index >= marker) {
                Some("rolled back in the timeline")
            } else if suppressed {
                Some("suppressed in the design")
            } else {
                None
            };
            let id = row.get("id").and_then(Value::as_u64);
            if left_out.is_none() {
                if let Some(why) = id.and_then(|id| blocked.remove(&id)) {
                    reason.get_or_insert(format!(
                        "feature {:?}: {why}",
                        text(row, "name").unwrap_or(kind)
                    ));
                }
                if kind == "sketch" {
                    sketches.push(row.clone());
                }
                features.push(row.clone());
            }
            outcomes.push(FeatureOutcome {
                body_unchecked: false,
                source_id: id.map(|id| id.to_string()),
                selected_face_ids: Vec::new(),
                fillet_order_evidence: None,
                blend_diagnostics: Vec::new(),
                output: FeatureOutput::default(),
                name: text(row, "name").map(str::to_owned),
                kind: kind.to_owned(),
                status: if left_out.is_some() {
                    FeatureStatus::LeftOut
                } else {
                    FeatureStatus::Mapped
                },
                reason: left_out.map(str::to_owned),
                ordinal: u64::try_from(index).ok(),
                variant: None,
                profile_unverified: false,
                reapplied: false,
                final_body: false,
                inferred: None,
                stated: None,
            });
        }
        parts.push(SavedPart {
            name: part_name,
            mapping: MappedHistory {
                features: match reason {
                    Some(why) => Err(why),
                    None => Ok(features),
                },
                sketches,
                outcomes,
                parameter_values,
            },
            parameters: Arc::clone(&parameters),
        });
    }
    Ok(SavedDesign {
        name,
        format,
        parts,
        notes,
    })
}

impl SavedDesign {
    /// The whole design as one history, for a writer that writes one part. Features in several
    /// components cannot be rebuilt yet, so that history holds only the reason.
    pub fn history(&self) -> Option<(MappedHistory, Arc<[SavedParameter]>)> {
        let first = self.parts.first()?;
        if self.parts.len() == 1 {
            return Some((first.mapping.clone(), Arc::clone(&first.parameters)));
        }
        let mut sketches = Vec::new();
        let mut outcomes = Vec::new();
        let mut parameter_values = BTreeMap::new();
        for part in &self.parts {
            sketches.extend(part.mapping.sketches.iter().cloned());
            parameter_values.extend(part.mapping.parameter_values.clone());
            outcomes.extend(part.mapping.outcomes.iter().cloned().map(|mut outcome| {
                outcome.name = Some(format!(
                    "{}: {}",
                    part.name,
                    outcome.name.as_deref().unwrap_or(&outcome.kind)
                ));
                outcome
            }));
        }
        // Parts share sketches, and each step is listed once, in the design's order.
        outcomes.sort_by_key(|outcome| outcome.ordinal);
        outcomes.dedup_by_key(|outcome| outcome.ordinal);
        let order: HashMap<&str, Option<u64>> = outcomes
            .iter()
            .filter_map(|outcome| Some((outcome.source_id.as_deref()?, outcome.ordinal)))
            .collect();
        sketches.sort_by_cached_key(|row| {
            let id = row.get("id").and_then(Value::as_u64)?.to_string();
            order.get(id.as_str()).copied().flatten()
        });
        sketches.dedup();
        Some((
            MappedHistory {
                features: Err("features in several components are not supported yet".to_owned()),
                sketches,
                outcomes,
                parameter_values,
            },
            Arc::clone(&first.parameters),
        ))
    }
}

fn check_identities(document: &Value) -> Result<(), Error> {
    let mut ids = BTreeSet::new();
    for row in list(document, "features") {
        if !row.is_object() {
            return Err(unreadable("a feature in the design is not an object"));
        }
        if let Some(id) = row.get("id").and_then(Value::as_u64) {
            if !ids.insert(id) {
                return Err(unreadable(format!(
                    "two features have the id {id}; open and save the design in a current SolidCraft"
                )));
            }
        }
    }
    Ok(())
}

fn too_many_components() -> Error {
    unreadable("designs with more than 1000 components are not supported yet")
}

/// The features of each component, in timeline order.
struct Grouped<'a> {
    /// Components in the order their first feature appears.
    order: Vec<u64>,
    groups: HashMap<u64, Vec<(usize, &'a Value)>>,
    /// Components that were not given every sketch they use.
    unshared: HashSet<u64>,
}

/// The sketches a feature is made from.
fn sketches_of(row: &Value) -> impl Iterator<Item = u64> + '_ {
    ["/sketch", "/path_sketch", "/points/sketch", "/axis/sketch"]
        .into_iter()
        .filter_map(move |pointer| row.pointer(pointer)?.as_u64())
        .chain(
            list(row, "sections")
                .iter()
                .filter_map(|section| section.get("sketch")?.as_u64()),
        )
}

/// Groups the features by component. A sketch also goes to every component whose features use
/// it: New Component puts the feature (`component`, `started_component`) in the new component
/// and leaves its sketch behind. A component left with nothing but sketches that others took is
/// not a part of its own.
fn group(features: &[Value]) -> Result<Grouped<'_>, Error> {
    let component_of = |row: &Value| row.get("component").and_then(Value::as_u64).unwrap_or(0);
    let is_sketch = |row: &Value| text(row, "type") == Some("sketch");
    let mut solid = HashSet::new();
    let mut users: HashMap<u64, BTreeSet<u64>> = HashMap::new();
    let mut seen = HashSet::new();
    for row in features {
        let component = component_of(row);
        seen.insert(component);
        if seen.len() > MAX_COMPONENTS {
            return Err(too_many_components());
        }
        if !is_sketch(row) {
            solid.insert(component);
            for sketch in sketches_of(row) {
                users.entry(sketch).or_default().insert(component);
            }
        }
    }
    let mut grouped = Grouped {
        order: Vec::new(),
        groups: HashMap::new(),
        unshared: HashSet::new(),
    };
    let mut shared = 0;
    for (index, row) in features.iter().enumerate() {
        let own = component_of(row);
        let mut others: Vec<u64> = row
            .get("id")
            .and_then(Value::as_u64)
            .filter(|_| is_sketch(row))
            .and_then(|id| users.get(&id))
            .map(|users| users.iter().copied().filter(|c| *c != own).collect())
            .unwrap_or_default();
        if !is_sketch(row) || solid.contains(&own) || others.is_empty() {
            others.insert(0, own);
        }
        for (n, component) in others.into_iter().enumerate() {
            if n > 0 {
                shared += 1;
                if shared > MAX_SHARED_SKETCHES {
                    grouped.unshared.insert(component);
                    continue;
                }
            }
            grouped
                .groups
                .entry(component)
                .or_insert_with(|| {
                    grouped.order.push(component);
                    Vec::new()
                })
                .push((index, row));
        }
    }
    Ok(grouped)
}

/// The values the rows of one part read.
fn read_by(
    rows: &[(usize, &Value)],
    values: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut read = BTreeMap::new();
    for (_, row) in rows {
        for input in inputs::of(row) {
            let Some(Value::String(source)) = row.pointer(&input.pointer) else {
                continue;
            };
            for name in expr::names(source) {
                if let Some(value) = values.get(&name) {
                    read.insert(name, value.clone());
                }
            }
        }
    }
    read
}

/// Where the components of a design stand.
struct Placements {
    parent_of: HashMap<u64, u64>,
    /// For each component, how often it is placed and whether any placement moves it.
    placed: HashMap<u64, (usize, bool)>,
    bodies_moved: bool,
}

impl Placements {
    fn of(document: &Value) -> Placements {
        let parent_of = list(document, "components")
            .iter()
            .filter_map(|c| {
                Some((
                    c.get("id")?.as_u64()?,
                    c.get("parent").and_then(Value::as_u64).unwrap_or(0),
                ))
            })
            .collect();
        let mut placed: HashMap<u64, (usize, bool)> = HashMap::new();
        for occurrence in list(document, "occurrences") {
            let Some(component) = occurrence.get("component").and_then(Value::as_u64) else {
                continue;
            };
            let entry = placed.entry(component).or_default();
            entry.0 += 1;
            entry.1 |= occurrence
                .get("transform")
                .is_some_and(|transform| !identity(transform));
        }
        Placements {
            parent_of,
            placed,
            bodies_moved: document
                .get("body_offsets")
                .and_then(Value::as_object)
                .is_some_and(|offsets| !offsets.is_empty()),
        }
    }

    /// Why the rows of `component` would not land where the finished shape has them.
    fn moved(&self, component: u64) -> Option<String> {
        if self.bodies_moved {
            return Some("bodies moved between components are not supported yet".to_owned());
        }
        let mut current = component;
        // A chain longer than the list is a cycle.
        for _ in 0..=self.parent_of.len() {
            if current == 0 {
                return None;
            }
            let (times, moved) = self.placed.get(&current).copied().unwrap_or_default();
            if times > 1 {
                return Some("components placed more than once are not supported yet".to_owned());
            }
            if moved {
                return Some("moved components are not supported yet".to_owned());
            }
            current = self.parent_of.get(&current).copied().unwrap_or(0);
        }
        Some("the components of this design contain each other".to_owned())
    }
}

fn identity(transform: &Value) -> bool {
    let Some(rows) = transform.as_array() else {
        return false;
    };
    rows.iter().enumerate().all(|(i, row)| {
        row.as_array().is_some_and(|row| {
            row.iter().enumerate().all(|(j, v)| {
                let want = if i == j { 1.0 } else { 0.0 };
                v.as_f64().is_some_and(|v| (v - want).abs() < 1e-9)
            })
        })
    })
}

/// Notes for what the design holds that a rebuild script does not carry.
fn carried(document: &Value, notes: &mut Vec<String>) {
    fn filled(value: &Value) -> bool {
        match value {
            Value::Null | Value::Bool(false) => false,
            Value::Array(a) => !a.is_empty(),
            Value::Object(o) => o.values().any(filled),
            _ => true,
        }
    }
    for (keys, what) in [
        (&["assembly", "cable_routes"][..], "joints and routes"),
        (&["appearances"], "appearances"),
        (
            &["materials", "file_materials", "user_materials"],
            "materials",
        ),
        (&["configs"], "other configurations"),
        (&["drawings"], "drawings"),
        (
            &["canvases", "point_clouds"],
            "reference images and point clouds",
        ),
        (&["notes", "annotations"], "notes and annotations"),
        (&["welds"], "welds"),
        (&["links"], "links to other designs"),
        (&["text_params"], "text parameters"),
    ] {
        if keys.iter().any(|key| document.get(key).is_some_and(filled)) {
            notes.push(format!("{what} are not carried over"));
        }
    }
}

/// The value of a parameter as the writers' rows use it.
fn quantity(parameter: &SavedParameter) -> Option<(String, String)> {
    let value = parameter.value?;
    let unit = match expr::kind_of_unit(&parameter.unit) {
        InputKind::Length => " mm",
        InputKind::Angle => " deg",
        InputKind::Unitless => "",
        InputKind::Other => return None,
    };
    Some((parameter.name.clone(), format!("{value}{unit}")))
}

/// Reads the parameters and the named feature inputs, and evaluates them. In a design whose
/// unit is not the millimeter, inputs that hold bare numbers are rewritten in millimeters.
fn parameters(document: &mut Value, notes: &mut Vec<String>) -> Result<Vec<SavedParameter>, Error> {
    let scale = expr::length_scale(text(document, "units").unwrap_or("mm"));
    let mut sources = Vec::new();
    for row in list(document, "params") {
        let (Some(name), Some(expression)) = (text(row, "name"), text(row, "expr")) else {
            return Err(unreadable("a parameter has no name or expression"));
        };
        let unit = text(row, "unit").unwrap_or("mm");
        sources.push(expr::Source {
            name: name.to_owned(),
            expression: expression.to_owned(),
            unit: unit.to_owned(),
            model: row.get("model").and_then(Value::as_bool) == Some(true),
            refused: None,
        });
    }
    let design_unit = text(document, "units").unwrap_or("mm");
    for row in list(document, "features") {
        let kind = text(row, "type").unwrap_or("unknown");
        let known = inputs::known(row);
        let why = match known {
            Some(_) => format!("this input of a {kind} feature is not read yet"),
            None => format!("it is an input of a {kind} feature, which is not supported yet"),
        };
        let mut fields = known
            .into_iter()
            .flatten()
            .filter(|input| input.role == Role::Input);
        for name in list(row, "param_names") {
            let input = fields.next();
            let Some(name) = name.as_str().filter(|name| !name.is_empty()) else {
                continue;
            };
            let source = input.and_then(|input| match row.pointer(&input.pointer) {
                Some(Value::String(text)) => Some((input.kind, text.clone())),
                Some(Value::Number(number)) => Some((input.kind, number.to_string())),
                _ => None,
            });
            sources.push(match source {
                // As SolidCraft lists it: a bare number is in millimeters, and only an
                // expression reads bare numbers in the design's unit.
                Some((kind, expression)) => expr::Source {
                    name: name.to_owned(),
                    unit: match kind {
                        InputKind::Length if !expr::is_literal(&expression) => design_unit,
                        kind => kind.unit(),
                    }
                    .to_owned(),
                    expression,
                    model: true,
                    refused: None,
                },
                None => expr::Source {
                    name: name.to_owned(),
                    expression: String::new(),
                    unit: String::new(),
                    model: true,
                    refused: Some(why.clone()),
                },
            });
        }
    }
    if sources.len() > MAX_PARAMETERS {
        return Err(unreadable(
            "designs with more than 100000 parameters are not supported yet",
        ));
    }
    if let Some(twice) = repeated(&sources) {
        return Err(unreadable(format!(
            "two parameters are called {twice:?}; open and save the design in a current SolidCraft"
        )));
    }
    let values = expr::resolve(&sources, scale);
    let mut parameters = Vec::with_capacity(sources.len());
    let mut failed = 0_usize;
    for source in sources {
        let value = match values.get(&source.name) {
            Some(Ok(value)) => Some(expr::reported(*value, expr::kind_of_unit(&source.unit))),
            Some(Err(why)) => {
                failed += 1;
                if failed <= 5 {
                    notes.push(format!(
                        "parameter {:?} was not evaluated: {why}",
                        source.name
                    ));
                }
                None
            }
            None => None,
        };
        parameters.push(SavedParameter {
            name: source.name,
            expression: source.expression,
            unit: source.unit,
            value,
            model: source.model,
        });
    }
    if failed > 5 {
        notes.push(format!("{} more parameters were not evaluated", failed - 5));
    }
    if (scale - 1.0).abs() > f64::EPSILON {
        in_millimeters(document, &values, scale, notes);
    }
    Ok(parameters)
}

/// The first parameter name used twice.
fn repeated(sources: &[expr::Source]) -> Option<&str> {
    let mut seen = BTreeSet::new();
    sources
        .iter()
        .map(|source| source.name.as_str())
        .find(|name| !seen.insert(*name))
}

/// Rewrites every length whose value depends on the design's unit as millimeters.
fn in_millimeters(
    document: &mut Value,
    values: &HashMap<String, Result<expr::Value, String>>,
    scale: f64,
    notes: &mut Vec<String>,
) {
    let Some(rows) = document.get_mut("features").and_then(Value::as_array_mut) else {
        return;
    };
    let lookup = |name: &str| values.get(name).cloned();
    let mut changed = false;
    for row in rows {
        for input in inputs::of(row) {
            if input.kind != InputKind::Length {
                continue;
            }
            let Some(slot) = row.pointer_mut(&input.pointer) else {
                continue;
            };
            // A plain number is already in millimeters.
            let Value::String(text) = slot else {
                continue;
            };
            if expr::is_literal(text) {
                continue;
            }
            let read = |scale| expr::evaluate(text, &lookup, InputKind::Length, scale);
            let (Ok(in_unit), Ok(in_mm)) = (read(scale), read(1.0)) else {
                continue;
            };
            if in_unit.to_bits() != in_mm.to_bits() {
                *text = format!("{} mm", expr::rounded(in_unit));
                changed = true;
            }
        }
    }
    if changed {
        notes.push(
            "expressions that read bare numbers in the design's unit were written in millimeters, so those inputs no longer follow them"
                .to_owned(),
        );
    }
}

/// `rows` with every expression replaced by its value, for a writer that cannot evaluate them:
/// lengths as `12 mm`, angles as `30 deg`, counts as `3`, and positions as numbers.
pub fn evaluated_rows(rows: &[Value], parameters: &[SavedParameter]) -> Result<Vec<Value>, String> {
    let known: HashMap<&str, Option<expr::Value>> = parameters
        .iter()
        .map(|p| {
            (
                p.name.as_str(),
                p.value.map(|v| expr::from_reported(v, &p.unit)),
            )
        })
        .collect();
    let lookup = |name: &str| {
        known
            .get(name)
            .map(|value| value.ok_or_else(|| format!("parameter {name:?} has no value")))
    };
    let mut rows = rows.to_vec();
    for row in &mut rows {
        let name = text(row, "name").unwrap_or("feature").to_owned();
        for input in inputs::of(row) {
            let Some(slot) = row.pointer_mut(&input.pointer) else {
                continue;
            };
            let Value::String(source) = slot else {
                continue;
            };
            let value = expr::evaluate(source, &lookup, input.kind, 1.0)
                .map_err(|why| format!("feature {name:?}: {why}"))?;
            let value = expr::rounded(value);
            *slot = match (input.role, input.kind) {
                (Role::Placement, _) => Value::from(value),
                (Role::Input, InputKind::Length) => Value::from(format!("{value} mm")),
                (Role::Input, InputKind::Angle) => Value::from(format!("{value} deg")),
                (Role::Input, _) => Value::from(format!("{value}")),
            };
        }
    }
    Ok(rows)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests;
