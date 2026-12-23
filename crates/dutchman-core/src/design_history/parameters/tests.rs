//! Synthetic wire records with an independently retained legacy baseline.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;

use crate::ir_read::Fallback;

use serde_json::json;

fn parameter(id: &str, position: u32, owner: Option<&str>) -> Value {
    let mut row = json!({"id": id, "scope": "part", "position": position,
        "name": "width", "kind": {"kind": "quantity", "value": {"length":1,"mass":0,"angle":0,"time":0}},
        "unit": [{"symbol":"mm","power":1}],
        "definition": {"kind":"expression", "value":{"kind":"source", "value":{
            "dialect":{"kind":"fusion"},
            "tokens":[{"kind":"text","value":"size / 2"}], "unplaced":[]}}},
        "value":{"kind":"number","value":7.0}});
    if let Some(owner) = owner {
        row["owner"] = json!({"kind":"feature","value":owner});
    }
    row
}

fn document(rows: Vec<Value>) -> ReadView {
    ReadView::from_test_document(json!({"model":{},"design":{
        "scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","members":[
            {"kind":"feature","value":"a"},{"kind":"feature","value":"b"}]}}],
        "features":[{"id":"a","name":"Edit"},{"id":"b","name":"Edit"}],
        "parameters":rows}}))
}

#[test]
fn unnamed_positional_sketch_parameters_keep_a_constraint_label() {
    let mut row = parameter("p", 3, Some("a"));
    row.as_object_mut().unwrap().remove("name");
    row["definition"] = json!({"kind":"expression","value":{"kind":"neutral","value":{"text":"-4 mm","refs":[],"measures":[]}}});
    let mut wire = json!({"model":{},"design":{
        "scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","members":[{"kind":"feature","value":"a"}]}}],
        "features":[{"id":"a","name":"Profile"}],
        "sketches":[{"id":"profile","owner":"a"}],"parameters":[row]}});
    let result = read(&ReadView::from_test_document(wire.clone()), "part");
    assert_eq!(result.source, Source::Design, "{:?}", result.fallback);
    assert_eq!(result.rows[0].entry.name, "Constraint4");
    wire["design"]["sketches"] = json!([]);
    assert_eq!(
        read(&ReadView::from_test_document(wire), "part").source,
        Source::Declined
    );
}

#[test]
fn null_owner_keeps_scope_parameters() {
    let mut row = parameter("p", 0, None);
    row["definition"] = json!({"kind":"driven"});
    row["owner"] = Value::Null;
    let result = read(&document(vec![row]), "part");
    assert_eq!(result.source, Source::Design, "{:?}", result.fallback);
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].owner, None);
    assert!(result.rows[0].entry.value.is_some());
}

#[test]
fn driven_and_unset_keep_caches_without_inventing_expressions() {
    for definition in ["driven", "unset"] {
        let mut row = parameter("p", 0, None);
        row["definition"] = json!({"kind":definition});
        if definition == "unset" {
            row.as_object_mut().unwrap().remove("value");
        }
        let result = read(&document(vec![row]), "part");
        assert_eq!(result.source, Source::Design);
        assert_eq!(result.rows[0].entry.expression, "");
        assert_eq!(result.rows[0].entry.value.is_some(), definition == "driven");
    }
}

#[test]
fn duplicate_identity_and_position_are_refused() {
    for bad in [parameter("p", 1, None), parameter("q", 0, None)] {
        let result = read(&document(vec![parameter("p", 0, None), bad]), "part");
        assert_eq!(result.source, Source::Declined);
    }
}

#[test]
fn an_assigned_definition_is_declined_and_neutral_text_is_read() {
    let mut row = parameter("p", 0, None);
    row["definition"] = json!({"kind":"assigned","value":"program"});
    assert_eq!(read(&document(vec![row]), "part").source, Source::Declined);
    let mut row = parameter("p", 0, None);
    row["definition"] = json!({"kind":"expression","value":{"kind":"neutral","value":{"text":"7 mm","refs":[],"measures":[]}}});
    let result = read(&document(vec![row]), "part");
    assert_eq!(result.source, Source::Design, "{:?}", result.fallback);
    assert_eq!(result.rows[0].entry.expression, "7 mm");
    // A neutral expression that measures the geometry has no text of its own.
    let mut row = parameter("p", 0, None);
    row["definition"] = json!({"kind":"expression","value":{"kind":"neutral","value":{"text":"@0","refs":[],"measures":[{}]}}});
    assert_eq!(read(&document(vec![row]), "part").source, Source::Declined);
}

#[test]
fn the_design_reads_as_the_parameters_listing() {
    let ir = cadmpeg_ir::examples::unit_cube().unwrap();
    let mut document = crate::ir_wire::to_value(&ir).unwrap();
    document["design"] = document_with_parameter();
    let view = ReadView::from_test_document(document);
    let result = read(&view, "part");
    assert_eq!(result.source, Source::Design);
    assert_eq!(
        result.rows.into_iter().map(|p| p.entry).collect::<Vec<_>>(),
        [ParameterEntry {
            name: "width".into(),
            value: Some(ParameterAmount::Number(7.0)),
            unit: Some("mm"),
            expression: "size / 2".into(),
            feature: None,
        }]
    );
}

fn document_with_parameter() -> Value {
    json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","members":[
            {"kind":"feature","value":"a"}]}}],
        "features":[{"id":"a","name":"Edit"}],
        "parameters":[parameter("synthetic:model:parameter#1",0,None)]})
}

#[test]
fn cached_angle_uses_degrees_and_boolean_is_not_a_number() {
    let mut angle = parameter("p", 0, None);
    angle["kind"]["value"] = json!({"length":0,"mass":0,"angle":1,"time":0});
    angle["unit"] = json!([{"symbol":"rad","power":1}]);
    angle["value"]["value"] = json!(std::f64::consts::FRAC_PI_2);
    let result = read(&document(vec![angle]), "part");
    assert_eq!(result.source, Source::Design);
    assert_eq!(
        result.rows[0].entry.value,
        Some(ParameterAmount::Number(90.0))
    );
    assert_eq!(result.rows[0].entry.unit, Some("deg"));
    let mut flag = parameter("p", 0, None);
    flag["kind"] = json!({"kind":"boolean"});
    flag.as_object_mut().unwrap().remove("unit");
    flag["value"] = json!({"kind":"boolean","value":true});
    let result = read(&document(vec![flag]), "part");
    assert_eq!(result.source, Source::Design);
    assert_eq!(
        result.rows[0].entry.value,
        Some(ParameterAmount::Boolean(true))
    );
}

#[test]
fn excessive_records_and_expression_text_are_refused() {
    let rows = vec![parameter("p", 0, None); MAX_RECORDS + 1];
    assert_eq!(read(&document(rows), "part").source, Source::Declined);
    let mut row = parameter("p", 0, None);
    row["definition"]["value"]["value"]["tokens"][0]["value"] = json!("x".repeat(MAX_TEXT + 1));
    let result = read(&document(vec![row]), "part");
    assert!(
        matches!(result.fallback,Some(Fallback::Incomplete(ref reason)) if reason.contains("too long"))
    );
}

fn sheet_document(parameters: Vec<Value>, cells: Vec<Value>) -> ReadView {
    ReadView::from_test_document(json!({"model":{},"design":{
        "scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","name":"Body","members":[
            {"kind":"feature","value":"a"},{"kind":"feature","value":"b"}]}}],
        "features":[{"id":"a","name":"Sheet"},{"id":"b","name":"Pad"}],
        "parameters":parameters,
        "spreadsheets":[{"id":"s","cells":cells,"column_widths":[],"row_heights":[],"merged_ranges":[]}]}}))
}

#[test]
fn a_cell_without_an_alias_is_named_by_its_address_not_refused() {
    let mut cell = parameter("p", 0, Some("a"));
    cell.as_object_mut().unwrap().remove("name");
    let result = read(
        &sheet_document(vec![cell], vec![json!({"address":"B2","parameter":"p"})]),
        "part",
    );
    assert_eq!(result.source, Source::Design, "{:?}", result.fallback);
    assert_eq!(result.rows[0].cell.as_deref(), Some("B2"));
    assert_eq!(result.rows[0].entry.name, "");
    assert_eq!(result.rows[0].entry.feature.as_deref(), Some("Sheet"));
    // A parameter that is no cell has no other name to fall back on.
    let mut loose = parameter("p", 0, Some("a"));
    loose.as_object_mut().unwrap().remove("name");
    assert_eq!(
        read(&sheet_document(vec![loose], vec![]), "part").source,
        Source::Declined
    );
}

#[test]
fn a_cell_is_held_by_one_sheet_only() {
    let result = read(
        &sheet_document(
            vec![parameter("p", 0, Some("a"))],
            vec![
                json!({"address":"A1","parameter":"p"}),
                json!({"address":"A2","parameter":"p"}),
            ],
        ),
        "part",
    );
    assert_eq!(result.source, Source::Declined);
}

#[test]
fn parameters_a_source_lists_in_several_lists_keep_a_stable_order() {
    let mut second = parameter("q", 0, Some("a"));
    second.as_object_mut().unwrap().remove("position");
    let mut first = parameter("p", 0, Some("a"));
    first.as_object_mut().unwrap().remove("position");
    let result = read(&sheet_document(vec![second, first], vec![]), "part");
    assert_eq!(result.source, Source::Design, "{:?}", result.fallback);
    let ids: Vec<_> = result.rows.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["p", "q"]);
}

#[test]
fn a_parameter_a_container_owns_is_read_after_the_features_with_the_container_name() {
    let mut owned = parameter("c", 0, None);
    owned["owner"] = json!({"kind":"container","value":"root"});
    let result = read(
        &sheet_document(
            vec![owned, parameter("f", 0, Some("b")), parameter("u", 0, None)],
            vec![],
        ),
        "part",
    );
    assert_eq!(result.source, Source::Design, "{:?}", result.fallback);
    let ids: Vec<_> = result.rows.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["u", "f", "c"]);
    assert_eq!(result.rows[2].owner.as_deref(), Some("root"));
    assert_eq!(result.rows[2].entry.feature.as_deref(), Some("Body"));
}

fn configured(overrides: Value) -> ReadView {
    ReadView::from_test_document(json!({"model":{},"design":{
        "scopes":[{"definition":"part","roots":["root"],"active_configuration":"c"}],
        "containers":[{"kind":"ordered","value":{"id":"root","members":[
            {"kind":"feature","value":"a"}]}}],
        "features":[{"id":"a","name":"Edit"}],
        "configurations":[{"id":"c","scope":"part","overrides":overrides,"active_arrangements":[]}],
        "parameters":[parameter("p", 0, None)]}}))
}

#[test]
fn the_active_configuration_is_the_base_unless_it_states_values_of_its_own() {
    let none = json!({"parameters":[],"features":[],"occurrences":[],"definitions":[]});
    let result = read(&configured(none), "part");
    assert_eq!(result.source, Source::Design, "{:?}", result.fallback);
    let own = json!({"parameters":[["p",{"value":{"kind":"number","value":1.0}}]],
        "features":[],"occurrences":[],"definitions":[]});
    let result = read(&configured(own), "part");
    assert_eq!(result.source, Source::Declined);
    assert!(
        matches!(result.fallback, Some(Fallback::Incomplete(ref why)) if why.contains("parameter values")),
        "{:?}",
        result.fallback
    );
}

fn referring(tokens: Value, from: Option<&str>) -> Value {
    let mut row = parameter("q", 1, from);
    row["definition"]["value"]["value"]["tokens"] = tokens;
    row
}

fn reference_to(id: &str) -> Value {
    json!({"kind":"reference","value":{"target":{"kind":"parameter","value":id}}})
}

#[test]
fn a_reference_is_spelled_by_the_name_of_its_parameter() {
    let mut width = parameter("p", 0, None);
    width["name"] = json!("width");
    let tokens = json!([reference_to("p"), {"kind":"text","value":" / 2"}]);
    let result = read(
        &sheet_document(vec![width, referring(tokens, None)], vec![]),
        "part",
    );
    assert_eq!(result.source, Source::Design, "{:?}", result.fallback);
    assert_eq!(result.rows[1].entry.expression, "width / 2");
    assert_eq!(result.rows[1].dependencies, ["p"]);
}

#[test]
fn a_reference_to_another_owners_parameter_is_qualified_by_that_owner() {
    let mut width = parameter("p", 0, Some("a"));
    width["name"] = json!("width");
    let tokens = json!([reference_to("p"), {"kind":"text","value":" * 2"}]);
    // From the same owner the name stands alone; from another it is qualified.
    let mut near = referring(tokens.clone(), Some("a"));
    near["id"] = json!("near");
    near["position"] = json!(1);
    let mut far = referring(tokens, Some("b"));
    far["id"] = json!("far");
    let result = read(&sheet_document(vec![width, near, far], vec![]), "part");
    assert_eq!(result.source, Source::Design, "{:?}", result.fallback);
    let by_id = |id: &str| result.rows.iter().find(|row| row.id == id).unwrap();
    assert_eq!(by_id("near").entry.expression, "width * 2");
    assert_eq!(by_id("far").entry.expression, "Sheet.width * 2");
}

#[test]
fn an_unaliased_cell_is_referred_to_by_its_address() {
    let mut cell = parameter("p", 0, Some("a"));
    cell.as_object_mut().unwrap().remove("name");
    let tokens = json!([reference_to("p"), {"kind":"text","value":" + 1"}]);
    let result = read(
        &sheet_document(
            vec![cell, referring(tokens, Some("b"))],
            vec![json!({"address":"B2","parameter":"p"})],
        ),
        "part",
    );
    assert_eq!(result.source, Source::Design, "{:?}", result.fallback);
    assert_eq!(result.rows[1].entry.expression, "Sheet.B2 + 1");
}

#[test]
fn a_reference_the_design_does_not_state_declines_the_scope() {
    let result = read(
        &sheet_document(vec![referring(json!([reference_to("gone")]), None)], vec![]),
        "part",
    );
    assert_eq!(result.source, Source::Declined);
    let through = json!([{"kind":"reference","value":{"target":{"kind":"parameter","value":"q"},"through":{"path":[]}}}]);
    let result = read(
        &sheet_document(vec![referring(through, None)], vec![]),
        "part",
    );
    assert_eq!(result.source, Source::Declined);
}

fn scoped(id: &str, scope: &str, value: Option<f64>) -> Value {
    let mut row = json!({"id": id, "scope": scope, "name": "Depth",
        "kind": {"kind": "quantity", "value": {"length":1,"mass":0,"angle":0,"time":0}},
        "unit": [{"symbol":"mm","power":1}], "definition": {"kind":"driven"}});
    if let Some(value) = value {
        row["value"] = json!({"kind":"number","value":value});
    }
    row
}

#[test]
fn a_binding_finds_its_parameter_in_every_scope_and_id_form() {
    let root = "f3d:model:parameter#1";
    let component = "f3d:model:parameter#2";
    let member = "f3d:abc.f3d@model:parameter#3:Stream.dat261";
    let design = json!({"parameters": [
        scoped(root, "root", Some(1.0)),
        scoped(component, "component", Some(2.0)),
        scoped(member, "component", Some(3.0)),
        scoped("f3d:other.f3d@model:parameter#9", "component", Some(4.0)),
        scoped("f3d:model:parameter#9", "root", Some(5.0)),
        scoped("f3d:model:parameter#8", "root", None),
    ]});
    let value = |kind: &str, id: &str| {
        bound(&design, &json!({"kind": kind, "value": id}))
            .map(|found| found.map(|found| (found.name, found.value)))
    };
    // A literal binds nothing; a parameter of the root or of a component scope is found.
    assert_eq!(
        bound(&design, &json!({"kind":"literal","value":3.0})),
        Ok(None)
    );
    assert_eq!(value("parameter", root), Ok(Some(("Depth".into(), 1.0))));
    assert_eq!(
        value("parameter", component),
        Ok(Some(("Depth".into(), 2.0)))
    );
    // The member-document-qualified form, as stated and without its qualifier.
    assert_eq!(value("negated", member), Ok(Some(("Depth".into(), -3.0))));
    assert_eq!(
        value("parameter", "f3d:model:parameter#3:Stream.dat261"),
        Ok(Some(("Depth".into(), 3.0)))
    );
    assert_eq!(
        value("parameter", "f3d:abc.f3d@model:parameter#2"),
        Ok(Some(("Depth".into(), 2.0)))
    );
    // Two parameters that differ only by qualifier are not guessed between.
    assert!(value("parameter", "f3d:model:parameter#9")
        .unwrap()
        .is_some());
    assert!(value("parameter", "f3d:third.f3d@model:parameter#9")
        .unwrap_err()
        .contains("ambiguous"));
    // Never a guess: no such parameter, and no resolved value.
    assert!(value("parameter", "f3d:model:parameter#7")
        .unwrap_err()
        .contains("missing"));
    assert!(value("parameter", "f3d:model:parameter#8")
        .unwrap_err()
        .contains("no resolved value"));
}

#[test]
fn quantity_literals_keep_the_expression_and_its_parameter_reference() {
    assert_eq!(
        expression_units("Width / 2 + 0.005[m]"),
        "Width / 2 + 0.005 m"
    );
    assert_eq!(expression_units("2[ul] * Width"), "2 ul * Width");
    assert_eq!(
        expression_units("Width[m] + 1[unknown]"),
        "Width[m] + 1[unknown]"
    );
}

#[test]
fn a_structural_group_does_not_discard_the_scopes_parameters() {
    for native_kind in ["fcstd:tree_node", "fcstd:unknown"] {
        let view = ReadView::from_test_document(json!({"model":{},"design":{
            "scopes":[{"definition":"part","roots":["group","body"]}],
            "containers":[
                {"kind":"ordered","value":{"id":"body","kind":"timeline","members":[
                    {"kind":"feature","value":"pad"}]}},
                {"kind":"unordered","value":{"id":"group","kind":"group","members":[
                    {"kind":"feature","value":"sheet"}]}}
            ],
            "features":[{"id":"pad","name":"Pad"},
                {"id":"sheet","name":"Sheet","definition":{"operation":{
                    "kind":"native","value":{"kind":native_kind}}}}],
            "parameters":[parameter("width",0,Some("sheet"))]
        }}));
        let result = read(&view, "part");
        if native_kind.ends_with(":tree_node") {
            assert_eq!(result.source, Source::Design, "{:?}", result.fallback);
            assert_eq!(result.rows.len(), 1);
            assert_eq!(result.rows[0].entry.expression, "size / 2");
            assert_eq!(result.rows[0].owner.as_deref(), Some("sheet"));
        } else {
            assert_eq!(result.source, Source::Declined);
        }
    }
}

#[test]
fn length_display_units_do_not_change_canonical_caches_or_bound_dimensions() {
    for unit in ["mm", "cm", "m", "in", "ft"] {
        let mut row = parameter("p", 0, None);
        row["unit"][0]["symbol"] = json!(unit);
        row["value"]["value"] = json!(25.4);
        let result = read(&document(vec![row.clone()]), "part");
        assert_eq!(result.source, Source::Design);
        assert_eq!(result.rows[0].display_unit, Some(unit));
        assert_eq!(result.rows[0].entry.unit, Some("mm"));
        assert_eq!(
            result.rows[0].entry.value,
            Some(ParameterAmount::Number(25.4))
        );
        let design = json!({"parameters":[row]});
        assert_eq!(
            bound(&design, &json!({"kind":"parameter","value":"p"}))
                .unwrap()
                .unwrap()
                .value,
            25.4
        );
    }
}

#[test]
fn undeclared_quantity_units_use_canonical_display_and_bind_canonical_values() {
    for (quantity, cache, unit) in [
        (Quantity::LENGTH, 7.0, Some("mm")),
        (Quantity::ANGLE, std::f64::consts::FRAC_PI_2, Some("rad")),
        (Quantity::REAL, 3.0, None),
    ] {
        let mut row = parameter("p", 0, None);
        row["kind"] = serde_json::to_value(ValueKind::Quantity(quantity)).unwrap();
        row.as_object_mut().unwrap().remove("unit");
        row["value"]["value"] = json!(cache);
        let result = read(&document(vec![row.clone()]), "part");
        assert_eq!(result.source, Source::Design, "{:?}", result.fallback);
        assert_eq!(
            result.rows[0].entry.value,
            Some(ParameterAmount::Number(cache))
        );
        assert_eq!(result.rows[0].entry.unit, unit);
        assert_eq!(result.rows[0].display_unit, unit);
        let design = json!({"parameters":[row]});
        let binder = Binder::new(&design);
        assert_eq!(
            binder
                .number(&json!({"kind":"parameter","value":"p"}))
                .unwrap(),
            cache
        );
    }
}

#[test]
fn declared_units_keep_their_display_and_validation() {
    let mut row = parameter("p", 0, None);
    row["unit"] = json!([{"symbol":"in","power":1}]);
    let result = read(&document(vec![row.clone()]), "part");
    assert_eq!(result.source, Source::Design);
    assert_eq!(result.rows[0].display_unit, Some("in"));
    assert_eq!(result.rows[0].entry.unit, Some("mm"));
    assert_eq!(
        result.rows[0].entry.value,
        Some(ParameterAmount::Number(7.0))
    );
    row["unit"] = json!([{"symbol":"rad","power":1}]);
    assert_eq!(read(&document(vec![row]), "part").source, Source::Declined);
}

#[test]
fn composite_and_unsupported_quantities_still_decline_without_units() {
    for quantity in [
        json!({"length":2,"mass":0,"angle":0,"time":0}),
        json!({"length":1,"mass":0,"angle":0,"time":-1}),
        json!({"length":0,"mass":1,"angle":0,"time":0}),
    ] {
        let mut row = parameter("p", 0, None);
        row["kind"]["value"] = quantity;
        row.as_object_mut().unwrap().remove("unit");
        let result = read(&document(vec![row]), "part");
        assert_eq!(result.source, Source::Declined);
        assert!(
            matches!(result.fallback, Some(Fallback::Incomplete(ref reason))
            if reason.contains("quantity is not supported yet"))
        );
    }
}

#[test]
fn composite_declared_units_keep_the_existing_fallback() {
    let mut row = parameter("p", 0, None);
    row["kind"]["value"] = json!({"length":2,"mass":0,"angle":0,"time":0});
    row["unit"] = json!([{"symbol":"mm","power":2}]);
    assert_eq!(read(&document(vec![row]), "part").source, Source::Declined);
}

#[test]
fn retaining_parameters_without_sketches_requires_an_explicit_capability() {
    let mut row = parameter("p", 0, None);
    assert!(!read(&document(vec![row.clone()]), "part").rows[0].retain_without_sketches);
    for enabled in [false, true] {
        row.as_object_mut().unwrap().insert(
            "source_settings".to_owned(),
            json!({
                "dutchman:retain_without_sketches":{"kind":"bool",
                    "value":{"kind":"literal","value":enabled}}
            }),
        );
        assert_eq!(
            read(&document(vec![row.clone()]), "part").rows[0].retain_without_sketches,
            enabled
        );
    }
}

#[test]
fn integer_occurrences_bind_as_numbers_but_boolean_flags_do_not() {
    let mut row = parameter("p", 0, None);
    row["kind"] = json!({"kind":"integer"});
    row.as_object_mut().unwrap().remove("unit");
    row["value"] = json!({"kind":"integer","value":6});
    let dimension = json!({"kind":"parameter","value":"p"});
    for (kind, expected) in [("parameter", 6.0), ("negated", -6.0)] {
        let mut pick = dimension.clone();
        pick["kind"] = json!(kind);
        let binding = bound(&json!({"parameters":[row.clone()]}), &pick)
            .unwrap()
            .unwrap();
        assert_eq!(binding.value, expected);
    }
    row["kind"] = json!({"kind":"boolean"});
    row["value"] = json!({"kind":"boolean","value":true});
    assert!(bound(&json!({"parameters":[row]}), &dimension).is_err());
}

// Keep the transactional reader's first refusal visible in the round-trip gate.
#[test]
#[cfg(feature = "freecad")]
fn round_trip_parameter_diagnostics() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dutchman-solidcraft/tests/fixtures/P09a.FCStd");
    let model = crate::read(
        crate::Format::FreeCadDocument,
        &path,
        &mut crate::Report::default(),
    )
    .unwrap();
    let view = ReadView::new(&model.ir).unwrap();
    for scope in view.design().rows("scopes") {
        let definition = text(scope, "definition").unwrap();
        let result = read(&view, definition);
        assert_eq!(
            result.source,
            crate::ir_read::Source::Design,
            "{:?}",
            result.fallback
        );
    }
}

#[test]
fn fusion_member_stream_keys_resolve_without_crossing_members() {
    let stream = "FusionAssetName[Active]/Design1/BulkStream.dat";
    let members = [
        ("11111111-1111-4111-8111-111111111111.f3d", 4.0),
        ("22222222-2222-4222-8222-222222222222.f3d", 8.0),
    ];
    let id = |member: &str, embedded: bool, encoded: bool, record: u32| {
        let namespace = if embedded {
            "model".to_owned()
        } else {
            format!("{member}@model")
        };
        let colon = if encoded { "%3A" } else { ":" };
        let stream = if embedded {
            format!("f3d{colon}{member}@{stream}")
        } else {
            format!("f3d{colon}{stream}")
        };
        format!(
            "f3d:{namespace}:parameter#{}:{stream}{record}",
            stream.len()
        )
    };
    for table_embedded in [false, true] {
        let rows: Vec<_> = members
            .iter()
            .map(|(member, value)| {
                let mut row = parameter(&id(member, table_embedded, false, 242), 0, None);
                row["value"]["value"] = json!(value);
                row
            })
            .collect();
        let design = json!({"parameters": rows});
        for (member, value) in members {
            let reference = id(member, !table_embedded, true, 242);
            let dimension = json!({"kind":"parameter", "value":reference});
            assert_eq!(bound(&design, &dimension).unwrap().unwrap().value, value);
            let missing = id(member, !table_embedded, true, 336);
            assert_eq!(
                bound(&design, &json!({"kind":"parameter","value":missing})),
                Err(format!("dimension parameter {missing} is missing"))
            );
        }
        let missing = id("absent.f3d", false, true, 242);
        assert_eq!(
            bound(&design, &json!({"kind":"parameter","value":missing})),
            Err(format!("dimension parameter {missing} is missing"))
        );
    }
}

#[test]
fn fusion_member_dimensions_bind_unprefixed_stream_table_keys() {
    let members = [
        ("11111111-1111-4111-8111-111111111111.f3d", 4.0),
        ("22222222-2222-4222-8222-222222222222.f3d", 8.0),
    ];
    for asset in ["FusionAssetName", "FusionAssetName_2"] {
        let stream = format!("{asset}[Active]/Design1/BulkStream.dat");
        let table_id = |member: &str, record| {
            format!(
                "f3d:{member}@model:parameter#{}:{stream}{record}",
                stream.len()
            )
        };
        let reference = |member: &str, record| {
            let encoded = format!("f3d%3A{stream}");
            format!(
                "f3d:{member}@model:parameter#{}:{encoded}{record}",
                encoded.len()
            )
        };
        let rows: Vec<_> = members
            .iter()
            .map(|(member, value)| {
                let mut row = parameter(&table_id(member, 17), 0, None);
                row["value"]["value"] = json!(value);
                row
            })
            .collect();
        let design = json!({"parameters":rows});
        for (member, value) in members {
            let key = reference(member, 17);
            assert_eq!(
                bound(&design, &json!({"kind":"parameter","value":key}))
                    .unwrap()
                    .unwrap()
                    .value,
                value
            );
            let missing = reference(member, 18);
            assert_eq!(
                bound(&design, &json!({"kind":"parameter","value":missing})),
                Err(format!("dimension parameter {missing} is missing"))
            );
        }
        let missing = reference("absent.f3d", 17);
        assert_eq!(
            bound(&design, &json!({"kind":"parameter","value":missing})),
            Err(format!("dimension parameter {missing} is missing"))
        );
    }
}

#[test]
fn a_native_record_offset_is_not_read_as_a_parameter_record_number() {
    let id = |record: u32| format!("f3d:model:parameter#16:f3d%3ADesign.dat{record}");
    let mut row = scoped(&id(12), "root", Some(5.0));
    // A native record is keyed by its byte offset, not by its record number.
    row["native_ref"] = json!("f3d:Design.dat:design-parameter#707");
    let wanted = id(707);
    assert_eq!(
        bound(
            &json!({"parameters": [row]}),
            &json!({"kind":"parameter","value":wanted})
        ),
        Err(format!("dimension parameter {wanted} is missing"))
    );
}

#[test]
fn a_stream_identity_may_omit_the_member_but_never_names_another() {
    let alone = "f3d:model:parameter#16:f3d%3ADesign.dat707";
    let left = "f3d:left@model:parameter#16:f3d%3ADesign.dat707";
    let right = "f3d:right@model:parameter#16:f3d%3ADesign.dat707";
    let value = |rows: &[&str], wanted: &str| {
        let rows: Vec<_> = rows
            .iter()
            .map(|id| scoped(id, "root", Some(5.0)))
            .collect();
        bound(
            &json!({"parameters": rows}),
            &json!({"kind":"parameter","value":wanted}),
        )
        .map(|found| found.map(|found| found.value))
    };
    assert_eq!(value(&[left], alone), Ok(Some(5.0)));
    assert_eq!(value(&[alone], left), Ok(Some(5.0)));
    assert_eq!(
        value(&[left, right], alone),
        Err(format!("dimension parameter {alone} is ambiguous"))
    );
    assert_eq!(
        value(&[right], left),
        Err(format!("dimension parameter {left} is missing"))
    );
}

#[test]
fn a_name_qualified_by_its_owner_binds_that_owners_parameter() {
    let owned = |id: &str, kind: &str, owner: &str, value: f64| {
        let mut row = scoped(id, "part", Some(value));
        row["owner"] = json!({"kind": kind, "value": owner});
        row
    };
    let design = json!({
        "features": [{"id":"a","name":"Pad"}],
        "containers": [{"kind":"ordered","value":{"id":"b","name":"Group"}}],
        "parameters": [owned("p1", "feature", "a", 2.0), owned("p2", "container", "b", 3.0)]});
    for (name, value) in [("Pad:Depth", 2.0), ("Group:Depth", 3.0), ("b:Depth", 3.0)] {
        let found = bound(&design, &json!({"kind":"parameter","value":name}));
        assert_eq!(found.unwrap().unwrap().value, value, "{name}");
    }
}

#[test]
fn canonical_stream_lookup_keeps_exact_priority_and_refuses_conflicting_members() {
    let key = "f3d:left@model:parameter#12:f3d%3AStream7";
    let other = "f3d:right@model:parameter#6:Stream7";
    let exact = scoped(key, "root", Some(2.0));
    let alias = scoped("f3d:left@model:parameter#6:Stream7", "root", Some(4.0));
    let dimension = json!({"kind":"parameter","value":key});
    assert_eq!(
        bound(&json!({"parameters":[exact,alias]}), &dimension)
            .unwrap()
            .unwrap()
            .value,
        2.0
    );
    assert!(bound(
        &json!({"parameters":[scoped(other,"root",Some(8.0))]}),
        &dimension
    )
    .unwrap_err()
    .ends_with("is missing"));
    assert!(fusion_parameter_key("f3d:left@model:parameter#18:f3d%3Aright@Stream7").is_none());
}

/// A typed reference needs an identity that cadmpeg accepts.
fn full_id(key: &str) -> String {
    format!("test:design:parameter#{key}")
}

fn neutral_parameter(id: &str, expression: &str, refs: Value) -> Value {
    let mut row = parameter(id, 0, None);
    row["name"] = json!(id);
    row.as_object_mut().unwrap().remove("position");
    row.as_object_mut().unwrap().remove("value");
    row["definition"] = json!({"kind":"expression","value":{"kind":"neutral",
        "value":{"text":expression,"refs":refs,"measures":[]}}});
    row
}

#[test]
fn evaluates_neutral_length_and_angle_units() {
    for (unit, expected, angle) in [
        ("nm", 1e-6, false),
        ("um", 1e-3, false),
        ("mm", 1.0, false),
        ("cm", 10.0, false),
        ("m", 1000.0, false),
        ("km", 1e6, false),
        ("in", 25.4, false),
        ("ft", 304.8, false),
        ("yd", 914.4, false),
        ("mi", 1609344.0, false),
        ("rad", 1.0, true),
        ("deg", std::f64::consts::PI / 180.0, true),
        ("grad", std::f64::consts::PI / 200.0, true),
        ("arcmin", std::f64::consts::PI / 10800.0, true),
        ("arcsec", std::f64::consts::PI / 648000.0, true),
        ("rev", std::f64::consts::TAU, true),
    ] {
        let mut row = neutral_parameter("p", &format!("1[{unit}]"), json!([]));
        if angle {
            row["kind"]["value"] = json!({"length":0,"mass":0,"angle":1,"time":0});
            row["unit"] = json!([{"symbol":"rad","power":1}]);
        }
        let design = json!({"parameters":[row]});
        let binder = Binder::new(&design);
        let dimension = json!({"kind":"parameter","value":"p"});
        let value = if angle {
            binder.angle(&dimension)
        } else {
            binder.number(&dimension)
        }
        .unwrap();
        assert!((value - expected).abs() < 1e-10, "{unit}");
        assert_eq!(binder.evaluated(), vec!["p"]);
        assert!(design["parameters"][0].get("value").is_none());
    }
}

#[test]
fn evaluates_variable_chain_and_integer_count() {
    let reference = |id| json!([{"target":{"kind":"parameter","value":full_id(id)}}]);
    let mut count = neutral_parameter(&full_id("count"), "2 + 3", json!([]));
    count["kind"] = json!({"kind":"integer"});
    count.as_object_mut().unwrap().remove("unit");
    let design = json!({"parameters":[
        neutral_parameter(&full_id("a"), "20[mm]", json!([])),
        neutral_parameter(&full_id("b"), "$0 / 2", reference("a")),
        neutral_parameter(&full_id("c"), "$0 / 2", reference("b")), count
    ]});
    let binder = Binder::new(&design);
    for (id, expected) in [("b", 10.0), ("c", 5.0)] {
        assert_eq!(
            binder
                .number(&json!({"kind":"parameter","value":full_id(id)}))
                .unwrap(),
            expected
        );
    }
    let count = json!({"kind":"parameter","value":full_id("count")});
    assert_eq!(binder.plain(&count).unwrap(), 5.0);
}

#[test]
fn refuses_unresolved_expressions_without_replacing_stored_values() {
    let mut source = parameter(&full_id("source"), 0, None);
    source.as_object_mut().unwrap().remove("value");
    let mut driven = neutral_parameter(&full_id("driven"), "1[mm]", json!([]));
    driven["definition"] = json!({"kind":"driven"});
    let reference = |id| json!([{"target":{"kind":"parameter","value":full_id(id)}}]);
    let design = json!({"parameters":[source, driven,
        neutral_parameter(&full_id("missing"), "$0", reference("absent")),
        neutral_parameter(&full_id("cycle"), "$0", reference("cycle")),
        neutral_parameter(&full_id("domain"), "1[mm] / 0", json!([])),
        neutral_parameter(&full_id("overflow"), "1e300[mm] * 1e300", json!([])),
        neutral_parameter(&full_id("kind"), "1[rad]", json!([])),
        parameter(&full_id("stored"), 0, None)]});
    let binder = Binder::new(&design);
    for id in [
        "source", "driven", "missing", "cycle", "domain", "overflow", "kind",
    ] {
        assert!(
            binder
                .number(&json!({"kind":"parameter","value":full_id(id)}))
                .is_err(),
            "{id}"
        );
    }
    assert_eq!(
        binder
            .number(&json!({"kind":"parameter","value":full_id("stored")}))
            .unwrap(),
        7.0
    );
}

#[test]
fn evaluated_reassignment_uses_the_bound_assignment_identity() {
    // The decoder binds each use to an assignment identity, rather than a spelling.
    let old = neutral_parameter(&full_id("old"), "4[mm]", json!([]));
    let mut latest = neutral_parameter(&full_id("latest"), "12[mm]", json!([]));
    latest["name"] = json!("width");
    let depth = neutral_parameter(
        &full_id("depth"),
        "$0 / 2",
        json!([{"target":{"kind":"parameter","value":full_id("latest")}}]),
    );
    let design = json!({"parameters":[old, latest, depth]});
    assert_eq!(
        Binder::new(&design)
            .number(&json!({"kind":"parameter","value":full_id("depth")}))
            .unwrap(),
        6.0
    );
}

#[test]
fn measures_and_suppressed_variables_keep_the_named_refusal() {
    let mut measure = neutral_parameter(&full_id("measure"), "1[mm]", json!([]));
    measure["definition"]["value"]["value"]["measures"] = json!([{}]);
    let mut variable = neutral_parameter(&full_id("variable"), "2[mm]", json!([]));
    variable["owner"] = json!({"kind":"feature","value":"suppressed"});
    let depth = neutral_parameter(
        &full_id("depth"),
        "$0",
        json!([{"target":{"kind":"parameter","value":full_id("variable")}}]),
    );
    let design = json!({"parameters":[measure, variable, depth],
        "features":[{"id":"suppressed","suppressed":{"kind":"literal","value":true}}]});
    let binder = Binder::new(&design);
    for name in ["measure", "depth"] {
        let reason = binder
            .number(&json!({"kind":"parameter","value":full_id(name)}))
            .unwrap_err();
        assert!(reason.contains(name), "{reason}");
        assert!(reason.contains("no resolved value"), "{reason}");
    }
}

#[test]
fn a_zero_beside_an_onshape_expression_is_not_a_value() {
    let count = |id: &str| {
        let mut row = parameter(id, 0, None);
        row["kind"]["value"]["length"] = json!(0);
        row["unit"] = json!([]);
        row["definition"]["value"] =
            json!({"kind":"neutral","value":{"text":"3","refs":[],"measures":[]}});
        row["value"]["value"] = json!(0.0);
        row
    };
    let read_one = |row: Value| read(&document(vec![row]), "part").rows.remove(0);
    let onshape = read_one(count("onshape:model:parameter#count"));
    assert_eq!(onshape.entry.value, None);
    assert_eq!(onshape.entry.expression, "3");
    let design = json!({"parameters":[count("onshape:model:parameter#count")]});
    let refused = bound(
        &design,
        &json!({"kind":"parameter","value":"onshape:model:parameter#count"}),
    );
    assert!(refused.is_err());
    let other = read_one(count("other:model:parameter#count"));
    assert_eq!(other.entry.value, Some(ParameterAmount::Number(0.0)));
}

#[test]
fn a_length_without_a_unit_or_a_value_is_marked() {
    let missing = |text: &str, value: Option<f64>| {
        let mut row = parameter("gap", 0, None);
        row["definition"]["value"]["value"]["tokens"][0]["value"] = json!(text);
        match value {
            Some(value) => row["value"]["value"] = json!(value),
            None => {
                row.as_object_mut().unwrap().remove("value");
            }
        }
        read(&document(vec![row]), "part").rows[0].unit_missing
    };
    assert!(missing("2", None));
    assert!(missing("(1 + 2) / 4", None));
    assert!(!missing("2 in", None));
    assert!(!missing("size / 2", None));
    assert!(!missing("2", Some(50.8)));
}

#[test]
fn an_onshape_expression_beside_a_placeholder_zero_is_worked_out() {
    let id = "onshape:model:parameter#depth";
    let design = |expression: &str| {
        let mut row = neutral_parameter(id, expression, json!([]));
        row["value"] = parameter(id, 0, None)["value"].clone();
        row["value"]["value"] = json!(0.0);
        json!({"parameters":[row]})
    };
    for (expression, expected) in [("12[mm] / 2", 6.0), ("0[mm]", 0.0)] {
        let design = design(expression);
        let binder = Binder::new(&design);
        for (kind, sign) in [("parameter", 1.0), ("negated", -1.0)] {
            let value = binder.number(&json!({"kind":kind,"value":id})).unwrap();
            assert!((value - sign * expected).abs() < 1e-12, "{expression}");
        }
        assert_eq!(binder.evaluated(), vec![id]);
    }
}

/// A value worked out from an expression must have the unit its field takes. Without this a
/// length would be written as an angle, or an angle as a depth.
#[test]
fn a_worked_out_value_fits_only_a_field_of_its_unit() {
    let row = neutral_parameter("p", "6[mm] * 2", json!([]));
    let design = json!({"parameters":[row]});
    let binder = Binder::new(&design);
    let dimension = json!({"kind":"parameter","value":"p"});
    assert_eq!(binder.number(&dimension).unwrap(), 12.0);
    assert_eq!(binder.any(&dimension).unwrap(), 12.0);
    for (result, what) in [
        (binder.angle(&dimension), "does not give an angle"),
        (binder.plain(&dimension), "does not give a plain number"),
    ] {
        let reason = result.unwrap_err();
        assert!(reason.contains(what), "{reason}");
    }
}

#[test]
fn a_creo_parameter_of_no_readable_kind_is_left_out_alone() {
    let mut unread = parameter("creo:unread", 0, None);
    unread.as_object_mut().unwrap().remove("kind");
    unread.as_object_mut().unwrap().remove("unit");
    let mut mass = parameter("creo:mass", 1, None);
    mass["kind"]["value"] = json!({"length":0,"mass":1,"angle":0,"time":0});
    mass.as_object_mut().unwrap().remove("unit");
    let kept = parameter("creo:kept", 2, None);
    let result = read(&document(vec![unread.clone(), mass, kept]), "part");
    assert_eq!(result.source, Source::Design, "{:?}", result.fallback);
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].id, "creo:kept");

    // Another source's parameters are still stated all or none.
    unread["id"] = json!("p");
    let result = read(&document(vec![unread, parameter("q", 1, None)]), "part");
    assert_eq!(result.source, Source::Declined);
}

#[test]
fn creo_relation_parameters_are_kept_without_sketches() {
    let rows = vec![
        parameter("creo:relsym:parameter#0", 0, None),
        parameter("creo:relsym:dimension#4", 1, None),
    ];
    let result = read(&document(rows), "part");
    assert_eq!(result.source, Source::Design, "{:?}", result.fallback);
    let retained: Vec<bool> = result
        .rows
        .iter()
        .map(|row| row.retain_without_sketches)
        .collect();
    assert_eq!(retained, [true, false]);
}

#[test]
fn a_member_missing_beside_another_member_is_not_bound_to_an_unqualified_row() {
    let missing = |rows: &[&str], wanted: &str| {
        let rows: Vec<_> = rows
            .iter()
            .map(|id| scoped(id, "root", Some(5.0)))
            .collect();
        bound(
            &json!({"parameters": rows}),
            &json!({"kind":"parameter","value":wanted}),
        )
        .unwrap_err()
    };
    let alone = "f3d:model:parameter#16:f3d%3ADesign.dat707";
    let right = "f3d:right@model:parameter#16:f3d%3ADesign.dat707";
    let left = "f3d:left@model:parameter#16:f3d%3ADesign.dat707";
    assert_eq!(
        missing(&[alone, right], left),
        format!("dimension parameter {left} is ambiguous")
    );
    // Identities without a stream key keep their members apart too.
    let left = "f3d:left@model:parameter#9";
    assert_eq!(
        missing(&["f3d:right@model:parameter#9"], left),
        format!("dimension parameter {left} is missing")
    );
    // An identity that contradicts itself names neither of its members.
    let torn = "f3d:left@model:parameter#18:f3d%3Aright@Stream7";
    assert_eq!(
        missing(&["f3d:model:parameter#18:f3d%3Aright@Stream7"], torn),
        format!("dimension parameter {torn} is missing")
    );
}

#[test]
fn a_member_may_be_omitted_across_stream_encodings() {
    let encoded = "f3d:model:parameter#16:f3d%3ADesign.dat707";
    let plain = "f3d:left@model:parameter#10:Design.dat707";
    for (row, wanted) in [(plain, encoded), (encoded, plain)] {
        let design = json!({"parameters": [scoped(row, "root", Some(5.0))]});
        let found = bound(&design, &json!({"kind":"parameter","value":wanted}));
        assert_eq!(found.unwrap().unwrap().value, 5.0, "{wanted}");
    }
}

#[test]
fn a_name_two_owners_share_is_refused() {
    let owned = |id: &str, owner: Value| {
        let mut row = scoped(id, "part", Some(2.0));
        row["owner"] = owner;
        row
    };
    let feature = |id: &str| json!({"kind":"feature","value":id});
    let mut design = json!({
        "features": [{"id":"a","name":"Pad"}, {"id":"b","name":"Pad"}],
        "parameters": [owned("p1", feature("a")), owned("p2", feature("b"))]});
    let pick = json!({"kind":"parameter","value":"Pad:Depth"});
    assert_eq!(
        bound(&design, &pick),
        Err("dimension parameter Pad:Depth is ambiguous".into())
    );
    // An owner without a readable id never matches a feature without one.
    design["features"] = json!([{"name":"Pad"}]);
    design["parameters"] = json!([owned("p1", json!({"kind":"feature","value":1}))]);
    assert_eq!(
        bound(&design, &pick),
        Err("dimension parameter Pad:Depth is missing".into())
    );
}
