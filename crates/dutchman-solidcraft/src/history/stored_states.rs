//! The bodies a Fusion design stores after each step of a history, for the check that compares
//! the replay with them step by step.

use std::collections::{BTreeMap, BTreeSet};

use dutchman_core::design_history::states::measures::{DesignStates, MeasuredBody, StoredStep};
use dutchman_core::Model;
use serde_json::Value;

use super::{base, History, Mapping};
use crate::verify::{states, StoredBody};

/// The steps of `history` that can be compared with a stored state, in timeline order: the id
/// of the last feature written for each source row, and the row. The source states the bodies
/// only after the whole source feature, so a helper written ahead of it is no step of its own.
/// Sketches build no body.
pub(crate) fn steps(history: &History) -> Vec<(u64, usize)> {
    let mut steps: Vec<(u64, usize)> = Vec::new();
    for feature in &history.features {
        if feature.get("type").and_then(Value::as_str) == Some("sketch") {
            continue;
        }
        let Some(id) = feature.get("id").and_then(Value::as_u64) else {
            continue;
        };
        let Some(row) = history.sources.get(&id).copied() else {
            continue;
        };
        match steps.last_mut() {
            Some((last, at)) if *at == row => *last = id,
            _ => steps.push((id, row)),
        }
    }
    steps
}

/// Takes from `stored` the source's own state after every step of a history about to be kept
/// in part. A step without a usable state is left out, which is unknown.
pub(crate) fn measure(mapping: &mut Mapping, stored: &DesignStates<'_>, part: &Model) {
    let Mapping {
        result, features, ..
    } = mapping;
    let Ok(history) = result else {
        return;
    };
    // These bodies are written once, as the design ends with them. The replay holds them so from
    // the first step on, whatever the later steps still do to them in the source.
    let finished: BTreeSet<String> = history
        .features
        .iter()
        .flat_map(base::finished_bodies)
        .map(str::to_owned)
        .collect();
    let steps = steps(history);
    let mut found = BTreeMap::new();
    for (_, row) in &steps {
        let Some(outcome) = features.get(*row) else {
            continue;
        };
        let Some(source) = outcome.source_id.as_deref() else {
            continue;
        };
        let Some(mut step) = stored.after(part, source) else {
            continue;
        };
        let stated = step.bodies.len();
        step.bodies
            .retain(|body| body.as_it_ends || !finished.contains(&body.id));
        step.complete &= step.bodies.len() == stated;
        found.insert(*row, step);
    }
    history.stored_states = found;
}

/// A stored step as exact bodies, for the checks made while features map. `None` unless the
/// source's list is complete, the state can't lack anything unsaid, and every body has an exact
/// box and volume: a box alone can't tell one profile region from another.
pub(crate) fn exact(step: &StoredStep) -> Option<Vec<StoredBody>> {
    if !step.complete {
        return None;
    }
    shown(step)
}

/// The same where the source's list can lack a body, for a check that takes the replay only when
/// it holds exactly these: a body the list lacks then refuses the replay that makes it.
pub(crate) fn shown(step: &StoredStep) -> Option<Vec<StoredBody>> {
    if step.may_be_short || step.bodies.is_empty() {
        return None;
    }
    step.bodies.iter().map(exact_body).collect()
}

fn exact_body(body: &MeasuredBody) -> Option<StoredBody> {
    let ([x, y, z], [to_x, to_y, to_z]) = states::exact_box(body.bounds.as_ref()?)?;
    // Equal boxes and face counts can hold pockets of different depths.
    let (volume, _) = body.volume.filter(|volume| states::exact_volume(*volume))?;
    Some(StoredBody {
        lengths: Some([to_x - x, to_y - y, to_z - z]),
        center: [(x + to_x) * 0.5, (y + to_y) * 0.5, (z + to_z) * 0.5],
        exact: true,
        volume: Some(volume),
        // As stored: a source that splits a surface refuses the inference, which is the safe way
        // to be wrong before the feature is written.
        faces: body.faces.map(|(_, stored)| stored),
    })
}

#[cfg(test)]
pub(super) mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use dutchman_core::design_history::states::measures::StoredBox;
    use dutchman_core::{Report, Severity};
    use serde_json::json;

    #[test]
    fn a_step_is_the_last_body_feature_of_its_source_row() {
        let history = History {
            features: vec![
                json!({"id": 1, "type": "sketch"}),
                // An import written ahead of the feature that uses it.
                json!({"id": 2, "type": "import"}),
                json!({"id": 3, "type": "extrude"}),
                json!({"id": 4, "type": "sketch"}),
                json!({"id": 5, "type": "fillet"}),
                // No source row: nothing to compare it with.
                json!({"id": 6, "type": "extrude"}),
            ],
            sources: BTreeMap::from([(1, 0), (2, 1), (3, 1), (4, 2), (5, 3)]),
            ..History::default()
        };
        assert_eq!(steps(&history), [(3, 1), (5, 3)]);
    }

    const SCOPE: &str = "test:design:product-definition#1";
    const CUBE: &str = "synthetic:cube:body#0";

    fn feature_id(n: usize) -> String {
        format!("test:design:feature#{n}")
    }

    /// The cadmpeg example cube, 10 mm a side, as a Fusion design of three features. States are
    /// stored after the first two, where the cube still stood 7 mm away along X: the third
    /// feature changes the body.
    pub(in crate::history) fn design() -> Model {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../dutchman-core/tests/fixtures/generated_unit_cube.f3d");
        let format = dutchman_core::Format::FusionArchive;
        let mut model = dutchman_core::read(format, &path, &mut Report::default()).unwrap();
        let cube = cadmpeg_ir::examples::unit_cube().unwrap();
        let mut wire = dutchman_core::ir_wire::to_value(&cube).unwrap();
        let mut earlier = serde_json::to_value(&cube.geometry).unwrap();
        for (arena, key) in [
            ("points", "position"),
            ("surfaces", "origin"),
            ("curves", "origin"),
        ] {
            for row in earlier[arena].as_array_mut().unwrap() {
                shift(row, key);
            }
        }
        let mut nothing = earlier.clone();
        for rows in nothing.as_object_mut().unwrap().values_mut() {
            *rows = json!([]);
        }
        let at = |n: usize| json!({"kind": "after", "value": {"kind": "feature", "value": feature_id(n)}});
        let state = |n: usize, records: &Value, base: Value| {
            json!({"id": format!("test:design:evaluation#{n}"), "scope": SCOPE,
                "status": "current", "of": {"kind": "state", "value": at(n)},
                "content": {"base": base, "delta": {"records": records, "removed": [],
                    "names": [], "owners": {}, "members": {}, "instance_bodies": [],
                    "poses": []}}})
        };
        let definitions = wire["model"]["product_definitions"].as_array_mut().unwrap();
        for definition in definitions.iter_mut() {
            definition["bodies"] = json!([]);
        }
        definitions.push(json!({"id": SCOPE, "storage": {"kind": "embedded"},
            "bom_properties": {}, "bodies": [CUBE], "occurrences": [], "instance_bodies": []}));
        let members: Vec<Value> = (1..4)
            .map(|n| json!({"kind": "feature", "value": feature_id(n)}))
            .collect();
        let design = &mut wire["design"];
        design["scopes"] = json!([{"definition": SCOPE, "roots": ["test:design:timeline#1"],
            "active_arrangements": [], "occurrences": {}, "unproduced": [],
            "current": [{"at": at(3), "bodies": [CUBE], "poses": [], "status": "current"}]}]);
        design["containers"] = json!([{"kind": "ordered", "value": {
            "id": "test:design:timeline#1", "kind": "timeline", "members": members,
            "folders": [], "rollback": {"kind": "end"}}}]);
        design["features"] = (1..4)
            .map(|n| {
                json!({"id": feature_id(n), "name": format!("Step {n}"),
                    "definition": {"operation": {"kind": "native", "value": {
                        "kind": "f3d:Align", "native_options": {}, "source_settings": {}}}}})
            })
            .collect();
        design["evaluations"] = json!([
            state(2, &earlier, json!({"kind": "current", "value": at(3)})),
            state(
                1,
                &nothing,
                json!({"kind": "evaluation", "value": "test:design:evaluation#2"})
            ),
        ]);
        let source = model.ir.source.clone();
        *model.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
        model.ir.source = source;
        model
    }

    /// Moves every point stored under `key` in `value` by 7 mm along X.
    fn shift(value: &mut Value, key: &str) {
        match value {
            Value::Object(fields) => {
                for (name, child) in fields {
                    if name == key {
                        if let Some(x) = child.get_mut("x") {
                            *x = json!(x.as_f64().unwrap() + 7.0);
                        }
                    } else {
                        shift(child, key);
                    }
                }
            }
            Value::Array(rows) => rows.iter_mut().for_each(|row| shift(row, key)),
            _ => {}
        }
    }

    /// The stored states taken for a history of [`design`]: an extrude, a fillet and a chamfer.
    /// `imported`: the first step is written as the body the design ends with.
    fn measured_design(imported: bool, losses: &[(&str, &str)]) -> BTreeMap<usize, StoredStep> {
        let model = design();
        let mut report = Report::default();
        for (code, text) in losses {
            report.push_coded(
                Severity::Info,
                *code,
                code,
                format!("scope {SCOPE}: {text}"),
            );
        }
        let mut history = History::default();
        let mut features = Vec::new();
        for (row, kind) in ["extrude", "fillet", "chamfer"].into_iter().enumerate() {
            let id = row as u64 + 1;
            let mut written = json!({"id": id, "type": kind, "name": format!("Step {id}")});
            if imported && row == 0 {
                written["type"] = json!("import");
                written["_bodies"] = json!([CUBE]);
            }
            history.features.push(written);
            history.sources.insert(id, row);
            features.push(dutchman_core::FeatureOutcome {
                source_id: Some(feature_id(row + 1)),
                selected_face_ids: Vec::new(),
                fillet_order_evidence: None,
                blend_diagnostics: Vec::new(),
                output: Default::default(),
                name: Some(format!("Step {id}")),
                kind: kind.to_owned(),
                status: dutchman_core::FeatureStatus::Mapped,
                reason: None,
                ordinal: None,
                variant: None,
                profile_unverified: false,
                body_unchecked: false,
                reapplied: false,
                final_body: false,
                inferred: None,
                stated: None,
            });
        }
        let mut mapping = Mapping {
            notes: Report::default(),
            result: Ok(history),
            features,
            references: History::default(),
            keep_sketches: false,
            withdrawn: Vec::new(),
        };
        let stored = DesignStates::new(&model, report.losses(), true);
        measure(&mut mapping, &stored, &model);
        mapping.result.unwrap().stored_states
    }

    #[test]
    fn each_step_gets_the_body_stored_after_it() {
        let steps = measured_design(false, &[]);
        // No state is stored after the last step: the final check compares it.
        assert_eq!(steps.keys().copied().collect::<Vec<_>>(), [0, 1]);
        let volume = |row: usize| steps[&row].bodies[0].volume.map(|(volume, _)| volume);
        // A box can't show a pocket of the wrong depth, so every step has its volume.
        for row in [0, 1] {
            assert!((volume(row).unwrap() - 1000.0).abs() < 1e-6);
        }
    }

    #[test]
    fn a_body_written_as_the_design_ends_waits_for_its_last_change() {
        // The last step still changes the body, so neither step before it has anything to
        // compare. Written as its own feature makes it, the body is compared.
        let bodies = |imported: bool| {
            let steps = measured_design(imported, &[]);
            [0, 1].map(|row| steps[&row].bodies.len())
        };
        assert_eq!(bodies(true), [0, 0]);
        assert_eq!(bodies(false), [1, 1]);
        // What is left out is known to be missing.
        let complete = |imported: bool| {
            let steps = measured_design(imported, &[]);
            [0, 1].map(|row| steps[&row].complete)
        };
        assert_eq!(complete(true), [false, false]);
        assert_eq!(complete(false), [true, true]);
    }

    #[test]
    fn what_the_reader_assumed_reaches_the_steps_of_a_history() {
        let steps = measured_design(
            false,
            &[("f3d/history.state-inferred", "worded in another way.")],
        );
        assert!(steps.is_empty());
        let omitted = "the states after its timeline items omit the bodies f3d:x:body#8 of the head of x.smbh: y.";
        let steps = measured_design(false, &[("f3d/history.state-body-omitted", omitted)]);
        assert!(steps.len() == 2 && steps.values().all(|step| !step.counted && !step.complete));
    }

    /// A split that cuts beyond its tool stays where a stored state can show what it made.
    #[test]
    fn a_split_beyond_its_tool_waits_only_for_a_state_that_can_differ() {
        let cube = ([0.0; 3], [10.0; 3]);
        let step = StoredStep {
            bodies: vec![MeasuredBody {
                id: "synthetic:body#1".to_owned(),
                bounds: Some(StoredBox {
                    outer: cube,
                    inner: Some(cube),
                }),
                faces: None,
                volume: None,
                centroid: None,
                area: None,
                pieces: 1,
                as_it_ends: false,
            }],
            counted: true,
            complete: true,
            may_be_short: false,
        };
        let with = |row: usize, step: StoredStep| History {
            features: vec![
                json!({"id": 1, "type": "extrude", "name": "Posts"}),
                json!({"id": 2, "type": "split", "name": "Split"}),
                json!({"id": 3, "type": "fillet", "name": "Fillet"}),
            ],
            sources: BTreeMap::from([(1, 0), (2, 1), (3, 2)]),
            splits_beyond_tool: BTreeMap::from([(
                2,
                ["synthetic:body#1", "synthetic:body#2"]
                    .map(str::to_owned)
                    .into(),
            )]),
            stored_states: BTreeMap::from([(row, step)]),
            ..History::default()
        };
        let refused = |history: &History, confirmed: &[usize]| {
            let confirmed = confirmed.iter().copied().collect();
            let found = history.first_split_beyond_tool(&confirmed);
            found.map(|(row, _)| row)
        };
        // A state before the split says nothing; one after it, or after a later step, does.
        assert_eq!(refused(&with(0, step.clone()), &[0]), Some(1));
        for row in [1, 2] {
            assert_eq!(refused(&with(row, step.clone()), &[]), None);
        }
        // A later step that was cut is no longer compared.
        let mut cut = with(2, step.clone());
        cut.features.pop();
        assert_eq!(refused(&cut, &[]), Some(1));
        // Where the source stores the bodies the kept steps end with, that comparison decides.
        let mut ended = with(0, step.clone());
        let end = StoredBody {
            lengths: None,
            center: [5.0; 3],
            exact: false,
            volume: None,
            faces: None,
        };
        ended.stored_bodies.insert(3, vec![end]);
        assert_eq!(refused(&ended, &[]), None);
        // A body that is not known to reach anywhere can't show that the replay's is smaller,
        // and a measured one beside the pieces says nothing about them.
        let mut outer = step.clone();
        outer.bodies[0].bounds.as_mut().unwrap().inner = None;
        assert_eq!(refused(&with(1, outer.clone()), &[]), Some(1));
        outer.bodies[0].volume = Some((1000.0, 1e-3));
        assert_eq!(refused(&with(1, outer), &[]), None);
        let beside = |measured: [bool; 3]| {
            let mut state = step.clone();
            let body = state.bodies.remove(0);
            for (n, measured) in measured.into_iter().enumerate() {
                let mut body = body.clone();
                body.id = format!("synthetic:body#{}", n + 1);
                body.bounds = body.bounds.filter(|_| measured);
                state.bodies.push(body);
            }
            with(1, state)
        };
        assert_eq!(refused(&beside([false, true, true]), &[]), Some(1));
        assert_eq!(refused(&beside([true, false, true]), &[]), Some(1));
        assert_eq!(refused(&beside([true, true, false]), &[]), None);
        // Without the ids of both pieces, every body has to be known.
        let mut unnamed = beside([true, true, false]);
        unnamed.splits_beyond_tool = BTreeMap::from([(2, BTreeSet::new())]);
        assert_eq!(refused(&unnamed, &[]), Some(1));
        // States in which no difference would count, unless one was found to match.
        let mut short = step.clone();
        short.may_be_short = true;
        let mut pieces = step.clone();
        pieces.bodies[0].pieces = 2;
        let mut unmeasured = step.clone();
        unmeasured.bodies[0].bounds = None;
        for state in [short, pieces, unmeasured] {
            let history = with(1, state);
            assert_eq!(refused(&history, &[]), Some(1));
            assert_eq!(refused(&history, &[1]), None);
        }
    }

    #[test]
    fn only_a_complete_step_of_exact_bodies_proves_an_inference() {
        let cube = ([0.0; 3], [10.0; 3]);
        let body = MeasuredBody {
            id: "synthetic:body#1".to_owned(),
            bounds: Some(StoredBox {
                outer: cube,
                inner: Some(cube),
            }),
            faces: Some((6, 7)),
            volume: Some((1000.0, 1e-3)),
            centroid: Some(([5.0; 3], 1e-6)),
            area: None,
            pieces: 1,
            as_it_ends: false,
        };
        let step = StoredStep {
            bodies: vec![body.clone()],
            counted: true,
            complete: true,
            may_be_short: false,
        };
        let found = exact(&step).unwrap();
        assert_eq!(found[0].center, [5.0; 3]);
        assert_eq!(found[0].lengths, Some([10.0; 3]));
        assert_eq!((found[0].volume, found[0].faces), (Some(1000.0), Some(7)));

        let mut loose = step.clone();
        loose.bodies[0].volume = Some((1000.0, 5.0));
        assert_eq!(exact(&loose), None);
        let mut open = step.clone();
        open.complete = false;
        assert_eq!(exact(&open), None);
        assert_eq!(shown(&open), Some(found));
        let mut short = step.clone();
        short.may_be_short = true;
        assert_eq!(exact(&short), None);
        assert_eq!(shown(&short), None);
        let mut unmeasured = step;
        unmeasured.bodies.push(MeasuredBody {
            bounds: None,
            ..body
        });
        assert_eq!(exact(&unmeasured), None);
    }
}
