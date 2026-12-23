//! `dutchman.history/1`: the feature history as Dutchman hands it to a module that writes.
//!
//! The rows come from [`super::project`], the same ones the SolidCraft mapper reads, but the
//! field names here are ours and documented in `docs/module-history.md`. They stay fixed within
//! a schema version, whatever the rows or cadmpeg's design layer call things.
//!
//! Nothing is guessed. A step this version cannot describe stays in the list as `unread` with
//! its reason, and a picked face or edge says how it is known.

mod geometry;
mod loops;
mod picks;
mod steps;

use std::collections::BTreeMap;

use cadmpeg_ir::CadIr;
use serde_json::{json, Map, Value};

use super::json::{kind, payload, rows, text};
use super::{parameters, states, Plan};
use crate::{Report, Severity};

/// The schema name of the history document.
pub const SCHEMA: &str = "dutchman.history/1";

/// The resolved number of each parameter.
type Values<'a> = BTreeMap<&'a str, f64>;

/// What every part of the export reads.
struct Source<'a> {
    design: &'a Value,
    plan: &'a Plan<'a>,
    /// Whether a body stands unmoved in the stored shape before a step.
    unmoved: &'a (dyn Fn(&str, &str) -> bool + 'a),
    /// The projected sketch rows by sketch id.
    sketches: BTreeMap<&'a str, &'a Value>,
    /// The projected curve rows by entity id.
    curves: BTreeMap<&'a str, &'a Value>,
    /// The resolved number of each parameter, in millimeters or radians.
    values: &'a Values<'a>,
}

impl Source<'_> {
    /// A dimension: its value, its unit, and the parameter that drives it when the design binds
    /// one. `value` is the number the step uses, `stated` what the design states for it.
    fn dimension(&self, value: f64, unit: &str, stated: Option<&Value>) -> Value {
        dimension(self.values, value, unit, stated)
    }

    /// A dimension read straight from the design.
    fn stated(&self, stated: Option<&Value>, unit: &str) -> Result<Value, String> {
        let stated = stated.ok_or("a size is not stated")?;
        let value = match parameters::bound(self.design, stated)? {
            Some(bound) => bound.value,
            None => super::json::number(stated)?,
        };
        Ok(self.dimension(value, unit, Some(stated)))
    }
}

fn dimension(values: &Values<'_>, value: f64, unit: &str, stated: Option<&Value>) -> Value {
    let mut out = json!({"value": value, "unit": unit});
    let bound = stated
        .filter(|stated| matches!(kind(stated), Some("parameter" | "negated")))
        .and_then(|stated| payload(stated).as_str());
    let (Some(id), Some(fields)) = (bound, out.as_object_mut()) else {
        return out;
    };
    let Some(number) = values.get(id).copied().filter(|n| *n != 0.0) else {
        return out;
    };
    // The step may use the parameter's value negated, doubled, or halved.
    let ratio = value / number;
    if let Some(factor) = [1.0, -1.0, 2.0, -2.0, 0.5, -0.5]
        .into_iter()
        .find(|factor: &f64| (ratio - factor).abs() <= 1e-9)
    {
        fields.insert("parameter".into(), json!(id));
        if factor != 1.0 {
            fields.insert("factor".into(), json!(factor));
        }
    }
    out
}

/// The history of `ir` as a `dutchman.history/1` document. `format` is the source format's
/// stable id, `name` the design's display name, and `read` what was reported while the file was
/// read: the assumptions in it are part of what a module has to know.
pub fn history(ir: &CadIr, format: &str, name: &str, read: &Report) -> Value {
    let mut report = Report::default();
    let design = super::history_design(ir).unwrap_or(Value::Null);
    let rewritten = super::Rewritten {
        doubts: states::Doubts::read(read.losses()),
        ..super::Rewritten::default()
    };
    let projected = super::project_planned(ir, &design, &rewritten, &mut report);
    let index = states::StateIndex::new(ir);
    let unmoved = |step: &str, body: &str| index.input_body_unmoved(step, body);
    let mut out = Map::new();
    out.insert("schema".into(), json!(SCHEMA));
    out.insert("source".into(), json!({"format": format, "name": name}));
    out.insert("units".into(), json!({"length": "mm", "angle": "rad"}));
    out.insert("parameters".into(), parameter_rows(ir, &design));

    let values: Values<'_> = super::json::rows(&design, "parameters")
        .filter_map(|row| Some((text(row, "id")?, payload(row.get("value")?).as_f64()?)))
        .filter(|(_, value)| value.is_finite())
        .collect();
    let (rows, plan) = match projected {
        Some((mut rows, _, Some(mut plan))) => {
            // The rows took the stored shapes over; the picks are read against them.
            if let Some(Value::Array(states)) =
                rows.get_mut("feature_input_topologies").map(Value::take)
            {
                plan.input_topologies.extend(states);
                // Their order changed, so the positions by step are found again.
                plan.input_index.take();
            }
            if let Some(Value::Array(entries)) =
                rows.get_mut(crate::state_parts::ARENA).map(Value::take)
            {
                plan.parts = crate::state_parts::Parts::from_entries(entries);
            }
            (rows, plan)
        }
        other => {
            // Without a plan there is no order to hand over. The report holds the reason.
            let reason = report
                .losses()
                .iter()
                .find(|loss| loss.severity != Severity::Info)
                .map_or_else(
                    || "the file holds no feature history".to_owned(),
                    |loss| loss.detail.clone(),
                );
            out.insert("state".into(), json!("none"));
            out.insert("reason".into(), json!(reason));
            // A design saved without history can still hold sketches.
            let rows = other.map_or(Value::Null, |(rows, _, _)| rows);
            out.insert(
                "sketches".into(),
                sketch_rows(&BTreeMap::new(), &design, &values, &rows),
            );
            out.insert("steps".into(), json!([]));
            out.insert("notes".into(), notes(&[], &[read, &report]));
            out.insert("bodies".into(), body_rows(ir, &BTreeMap::new()));
            return Value::Object(out);
        }
    };
    let source = Source {
        design: &design,
        plan: &plan,
        unmoved: &unmoved,
        sketches: super::json::rows(&rows, "sketches")
            .filter_map(|row| Some((text(row, "id")?, row)))
            .collect(),
        curves: super::json::rows(&rows, "sketch_entities")
            .filter_map(|row| Some((text(row, "id")?, row)))
            .collect(),
        values: &values,
    };
    let steps = steps::list(&source, &rows);
    let unread = steps
        .iter()
        .any(|step| step.pointer("/operation/kind").and_then(Value::as_str) == Some("unread"));
    let mut makers = BTreeMap::new();
    for step in &steps {
        let id = text(step, "id").unwrap_or_default();
        for body in step
            .get("makes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            makers.insert(body.to_owned(), id.to_owned());
        }
    }
    out.insert(
        "state".into(),
        json!(if unread { "partial" } else { "read" }),
    );
    out.insert(
        "sketches".into(),
        sketch_rows(&plan.sketch_features, &design, &values, &rows),
    );
    out.insert("notes".into(), notes(&steps, &[read, &report]));
    out.insert("steps".into(), json!(steps));
    out.insert("bodies".into(), body_rows(ir, &makers));
    Value::Object(out)
}

/// The most notes handed over.
const MAX_NOTES: usize = 10_000;

/// What was assumed, approximated, or left out on the way here. A note belongs to the steps whose
/// ids its message names, as whole words, or to the one step it is reported about by name.
fn notes(steps: &[Value], reports: &[&Report]) -> Value {
    let mut owners: BTreeMap<&str, Option<&str>> = BTreeMap::new();
    for step in steps {
        let Some(id) = text(step, "id") else { continue };
        let sketch = step.pointer("/operation/sketch").and_then(Value::as_str);
        for key in [Some(id), text(step, "name"), sketch].into_iter().flatten() {
            owners
                .entry(key)
                .and_modify(|owner| {
                    // Two steps of one name: the note could mean either.
                    if *owner != Some(id) {
                        *owner = None;
                    }
                })
                .or_insert(Some(id));
        }
    }
    let ids: std::collections::BTreeSet<&str> =
        steps.iter().filter_map(|step| text(step, "id")).collect();
    let mut out: Vec<Value> = Vec::new();
    let mut said = std::collections::BTreeSet::new();
    for loss in reports.iter().flat_map(|report| report.losses()) {
        // Said by the document itself: where the history came from, why a step is unread, and
        // which curves have no stated role. Part positions are about assemblies.
        if matches!(
            loss.code.as_deref(),
            Some(super::CODE_PROJECTED | super::CODE_FEATURE | super::CODE_CONSTRUCTION)
        ) || loss.subject == "part positions"
        {
            continue;
        }
        let mut note = json!({
            "severity": match loss.severity {
                Severity::Info => "info",
                Severity::Degraded => "degraded",
                Severity::Dropped => "dropped",
            },
            "message": loss.detail,
        });
        if let Some(fields) = note.as_object_mut() {
            if let Some(code) = &loss.code {
                fields.insert("code".into(), json!(code));
            }
            let mut named: Vec<&str> = Vec::new();
            for word in loss.detail.split_whitespace() {
                let word = word.trim_matches(|c: char| ".,;:!?()[]{}\"'`".contains(c));
                if let Some(id) = ids.get(word).filter(|id| !named.contains(*id)) {
                    named.push(id);
                }
            }
            if named.is_empty() {
                named.extend(owners.get(loss.subject.as_str()).copied().flatten());
            }
            if !named.is_empty() {
                fields.insert("steps".into(), json!(named));
            } else if loss.code.as_deref() != Some(loss.subject.as_str()) {
                fields.insert("about".into(), json!(loss.subject));
            }
        }
        if out.len() < MAX_NOTES && said.insert(note.to_string()) {
            out.push(note);
        }
    }
    json!(out)
}

/// Every parameter with its value in the document's units. The expression and what it reads are
/// left out when the design does not state them completely.
fn parameter_rows(ir: &CadIr, design: &Value) -> Value {
    let read = super::parameters(ir);
    let read: BTreeMap<&str, &super::Parameter> =
        read.iter().map(|row| (row.id.as_str(), row)).collect();
    json!(rows(design, "parameters")
        .filter_map(|row| {
            let id = text(row, "id")?;
            let known = read.get(id);
            let mut out = Map::new();
            out.insert("id".into(), json!(id));
            let name = known
                .map(|known| known.entry.name.as_str())
                .or_else(|| text(row, "name"));
            if let Some(name) = name.filter(|name| !name.is_empty()) {
                out.insert("name".into(), json!(name));
            }
            if let Some(owner) = row
                .get("owner")
                .filter(|owner| kind(owner) == Some("feature"))
                .and_then(|owner| payload(owner).as_str())
            {
                out.insert("step".into(), json!(owner));
            }
            let value = row.get("value").map(payload).filter(|v| !v.is_null());
            out.insert("value".into(), value.cloned().unwrap_or(Value::Null));
            if let Some(known) = known {
                let unit = match known.entry.unit {
                    Some("mm") => "mm",
                    Some("deg" | "rad") => "rad",
                    _ => "none",
                };
                out.insert("unit".into(), json!(unit));
                if !known.entry.expression.is_empty() {
                    out.insert("expression".into(), json!(known.entry.expression));
                }
                if !known.dependencies.is_empty() {
                    out.insert("reads".into(), json!(known.dependencies));
                }
            }
            Some(Value::Object(out))
        })
        .collect::<Vec<_>>())
}

/// The bodies of the final shape, with the last step that made or changed each.
fn body_rows(ir: &CadIr, makers: &BTreeMap<String, String>) -> Value {
    use cadmpeg_ir::topology::BodyKind;
    json!(ir
        .geometry
        .bodies
        .iter()
        .map(|body| {
            let mut out = Map::new();
            out.insert("id".into(), json!(body.id.as_str()));
            if let Some(name) = &body.name {
                out.insert("name".into(), json!(name));
            }
            out.insert(
                "kind".into(),
                json!(match body.kind {
                    BodyKind::Solid => "solid",
                    BodyKind::Sheet => "surface",
                    BodyKind::Wire => "wire",
                    BodyKind::General => "mixed",
                }),
            );
            if let Some(step) = makers.get(body.id.as_str()) {
                out.insert("step".into(), json!(step));
            }
            Value::Object(out)
        })
        .collect::<Vec<_>>())
}

/// The sketches, with the step that carries each.
fn sketch_rows(
    carriers: &BTreeMap<String, String>,
    design: &Value,
    values: &Values<'_>,
    rows_: &Value,
) -> Value {
    // The projection reads a curve whose role the source leaves open as an ordinary one. Here it
    // stays open.
    let stated: BTreeMap<&str, bool> = rows(design, "sketch_entities")
        .filter_map(|row| {
            Some((
                text(row, "id")?,
                row.get("construction").and_then(Value::as_bool)?,
            ))
        })
        .collect();
    let mut curves: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
    for row in rows(rows_, "sketch_entities") {
        let (Some(sketch), Some(id)) = (text(row, "sketch"), text(row, "id")) else {
            continue;
        };
        let mut curve = geometry::flat_curve(row.get("geometry").unwrap_or(&Value::Null));
        if let Some(fields) = curve.as_object_mut() {
            fields.insert("id".into(), json!(id));
            fields.insert("construction".into(), json!(stated.get(id)));
        }
        curves.entry(sketch).or_default().push(curve);
    }
    let mut constraints: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
    // The projection's row says most about a constraint. Where it has none, or only a placeholder,
    // the design's own record is read, so every constraint of a sketch is in the list.
    let mut projected: BTreeMap<&str, &Value> = rows(rows_, "sketch_constraints")
        .filter_map(|row| Some((text(row, "id")?, row)))
        .collect();
    for record in rows(design, "sketch_constraints") {
        let (Some(sketch), Some(id)) = (text(record, "sketch"), text(record, "id")) else {
            continue;
        };
        let read = projected
            .remove(id)
            .map(|row| steps::constraint(values, row))
            .filter(|read| text(read, "kind") != Some("unread"))
            .unwrap_or_else(|| steps::stated_constraint(design, values, record));
        constraints.entry(sketch).or_default().push(read);
    }
    // What is left has no record of its own: a curve the source keeps as a copy of another.
    for row in projected.into_values() {
        if let Some(sketch) = text(row, "sketch") {
            constraints
                .entry(sketch)
                .or_default()
                .push(steps::constraint(values, row));
        }
    }
    json!(rows(rows_, "sketches")
        .filter_map(|row| {
            let id = text(row, "id")?;
            let mut out = Map::new();
            out.insert("id".into(), json!(id));
            if let Some(name) = text(row, "name") {
                out.insert("name".into(), json!(name));
            }
            if let Some(step) = carriers.get(id) {
                out.insert("step".into(), json!(step));
            }
            out.insert(
                "plane".into(),
                row.pointer("/placement/frame")
                    .and_then(geometry::frame)
                    .unwrap_or(Value::Null),
            );
            out.insert(
                "curves".into(),
                json!(curves.remove(id).unwrap_or_default()),
            );
            out.insert(
                "constraints".into(),
                json!(constraints.remove(id).unwrap_or_default()),
            );
            Some(Value::Object(out))
        })
        .collect::<Vec<_>>())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn said(message: &str, subject: &str) -> Value {
        let steps = [
            json!({"id": "f3d:design:feature#1", "name": "Pad"}),
            json!({"id": "f3d:design:feature#12", "name": "Pad"}),
            json!({"id": "f3d:design:feature#2", "name": "Cut"}),
            json!({"id": "f3d:design:feature#3", "name": "Outline",
                "operation": {"kind": "sketch", "sketch": "f3d:design:sketch#7"}}),
        ];
        let mut report = Report::default();
        report.push_coded(Severity::Degraded, subject, "test/assumed", message);
        notes(&steps, &[&report])[0]["steps"].clone()
    }

    #[test]
    fn a_note_belongs_to_the_steps_its_message_names_as_whole_words() {
        assert_eq!(
            said(
                "the extrude (f3d:design:feature#12), assumed",
                "test/assumed"
            ),
            json!(["f3d:design:feature#12"])
        );
        assert_eq!(
            said(
                "f3d:design:feature#2 and f3d:design:feature#1 share a state",
                "test/assumed"
            ),
            json!(["f3d:design:feature#2", "f3d:design:feature#1"])
        );
        assert_eq!(
            said("scope f3d:design:scope#1", "test/assumed"),
            Value::Null
        );
    }

    #[test]
    fn a_note_about_a_name_belongs_to_a_step_only_when_one_step_has_it() {
        assert_eq!(said("left out", "Cut"), json!(["f3d:design:feature#2"]));
        assert_eq!(said("left out", "Pad"), Value::Null);
        assert_eq!(
            said("left out", "f3d:design:sketch#7"),
            json!(["f3d:design:feature#3"])
        );
    }
}
