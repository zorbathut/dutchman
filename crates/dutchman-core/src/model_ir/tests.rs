use super::*;
use crate::design_history::tests as design;
use crate::design_history::PROJECTION_CALLS;

fn two_steps() -> ModelIr {
    design::design_only(
        (1..=2)
            .map(|n| {
                design::feature(
                    n,
                    "Step",
                    design::extrude(n, Some(design::blind(2.0)), design::new_body()),
                )
            })
            .collect(),
        (1..=2).map(|n| design::square_sketch(n, n)).collect(),
        None,
    )
    .into()
}

fn calls() -> usize {
    PROJECTION_CALLS.with(std::cell::Cell::get)
}

fn same(a: &History, b: &History) {
    assert_eq!(a.rows(), b.rows());
    assert_eq!(format!("{:?}", a.notes), format!("{:?}", b.notes));
}

#[test]
fn every_reader_of_an_unchanged_document_gets_the_kept_rows() {
    let ir = two_steps();
    let fresh = History::of(&ir, &Default::default());
    let view = crate::ir_wire::to_value(&ir).unwrap();
    let before = calls();
    same(&ir.keep_history(), &fresh);
    same(&ir.history(), &fresh);
    assert!(!ir.projects_nothing());
    assert_eq!(crate::ir_wire::model_to_value(&ir).unwrap(), view);
    let sketches = ir.sketch_rows().unwrap();
    for arena in SKETCH_ARENAS {
        assert_eq!(sketches.get(arena), view["model"].get(arena), "{arena}");
    }
    let features = fresh.rows().unwrap()["features"].as_array().unwrap();
    assert_eq!(&*ir.feature_rows(), features.as_slice());
    let taken = ir.take_history();
    same(&taken, &fresh);
    assert_eq!(
        crate::ir_wire::with_rows(&ir, taken.into_rows()).unwrap(),
        view
    );
    assert_eq!(calls(), before + 1);
    // Handed over: the next reader projects again, and whether there is a history stays known.
    assert!(!ir.projects_nothing());
    assert_eq!(calls(), before + 1);
    same(&ir.history(), &fresh);
    assert_eq!(calls(), before + 2);
}

#[test]
fn a_mutable_access_drops_the_kept_rows() {
    let mut ir = two_steps();
    let first = ir.keep_history();
    let copy = ir.clone();
    ir.design.features.pop();
    let before = calls();
    let changed = ir.history();
    assert_eq!(calls(), before + 1);
    same(&changed, &History::of(&ir, &Default::default()));
    assert_ne!(changed.rows(), first.rows());

    // A copy made before the change still holds the document the rows belong to.
    let before = calls();
    same(&copy.history(), &first);
    assert_eq!(calls(), before);

    // Reduced rows go the same way.
    copy.keep_sketch_rows();
    let before = calls();
    assert_eq!(
        &*copy.feature_rows(),
        first.rows().unwrap()["features"]
            .as_array()
            .unwrap()
            .as_slice()
    );
    assert_eq!(calls(), before);
    let mut reduced = copy.clone();
    let rows = reduced.sketch_rows().unwrap();
    reduced.design.features.clear();
    assert_ne!(reduced.sketch_rows().unwrap(), rows);

    // So does replacing the whole document.
    let mut replaced = copy.clone();
    *replaced = CadIr::empty();
    assert!(replaced.projects_nothing());
}

#[test]
fn a_declined_history_is_projected_once_and_says_why_every_time() {
    let mut ir = two_steps();
    ir.design.containers.clear();
    let fresh = History::of(&ir, &Default::default());
    assert!(fresh.rows().is_none());
    let before = calls();
    let _ = ir.keep_history();
    for _ in 0..2 {
        same(&ir.take_history(), &fresh);
        assert!(ir.projects_nothing());
    }
    assert_eq!(calls(), before + 1);
}
