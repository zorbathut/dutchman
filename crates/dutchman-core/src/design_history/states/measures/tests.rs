//! Tests of the measures of stored states, on synthetic CADIR with a Fusion source.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::path::Path;

use cadmpeg_ir::CadIr;
use serde_json::{json, Value};

use super::{DesignStates, Limits, MeasuredBody, StoredStep, LIMITS};
use crate::design_history::tests::{
    blind, cut, design_only, extrude, feature, feature_id, native, new_body, square_sketch,
};
use crate::{Format, Model, Report, Severity};

const SCOPE: &str = "test:design:product-definition#1";
const OTHER: &str = "test:design:product-definition#2";
const CUBE: &str = "synthetic:cube:body#0";

fn fixture(name: &str) -> (Model, Report) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let mut report = Report::default();
    let model = crate::read(Format::FusionArchive, &path, &mut report).unwrap();
    (model, report)
}

fn model(ir: CadIr) -> Model {
    // The source record of a Fusion design, as the reader writes it.
    let (mut model, _) = fixture("generated_unit_cube.f3d");
    let source = model.ir.source.clone();
    *model.ir = ir;
    model.ir.source = source;
    model.name = "Synthetic".to_owned();
    model
}

/// `geometry` with ids of its own and every X coordinate moved by `x`.
fn moved(geometry: &Value, space: &str, x: f64) -> Value {
    fn shift(value: &mut Value, x: f64) {
        match value {
            Value::Object(fields) => {
                for (key, child) in fields {
                    let point = matches!(key.as_str(), "position" | "origin" | "center");
                    if let Some(at) = child.get_mut("x").filter(|_| point) {
                        *at = json!(at.as_f64().unwrap() + x);
                    } else {
                        shift(child, x);
                    }
                }
            }
            Value::Array(rows) => rows.iter_mut().for_each(|row| shift(row, x)),
            _ => {}
        }
    }
    let text = geometry.to_string().replace("synthetic:cube:", space);
    let mut geometry: Value = serde_json::from_str(&text).unwrap();
    shift(&mut geometry, x);
    geometry
}

/// Every record of both geometries.
fn both(first: &Value, second: &Value) -> Value {
    let mut all = first.clone();
    for (arena, rows) in all.as_object_mut().unwrap() {
        let more = second[arena].as_array().unwrap().iter().cloned();
        rows.as_array_mut().unwrap().extend(more);
    }
    all
}

fn position(n: u32) -> Value {
    json!({"kind": "after", "value": {"kind": "feature", "value": feature_id(n)}})
}

/// The state after feature `n`: `base` with `records` put in.
fn state(n: u32, records: &Value, base: &Value) -> Value {
    json!({
        "id": format!("test:design:evaluation#{n}"), "scope": SCOPE, "status": "current",
        "of": {"kind": "state", "value": position(n)},
        "content": {"base": base, "delta": {"records": records, "removed": [],
            "names": [], "owners": {}, "members": {}, "instance_bodies": [], "poses": []}}
    })
}

fn after(n: u32) -> Value {
    json!({"kind": "evaluation", "value": format!("test:design:evaluation#{n}")})
}

/// The chain's root: the design as it ends, after the third feature.
fn current() -> Value {
    json!({"kind": "current", "value": position(3)})
}

/// Three features over the cube. `evaluations` gets the cube's geometry and the same arenas
/// with nothing in them.
fn design(evaluations: impl FnOnce(&Value, &Value) -> Vec<Value>) -> CadIr {
    design_of(
        [
            extrude(1, Some(blind(5.0)), new_body()),
            extrude(2, Some(blind(2.0)), cut()),
            extrude(3, Some(blind(2.0)), cut()),
        ],
        evaluations,
    )
}

/// [`design`] with the operations of its features.
fn design_of(
    operations: [Value; 3],
    evaluations: impl FnOnce(&Value, &Value) -> Vec<Value>,
) -> CadIr {
    let [first, second, third] = operations;
    let ir = design_only(
        vec![
            feature(1, "Base", first),
            feature(2, "Hole", second),
            feature(3, "Slot", third),
        ],
        vec![
            square_sketch(1, 1),
            square_sketch(2, 2),
            square_sketch(3, 3),
        ],
        None,
    );
    let cube = serde_json::to_value(&ir.geometry).unwrap();
    let mut nothing = cube.clone();
    for rows in nothing.as_object_mut().unwrap().values_mut() {
        *rows = json!([]);
    }
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    let definitions = wire["model"]["product_definitions"].as_array_mut().unwrap();
    // The definition with the timeline owns the cube, as the root component of a Fusion design
    // does. The example gives it to a definition of its own, and a body no definition lists
    // belongs to the timeline's.
    for definition in definitions.iter_mut() {
        let root = definition["id"] == SCOPE;
        definition["bodies"] = if root { json!([CUBE]) } else { json!([]) };
    }
    definitions.push(
        json!({"id": OTHER, "storage": {"kind": "embedded"}, "bom_properties": {},
        "bodies": [], "occurrences": [], "instance_bodies": []}),
    );
    wire["design"]["scopes"][0]["current"] =
        json!([{"at": position(3), "bodies": [CUBE], "poses": [], "status": "current"}]);
    wire["design"]["evaluations"] = Value::Array(evaluations(&cube, &nothing));
    crate::ir_wire::from_value(wire).unwrap()
}

/// The states of `model` with `losses` reported, as `(code after "f3d/", text after the scope)`.
fn states<'a>(model: &'a Model, losses: &[(&str, &str)]) -> DesignStates<'a> {
    let mut report = Report::default();
    for (code, text) in losses {
        let code = format!("f3d/{code}");
        report.push_coded(
            Severity::Info,
            code.as_str(),
            code.as_str(),
            format!("scope {SCOPE}: {text}"),
        );
    }
    DesignStates::new(model, report.losses(), true)
}

fn ids(step: &StoredStep) -> Vec<&str> {
    step.bodies.iter().map(|body| body.id.as_str()).collect()
}

fn extents(body: &MeasuredBody) -> [f64; 3] {
    let bounds = body.bounds.unwrap();
    assert_eq!(bounds.inner, Some(bounds.outer), "a cube's box is tight");
    let (low, high) = bounds.outer;
    [high[0] - low[0], high[1] - low[1], high[2] - low[2]]
}

/// The cube as it ends in the last two steps, and a second one beside it before that.
fn chain() -> CadIr {
    design(|cube, nothing| {
        vec![
            state(3, nothing, &current()),
            state(2, nothing, &after(3)),
            state(1, &moved(cube, "synthetic:second:", 100.0), &after(2)),
        ]
    })
}

#[test]
fn what_a_file_leaves_open_is_told_from_how_closely_a_volume_was_computed() {
    let errors = |linear: f64| {
        let mut ir = chain();
        ir.tolerances = cadmpeg_ir::units::Tolerances::new(linear, 1e-6).unwrap();
        let part = model(ir);
        let step = states(&part, &[]).after(&part, &feature_id(3)).unwrap();
        let body = &step.bodies[0];
        let (volume, error) = body.volume.unwrap();
        (error / volume, body.volume_computing / volume)
    };
    let (close, computed) = errors(1e-6);
    assert!(close < 1e-4 && computed < 1e-4, "{close} {computed}");
    // A wide tolerance opens the volume and leaves the computation as it was.
    let (open, computed) = errors(0.01);
    assert!(open > 1e-3 && computed < 1e-6, "{open} {computed}");
}

#[test]
fn a_chain_of_changes_is_measured_as_whole_states() {
    let part = model(chain());
    let states = states(&part, &[]);
    let last = states.after(&part, &feature_id(3)).unwrap();
    assert_eq!(ids(&last), [CUBE]);
    let [body] = last.bodies.as_slice() else {
        panic!("{last:?}");
    };
    let [x, y, z] = extents(body);
    assert!(x > 0.0);
    assert_eq!(body.faces, Some((6, 6)));
    let (volume, error) = body.volume.unwrap();
    assert!((volume - x * y * z).abs() <= error + 1e-9 * volume);
    assert!(body.as_it_ends && last.counted);
    assert_eq!(states.after(&part, &feature_id(2)), Some(last));
    let first = states.after(&part, &feature_id(1)).unwrap();
    assert_eq!(ids(&first), [CUBE, "synthetic:second:body#0"]);
    assert!(first.bodies[0].as_it_ends);
    // The second cube is not in the design as it ends.
    assert!(!first.bodies[1].as_it_ends);
}

#[test]
fn a_body_a_later_step_changes_is_measured_again_and_not_as_it_ends() {
    // The first state holds the cube with every point moved: the same ids, another place.
    let part = model(design(|cube, nothing| {
        vec![
            state(3, nothing, &current()),
            state(1, &moved(cube, "synthetic:cube:", 7.0), &after(3)),
        ]
    }));
    let states = states(&part, &[]);
    let last = states.after(&part, &feature_id(3)).unwrap();
    let first = states.after(&part, &feature_id(1)).unwrap();
    let low = |step: &StoredStep| step.bodies[0].bounds.unwrap().outer.0[0];
    assert!((low(&first) - low(&last) - 7.0).abs() < 1e-9);
    assert!(last.bodies[0].as_it_ends && !first.bodies[0].as_it_ends);
    // No state after the second feature is stored: unknown, not "no bodies".
    assert_eq!(states.after(&part, &feature_id(2)), None);
}

/// `geometry` with a construction for the curve `made`, as a part of the curve `source`.
fn construct(geometry: &mut Value, made: &str, source: &str) {
    let arenas = geometry.as_object_mut().unwrap();
    let rows = arenas.entry("procedural_curves").or_insert(json!([]));
    rows.as_array_mut().unwrap().push(
        json!({"id": format!("{made}:construction"), "curve": made, "definition": {
        "kind": "subset", "source": source, "parameter_range": [0.0, 1.0], "sense": true}}),
    );
}

/// Adds the curves `ids` to `geometry`, each as the first curve is. No edge lies on them.
fn loose_curves(geometry: &mut Value, ids: &[&str]) {
    let rows = geometry["curves"].as_array_mut().unwrap();
    for id in ids {
        let mut row = rows[0].clone();
        row["id"] = json!(id);
        rows.push(row);
    }
}

#[test]
fn a_changed_support_of_a_construction_changes_only_its_own_body() {
    let cube = serde_json::to_value(cadmpeg_ir::examples::unit_cube().unwrap().geometry).unwrap();
    let other = moved(&cube, "synthetic:second:", 100.0);
    let curve = |geometry: &Value| geometry["edges"][0]["carrier"]["curve"].clone();
    let (ours, theirs) = (curve(&cube), curve(&other));
    let (ours, theirs) = (ours.as_str().unwrap(), theirs.as_str().unwrap());
    let mut all = both(&cube, &other);
    let loose = [
        "test:model:curve#near",
        "test:model:curve#far",
        "test:model:curve#shared",
        "test:model:curve#free",
    ];
    loose_curves(&mut all, &loose);
    // An edge's curve is part of a curve that is itself part of another, and that one of the
    // first again. Both bodies reach the shared one.
    construct(&mut all, ours, "test:model:curve#near");
    construct(&mut all, "test:model:curve#near", "test:model:curve#far");
    construct(&mut all, "test:model:curve#far", "test:model:curve#near");
    construct(&mut all, theirs, "test:model:curve#shared");
    let edge = cube["edges"][1]["carrier"]["curve"].as_str().unwrap();
    construct(&mut all, edge, "test:model:curve#shared");
    let records: cadmpeg_ir::document::Topology = serde_json::from_value(all).unwrap();
    let held = super::holders(&records);
    assert_eq!(held.get("test:model:curve#near"), Some(&Some(CUBE)));
    assert_eq!(held.get("test:model:curve#far"), Some(&Some(CUBE)));
    assert_eq!(
        held.get("test:model:curve#far:construction"),
        Some(&Some(CUBE))
    );
    assert_eq!(held.get("test:model:curve#shared"), Some(&None));
    assert_eq!(held.get("test:model:curve#free"), None);
    // The bodies a change of one curve alone touches.
    let touched = |id: &str| {
        let mut delta = super::StateDelta::default();
        delta.records.curves = records
            .curves
            .iter()
            .filter(|curve| curve.id.as_str() == id)
            .cloned()
            .collect();
        super::touched(&delta, &[&held])
            .map(|bodies| bodies.into_iter().map(str::to_owned).collect::<Vec<_>>())
    };
    assert_eq!(touched("test:model:curve#far"), Some(vec![CUBE.to_owned()]));
    assert_eq!(touched("test:model:curve#shared"), None);
    assert_eq!(touched("test:model:curve#free"), None);
}

#[test]
fn a_state_the_reader_inferred_is_unknown_and_the_others_stay() {
    let part = model(chain());
    let two = feature_id(2);
    for (code, text) in [
        (
            "history.state-inferred",
            format!("the state after feature {two} is taken to be state 4 of x.smbh: y."),
        ),
        (
            "history.state-inferred",
            format!("the states after features {two} are inferred: y."),
        ),
        (
            "history.state-held",
            format!("features {two} store no history state: the state after each is taken to be the state that each history holds at it, as such an item changes no history."),
        ),
    ] {
        let states = states(&part, &[(code, &text)]);
        assert_eq!(states.after(&part, &two), None, "{text}");
        assert!(states.after(&part, &feature_id(1)).is_some());
        assert!(states.after(&part, &feature_id(3)).is_some());
    }
}

#[test]
fn a_named_native_record_says_nothing_about_a_state() {
    // cadmpeg names the record of inferred states too, and of sound ones not always.
    let named = model(design(|_, nothing| {
        let mut state = state(3, nothing, &current());
        state["native_ref"] = json!("f3d:native:record#1");
        vec![state]
    }));
    assert!(states(&named, &[]).after(&named, &feature_id(3)).is_some());
}

#[test]
fn bodies_held_on_an_assumption_are_left_out_of_every_state() {
    let part = model(chain());
    let second = "synthetic:second:body#0";
    for (code, text) in [
        (
            "history.state-body-inherited",
            format!("the states after its timeline items hold the current bodies {second} as the current geometry does, also before the item that makes them: x."),
        ),
        (
            "history.state-owner-assumed",
            format!("the states after its timeline items give the bodies {second} of x.smbh the owner {SCOPE} of the current bodies of that history; the file states no owner for them."),
        ),
        (
            "assembly.component-body-owner-fallback",
            format!("the states after its timeline items give the consumed bodies {second} of x.smbh the owner {SCOPE} that their entity cluster places them in, because x."),
        ),
    ] {
        let first = states(&part, &[(code, &text)])
            .after(&part, &feature_id(1))
            .unwrap();
        assert_eq!(ids(&first), [CUBE], "{text}");
        // What else the reader filled in isn't known, so the number of bodies proves nothing.
        assert!(!first.counted);
    }
}

#[test]
fn omitted_bodies_make_the_count_no_evidence() {
    let part = model(chain());
    let text = "the states after its timeline items omit the bodies f3d:x:body#8 of the head of x.smbh: the owner of their body-map pairs is not known.";
    let states = states(&part, &[("history.state-body-omitted", text)]);
    let first = states.after(&part, &feature_id(1)).unwrap();
    assert_eq!(first.bodies.len(), 2);
    assert!(!first.counted);
}

#[test]
fn a_loss_that_cannot_be_read_makes_every_state_unknown() {
    let part = model(chain());
    let states = states(
        &part,
        &[("history.state-inferred", "worded in another way.")],
    );
    for n in 1..=3 {
        assert_eq!(states.after(&part, &feature_id(n)), None);
    }
}

/// The Remove of a component, as cadmpeg names it.
const REMOVE: &str = "f3d:D3DC9613-9714-4DBE-99C4-0A76DB3327F1";

/// A Mirror Component, as cadmpeg names it.
const MIRROR: &str = "f3d:71BBEDD5-81F8-4585-816B-05908C207204";

const PART_BODY: &str = "synthetic:other:body#0";

/// A design with the cube at its root and a second one in a component of its own, and the
/// component as a part. The second cube stood elsewhere before the last step. `last` is the last
/// feature's operation, and the part's history has the features `built`.
fn component(last: Value, built: &[u32]) -> (Model, Model) {
    let whole = design_of(
        [
            extrude(1, Some(blind(5.0)), new_body()),
            extrude(2, Some(blind(2.0)), new_body()),
            last,
        ],
        |cube, nothing| {
            let mut second = state(2, &moved(cube, "synthetic:other:", 50.0), &after(3));
            second["content"]["delta"]["owners"] = json!({PART_BODY: OTHER});
            let mut first = state(1, nothing, &after(2));
            let gone = moved(cube, "synthetic:other:", 0.0);
            first["content"]["delta"]["removed"] = removed(&gone);
            first["content"]["delta"]["owners"] = json!({PART_BODY: null});
            vec![
                state(3, &moved(cube, "synthetic:other:", 100.0), &current()),
                second,
                first,
            ]
        },
    );
    let mut wire = crate::ir_wire::to_value(&whole).unwrap();
    let other = moved(&wire["geometry"], "synthetic:other:", 100.0);
    wire["geometry"] = both(&wire["geometry"], &other);
    wire["design"]["scopes"][0]["current"][0]["bodies"] = json!([CUBE, PART_BODY]);
    for definition in wire["model"]["product_definitions"].as_array_mut().unwrap() {
        if definition["id"] == OTHER {
            definition["bodies"] = json!([PART_BODY]);
        }
    }
    let whole = model(crate::ir_wire::from_value(wire).unwrap());
    let mut part = whole.clone();
    part.ir.fragment = true;
    part.ir.geometry = serde_json::from_value(other).unwrap();
    let kept: Vec<String> = built.iter().map(|n| feature_id(*n)).collect();
    part.ir
        .design
        .features
        .retain(|feature| kept.iter().any(|id| id == feature.id.as_str()));
    (whole, part)
}

/// References to every record of `geometry`, for a change that takes them away.
fn removed(geometry: &Value) -> Value {
    let kind = |arena: &str| match arena {
        "bodies" => "body".to_owned(),
        "vertices" => "vertex".to_owned(),
        _ => arena.trim_end_matches('s').to_owned(),
    };
    let rows = geometry
        .as_object()
        .unwrap()
        .iter()
        .flat_map(|(arena, rows)| {
            let kind = kind(arena);
            rows.as_array()
                .unwrap()
                .iter()
                .map(move |row| json!({"kind": kind, "value": row["id"]}))
                .collect::<Vec<_>>()
        });
    rows.collect()
}

#[test]
fn a_component_reads_its_own_bodies_from_the_whole_design() {
    let (whole, mut part) = component(extrude(3, Some(blind(2.0)), cut()), &[2, 3]);
    let states = states(&whole, &[]);
    let step = states.after(&part, &feature_id(2)).unwrap();
    assert_eq!(ids(&step), [PART_BODY]);
    assert!(!step.bodies[0].as_it_ends);
    // Before the feature that made it, the component had no body.
    let first = states.after(&part, &feature_id(1)).unwrap();
    assert!(first.bodies.is_empty());
    // Two components in one body list can't be told apart.
    assert_eq!(states.after(&whole, &feature_id(2)), None);
    // Another file's ids mean nothing here, and a slice can't resolve a state itself.
    part.source_file = Some("other.f3d".to_owned());
    assert_eq!(states.after(&part, &feature_id(2)), None);
    assert_eq!(
        DesignStates::new(&part, &[], true).after(&part, &feature_id(2)),
        None
    );
}

const POSES: (&str, &str) = (
    "history.state-poses-assumed",
    "the states after features x take the current occurrence poses and membership: features y after them move, create, or re-own occurrences, and the decoder reads no earlier pose or membership.",
);

#[test]
fn occurrences_that_move_later_leave_the_bodies_of_a_component_alone() {
    // The part's own history does not have the feature that made its body, so an uncertain
    // owner would leave the body out.
    for kind in [
        "f3d:CutPaste",
        "f3d:CopyPaste",
        "f3d:NewComponent",
        "f3d:Position",
        REMOVE,
        "f3d:d3dc9613-9714-4dbe-99c4-0a76db3327f1",
        MIRROR,
    ] {
        let (whole, part) = component(native(kind), &[3]);
        let step = states(&whole, &[POSES])
            .after(&part, &feature_id(2))
            .unwrap();
        assert_eq!(ids(&step), [PART_BODY], "{kind}");
        assert!(step.counted && step.complete);
        // The box is the body's own, in its own records: the poses don't enter it.
        assert!(step.bodies[0].bounds.unwrap().outer.0[0] > 40.0);
    }
}

#[test]
fn a_body_moved_into_a_component_counts_only_where_the_part_built_it() {
    // cadmpeg gives the body its final owner at every step, and no loss says so by itself.
    for kind in ["f3d:BodyToComponent", "f3d:Paste", "f3d:Something new"] {
        for losses in [&[POSES][..], &[]] {
            let (whole, part) = component(native(kind), &[3]);
            let step = states(&whole, losses).after(&part, &feature_id(2)).unwrap();
            assert!(step.bodies.is_empty(), "{kind}: {step:?}");
            // The body left out here may have been the component's all along.
            assert!(!step.complete, "{kind}");
            // The part whose history made it is still held to it: the 8 carried-sketch designs.
            let (whole, part) = component(native(kind), &[2, 3]);
            let step = states(&whole, losses).after(&part, &feature_id(2)).unwrap();
            assert_eq!(ids(&step), [PART_BODY], "{kind}");
        }
    }
    // The same where the reader could not settle the owners at all.
    let unresolved = "assembly.component-body-owner-unresolved";
    let (whole, part) = component(extrude(3, Some(blind(2.0)), cut()), &[3]);
    let mut report = Report::default();
    let code = format!("f3d/{unresolved}");
    report.push_coded(
        Severity::Info,
        code.as_str(),
        &code,
        "1 solved body binding has no owner.",
    );
    let states = DesignStates::new(&whole, report.losses(), true);
    assert!(states
        .after(&part, &feature_id(3))
        .unwrap()
        .bodies
        .is_empty());
}

/// cadmpeg's loss for states above the one that `feature`, the last item of a history, names.
fn tail(feature: &str) -> String {
    format!("no timeline position joins the states 8 of x.smbh, which it stores after state 7 of feature {feature}. They are the states of scopes that the timeline does not list, or of items whose scope tail is not read; the current state is taken to hold their change.")
}

#[test]
fn a_state_short_of_its_last_changes_is_unknown_and_so_is_what_builds_on_it() {
    // The second step is the last of its history and names a state below that history's last.
    // The state after the third, an item of another history, still holds the second cube, which
    // the changes the loss is about took away.
    let part = model(design(|cube, nothing| {
        vec![
            state(3, &moved(cube, "synthetic:second:", 100.0), &current()),
            state(2, nothing, &after(3)),
            state(1, nothing, &after(2)),
        ]
    }));
    let text = tail(&feature_id(2));
    let short = states(&part, &[("history.state-tail-assumed", &text)]);
    assert_eq!(short.after(&part, &feature_id(2)), None);
    // Only what the design ends with is sure to lack nothing.
    let later = short.after(&part, &feature_id(3)).unwrap();
    assert_eq!(ids(&later), [CUBE]);
    assert!(!later.counted);
    // The states before it are stored as they were.
    let first = short.after(&part, &feature_id(1)).unwrap();
    assert_eq!(first.bodies.len(), 2);
    assert!(first.counted);
}

#[test]
fn a_state_that_only_stands_for_the_end_is_unknown_when_the_end_holds_more() {
    // The last step has no change of its own here: its state is the current one, with the
    // changes no step accounts for.
    let part = model(chain());
    let text = tail(&feature_id(1));
    let states = states(&part, &[("history.state-tail-assumed", &text)]);
    assert_eq!(states.after(&part, &feature_id(3)), None);
    assert!(states.after(&part, &feature_id(2)).is_some());
}

/// A Base Feature that brought in `bodies`.
fn stored(bodies: Value) -> Value {
    json!({"kind": "stored", "value": {"bodies": bodies, "tessellations": [],
        "origin": {"kind": "base"}, "native_options": {}, "source_settings": {}}})
}

#[test]
fn a_step_that_can_store_several_states_says_so() {
    let pattern = json!({"kind": "unresolved", "value": {"family": "pattern",
        "native_options": {}, "source_settings": {}}});
    let part = model(design_of(
        [
            stored(json!([CUBE, "synthetic:second:body#0"])),
            pattern,
            stored(json!([CUBE])),
        ],
        |cube, nothing| {
            vec![
                state(3, &moved(cube, "synthetic:second:", 100.0), &current()),
                state(2, nothing, &after(3)),
                state(1, nothing, &after(2)),
            ]
        },
    ));
    let states = states(&part, &[]);
    let several = [1, 2, 3].map(|n| states.after(&part, &feature_id(n)).unwrap().may_be_short);
    assert_eq!(several, [true, true, false]);
}

#[test]
fn a_last_step_that_adds_a_body_leaves_the_others_as_the_design_ends() {
    let second = "synthetic:second:body#0";
    // cadmpeg states no state after the last step. The one before it is the finished design
    // without what that step added.
    let ir = design(|cube, nothing| {
        let mut before = state(2, nothing, &current());
        before["content"]["delta"]["removed"] = removed(&moved(cube, "synthetic:second:", 100.0));
        vec![
            before,
            state(1, &moved(cube, "synthetic:cube:", 7.0), &after(2)),
        ]
    });
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    let added = moved(&wire["geometry"], "synthetic:second:", 100.0);
    wire["geometry"] = both(&wire["geometry"], &added);
    wire["design"]["scopes"][0]["current"][0]["bodies"] = json!([CUBE, second]);
    let part = model(crate::ir_wire::from_value(wire).unwrap());
    let states = states(&part, &[]);
    let before = states.after(&part, &feature_id(2)).unwrap();
    assert_eq!(ids(&before), [CUBE]);
    assert!(before.bodies[0].as_it_ends);
    let first = states.after(&part, &feature_id(1)).unwrap();
    assert!(!first.bodies[0].as_it_ends);
}

#[test]
fn after_a_step_without_a_state_only_bodies_the_design_ends_with_are_compared() {
    // The second step has no state. It may have deleted the second cube, which the state after
    // the third would then still hold.
    let part = model(design(|cube, _| {
        vec![
            state(3, &moved(cube, "synthetic:second:", 100.0), &current()),
            state(1, &moved(cube, "synthetic:third:", 200.0), &after(3)),
        ]
    }));
    let two = feature_id(2);
    let text = format!("the states after features {two} are not stated: they store no history state, and the members and poses after them are not read.");
    let unread = states(&part, &[("history.state-unread", &text)]);
    let last = unread.after(&part, &feature_id(3)).unwrap();
    assert_eq!(ids(&last), [CUBE]);
    assert!(!last.counted && !last.complete);
    // The step before it is stored as it was.
    let first = unread.after(&part, &feature_id(1)).unwrap();
    assert_eq!(first.bodies.len(), 3);
    assert!(first.counted);
    // Without the loss, the missing state is one the reader had no doubt about.
    let clean = states(&part, &[]).after(&part, &feature_id(3)).unwrap();
    assert_eq!(clean.bodies.len(), 2);
}

#[test]
fn a_component_remove_without_a_state_takes_nothing_from_the_steps_before_it() {
    let extrude = |sketch| extrude(sketch, Some(blind(2.0)), new_body());
    let part = model(design_of(
        [extrude(1), native(REMOVE), extrude(3)],
        |cube, _| {
            vec![
                state(3, &moved(cube, "synthetic:second:", 100.0), &current()),
                state(1, &moved(cube, "synthetic:third:", 200.0), &after(3)),
            ]
        },
    ));
    let two = feature_id(2);
    let text = format!("the state after feature {two} is not stated: its scope tail is not read. The item is taken to commit no history state, and the states of the other items are their own stored states.");
    let unread = states(&part, &[("history.state-unread", &text)]);
    let first = unread.after(&part, &feature_id(1)).unwrap();
    assert_eq!(first.bodies.len(), 3);
    assert!(first.counted && first.complete);
    // The Remove may have changed a body, so the step after it is not sure.
    let last = unread.after(&part, &feature_id(3)).unwrap();
    assert!(!last.counted);
}

#[test]
fn steps_before_a_body_nothing_accounts_for_are_unknown() {
    let part = model(chain());
    let two = feature_id(2);
    let text = format!("the state before feature {two} is not stated: state 3 of x.smbh holds a body, and no earlier timeline item has a state of that history.");
    let states = states(&part, &[("history.state-unread", &text)]);
    assert_eq!(states.after(&part, &feature_id(1)), None);
    assert!(states.after(&part, &two).is_some());
}

#[test]
fn a_loss_about_one_history_leaves_the_bodies_of_the_others() {
    // The first step holds the cube of one history and the second cube of another.
    let (own, other) = ("f3d:brep/a.smbh/cube:", "f3d:brep/b.smbh/cube:");
    let mut wire = crate::ir_wire::to_value(&design(|cube, nothing| {
        vec![
            state(3, nothing, &current()),
            state(2, nothing, &after(3)),
            state(1, &moved(cube, "synthetic:second:", 100.0), &after(2)),
        ]
    }))
    .unwrap()
    .to_string();
    wire = wire
        .replace("synthetic:cube:", own)
        .replace("synthetic:second:", other);
    let part = model(crate::ir_wire::from_str(&wire).unwrap());
    let (first, second) = (format!("{own}body#0"), format!("{other}body#0"));
    let at_one = |code: &str, text: &str| {
        let states = states(&part, &[(code, text)]);
        states.after(&part, &feature_id(1)).map(|step| {
            assert!(!step.counted);
            ids(&step)
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
    };
    let unborn = |file: &str| {
        let text = format!("the state before feature {} is not stated: state 3 of x/BREP.{file} holds a body, and no earlier timeline item has a state of that history.", feature_id(2));
        at_one("history.state-unread", &text)
    };
    let short = |file: &str| {
        at_one(
            "history.state-tail-assumed",
            &tail(&feature_id(1)).replace("x.smbh", &format!("x/BREP.{file}")),
        )
    };
    for found in [unborn("a.smbh"), short("a.smbh")] {
        assert_eq!(found, Some(vec![second.clone()]));
    }
    for found in [unborn("b.smbh"), short("b.smbh")] {
        assert_eq!(found, Some(vec![first.clone()]));
    }
    // A history no body is of was not understood: every body may be meant.
    assert_eq!(unborn("c.smbh"), None);
    assert_eq!(short("c.smbh"), None);
}

/// Whether the state after the second step counts for one component of [`component`]: the one of
/// its own, or the one at the root. The first step is the last of `short`'s history.
struct Counts {
    root: bool,
    /// What the ids of the cube at the root and of the other component's begin with.
    spaces: [&'static str; 2],
    short: Vec<&'static str>,
    last: Value,
    /// More losses, as [`states`] takes them.
    losses: Vec<(&'static str, String)>,
    edit: fn(&mut Value),
}

/// What the ids begin with of the cube at the root, of the other component's, and of a third one,
/// which gets the history that is short.
const ROOTS: &str = "f3d:brep/b.smbh/cube:";
const OWN: &str = "f3d:brep/a.smbh/part:";
const MORE: &str = "synthetic:more:";

impl Default for Counts {
    fn default() -> Self {
        Self {
            root: false,
            spaces: [ROOTS, OWN],
            short: vec!["b.smbh"],
            last: extrude(3, Some(blind(2.0)), cut()),
            losses: Vec::new(),
            edit: |_| {},
        }
    }
}

impl Counts {
    fn read(&self) -> bool {
        let (whole, mut part) = component(self.last.clone(), &[2, 3]);
        if self.root {
            let cube = |id: &str| id.starts_with("synthetic:cube:");
            part.ir.geometry = whole.ir.geometry.clone();
            part.ir
                .geometry
                .bodies
                .retain(|body| cube(body.id.as_str()));
        }
        let more = format!("f3d:brep/{}/more:", self.short[0]);
        let named = |model: &Model, edit: fn(&mut Value)| {
            let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
            edit(&mut wire);
            let wire = wire
                .to_string()
                .replace("synthetic:cube:", self.spaces[0])
                .replace("synthetic:other:", self.spaces[1])
                .replace(MORE, &more);
            let mut named = model.clone();
            *named.ir = crate::ir_wire::from_str(&wire).unwrap();
            named
        };
        let (whole, part) = (named(&whole, self.edit), named(&part, |_| {}));
        let tails = self.short.iter().map(|file| {
            let text = tail(&feature_id(1)).replace("x.smbh", &format!("x/BREP.{file}"));
            ("history.state-tail-assumed", text)
        });
        let losses: Vec<_> = tails.chain(self.losses.clone()).collect();
        let losses: Vec<_> = losses.iter().map(|(code, text)| (*code, &**text)).collect();
        let step = states(&whole, &losses)
            .after(&part, &feature_id(2))
            .unwrap();
        assert!(!step.counted || step.bodies.len() == 1);
        assert_eq!(step.counted, step.complete);
        step.counted
    }
}

/// A third cube, with the body `kind`.
fn more(wire: &Value, kind: &str) -> Value {
    let mut more = wire["geometry"].clone();
    for rows in more.as_object_mut().unwrap().values_mut() {
        let of_cube = |row: &Value| row["id"].as_str().unwrap().starts_with("synthetic:cube:");
        rows.as_array_mut().unwrap().retain(of_cube);
    }
    let mut more = moved(&more, MORE, 70.0);
    more["bodies"][0]["kind"] = json!(kind);
    more
}

/// The stored state after the step `n`. A document keeps its evaluations in id order.
fn stored_after(wire: &mut Value, n: usize) -> &mut Value {
    &mut wire["design"]["evaluations"][n - 1]
}

/// Puts a third body in the first state alone, as the other component's.
fn early(wire: &mut Value, kind: &str) {
    let more = more(wire, kind);
    let first = &mut stored_after(wire, 1)["content"]["delta"];
    first["owners"][more["bodies"][0]["id"].as_str().unwrap()] = json!(OTHER);
    first["records"] = more;
}

/// Lets the design end with a third body of `owner`, which every state has, or none.
fn late(wire: &mut Value, kind: &str, owner: Option<&str>, in_states: bool) {
    let more = more(wire, kind);
    wire["geometry"] = both(&wire["geometry"], &more);
    let id = more["bodies"][0]["id"].clone();
    let add = |bodies: &mut Value| bodies.as_array_mut().unwrap().push(id.clone());
    add(&mut wire["design"]["scopes"][0]["current"][0]["bodies"]);
    for definition in wire["model"]["product_definitions"].as_array_mut().unwrap() {
        if definition["id"].as_str() == owner {
            add(&mut definition["bodies"]);
        }
    }
    if !in_states {
        stored_after(wire, 3)["content"]["delta"]["removed"] = removed(&more);
    }
}

#[test]
fn a_history_of_another_component_leaves_the_count_of_this_one() {
    let counts = Counts::default;
    // The changes that are missing are those of a history only the other component has.
    assert!(counts().read());
    let root = || Counts {
        root: true,
        short: vec!["a.smbh"],
        ..counts()
    };
    assert!(root().read());
    // A saved wire that no component owns is no body of one, at the root either.
    let edit: fn(&mut Value) = |wire| late(wire, "wire", None, true);
    assert!(Counts { edit, ..counts() }.read());
    assert!(Counts { edit, ..root() }.read());
    // The design ends as the last step leaves it, so that one needs no state.
    let edit: fn(&mut Value) = |wire| {
        stored_after(wire, 2)["content"]["base"] = current();
        let states = wire["design"]["evaluations"].as_array_mut().unwrap();
        states.truncate(2);
    };
    assert!(Counts { edit, ..counts() }.read());
}

#[test]
fn a_history_that_can_be_this_components_makes_its_count_no_evidence() {
    let counts = Counts::default;
    let short = |short: &[&'static str]| Counts {
        short: short.to_vec(),
        ..counts()
    };
    let spaces = |spaces| Counts { spaces, ..counts() };
    let edit = |edit| Counts { edit, ..counts() };
    let loss = |code, text: String| Counts {
        losses: vec![(code, text)],
        ..counts()
    };
    let (two, three) = (feature_id(2), feature_id(3));
    let cases = [
        ("its own history", short(&["a.smbh"])),
        ("a history of no body", short(&["c.smbh"])),
        ("one of the two is of no body", short(&["b.smbh", "c.smbh"])),
        ("one of the two is its own", short(&["b.smbh", "a.smbh"])),
        ("its body names no history", spaces([ROOTS, "synthetic:other:"])),
        ("a solid it once had", edit(|wire| early(wire, "solid"))),
        ("a wire it once had", edit(|wire| early(wire, "wire"))),
        (
            "a solid it ends with",
            edit(|wire| late(wire, "solid", Some(OTHER), false)),
        ),
        (
            "a wire it ends with",
            edit(|wire| late(wire, "wire", Some(OTHER), false)),
        ),
        (
            "a solid without an owner",
            edit(|wire| late(wire, "solid", None, false)),
        ),
        (
            "the root's wire",
            Counts {
                root: true,
                short: vec!["a.smbh"],
                edit: |wire| late(wire, "wire", Some(SCOPE), true),
                ..counts()
            },
        ),
        (
            "a state that is out of date",
            edit(|wire| stored_after(wire, 1)["status"] = json!("stale")),
        ),
        (
            "a step without a state",
            edit(|wire| {
                let states = wire["design"]["evaluations"].as_array_mut().unwrap();
                states.remove(0);
            }),
        ),
        (
            "a body that can have come from the other component",
            Counts {
                last: native("f3d:Paste"),
                ..counts()
            },
        ),
        (
            "a body no step accounts for",
            loss("history.state-unread", format!("the state before feature {three} is not stated: state 3 of x/BREP.b.smbh holds a body, and no earlier timeline item has a state of that history.")),
        ),
        (
            "an inferred state",
            loss("history.state-inferred", format!("the states after features {two} are inferred: the states of x/BREP.b.smbh after state 3 do not meet.")),
        ),
        (
            "bodies left out",
            loss("history.state-body-omitted", "the states after its timeline items omit the bodies f3d:x:body#8 of the head of x.smbh: the owner of their body-map pairs is not known.".to_owned()),
        ),
        (
            "a body held on an assumption",
            loss("history.state-body-inherited", format!("the states after its timeline items hold the current bodies {ROOTS}body#0 as the current geometry does, also before the item that makes them: x.")),
        ),
    ];
    for (why, case) in cases {
        assert!(!case.read(), "{why}");
    }
}

#[test]
fn stored_geometry_is_awaited_until_one_state_holds_all_of_it() {
    // cadmpeg shows one of the two bodies a Base Feature brought in one state too late.
    let second = "synthetic:second:body#0";
    let steps = |bodies: Value| {
        let part = model(design_of(
            [
                stored(bodies),
                extrude(2, Some(blind(2.0)), cut()),
                extrude(3, Some(blind(2.0)), cut()),
            ],
            |cube, nothing| {
                let more = moved(cube, "synthetic:second:", 100.0);
                let mut first = state(1, nothing, &after(2));
                first["content"]["delta"]["removed"] = removed(&more);
                vec![
                    state(3, &more, &current()),
                    state(2, nothing, &after(3)),
                    first,
                ]
            },
        ));
        let states = states(&part, &[]);
        [1, 2, 3].map(|n| states.after(&part, &feature_id(n)).is_some())
    };
    assert_eq!(steps(json!([CUBE, second])), [false, true, true]);
    assert_eq!(steps(json!([CUBE])), [true; 3]);
    // A body no state ever holds is awaited to the end.
    assert_eq!(steps(json!([CUBE, "synthetic:never:body#0"])), [false; 3]);
}

#[test]
fn stale_ambiguous_and_broken_states_are_unknown() {
    let changed = |change: fn(&mut Vec<Value>)| {
        model(design(|_, nothing| {
            let mut rows = vec![
                state(3, nothing, &current()),
                state(2, nothing, &after(3)),
                state(1, nothing, &after(2)),
            ];
            change(&mut rows);
            rows
        }))
    };
    let known = |part: &Model| {
        let states = states(part, &[]);
        [1, 2, 3].map(|n| states.after(part, &feature_id(n)).is_some())
    };
    assert_eq!(known(&changed(|_| {})), [true; 3]);
    // Every state stated from a stale one is no better than it.
    let stale = changed(|rows| rows[1]["status"] = json!("stale"));
    assert_eq!(known(&stale), [false, false, true]);
    let twice = changed(|rows| {
        let mut again = rows[0].clone();
        again["id"] = json!("test:design:evaluation#9");
        rows.push(again);
    });
    assert_eq!(known(&twice), [true, true, false]);
    let broken = changed(|rows| rows[1]["content"]["base"] = after(8));
    assert_eq!(known(&broken), [false, false, true]);
}

#[test]
fn only_fusion_states_are_measured() {
    let mut part = model(chain());
    part.ir.source = None;
    assert_eq!(states(&part, &[]).after(&part, &feature_id(3)), None);
}

#[test]
fn a_design_past_the_limits_leaves_its_earliest_states_unmeasured() {
    let part = model(chain());
    let known = |limits: Limits| {
        let mut states = states(&part, &[]);
        states.limits = limits;
        [1, 2, 3].map(|n| states.after(&part, &feature_id(n)).is_some())
    };
    assert_eq!(known(LIMITS), [true; 3]);
    // The cube's six faces are measured once for the last two states, the second cube's after.
    assert_eq!(
        known(Limits {
            faces: 11,
            ..LIMITS
        }),
        [false, true, true]
    );
    assert_eq!(
        known(Limits {
            faces: 12,
            ..LIMITS
        }),
        [true; 3]
    );
    let cube = crate::ir_retain::identities(&part.ir.geometry).len();
    // The first state holds two cubes: too large by itself, before anything is resolved.
    let single = Limits {
        state_records: cube,
        ..LIMITS
    };
    assert_eq!(known(single), [false, true, true]);
    let all = Limits {
        records: 2 * cube,
        ..LIMITS
    };
    assert_eq!(known(all), [false, true, true]);
}

#[test]
fn adjacent_faces_of_one_surface_count_once() {
    let ir = design(|_, _| Vec::new());
    assert_eq!(super::face_counts(&ir.geometry)[CUBE], (6, 6));
    // Put another face on the first one's plane: where the two meet at an edge they are pieces
    // of one surface, as a Split Face leaves them.
    let shared = ir.geometry.faces[0].surface.clone();
    let edges = |at: usize| -> std::collections::BTreeSet<String> {
        let loops: std::collections::BTreeSet<_> = ir
            .geometry
            .loops
            .iter()
            .filter(|row| row.face == ir.geometry.faces[at].id)
            .map(|row| row.id.clone())
            .collect();
        ir.geometry
            .coedges
            .iter()
            .filter(|row| loops.contains(&row.owner_loop))
            .map(|row| row.edge.as_str().to_owned())
            .collect()
    };
    let meets = |at: usize| edges(0).intersection(&edges(at)).next().is_some();
    let on = |at: usize| {
        let mut records = ir.geometry.clone();
        records.faces[at].surface = shared.clone();
        super::face_counts(&records)[CUBE]
    };
    assert_eq!(on((1..6).find(|at| meets(*at)).unwrap()), (5, 6));
    // The opposite face shares no edge with it, so it stays a face of its own.
    assert_eq!(on((1..6).find(|at| !meets(*at)).unwrap()), (6, 6));
    let mut unread = ir.geometry.clone();
    unread.surfaces.retain(|surface| surface.id != shared);
    assert!(super::face_counts(&unread).is_empty());
}

/// Fails when a new pin words a loss about the states in a way that isn't understood here, or has
/// a new code for one: the states would then quietly stop being used.
#[test]
fn the_losses_of_real_designs_are_understood() {
    let mut codes = std::collections::BTreeSet::new();
    for name in ["extrude_two_sided_signs.f3d", "joint_revolute_limits.f3d"] {
        let (part, report) = fixture(name);
        let states = DesignStates::new(&part, report.losses(), true);
        let unreadable = states.qualifiers.unreadable();
        assert!(unreadable.is_empty(), "{name}: {unreadable:?}");
        codes.extend(
            report
                .losses()
                .iter()
                .filter_map(|loss| loss.code.clone())
                .filter(|code| code.starts_with("f3d/history.state")),
        );
    }
    // Without a loss of the kind the test would say nothing.
    assert!(!codes.is_empty());
}

#[test]
fn the_states_of_a_real_design_hold_what_its_author_describes() {
    // Four squares, each extruded to two sides as a new body, then three more extrudes.
    let (part, report) = fixture("extrude_two_sided_signs.f3d");
    let states = DesignStates::new(&part, report.losses(), true);
    let steps: Vec<StoredStep> = part
        .ir
        .design
        .features
        .iter()
        .filter(|feature| {
            matches!(
                feature.definition.operation,
                cadmpeg_ir::design::feature::FeatureOperation::Extrude(_)
            )
        })
        .filter_map(|feature| states.after(&part, feature.id.as_str()))
        .collect();
    let mut spans: Vec<Vec<[f64; 2]>> = steps
        .iter()
        .map(|step| {
            let mut spans: Vec<[f64; 2]> = step
                .bodies
                .iter()
                .filter_map(|body| {
                    let (low, high) = body.bounds?.outer;
                    Some([low[2].round(), high[2].round()])
                })
                .collect();
            spans.sort_by(|a, b| a.partial_cmp(b).unwrap());
            spans
        })
        .collect();
    spans.sort_by_key(Vec::len);
    let four = [[-20.0, -5.0], [-20.0, 5.0], [-5.0, 20.0], [5.0, 20.0]];
    assert!(
        spans.iter().any(|spans| *spans == four),
        "{spans:?} {:?}",
        report.losses()
    );
    for body in steps.iter().flat_map(|step| &step.bodies) {
        assert!(body.volume.is_some() && body.centroid.is_some() && body.pieces == 1);
    }
}

/// Joints and placements touch occurrences only. A step that can make, copy or move a body, or
/// whose effect isn't known, must keep its share of a stored difference.
#[test]
fn only_steps_that_touch_no_body_leave_the_bodies_alone() {
    let unresolved = |family: &str| {
        json!({"kind": "unresolved",
            "value": {"family": family, "native_options": {}, "source_settings": {}}})
    };
    let leaves =
        |operation: Value| super::leaves_bodies(&serde_json::from_value(operation).unwrap());
    for family in [
        "sketch",
        "datum",
        "decal",
        "joint",
        "rigid_group",
        "place",
        "place_set",
        "component_pattern",
        "mirror_components",
    ] {
        assert!(leaves(unresolved(family)), "{family}");
    }
    for family in [
        "extrude",
        "pattern",
        "combine",
        "transform_bodies",
        "delete_bodies",
    ] {
        assert!(!leaves(unresolved(family)), "{family}");
    }
    for (kind, alone) in [
        ("f3d:Ground", true),
        ("f3d:CopyPaste", true),
        ("f3d:CopyPasteBodies", false),
        ("f3d:BodyToComponent", false),
        ("test:Shape", false),
    ] {
        assert_eq!(leaves(native(kind)), alone, "{kind}");
    }
    let mut marked = native("test:Shape");
    marked["value"]["marker"] = json!("weldment");
    assert!(leaves(marked));
}
