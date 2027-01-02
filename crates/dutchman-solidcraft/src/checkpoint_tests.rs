//! Synthetic checkpoint states over the public generated-cube fixture. The evaluator
//! returns the same measurements through isolated prefixes and measured rollbacks.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;
use serde_json::json;
use std::path::Path;
use std::sync::Mutex;

#[derive(Clone, Copy, Debug)]
enum Fault {
    None,
    Difference,
    MissingBox,
    RefusedBatch,
    MissingResult,
    RollError,
    TimelineError,
    BodyError,
    PersistentBodyError,
    Timeout,
}

#[derive(Debug)]
struct Host {
    batch: bool,
    fault: Fault,
    calls: Mutex<(usize, usize)>,
}

impl Host {
    fn measured(&self, id: u64) -> Value {
        let z = if id == 4 && matches!(self.fault, Fault::Difference) {
            12.0
        } else {
            5.0
        };
        let mut body = json!({"volume_mm3":1000.0,"faces":6,"center_of_mass":[5,5,z],"bbox":{"min":[0,0,z-5.0],"max":[10,10,z+5.0]}});
        if id == 3 && matches!(self.fault, Fault::MissingBox) {
            body.as_object_mut().unwrap().remove("bbox");
        }
        let mut bodies = vec![body];
        if (id == 2 && matches!(self.fault, Fault::BodyError))
            || matches!(self.fault, Fault::PersistentBodyError)
        {
            bodies.push(json!({"name":"Stored shell","error":"nonpositive mass or volume"}));
        }
        json!({"bodies":bodies,"timeline":[]})
    }
}

impl SolidCraftEvaluator for Host {
    fn supports_measured_rollbacks(&self) -> bool {
        self.batch
    }
    fn evaluate(&self, design: &[u8], timeout: Duration, _: &str) -> Result<Value, String> {
        assert!(!timeout.is_zero());
        self.calls.lock().unwrap().0 += 1;
        if matches!(self.fault, Fault::Timeout) {
            std::thread::sleep(timeout);
            return Err("Synthetic timeout".into());
        }
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(design)).unwrap();
        let doc: Value =
            serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
        let id = doc["features"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["type"] == "extrude" || f["name"] == "Stored base")
            .filter_map(|f| f["id"].as_u64())
            .next_back()
            .unwrap();
        Ok(self.measured(id))
    }
    fn run(
        &self,
        _: &[u8],
        commands: &[Value],
        timeout: Duration,
        label: &str,
    ) -> Result<Vec<Value>, String> {
        assert!(self.batch);
        assert_eq!(label, "checkpoints");
        assert!(!timeout.is_zero());
        self.calls.lock().unwrap().1 += 1;
        if matches!(self.fault, Fault::RefusedBatch | Fault::Timeout) {
            return Err("Synthetic unsupported host".into());
        }
        let mut results = Vec::new();
        let mut ids = Vec::new();
        for pair in commands.as_chunks::<2>().0 {
            assert_eq!(pair[0]["command"], "timeline.roll_to");
            assert_eq!(
                pair[1],
                json!({"command":"document.inspect","params":{"measure":true}})
            );
            let id = pair[0]["params"]["feature"].as_u64().unwrap();
            ids.push(id);
            results.push(if matches!(self.fault, Fault::RollError) {
                json!({"error":"Synthetic rollback refusal"})
            } else {
                json!({"marker":id})
            });
            let mut measured = self.measured(id);
            if matches!(self.fault, Fault::TimelineError) {
                measured["timeline"] =
                    json!([{"name":"Synthetic feature","error":"Synthetic refusal"}]);
            }
            results.push(measured);
        }
        assert_eq!(ids, [2, 3, 4]); // The import helper at 1 is not a source checkpoint.
        if matches!(self.fault, Fault::MissingResult) {
            results.pop();
        }
        Ok(results)
    }
}

fn fixture() -> (Model, String, history::History) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dutchman-core/tests/fixtures/generated_unit_cube.f3d");
    let model = dutchman_core::read(
        dutchman_core::Format::FusionArchive,
        &path,
        &mut Report::default(),
    )
    .unwrap();
    let step = step::restate(&model, &mut Report::default()).unwrap();
    let mut history = history::History {
        next_id: 5,
        ..Default::default()
    };
    for id in 1..=4 {
        history
            .features
            .push(json!({"id":id,"type":"extrude","name":format!("Synthetic edit {id}")}));
        history
            .sources
            .insert(id, if id <= 2 { 0 } else { id as usize - 2 });
        if id != 1 {
            history.stored_bodies.insert(
                id,
                vec![verify::StoredBody {
                    lengths: None,
                    center: [5.0; 3],
                    exact: true,
                    volume: None,
                    faces: None,
                }],
            );
        }
    }
    (model, step, history)
}

#[test]
fn checkpoint_batches_preserve_fixture_stops_and_skip_helper_states() {
    let (model, step, history) = fixture();
    let writer = SolidCraftWriter::default().target_version(Some(SolidCraftVersion::default()));
    for fault in [
        Fault::None,
        Fault::Difference,
        Fault::MissingBox,
        Fault::RefusedBatch,
        Fault::MissingResult,
        Fault::RollError,
        Fault::TimelineError,
    ] {
        let mut outcomes = Vec::new();
        for batch in [false, true] {
            let host = Host {
                batch,
                fault,
                calls: Mutex::new((0, 0)),
            };
            outcomes.push(writer.checkpoint_stop(
                &model,
                &history,
                &step,
                &host,
                Duration::from_secs(120),
                &mut Report::default(),
            ));
            let (evals, runs) = *host.calls.lock().unwrap();
            if batch && matches!(fault, Fault::None | Fault::Difference) {
                assert_eq!((evals, runs), (0, 1));
            } else if batch {
                assert_eq!(runs, 1);
                assert!(evals > 0);
            } else {
                assert_eq!(runs, 0);
            }
        }
        assert_eq!(outcomes[0], outcomes[1], "{fault:?}");
        match fault {
            Fault::None => assert_eq!(outcomes[0], Some(None)),
            Fault::Difference => assert_eq!(outcomes[0].as_ref().unwrap().as_ref().unwrap().0, 2),
            Fault::MissingBox => {
                assert_eq!(outcomes[0], Some(Some((1, CHECKPOINT_UNVERIFIED.into()))))
            }
            _ => {}
        }
    }
}

#[test]
fn checkpoint_batches_do_not_jump_over_missing_source_measurements() {
    let (model, step, mut history) = fixture();
    history.stored_bodies.remove(&3);
    let host = Host {
        batch: true,
        fault: Fault::None,
        calls: Mutex::new((0, 0)),
    };
    assert_eq!(
        SolidCraftWriter::default()
            .target_version(Some(SolidCraftVersion::default()))
            .checkpoint_stop(
                &model,
                &history,
                &step,
                &host,
                Duration::from_secs(120),
                &mut Report::default()
            ),
        Some(Some((1, CHECKPOINT_UNVERIFIED.into())))
    );
    assert_eq!(*host.calls.lock().unwrap(), (1, 0));
}

#[cfg(all(unix, not(target_family = "wasm")))]
#[test]
fn checkpoint_cli_capability_uses_the_discovered_version_line() {
    use std::os::unix::fs::PermissionsExt;
    for (version, supported) in [("0.18.2", false), ("0.52.0", true), ("0.53.0", true)] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("solidcraft-cli");
        std::fs::write(
            &path,
            format!("#!/bin/sh\nprintf 'solidcraft-cli {version}\\n'\n"),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        let cli = CliEvaluator::new(&path);
        assert!(!cli.supports_measured_rollbacks()); // No discovery is performed here.
        assert_eq!(
            verify::solidcraft_version(&Verification::With(path)),
            Some(format!("solidcraft-cli {version}"))
        );
        assert_eq!(cli.supports_measured_rollbacks(), supported);
    }
}

#[cfg(all(unix, not(target_family = "wasm")))]
fn measurement_cli(version: &str, measured: &Value) -> (tempfile::TempDir, CliEvaluator, Value) {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("solidcraft-cli");
    let full = json!({"bodies":[{"name":"Synthetic cube","volume_mm3":1000.0,
        "area_mm2":600.0,"bbox":{"min":[0,0,0],"max":[10,10,10]}}],
        "timeline":[],"full_eval":true});
    let program = r#"#!/bin/sh
kind=$1
if [ "$kind" = --version ]; then printf 'solidcraft-cli @VERSION@\n'; exit 0; fi
if [ "$kind" = run ]; then
    case "$(cat "$2")" in
        *'"command":"document.inspect"'*'"measure":true'*) ;;
        *) exit 78 ;;
    esac
fi
while [ "$#" -gt 0 ]; do
    if [ "$1" = --json-out ]; then shift; out=$1; break; fi
    shift
done
if [ "$kind" = run ]; then printf '%s\n' '[@MEASURED@]' > "$out";
elif [ "$kind" = eval ]; then printf '%s\n' '@FULL@' > "$out";
else exit 79; fi
"#
    .replace("@VERSION@", version)
    .replace("@MEASURED@", &measured.to_string())
    .replace("@FULL@", &full.to_string());
    std::fs::write(&path, program).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    verify::solidcraft_version(&Verification::With(path.clone())).unwrap();
    (dir, CliEvaluator::new(path), full)
}

#[cfg(all(unix, not(target_family = "wasm")))]
#[test]
fn checkpoint_measurements_keep_full_evaluation_api_and_older_cli_checks() {
    let measured = json!({"bodies":[{"name":"Synthetic cube","volume_mm3":1000.0,
        "area_mm2":600.0,"bbox":{"min":[0,0,0],"max":[10,10,10]}}],"timeline":[]});
    for version in ["0.18.2", "0.52.0", "0.53.0"] {
        let (_dir, cli, full) = measurement_cli(version, &measured);
        assert_eq!(
            cli.evaluate(b"synthetic", Duration::from_secs(5), "original")
                .unwrap(),
            full
        );
        assert_eq!(
            cli.measure(b"synthetic", Duration::from_secs(5), "original")
                .unwrap(),
            if version == "0.53.0" {
                measured.clone()
            } else {
                full
            }
        );
    }
}

#[cfg(all(unix, not(target_family = "wasm")))]
#[test]
fn checkpoint_measurements_fall_back_for_incomplete_answers_and_body_free_designs() {
    let complete = json!({"bodies":[{"name":"Synthetic cube","volume_mm3":1000.0,
        "area_mm2":600.0,"bbox":{"min":[0,0,0],"max":[10,10,10]}}],"timeline":[]});
    let mut no_area = complete.clone();
    no_area["bodies"][0]
        .as_object_mut()
        .unwrap()
        .remove("area_mm2");
    let mut no_box = complete.clone();
    no_box["bodies"][0].as_object_mut().unwrap().remove("bbox");
    for measured in [
        no_area,
        no_box,
        json!({"bodies":[],"timeline":[]}),
        json!({"bodies":[],"timeline":[{"error":{"message":"Synthetic unknown error shape"}}]}),
    ] {
        let (_dir, cli, full) = measurement_cli("0.53.0", &measured);
        assert_eq!(
            cli.measure(b"synthetic", Duration::from_secs(5), "original")
                .unwrap(),
            full
        );
    }
}

#[cfg(all(unix, not(target_family = "wasm")))]
#[test]
fn checkpoint_measurements_preserve_named_timeline_refusals() {
    let measured = json!({"bodies":[],"timeline":[{"name":"Synthetic refused feature","error":"Synthetic refusal"}]});
    let (_dir, cli, _) = measurement_cli("0.53.0", &measured);
    assert_eq!(
        cli.measure(b"synthetic", Duration::from_secs(5), "prefix")
            .unwrap(),
        measured
    );
}

#[test]
fn checkpoint_measurement_reuse_forwards_the_verification_request() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[derive(Debug, Default)]
    struct Measured(AtomicUsize);
    impl SolidCraftEvaluator for Measured {
        fn evaluate(&self, _: &[u8], _: Duration, _: &str) -> Result<Value, String> {
            Err("Synthetic full evaluation was not requested".into())
        }
        fn measure(&self, _: &[u8], _: Duration, _: &str) -> Result<Value, String> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(
                json!({"bodies":[{"name":"Synthetic cube","volume_mm3":1000.0,
                "area_mm2":600.0,"bbox":{"min":[0,0,0],"max":[10,10,10]}}],"timeline":[]}),
            )
        }
        fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
            Err("Synthetic commands were not requested".into())
        }
    }
    let host = std::sync::Arc::new(Measured::default());
    let reuse = evaluator::Reusing::new(host.clone());
    let first = reuse
        .measure(b"same synthetic design", Duration::from_secs(1), "import")
        .unwrap();
    assert_eq!(
        reuse
            .measure(b"same synthetic design", Duration::from_secs(1), "opening")
            .unwrap(),
        first
    );
    assert_eq!(host.0.load(Ordering::SeqCst), 1);
}

#[test]
fn source_import_body_error_keeps_checkpoint_but_rebuilt_body_error_stops_it() {
    let (model, step, mut history) = fixture();
    history
        .stored_bodies
        .get_mut(&2)
        .unwrap()
        .push(verify::StoredBody {
            lengths: None,
            center: [25.0; 3],
            exact: true,
            volume: None,
            faces: None,
        });
    let host = Host {
        batch: false,
        fault: Fault::BodyError,
        calls: Mutex::default(),
    };
    let writer = SolidCraftWriter::default().target_version(Some(SolidCraftVersion::default()));
    let mut report = Report::default();
    // A body created by a replayed feature still stops the checkpoint.
    assert_eq!(
        writer.checkpoint_stop(
            &model,
            &history,
            &step,
            &host,
            Duration::from_secs(120),
            &mut report
        ),
        Some(Some((0, CHECKPOINT_UNVERIFIED.into())))
    );
    assert!(report.losses().is_empty());
    history.features[1] = json!({"id":2,"type":"import","name":"Stored base",
        "body_names":["Stored shell"]});
    assert_eq!(
        writer.checkpoint_stop(
            &model,
            &history,
            &step,
            &host,
            Duration::from_secs(120),
            &mut report
        ),
        Some(None)
    );
    let notes = format!("{:?}", report.losses());
    assert!(notes.contains("Stored shell"), "{notes}");
    assert!(notes.contains("nonpositive mass or volume"), "{notes}");
    // The exception does not hide a mismatch in a measured source body.
    history.stored_bodies.get_mut(&2).unwrap()[0].center = [50.0; 3];
    assert!(writer
        .checkpoint_stop(
            &model,
            &history,
            &step,
            &host,
            Duration::from_secs(120),
            &mut report
        )
        .unwrap()
        .is_some());
}

#[test]
fn earlier_source_import_body_error_is_unchecked_at_later_checkpoints() {
    for batch in [false, true] {
        let (model, step, mut history) = fixture();
        // The base import survives into checkpoints after replayed edits.
        history.features[1] = json!({"id":2,"type":"import","name":"Stored base",
            "body_names":["Stored shell"]});
        for stored in history.stored_bodies.values_mut() {
            stored.push(verify::StoredBody {
                lengths: None,
                center: [25.0; 3],
                exact: true,
                volume: None,
                faces: None,
            });
        }
        let host = Host {
            batch,
            fault: Fault::PersistentBodyError,
            calls: Mutex::default(),
        };
        let writer = SolidCraftWriter::default().target_version(Some(SolidCraftVersion::default()));
        let mut report = Report::default();
        assert_eq!(
            writer.checkpoint_stop(
                &model,
                &history,
                &step,
                &host,
                Duration::from_secs(120),
                &mut report
            ),
            Some(None)
        );
        assert!(format!("{:?}", report.losses()).contains("Stored shell"));
        // Naming a different imported body cannot excuse a replay-side error.
        history.features[1]["body_names"] = json!(["Other stored body"]);
        assert_eq!(
            writer.checkpoint_stop(
                &model,
                &history,
                &step,
                &host,
                Duration::from_secs(120),
                &mut Report::default()
            ),
            Some(Some((0, CHECKPOINT_UNVERIFIED.into())))
        );
        history.features[1]["body_names"] = json!(["Stored shell"]);
        history.stored_bodies.get_mut(&2).unwrap()[0].center = [50.0; 3];
        assert!(writer
            .checkpoint_stop(
                &model,
                &history,
                &step,
                &host,
                Duration::from_secs(120),
                &mut Report::default()
            )
            .unwrap()
            .is_some());
    }
}

#[derive(Debug)]
struct DelayedHost {
    host: Host,
    delay: Duration,
}
impl SolidCraftEvaluator for DelayedHost {
    fn evaluate(&self, design: &[u8], timeout: Duration, label: &str) -> Result<Value, String> {
        std::thread::sleep(self.delay);
        self.host.evaluate(design, timeout, label)
    }
    fn run(
        &self,
        design: &[u8],
        commands: &[Value],
        timeout: Duration,
        label: &str,
    ) -> Result<Vec<Value>, String> {
        std::thread::sleep(self.delay);
        self.host.run(design, commands, timeout, label)
    }
}

#[test]
fn checkpoint_and_prefix_work_stops_do_not_depend_on_host_speed() {
    let (model, step, history) = fixture();
    let mut baseline = None;
    for delay in [Duration::ZERO, Duration::from_millis(2)] {
        for _ in 0..4 {
            let host = std::sync::Arc::new(DelayedHost {
                host: Host {
                    batch: false,
                    fault: Fault::None,
                    calls: Mutex::default(),
                },
                delay,
            });
            let writer = SolidCraftWriter::new().evaluator(host.clone());
            let checkpoint = writer.checkpoint_stop(
                &model,
                &history,
                &step,
                host.as_ref(),
                Duration::from_secs(120),
                &mut Report::default(),
            );
            if let Some(expected) = &baseline {
                assert_eq!(&checkpoint, expected);
            } else {
                baseline = Some(checkpoint);
            }
            let stopped = work::with_limit("checkpoint localization", 1, || {
                writer.checkpoint_stop(
                    &model,
                    &history,
                    &step,
                    host.as_ref(),
                    Duration::from_secs(120),
                    &mut Report::default(),
                )
            })
            .unwrap()
            .unwrap();
            assert!(
                stopped
                    .1
                    .contains("checkpoint localization exhausted its work budget of 1 proof steps"),
                "{stopped:?}"
            );
            let mut mapping =
                history::map(&model, &mut Report::default(), writer.resolved_version());
            mapping.result = Ok(history.clone());
            let calls_check = work::with_limit("partial-prefix evaluator calls", 0, || {
                writer.partial(
                    &model,
                    &mut mapping,
                    &step,
                    None,
                    &mut Report::default(),
                    None,
                    None,
                )
            })
            .unwrap();
            assert!(
                matches!(calls_check, Check::Flattened(ref why) if why.contains("partial-prefix evaluator calls exhausted its work budget of 0 proof steps")),
                "{calls_check:?}"
            );
            mapping.result = Ok(history.clone());
            let check = work::with_limit("partial-prefix verification", 0, || {
                writer.partial(
                    &model,
                    &mut mapping,
                    &step,
                    None,
                    &mut Report::default(),
                    None,
                    None,
                )
            })
            .unwrap();
            assert!(
                matches!(check, Check::Flattened(ref why) if why.contains("partial-prefix verification exhausted its work budget of 0 proof steps")),
                "{check:?}"
            );
        }
    }
}

/// The fixture with the source's own cube stored after each source row, volume included.
fn stated_fixture() -> (Model, String, history::History) {
    use dutchman_core::design_history::states::measures::{MeasuredBody, StoredBox, StoredStep};
    let (model, step, mut history) = fixture();
    history.stored_bodies.clear();
    let cube = ([0.0; 3], [10.0; 3]);
    for row in 0..3 {
        history.stored_states.insert(
            row,
            StoredStep {
                bodies: vec![MeasuredBody {
                    volume_computing: 0.0,
                    id: "synthetic:body#1".into(),
                    bounds: Some(StoredBox {
                        outer: cube,
                        inner: Some(cube),
                    }),
                    faces: None,
                    volume: Some((1000.0, 0.0)),
                    centroid: Some(([5.0; 3], 0.0)),
                    pieces: 1,
                    as_it_ends: false,
                }],
                counted: true,
                complete: true,
                may_be_short: false,
            },
        );
    }
    (model, step, history)
}

/// The state after an assumed step confirms it only when its change shows.
#[test]
fn an_assumed_step_is_compared_with_its_own_state_when_its_change_shows() {
    use history::{infer::Fit, stored_states::Around};
    let (model, step, history) = stated_fixture();
    let writer = SolidCraftWriter::new()
        .evaluator(std::sync::Arc::new(Host {
            batch: false,
            fault: Fault::None,
            calls: Mutex::default(),
        }))
        .target_version(Some(SolidCraftVersion::default()));
    let cube = history.stored_states[&0].clone();
    let sized = |volume: f64| {
        let mut state = cube.clone();
        state.bodies[0].volume = Some((volume, 0.0));
        state
    };
    let whole = writer.timeout;
    let fit = |before: Option<StoredStep>, after: StoredStep, time: Duration| {
        let left = ReadingTime::new(time);
        let previous = before.is_some().then_some(2);
        let states = || {
            Some(Around {
                before,
                after,
                previous,
            })
        };
        writer.own_state_fit(&model, &history, (3, true), &step, states, &left)
    };
    let matches = |fit| matches!(fit, Ok(Fit::Matches(_)));
    assert!(matches(fit(Some(sized(1500.0)), cube.clone(), whole)));
    assert!(matches(fit(None, cube.clone(), whole)));
    // The step changed nothing that can be seen: it may have been read either way.
    let unseen = |fit| matches!(fit, Ok(Fit::Differs(why)) if why.contains("changes too little"));
    assert!(unseen(fit(Some(cube.clone()), cube.clone(), whole)));
    let other = fit(Some(sized(1500.0)), sized(2000.0), whole);
    assert!(matches!(other, Ok(Fit::Differs(_))), "{other:?}");
    let mut short = cube.clone();
    short.may_be_short = true;
    let unknown = |fit| matches!(fit, Ok(Fit::Unknown));
    assert!(unknown(fit(None, short.clone(), whole)));
    // A mirror of one body makes one copy, so its state lacks none.
    let mirror = |bodies: Value, rows: [usize; 2]| {
        let mut mirrored = history.clone();
        let row =
            json!({"id": 3, "type": "mirror", "name": "Mirror", "features": [], "bodies": bodies});
        mirrored.features[2] = row;
        mirrored.sources.insert(3, rows[0]);
        mirrored.sources.insert(4, rows[1]);
        let states = || {
            Some(Around {
                before: Some(sized(1500.0)),
                after: short.clone(),
                previous: Some(2),
            })
        };
        let left = ReadingTime::new(whole);
        writer.own_state_fit(&model, &mirrored, (3, true), &step, states, &left)
    };
    assert!(matches(mirror(json!(["Body"]), [1, 2])));
    // One of several copies about the right plane can look like all of them about a wrong one.
    assert!(unknown(mirror(json!(["Body", "Other"]), [1, 2])));
    // Part of a step that writes more, as a composite pattern does.
    assert!(unknown(mirror(json!(["Body"]), [1, 1])));
    // Instead of a state that may be short, the replay's own bodies before the step count. Here
    // they are the same cube.
    let mut before = sized(1500.0);
    before.may_be_short = true;
    assert!(unseen(fit(Some(before), cube.clone(), whole)));
    // Half the time stays for the comparisons with a finished body.
    let spent = fit(None, cube.clone(), whole / 2);
    assert!(matches!(spent, Ok(Fit::Exhausted(_))), "{spent:?}");
    let left = ReadingTime::new(whole / 2 + Duration::from_millis(500));
    let slow = || {
        std::thread::sleep(Duration::from_millis(600));
        None
    };
    let none = writer.own_state_fit(&model, &history, (3, true), &step, slow, &left);
    assert!(matches!(none, Ok(Fit::Unknown)), "{none:?}");
    // However long the states take to measure, that half stays.
    assert_eq!(left.get(), whole / 2);
    // Without SolidCraft no state is even looked for.
    let mut off = writer.clone();
    off.evaluator = None;
    off.verification = Verification::Off;
    let looked = std::cell::Cell::new(false);
    let states = || {
        looked.set(true);
        None
    };
    let none = off.own_state_fit(&model, &history, (3, true), &step, states, &left);
    assert!(none.is_err() && !looked.get());
}

/// Answers every replay with the same evaluation, or with an error.
#[derive(Debug)]
struct Answer(Result<Value, String>);

impl SolidCraftEvaluator for Answer {
    fn evaluate(&self, _: &[u8], _: Duration, _: &str) -> Result<Value, String> {
        self.0.clone()
    }
    fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
        Err("Synthetic commands were not requested".into())
    }
}

/// What stopped the replay, or the writing of the design for it, is in the reason.
#[test]
fn a_result_that_cannot_be_compared_says_what_failed() {
    use history::stored_states::Around;
    const START: &str = "the result could not be prepared for verification: ";
    let (model, step, history) = stated_fixture();
    let reason = |answer: Result<Value, String>, history: &history::History| {
        let writer = SolidCraftWriter::new()
            .evaluator(std::sync::Arc::new(Answer(answer)))
            .target_version(Some(SolidCraftVersion::default()));
        let left = ReadingTime::new(writer.timeout);
        let states = || {
            Some(Around {
                before: None,
                after: history.stored_states[&0].clone(),
                previous: None,
            })
        };
        writer
            .own_state_fit(&model, history, (3, true), &step, states, &left)
            .unwrap_err()
    };
    let refused = json!({"bodies":[],"timeline":[
        {"name":"Synthetic combine","error":"the Boolean failed (site 7)"}]});
    assert_eq!(
        reason(Ok(refused), &history),
        format!("{START}SolidCraft refused feature \"Synthetic combine\": the Boolean failed")
    );
    let unmeasured = json!({"bodies":[{"name":"Body","error":"nonpositive mass or volume"}],
        "timeline":[]});
    assert_eq!(
        reason(Ok(unmeasured), &history),
        format!("{START}SolidCraft could not measure every body: nonpositive mass or volume")
    );
    assert_eq!(
        reason(Err("Synthetic refusal".to_owned()), &history),
        format!("{START}SolidCraft could not check it: Synthetic refusal")
    );
    // Dutchman refuses to write a number this large, so SolidCraft is never asked.
    let mut unwritable = history.clone();
    unwritable.features[2]["depth"] = json!(1e12);
    assert_eq!(
        reason(Err("SolidCraft was asked".to_owned()), &unwritable),
        format!(
            "{START}Dutchman could not write the design for the check: it holds a number that is \
             not finite or is too large"
        )
    );
}

fn set_volume(history: &mut history::History, row: usize, volume: Option<f64>) {
    let step = history.stored_states.get_mut(&row).unwrap();
    step.bodies[0].volume = volume.map(|volume| (volume, 0.0));
}

fn walk(
    model: &Model,
    history: &history::History,
    step: &str,
    batch: bool,
    fault: Fault,
) -> (StateWalk, (usize, usize)) {
    let host = std::sync::Arc::new(Host {
        batch,
        fault,
        calls: Mutex::default(),
    });
    let writer = SolidCraftWriter::new()
        .evaluator(host.clone())
        .target_version(Some(SolidCraftVersion::default()));
    let walk = writer.state_walk(model, history, step);
    let calls = *host.calls.lock().unwrap();
    (walk, calls)
}

fn confirmed(walk: &StateWalk) -> Vec<usize> {
    walk.confirmed.iter().copied().collect()
}

#[test]
fn a_step_that_may_fill_a_hole_is_kept_only_when_a_stored_volume_proves_it() {
    // The replay holds 1000 mm3 and six faces, the filled shape. A source with a hole there
    // stores less volume, or more faces: a small hole in a large plate changes only the faces.
    for (volume, faces, kept) in [
        (Some(1000.0), Some((6, 6)), true),
        (Some(900.0), Some((7, 7)), false),
        (Some(999.95), Some((7, 7)), false),
        (Some(1000.0), Some((7, 7)), false),
        (Some(1000.0), None, false),
        (None, Some((6, 6)), false),
    ] {
        let (model, step, mut history) = stated_fixture();
        set_volume(&mut history, 1, volume);
        history.stored_states.get_mut(&1).unwrap().bodies[0].faces = faces;
        history.holes_unknown.insert(3);
        let (found, _) = walk(&model, &history, &step, false, Fault::None);
        let mut mapping =
            history::map(&model, &mut Report::default(), SolidCraftVersion::default());
        mapping.result = Ok(history);
        assert_eq!(stop_unproven_holes(&mut mapping, Some(&found)), !kept);
        let left: Vec<u64> = mapping
            .result
            .unwrap()
            .features
            .iter()
            .filter_map(|feature| feature["id"].as_u64())
            .collect();
        let expected: &[u64] = if kept { &[1, 2, 3, 4] } else { &[1, 2] };
        assert_eq!(left, expected, "{volume:?} {faces:?}");
    }
}

#[test]
fn a_replay_is_compared_with_the_states_the_source_stores() {
    let (model, step, history) = stated_fixture();
    for batch in [false, true] {
        let (same, calls) = walk(&model, &history, &step, batch, Fault::None);
        assert_eq!(same.stop, None);
        assert_eq!(confirmed(&same), [0, 1, 2]);
        // One launch for all the steps where the host can roll its timeline.
        assert_eq!(calls, if batch { (0, 1) } else { (3, 0) });

        let (moved, calls) = walk(&model, &history, &step, batch, Fault::Difference);
        // Single launches stop at the last step that agrees before the one that differs.
        assert_eq!(confirmed(&moved), if batch { vec![0, 1] } else { vec![1] });
        assert_eq!(calls, if batch { (0, 1) } else { (2, 0) });
        let (source, reason) = moved.stop.unwrap();
        assert_eq!(source, 2);
        assert!(
            reason.contains("Synthetic edit 4: body differs from the source after this feature")
                && reason.contains("box is 7.0 mm off")
                && !reason.contains("could not be checked"),
            "{reason}"
        );
    }
}

#[test]
fn one_step_that_cannot_be_measured_costs_the_others_nothing() {
    let (model, step, history) = stated_fixture();
    for batch in [false, true] {
        let (found, calls) = walk(&model, &history, &step, batch, Fault::MissingBox);
        assert_eq!(found.stop, None);
        assert_eq!(confirmed(&found), [0, 2]);
        assert_eq!(calls, if batch { (0, 1) } else { (3, 0) });
    }
    // A launch without a usable answer is replaced by single ones.
    for fault in [Fault::RefusedBatch, Fault::MissingResult] {
        let (found, calls) = walk(&model, &history, &step, true, fault);
        assert_eq!(confirmed(&found), [0, 1, 2], "{fault:?}");
        assert_eq!(calls, (3, 1));
    }
    // One that runs out of time ends them: the others would take as long.
    for (batch, calls) in [(false, (1, 0)), (true, (1, 1))] {
        let host = std::sync::Arc::new(Host {
            batch,
            fault: Fault::Timeout,
            calls: Mutex::default(),
        });
        let writer = SolidCraftWriter::new()
            .evaluator(host.clone())
            .timeout(Duration::from_millis(5))
            .target_version(Some(SolidCraftVersion::default()));
        // So short a timeout would allow no launch at all.
        let found = work::with_limit("stored state checks", 8, || {
            writer.state_walk(&model, &history, &step)
        });
        assert!(found.stop.is_none() && found.confirmed.is_empty());
        assert_eq!(*host.calls.lock().unwrap(), calls);
    }
    // After a failed roll the measurement is of another step.
    let (found, _) = walk(&model, &history, &step, true, Fault::RollError);
    assert!(found.stop.is_none() && found.confirmed.is_empty());
}

#[test]
fn a_difference_after_unknown_steps_stops_after_the_last_step_compared() {
    let (model, step, mut history) = stated_fixture();
    history.stored_states.remove(&1);
    let (found, _) = walk(&model, &history, &step, false, Fault::Difference);
    let (source, reason) = found.stop.unwrap();
    // The difference shows after the fourth edit, and may have come in with the third.
    assert_eq!(source, 1);
    assert!(
        reason.contains("the steps from Synthetic edit 3 on could not be checked"),
        "{reason}"
    );
    history.stored_states.clear();
    let (nothing, calls) = walk(&model, &history, &step, false, Fault::Difference);
    assert_eq!((nothing.stop, calls), (None, (0, 0)));
}

#[test]
fn a_whole_replay_that_differs_keeps_the_steps_that_were_confirmed() {
    let (model, _, history) = stated_fixture();
    let stopped = |rows: &[usize]| {
        let version = SolidCraftVersion::default();
        let mut mapping = history::map(&model, &mut Report::default(), version);
        mapping.result = Ok(history.clone());
        let walk = StateWalk {
            confirmed: rows.iter().copied().collect(),
            ..StateWalk::default()
        };
        let stopped = SolidCraftWriter::stop_after_confirmed(&mut mapping, Some(&walk), "Whole");
        let history = mapping.result.unwrap();
        let left: Vec<usize> = history::stored_states::steps(&history)
            .iter()
            .map(|(_, row)| *row)
            .collect();
        (stopped, left, history.stop)
    };
    let (stops, left, why) = stopped(&[0, 1]);
    assert!(stops);
    assert_eq!(left, [0, 1]);
    assert!(
        why.as_deref()
            .is_some_and(|why| why
                .contains("Whole; Synthetic edit 3 is the last step that matches the bodies")),
        "{why:?}"
    );
    // A step between that nothing confirmed stays before a later one that was.
    assert_eq!(stopped(&[1]).1, [0, 1]);
    // Nothing to go by, or nothing after the last confirmed step: the caller decides.
    for rows in [&[][..], &[2], &[0, 1, 2]] {
        let (stops, left, _) = stopped(rows);
        assert!(!stops);
        assert_eq!(left, [0, 1, 2]);
    }
}

#[test]
fn a_whole_replay_that_differs_gives_up_its_confirmed_last_step_only() {
    let (model, _, history) = stated_fixture();
    let stopped = |rows: &[usize]| {
        let version = SolidCraftVersion::default();
        let mut mapping = history::map(&model, &mut Report::default(), version);
        mapping.result = Ok(history.clone());
        let walk = StateWalk {
            confirmed: rows.iter().copied().collect(),
            ..StateWalk::default()
        };
        let stops = SolidCraftWriter::stop_before_last(&mut mapping, Some(&walk), "Whole");
        let history = mapping.result.unwrap();
        let left: Vec<usize> = history::stored_states::steps(&history)
            .iter()
            .map(|(_, row)| *row)
            .collect();
        (stops, left, history.stop)
    };
    let (stops, left, why) = stopped(&[0, 1, 2]);
    assert!(stops);
    assert_eq!(left, [0, 1]);
    let why = why.unwrap();
    assert!(
        why.contains("Synthetic edit 4 matches the bodies the source stores")
            && why.contains("stops after Synthetic edit 3"),
        "{why}"
    );
    // What nothing confirmed just before the last step goes with it.
    assert_eq!(stopped(&[0, 2]).1, [0]);
    // Nothing confirmed before it, or the last step isn't confirmed: the caller decides.
    for rows in [&[][..], &[2], &[0, 1]] {
        let (stops, left, _) = stopped(rows);
        assert!(!stops);
        assert_eq!(left, [0, 1, 2]);
    }
}

#[test]
fn material_lost_in_the_middle_of_a_history_stops_it_there() {
    let (model, step, mut history) = stated_fixture();
    // The replay keeps the box and loses material in the third edit, as a fillet that deletes
    // part of its body does. The last step agrees in place.
    set_volume(&mut history, 1, Some(1200.0));
    set_volume(&mut history, 2, None);
    for batch in [false, true] {
        let (found, _) = walk(&model, &history, &step, batch, Fault::None);
        let (source, reason) = found.stop.unwrap();
        assert_eq!(source, 1);
        assert!(reason.contains("volume is 1000.000000 mm³"), "{reason}");
    }
    // Agreeing again at the last step doesn't excuse it.
    set_volume(&mut history, 2, Some(1000.0));
    for batch in [false, true] {
        let (found, _) = walk(&model, &history, &step, batch, Fault::None);
        assert_eq!(found.stop.unwrap().0, 1);
    }
    // Unless the state in between may be short of the step's last changes.
    history.stored_states.get_mut(&1).unwrap().may_be_short = true;
    for batch in [false, true] {
        let (short, _) = walk(&model, &history, &step, batch, Fault::None);
        assert_eq!(short.stop, None);
        assert_eq!(confirmed(&short), [0, 2]);
    }
}

/// Answers every step with the same bodies, so no step after the first changes anything.
#[derive(Debug)]
struct Unchanging {
    bodies: Value,
    batch: bool,
}
impl SolidCraftEvaluator for Unchanging {
    fn supports_measured_rollbacks(&self) -> bool {
        self.batch
    }
    fn evaluate(&self, _: &[u8], _: Duration, _: &str) -> Result<Value, String> {
        Ok(json!({"bodies": self.bodies, "timeline": []}))
    }
    fn run(
        &self,
        _: &[u8],
        commands: &[Value],
        _: Duration,
        _: &str,
    ) -> Result<Vec<Value>, String> {
        assert!(self.batch);
        Ok(commands
            .iter()
            .map(|_| json!({"bodies": self.bodies, "timeline": []}))
            .collect())
    }
}

/// Two 10 mm cubes, 50 mm apart, of which the replay changes neither: its third edit, a
/// Boolean of the kind `operation`, was given the wrong one. `volumes`: the first cube's in the
/// source after each step.
fn wrong_body_walk(operation: &str, volumes: [f64; 3], batch: bool) -> StateWalk {
    use dutchman_core::design_history::states::measures::StoredBox;
    let (model, step, mut history) = stated_fixture();
    history.features[2]["operation"] = json!(operation);
    for (row, volume) in volumes.into_iter().enumerate() {
        set_volume(&mut history, row, Some(volume));
        let state = history.stored_states.get_mut(&row).unwrap();
        let mut second = state.bodies[0].clone();
        let bounds = ([50.0, 0.0, 0.0], [60.0, 10.0, 10.0]);
        second.id = "synthetic:body#2".into();
        second.bounds = Some(StoredBox {
            outer: bounds,
            inner: Some(bounds),
        });
        second.volume = Some((1000.0, 0.0));
        second.centroid = Some(([55.0, 5.0, 5.0], 0.0));
        state.bodies.push(second);
    }
    let cube = |x: f64| {
        json!({"volume_mm3": 1000.0, "center_of_mass": [x + 5.0, 5.0, 5.0],
            "bbox": {"min": [x, 0.0, 0.0], "max": [x + 10.0, 10.0, 10.0]}})
    };
    SolidCraftWriter::new()
        .evaluator(std::sync::Arc::new(Unchanging {
            bodies: json!([cube(0.0), cube(50.0)]),
            batch,
        }))
        .target_version(Some(SolidCraftVersion::default()))
        .state_walk(&model, &history, &step)
}

#[test]
fn a_cut_on_the_wrong_body_stops_the_history_at_the_cut() {
    for batch in [false, true] {
        for (operation, what, after) in [
            // Too small a change for the state after the cut alone to show it: without the state
            // before it, the history stopped only at the next step.
            ("cut", "cut", 999.95),
            ("cut", "cut", 800.0),
            ("join", "join", 1000.05),
            ("intersect", "intersection", 800.0),
        ] {
            let found = wrong_body_walk(operation, [1000.0, after, 700.0], batch);
            let (source, reason) = found.stop.unwrap();
            assert_eq!(source, 1, "{operation} {after}, batch {batch}: {reason}");
            assert!(
                reason.contains(&format!(
                    "Synthetic edit 3: this {what} changes nothing in the rebuilt design, but in \
                     the source it changes a body's volume from 1000.000000 mm³ to {after:.6} mm³"
                )),
                "{reason}"
            );
        }
        // Nothing after the cut differs enough to be noticed either.
        let found = wrong_body_walk("cut", [1000.0, 999.95, 999.95], batch);
        assert_eq!(found.stop.unwrap().0, 1);
    }
}

#[test]
fn a_cut_that_removes_nothing_in_the_source_either_stays() {
    for batch in [false, true] {
        let found = wrong_body_walk("cut", [1000.0; 3], batch);
        assert_eq!(found.stop, None);
        assert_eq!(confirmed(&found), [0, 1, 2]);
        // A later difference is the later step's.
        let found = wrong_body_walk("cut", [1000.0, 1000.0, 700.0], batch);
        let (source, reason) = found.stop.unwrap();
        assert_eq!(source, 2);
        assert!(
            reason.contains("Synthetic edit 4: body differs"),
            "{reason}"
        );
        // An edit that is no Boolean is judged by the state after it alone.
        let found = wrong_body_walk("new_body", [1000.0, 999.95, 999.95], batch);
        assert_eq!(found.stop, None);
    }
}

/// Answers with the bodies after the last live step, or with `original` when no step is live.
#[derive(Debug)]
struct Joining {
    after: [Value; 3],
    original: Value,
    batch: bool,
}
impl Joining {
    fn bodies(&self, id: Option<u64>) -> Value {
        // Each source row's last feature is one above it.
        let bodies = id.map_or(&self.original, |id| &self.after[id.max(2) as usize - 2]);
        json!({"bodies": bodies, "timeline": []})
    }
}
impl SolidCraftEvaluator for Joining {
    fn supports_measured_rollbacks(&self) -> bool {
        self.batch
    }
    fn evaluate(&self, design: &[u8], _: Duration, _: &str) -> Result<Value, String> {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(design)).unwrap();
        let doc: Value =
            serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
        let live = doc["features"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["type"] == "extrude" && f["suppressed"] != true)
            .filter_map(|f| f["id"].as_u64())
            .max();
        Ok(self.bodies(live))
    }
    fn run(
        &self,
        _: &[u8],
        commands: &[Value],
        _: Duration,
        _: &str,
    ) -> Result<Vec<Value>, String> {
        if !self.batch {
            return Err("scripted host without commands".into());
        }
        Ok(commands
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|pair| {
                let id = pair[0]["params"]["feature"].as_u64();
                [json!({}), self.bodies(id)]
            })
            .collect())
    }
}

/// A box from `low` to `high` along X, 10 mm in the other two, and its volume.
type Bar = (f64, f64, f64);

/// The three source rows of [`stated_fixture`], where the source stores `stored` after each and
/// the replay gives `replayed`. `settled`: whether the first two states can confirm a step.
fn joining(
    stored: [&[Bar]; 3],
    replayed: [&[Bar]; 3],
    settled: [bool; 2],
    batch: bool,
) -> (Model, String, history::History, SolidCraftWriter) {
    use dutchman_core::design_history::states::measures::StoredBox;
    let (model, step, mut history) = stated_fixture();
    for (row, bars) in stored.into_iter().enumerate() {
        let state = history.stored_states.get_mut(&row).unwrap();
        let body = state.bodies[0].clone();
        state.bodies = bars
            .iter()
            .enumerate()
            .map(|(at, (low, high, volume))| {
                let mut body = body.clone();
                let bounds = ([*low, 0.0, 0.0], [*high, 10.0, 10.0]);
                body.id = format!("synthetic:body#{at}");
                body.bounds = Some(StoredBox {
                    outer: bounds,
                    inner: Some(bounds),
                });
                body.volume = Some((*volume, 0.0));
                body.centroid = Some(([f64::midpoint(*low, *high), 5.0, 5.0], 0.0));
                body
            })
            .collect();
        state.complete = settled.get(row).copied().unwrap_or(true);
    }
    let bodies = |bars: &[Bar]| {
        bars.iter()
            .map(|(low, high, volume)| {
                json!({"volume_mm3": volume, "center_of_mass": [f64::midpoint(*low, *high), 5, 5],
                    "bbox": {"min": [low, 0, 0], "max": [high, 10, 10]}})
            })
            .collect::<Value>()
    };
    let writer = SolidCraftWriter::new()
        .evaluator(std::sync::Arc::new(Joining {
            after: replayed.map(bodies),
            original: bodies(stored[2]),
            batch,
        }))
        .target_version(Some(SolidCraftVersion::default()));
    (model, step, history, writer)
}

const ONE: Bar = (0.0, 10.0, 1000.0);
const FAR: Bar = (50.0, 60.0, 1000.0);
/// Both in one body.
const BOTH: Bar = (0.0, 60.0, 2000.0);
const BRIDGED: Bar = (0.0, 60.0, 6000.0);

/// The rows [`SolidCraftWriter::partial`] keeps, why it stops, and what it says.
fn kept_of(
    parts: (Model, String, history::History, SolidCraftWriter),
    why: Option<&str>,
) -> (Vec<usize>, Option<String>, String) {
    let (model, step, history, writer) = parts;
    let mut mapping = history::map(&model, &mut Report::default(), writer.resolved_version());
    mapping.result = Ok(history);
    let check = writer
        .partial(
            &model,
            &mut mapping,
            &step,
            why.map(str::to_owned),
            &mut Report::default(),
            None,
            None,
        )
        .unwrap();
    let history = mapping.result.unwrap();
    let rows = history::stored_states::steps(&history)
        .iter()
        .map(|(_, row)| *row)
        .collect();
    (rows, history.stop, format!("{check:?}"))
}

#[test]
fn a_join_whose_pieces_stay_apart_stops_a_complete_history_before_it_alone() {
    for batch in [false, true] {
        // Neither state before the join confirms a step, or only the first does.
        for settled in [[false; 2], [true, false], [true; 2]] {
            let parts = joining(
                [&[ONE], &[ONE], &[ONE, FAR]],
                [&[ONE], &[ONE], &[BOTH]],
                settled,
                batch,
            );
            let why = "replay differs (1 bodies replayed, 2 expected)";
            let (rows, stop, said) = kept_of(parts, Some(why));
            assert_eq!(rows, [0, 1], "{settled:?}, batch {batch}: {said}");
            assert!(
                stop.is_some_and(|why| why.contains("1 body where the source has 2 bodies")),
                "{said}"
            );
        }
    }
}

#[test]
fn a_join_whose_pieces_meet_later_lets_the_history_go_on_unconfirmed() {
    for batch in [false, true] {
        let parts = || {
            joining(
                [&[ONE], &[ONE, FAR], &[BRIDGED]],
                [&[ONE], &[BOTH], &[BRIDGED]],
                [true; 2],
                batch,
            )
        };
        let (model, step, history, writer) = parts();
        let walk = writer.state_walk(&model, &history, &step);
        assert_eq!(walk.stop, None);
        // The body after the last step agrees by itself, but what came before is not certain.
        assert_eq!(confirmed(&walk), [0]);
        let ends = Compared::of(&history, Some(&walk), true);
        assert_eq!(ends.confirmed, [0].into());
        let (rows, _, said) = kept_of(parts(), None);
        assert_eq!(rows, [0, 1, 2], "{said}");
        assert!(
            said.contains("which agree with it only taken together"),
            "{said}"
        );
    }
}

#[test]
fn a_cut_that_changes_nothing_before_pieces_that_stay_apart_stops_the_history() {
    for batch in [false, true] {
        // The search for the last step that agrees by itself doesn't measure the first one.
        let less: Bar = (0.0, 10.0, 999.99);
        let (model, step, mut history, writer) = joining(
            [&[ONE], &[less], &[less, FAR]],
            [&[ONE], &[ONE], &[BOTH]],
            [true; 2],
            batch,
        );
        history.features[2]["operation"] = json!("cut");
        let (source, reason) = writer.state_walk(&model, &history, &step).stop.unwrap();
        assert_eq!(source, 1, "batch {batch}: {reason}");
        assert!(reason.contains("this cut changes nothing"), "{reason}");
    }
}

#[test]
fn a_corner_after_a_body_that_holds_several_is_not_confirmed() {
    let walk = StateWalk {
        unproven: [3, 5].into(),
        ..StateWalk::default()
    };
    let confirmed = |walk: Option<&StateWalk>| {
        let mut compared = Compared::default();
        compared.confirm_corners(vec![1, 4, 6], walk);
        compared.confirmed
    };
    assert_eq!(confirmed(Some(&walk)), [1].into());
    assert_eq!(confirmed(Some(&StateWalk::default())), [1, 4, 6].into());
    assert_eq!(confirmed(None), [1, 4, 6].into());
}

#[test]
fn a_cut_that_changes_nothing_in_a_body_that_holds_several_stops_the_history() {
    for batch in [false, true] {
        // Too small a change to show in the volume of the state after it.
        let (model, step, mut history, writer) = joining(
            [&[ONE], &[ONE, FAR], &[(0.0, 10.0, 999.99), FAR]],
            [&[ONE], &[BOTH], &[BOTH]],
            [true; 2],
            batch,
        );
        history.features[3]["operation"] = json!("cut");
        let (source, reason) = writer.state_walk(&model, &history, &step).stop.unwrap();
        assert_eq!(source, 2);
        assert!(reason.contains("this cut changes nothing"), "{reason}");
    }
}

#[test]
fn an_outside_cut_whose_stored_state_disagrees_is_proved_without_it() {
    use history::infer::{Fit, Measure};
    let inside = || {
        Ok(Fit::Matches(Measure {
            against: dutchman_core::InferredAgainst::OriginalShape,
            deviation: None,
        }))
    };
    let unused = || -> Result<Fit, String> { panic!("the state decided") };
    let refused = || Err("material lies outside".to_owned());
    let differs = || Some(Err("the box differs".to_owned()));
    // A state that agrees settles it.
    assert!(matches!(
        result_proof(Some(Ok(())), true, unused),
        Ok(Fit::Matches(Measure {
            against: dutchman_core::InferredAgainst::StoredBodies,
            ..
        }))
    ));
    // One that disagrees, or none, leaves the proof the cut had before.
    for agrees in [differs(), None] {
        assert!(matches!(
            result_proof(agrees.clone(), true, inside),
            Ok(Fit::Matches(_))
        ));
        assert_eq!(
            result_proof(agrees, true, refused).unwrap_err(),
            "material lies outside"
        );
    }
    // Other proofs have only the state.
    assert_eq!(
        result_proof(differs(), false, unused).unwrap_err(),
        "the box differs"
    );
    assert!(result_proof(None, false, unused).is_err());
}

#[test]
fn a_result_agrees_with_a_stored_state_in_box_volume_and_number() {
    let (model, step, history) = fixture();
    let host = std::sync::Arc::new(Host {
        batch: false,
        fault: Fault::None,
        calls: Mutex::default(),
    });
    let writer = SolidCraftWriter::new()
        .evaluator(host.clone())
        .target_version(Some(SolidCraftVersion::default()));
    let cube = verify::StoredBody {
        lengths: Some([10.0; 3]),
        center: [5.0; 3],
        exact: true,
        volume: Some(1000.0),
        faces: None,
    };
    let agrees = |stored: &[verify::StoredBody]| {
        writer
            .agrees_with_result(&model, &history, &step, host.as_ref(), stored)
            .is_ok()
    };
    assert!(agrees(&[cube]));
    let mut taller = cube;
    taller.lengths = Some([10.0, 10.0, 20.0]);
    assert!(!agrees(&[taller]));
    let mut lighter = cube;
    lighter.volume = Some(900.0);
    assert!(!agrees(&[lighter]));
    assert!(!agrees(&[cube, cube]));
}

#[test]
fn a_place_is_not_proven_by_an_unchanged_box() {
    use history::infer::Fit;
    let (model, step, mut history) = fixture();
    let host = std::sync::Arc::new(Host {
        batch: false,
        fault: Fault::None,
        calls: Mutex::default(),
    });
    let writer = SolidCraftWriter::new()
        .evaluator(host.clone())
        .target_version(Some(SolidCraftVersion::default()));
    let mut fit = |volume: Option<f64>| {
        // The box is the replay's own each time, as after a pocket of another depth.
        let stored = verify::StoredBody {
            lengths: Some([10.0; 3]),
            center: [5.0; 3],
            exact: true,
            volume,
            faces: None,
        };
        history.stored_bodies.insert(4, vec![stored]);
        writer.place_fit(&model, &history, 4, &step, host.as_ref())
    };
    assert!(matches!(fit(Some(1000.0)), Ok(Fit::Matches(_))));
    assert!(matches!(fit(Some(900.0)), Ok(Fit::Differs(_))));
    assert!(fit(None).is_err());
    // The comparison lets 0.1 mm³ of this 1000 mm³ body pass.
    let shows = |volume: f64| writer.place_shows(&model, &history, 4, &step, host.as_ref(), volume);
    assert!(shows(50.0).is_ok());
    assert!(shows(0.2).unwrap_err().contains("too close together"));
    assert!(shows(0.0).unwrap_err().contains("not known"));
}

/// The replay keeps its box in every case, as after a pocket of another depth. Only the volume
/// tells a step that was read wrong.
#[test]
fn an_assumed_step_needs_the_volume_and_not_only_the_box() {
    let host = std::sync::Arc::new(Host {
        batch: false,
        fault: Fault::None,
        calls: Mutex::default(),
    });
    let time = Duration::from_secs(60);
    let writer = SolidCraftWriter::new()
        .evaluator(host)
        .target_version(Some(SolidCraftVersion::default()))
        // The time that the steps below get is all of it, as in a conversion.
        .timeout(time);
    let steps = |volume: f64, budget: Duration| {
        let (model, step, mut history) = fixture();
        for id in [3, 4] {
            let stored = verify::StoredBody {
                lengths: Some([10.0; 3]),
                center: [5.0; 3],
                exact: true,
                volume: Some(volume),
                faces: None,
            };
            history.stored_bodies.insert(id, vec![stored]);
        }
        let mut mapping = history::assumed_step(history, 3, "in which direction it runs");
        let left = ReadingTime::new(budget);
        let stored = DesignStates::new(&model, &[], true);
        writer
            .prove_blends(&model, &mut mapping, &step, None, (&left, &stored))
            .unwrap();
        assert!(left.get() <= budget);
        let history = mapping.result.unwrap();
        (history.features.len(), history.stop)
    };
    assert_eq!(steps(1000.0, time), (4, None));
    let (kept, stop) = steps(900.0, time);
    assert_eq!(kept, 2);
    assert!(stop.unwrap().contains("in which direction it runs"));
    // Without time left nothing is confirmed.
    let (kept, stop) = steps(1000.0, Duration::ZERO);
    assert_eq!(kept, 2);
    assert!(stop.unwrap().contains("ran out"));
}

#[test]
fn a_step_that_differs_from_a_state_that_may_be_short_stays_unchecked() {
    let history = history::History {
        features: [1, 2, 3].map(|id| json!({"id": id})).into(),
        // The fourth feature was cut off.
        sources: [(1, 10), (2, 11), (3, 12), (4, 13)].into(),
        ..Default::default()
    };
    let walk = StateWalk {
        stop: None,
        apart: None,
        unproven: Default::default(),
        confirmed: [10, 13].into(),
        holes_proven: Default::default(),
        unsure: vec![(12, "Mirror".to_owned()), (13, "Cut off".to_owned())],
    };
    for (walk, end, confirmed) in [
        (Some(&walk), false, vec![10]),
        // The bodies at the end agree: only the step that differs from its own state is left.
        (Some(&walk), true, vec![10, 11]),
        (None, true, vec![10, 11, 12]),
        (None, false, vec![]),
    ] {
        let compared = Compared::of(&history, walk, end);
        assert_eq!(compared.confirmed, confirmed.into_iter().collect());
        let unsure: &[&str] = if walk.is_some() { &["Mirror"] } else { &[] };
        assert_eq!(compared.unsure, unsure);
    }
}

/// Answers every design with this many equal boxes.
#[derive(Debug)]
struct Boxes(usize);
impl SolidCraftEvaluator for Boxes {
    fn evaluate(&self, _: &[u8], _: Duration, _: &str) -> Result<Value, String> {
        let body = json!({"volume_mm3":1000.0,"bbox":{"min":[0,0,0],"max":[10,10,10]}});
        Ok(json!({"bodies":vec![body; self.0],"timeline":[]}))
    }
    fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
        Err("no commands are needed".into())
    }
}

#[test]
fn the_last_of_several_cuts_without_a_region_must_leave_a_body() {
    let (model, step, history) = fixture();
    let writer = SolidCraftWriter::default().target_version(Some(SolidCraftVersion::default()));
    let check = |several: bool, bodies: usize| {
        let mut history = history.clone();
        if several {
            history.features[3][history::SEVERAL_RESULT] = json!(true);
        }
        writer.outside_contained(
            &model,
            &mut history,
            4,
            &step,
            std::sync::Arc::new(Boxes(bodies)),
            &work::Budget::calls(Duration::from_secs(120), "test"),
        )
    };
    assert!(matches!(
        check(true, 1),
        Ok(history::infer::Fit::Matches(_))
    ));
    assert!(check(true, 0).unwrap_err().contains("leave no body"));
    // Any other cut without a region still needs a recorded result.
    assert!(check(false, 1).unwrap_err().contains("no recorded result"));
}

#[test]
fn a_flange_search_evaluates_the_original_once() {
    use crate::history::infer::Host as _;
    #[derive(Debug, Default)]
    struct Labelled(Mutex<Vec<String>>);
    impl SolidCraftEvaluator for Labelled {
        fn evaluate(&self, _: &[u8], _: Duration, _: &str) -> Result<Value, String> {
            Err("Synthetic full evaluation was not requested".into())
        }
        fn measure(&self, _: &[u8], _: Duration, label: &str) -> Result<Value, String> {
            self.0.lock().unwrap().push(label.to_owned());
            Ok(
                json!({"bodies":[{"name":"Synthetic cube","volume_mm3":1000.0,
                "area_mm2":600.0,"bbox":{"min":[0,0,0],"max":[10,10,10]}}],"timeline":[]}),
            )
        }
        fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
            Err("Synthetic commands were not requested".into())
        }
    }
    let (model, step, history) = fixture();
    let host = std::sync::Arc::new(Labelled::default());
    let writer = SolidCraftWriter::new()
        .target_version(Some(SolidCraftVersion::default()))
        .evaluator(host.clone());
    let stored = DesignStates::new(&model, &[], true);
    let mut measuring = Measuring {
        writer: &writer,
        model: &model,
        step: &step,
        progress: None,
        stored: &stored,
        search: None,
        rejected: None,
        choices: Default::default(),
        clock: Default::default(),
        readings: Default::default(),
        rebuilds: Default::default(),
    };
    // With no time left for sketch profiles, nothing more is measured.
    measuring.clock.budget = Duration::ZERO;
    assert_eq!(
        measuring.state_fit(&history, &[]),
        crate::history::infer::Fit::Unknown
    );
    assert_eq!(measuring.same_solids(&history, &history), None);
    assert!(measuring.start_search(Duration::from_secs(60)));
    measuring.search_fit(&history);
    measuring.search_fit(&history);
    let labels = host.0.lock().unwrap();
    let originals = labels.iter().filter(|label| *label == "original").count();
    assert_eq!(originals, 1, "{labels:?}");
    assert!(labels.len() > 2, "{labels:?}");
}

/// A volume or face count missing on either side leaves the shape unconfirmed.
#[test]
fn a_whole_shape_needs_every_measure_on_both_sides() {
    let stored = verify::StoredBody {
        lengths: Some([10.0; 3]),
        center: [5.0; 3],
        exact: true,
        volume: Some(1000.0),
        faces: Some(6),
    };
    let replayed = verify::Placed {
        lengths: Some([10.0; 3]),
        center: Some([5.0; 3]),
        size: Some(300.0_f64.sqrt()),
        volume: Some(1000.0),
        faces: Some(6),
    };
    let whole = |stored, replayed| verify::whole_shape_matches(Some(&[stored]), Some(&[replayed]));
    assert!(whole(stored, replayed));
    for (volume, faces) in [(None, Some(6)), (Some(1000.0), None)] {
        let short = verify::Placed {
            volume,
            faces,
            ..replayed
        };
        assert!(!whole(stored, short), "replayed {volume:?} {faces:?}");
        let short = verify::StoredBody {
            volume,
            faces,
            ..stored
        };
        assert!(!whole(short, replayed), "stored {volume:?} {faces:?}");
    }
}

/// Answers every design with this one body.
#[derive(Debug)]
struct OneBody(Value);
impl SolidCraftEvaluator for OneBody {
    fn evaluate(&self, _: &[u8], _: Duration, _: &str) -> Result<Value, String> {
        Ok(json!({"bodies": [self.0], "timeline": []}))
    }
    fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
        Err("no commands are needed".into())
    }
}

/// A 10 mm square face with round holes of 1 mm radius, extruded by 10 mm or turned once about
/// an axis 5 mm beside it. The holes lie symmetrically, so a filled one moves no center and
/// changes no box: only the volume and the face count tell.
#[test]
fn a_partial_history_with_a_filled_hole_never_says_that_its_bodies_match() {
    use std::f64::consts::PI;
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Known {
        Shape,
        VolumeAtTheSteps,
        VolumeAtTheEnd,
        PlaceAtTheSteps,
        PlaceAtTheEnd,
    }
    let said = |revolve: bool, holes: u32, filled: bool, known: Known, unmeasured: &str| {
        let (model, step, mut history) = stated_fixture();
        // The volume one square millimeter of the face makes, and the faces of a full body.
        let (kind, high, sweep, sides, area) = if revolve {
            ("revolve", [10.0, 15.0, 15.0], 20.0 * PI, 4, 800.0 * PI)
        } else {
            ("extrude", [10.0; 3], 10.0, 6, 600.0)
        };
        let low = if revolve {
            [0.0, -15.0, -15.0]
        } else {
            [0.0; 3]
        };
        let center = [0, 1, 2].map(|k: usize| f64::midpoint(low[k], high[k]));
        let volume = |holes: u32| (100.0 - PI * f64::from(holes)) * sweep;
        let made = if filled { 0 } else { holes };
        let mut body = json!({"volume_mm3": volume(made), "center_of_mass": center,
            "faces": sides + made, "area_mm2": area, "bbox": {"min": low, "max": high}});
        body.as_object_mut().unwrap().remove(unmeasured);
        for feature in &mut history.features {
            feature["type"] = json!(kind);
        }
        let shape = known == Known::Shape;
        for state in history.stored_states.values_mut() {
            let stored = &mut state.bodies[0];
            let bounds = stored.bounds.as_mut().unwrap();
            (bounds.outer, bounds.inner) = ((low, high), Some((low, high)));
            let measured = shape || known == Known::VolumeAtTheSteps;
            stored.volume = measured.then_some((volume(holes), 0.0));
            stored.centroid = measured.then_some((center, 0.0));
            let sides = u64::from(sides + holes);
            stored.faces = shape.then_some((sides, sides));
        }
        if matches!(known, Known::VolumeAtTheEnd | Known::PlaceAtTheEnd) {
            history.stored_states.clear();
        }
        let measured = shape || known == Known::VolumeAtTheEnd;
        history.stored_bodies.insert(
            4,
            vec![verify::StoredBody {
                lengths: Some([0, 1, 2].map(|k: usize| high[k] - low[k])),
                center,
                exact: true,
                volume: measured.then(|| volume(holes)),
                faces: measured.then(|| u64::from(sides + holes)),
            }],
        );
        let writer = SolidCraftWriter::new()
            .evaluator(std::sync::Arc::new(OneBody(body)))
            .target_version(Some(SolidCraftVersion::default()));
        let mut mapping = history::map(&model, &mut Report::default(), writer.resolved_version());
        mapping.result = Ok(history);
        let check = writer
            .partial(
                &model,
                &mut mapping,
                &step,
                None,
                &mut Report::default(),
                None,
                None,
            )
            .unwrap();
        format!("{check:?}")
    };
    let says_match = |said: &str| said.contains("the bodies they make match");
    for revolve in [false, true] {
        for holes in [1, 2] {
            for known in [
                Known::Shape,
                Known::VolumeAtTheSteps,
                Known::VolumeAtTheEnd,
                Known::PlaceAtTheSteps,
                Known::PlaceAtTheEnd,
            ] {
                let filled = said(revolve, holes, true, known, "");
                assert!(
                    !says_match(&filled),
                    "revolve {revolve}, {holes} holes, {known:?}: {filled}"
                );
                // The right body is said to match where its shape is known, and only there.
                let right = said(revolve, holes, false, known, "");
                assert_eq!(
                    says_match(&right),
                    !matches!(known, Known::PlaceAtTheSteps | Known::PlaceAtTheEnd),
                    "revolve {revolve}, {holes} holes, {known:?}: {right}"
                );
            }
            // A measure SolidCraft does not give of the rebuilt body was not compared.
            for unmeasured in ["volume_mm3", "faces"] {
                for filled in [true, false] {
                    let known = Known::VolumeAtTheEnd;
                    let said = said(revolve, holes, filled, known, unmeasured);
                    assert!(
                        !says_match(&said),
                        "revolve {revolve}, {holes} holes, no {unmeasured}: {said}"
                    );
                }
            }
        }
    }
}
