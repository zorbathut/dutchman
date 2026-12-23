#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;
use dutchman_core::{Check, MissingGeometry, Mode, Outcome};
use serde_json::json;

fn line(name: &str, edges: u64, gap: &str) -> String {
    format!(
        "solid '{name}': {edges} edges lie off their faces' surfaces by more than 0.00001 mm: \
         their tolerances are the gaps they have (up to {gap} mm)"
    )
}

fn found(name: &str, edges: u64, largest_mm: f64) -> Found {
    Found {
        name: name.to_owned(),
        edges,
        largest_mm,
    }
}

/// What a body `diagonal` mm across its box gets for a gap of `gap` mm: its notes, and
/// whether the result is partial.
fn verdict(diagonal: f64, gap: &str) -> (Vec<String>, bool) {
    let mut result = evaluation(&["Cover"], &line("Cover", 4, gap));
    result["bodies"][0]["bbox"]["max"] = json!([diagonal * 0.6, diagonal * 0.8, 0]);
    let report = recorded(&result);
    let notes = report.losses().iter().map(|l| l.detail.clone()).collect();
    (notes, report.incomplete_message().is_some())
}

/// An evaluation of bodies 100 mm across their box diagonal, with one import's `warning`.
fn evaluation(names: &[&str], warning: &str) -> Value {
    let bodies: Vec<Value> = names
        .iter()
        .map(|name| json!({"name": name, "bbox": {"min": [0, 0, 0], "max": [60, 80, 0]}}))
        .collect();
    json!({"bodies": bodies, "timeline": [{"id": 1, "warning": warning}]})
}

#[derive(Debug)]
struct Host(Option<Vec<String>>);

impl SolidCraftEvaluator for Host {
    fn evaluate(&self, _: &[u8], _: Duration, _: &str) -> Result<Value, String> {
        Err("not used".to_owned())
    }
    fn import_warnings(&self, _: &[u8], _: Duration, _: &str) -> Option<Vec<String>> {
        self.0.clone()
    }
    fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
        Err("not used".to_owned())
    }
}

fn recorded(result: &Value) -> Report {
    let mut report = Report::default();
    report.set_outcome(Outcome {
        mode: Mode::Import,
        check: Check::Verified,
        features: Vec::new(),
    });
    record(
        result,
        b"",
        &Host(None),
        Duration::from_secs(1),
        &mut report,
    );
    report
}

#[test]
fn both_number_forms_and_several_solids_are_read() {
    let warning = format!(
        "solid 'Cover': 5 seam edges added to faces that wind around their surface; {}; {} (+1 more)",
        line("Cover", 51, "3.608e-1"),
        line("Bob's lid; left", 2, "0.36"),
    );
    assert_eq!(
        parse(&warning),
        [
            found("Cover", 51, 0.3608),
            found("Bob's lid; left", 2, 0.36)
        ]
    );
    assert!(truncated(&warning));
    assert!(!truncated(&line("Cover", 1, "0.36")));
}

#[test]
fn another_form_is_ignored() {
    let good = line("Cover", 51, "0.36");
    for bad in [
        good.replace("(up to 0.36 mm)", "(up to 0.36 in)"),
        good.replace("0.36", "nan"),
        good.replace("0.36", "-0.36"),
        good.replace("51 edges", "some edges"),
        good.replace("solid 'Cover'", "sheet 'Cover'"),
        good.replace("0.00001 mm", "a lot"),
    ] {
        assert_eq!(parse(&bad), [], "{bad}");
    }
}

#[test]
fn other_notes_may_stand_before_and_after_the_gap() {
    let gap = "1 edges lie off their faces' surfaces by more than 0.000001 mm: their tolerances \
               are the gaps they have (up to 1.234e0 mm)";
    for warning in [
        format!("solid 'Cover': 2 faces were turned round; {gap}, 3 vertices moved"),
        format!("solid 'Lid': 1 face was split; solid 'Cover': {gap}; solid 'Lid': closed"),
    ] {
        assert_eq!(parse(&warning), [found("Cover", 1, 1.234)], "{warning}");
    }
}

#[test]
fn the_note_starts_at_its_limit() {
    assert_eq!(verdict(20.0, "9.999e-3"), (Vec::new(), false));
    let (notes, partial) = verdict(20.0, "1.000e-2");
    assert_eq!(notes.len(), 1);
    assert!(
        notes[0].contains("\"Cover\" lie up to 0.010 mm"),
        "{notes:?}"
    );
    assert!(!partial);
}

#[test]
fn a_small_body_is_partial_just_above_the_distance_limit() {
    // 0.2 % of 20 mm is 0.04 mm, so only the 0.1 mm limit decides.
    let (notes, partial) = verdict(20.0, "9.990e-2");
    assert_eq!((notes.len(), partial), (1, false));
    assert_eq!(verdict(20.0, "1.001e-1"), (Vec::new(), true));
}

#[test]
fn a_large_body_is_partial_just_above_its_share() {
    // 0.2 % of 1 m is 2 mm.
    let (notes, partial) = verdict(1000.0, "1.999e0");
    assert_eq!(notes.len(), 1);
    assert!(
        notes[0].contains("\"Cover\" lie up to 2.00 mm"),
        "{notes:?}"
    );
    assert!(!partial);
    assert_eq!(verdict(1000.0, "2.001e0"), (Vec::new(), true));
}

#[test]
fn a_gap_below_both_limits_changes_nothing() {
    let report = recorded(&evaluation(&["Cover"], &line("Cover", 4, "9e-3")));
    assert_eq!(report.edge_gaps(), []);
    assert_eq!(report.incomplete_message(), None);
    assert!(report.losses().is_empty());
}

#[test]
fn a_gap_between_the_limits_is_a_note() {
    // Above 0.1 mm, but not above 0.2 % of the 100 mm diagonal.
    let report = recorded(&evaluation(&["Cover"], &line("Cover", 4, "0.15")));
    assert_eq!(report.incomplete_message(), None);
    assert_eq!(report.outcome().unwrap().check, Check::Verified);
    assert_eq!(report.edge_gaps().len(), 1);
    assert_eq!(
        report.losses()[0].detail,
        "Some edges of \"Cover\" lie up to 0.15 mm off their faces, so its surfaces may be \
         slightly wrong there."
    );
}

#[test]
fn a_gap_above_both_limits_makes_the_result_partial() {
    let report = recorded(&evaluation(&["Cover"], &line("Cover", 51, "3.608e-1")));
    let said = "Some edges of \"Cover\" lie up to 0.36 mm off their faces, so its surfaces may \
                be slightly wrong there.";
    assert_eq!(report.incomplete_message().as_deref(), Some(said));
    assert_eq!(
        report.outcome().unwrap().check,
        Check::Partial(said.to_owned())
    );
    assert!(report.losses().is_empty());
}

#[test]
fn missing_geometry_and_edge_gaps_are_one_verdict_with_both_sentences() {
    let mut report = recorded(&evaluation(&["Cover"], &line("Cover", 51, "0.36")));
    report.record_missing_geometry(MissingGeometry {
        name: "Cover".to_owned(),
        faces: 27,
        faces_missing: 2,
        ..MissingGeometry::default()
    });
    let said = report.incomplete_message().unwrap();
    assert!(
        said.starts_with("2 of 27 faces are missing from \"Cover\"."),
        "{said}"
    );
    assert!(said.contains("lie up to 0.36 mm off their faces"), "{said}");
    assert_eq!(report.outcome().unwrap().check, Check::Partial(said));
}

#[test]
fn an_unmatched_name_is_judged_against_the_largest_body() {
    let gaps = judge(
        vec![found("Gone", 1, 0.15)],
        &BTreeMap::from([("A".to_owned(), 20.0), ("B".to_owned(), 100.0)]),
    );
    assert!(!gaps[0].needs_a_look);
    assert!(!judge(vec![found("Gone", 1, 5.0)], &BTreeMap::new())[0].needs_a_look);
}

#[test]
fn a_cut_list_is_read_again_from_the_step_import() {
    let design = crate::container::Container::new(b"ISO-10303-21;").unwrap();
    let blob = design.step_blob().to_owned();
    let design = design
        .finish(&json!({"features": [{"id": 1, "type": "import", "step_blob": blob}]}))
        .unwrap();
    let result = evaluation(&["A", "B"], &format!("{} (+1 more)", line("A", 2, "0.02")));
    let mut report = Report::default();
    let host = Host(Some(vec![line("A", 2, "0.02"), line("B", 3, "0.5")]));
    record(&result, &design, &host, Duration::from_secs(1), &mut report);
    let names: Vec<_> = report.edge_gaps().iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names, ["B", "A"]);
    assert!(report.incomplete_message().unwrap().contains("\"B\""));
}

#[test]
fn a_suppressed_import_says_nothing() {
    let mut result = evaluation(&["Cover"], &line("Cover", 51, "0.36"));
    result["timeline"][0]["suppressed"] = json!(true);
    assert_eq!(recorded(&result).edge_gaps(), []);
}

#[test]
fn a_cut_list_with_no_time_left_to_read_it_again_says_so() {
    let design = crate::container::Container::new(b"ISO-10303-21;").unwrap();
    let blob = design.step_blob().to_owned();
    let design = design
        .finish(&json!({"features": [{"id": 1, "type": "import", "step_blob": blob}]}))
        .unwrap();
    let result = evaluation(&["A", "B"], &format!("{} (+1 more)", line("A", 2, "0.02")));
    let mut report = Report::default();
    record(&result, &design, &Host(None), Duration::ZERO, &mut report);
    assert!(report.losses().iter().any(|loss| {
        loss.code.as_deref() == Some("verification/out-of-time")
            && loss.detail.contains("SolidCraft ran out of time after ")
    }));
}
