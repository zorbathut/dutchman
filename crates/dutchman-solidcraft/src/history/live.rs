//! Feature values the design binds to a parameter, written as that parameter's name, so editing
//! the parameter changes the feature.
//!
//! The binding is the stored operation's own dimension. A value the design states as a number
//! stays a number, whatever parameter happens to hold the same one.
//!
//! Mapping always writes the number and only offers the name beside it, so every replay that
//! builds or checks the history runs on numbers. [`settle`] then writes a name where
//! SolidCraft rebuilds the same bodies with it. Without that comparison the number stays.

use std::f64::consts::TAU;
use std::time::Duration;

use serde_json::{json, Map, Value};

use super::{Context, History};
use crate::verify::Placed;

/// The mapped feature's private field holding the names offered for its numbers, by field.
/// No written design carries it.
pub(crate) const NAMES: &str = "_parameter_names";

/// The replays that try names may together take this many times what the replay with the
/// numbers took, since each is a replay of the same history. One name that fails among 32
/// needs at most 11: all at once, then two halves at each of five levels.
const REPLAY_MULTIPLE: u32 = 12;

/// The switch by source format: whose bound feature values may be written as the parameter's
/// name. Every other format keeps its numbers until its files are counted.
pub(super) fn writes_parameter_names(format: &str) -> bool {
    format == "creo"
}

/// Whether the source of the history under way is one whose values may take names.
pub(super) fn follows_parameters(ctx: &Context) -> bool {
    ctx.source
        .and_then(|model| model.ir.source.as_ref())
        .is_some_and(|source| writes_parameter_names(source.format()))
}

/// Offers `name` for the field `key` of a mapped feature, which holds its number.
pub(super) fn offer(fields: &mut Map<String, Value>, key: &str, name: String) {
    if let Some(names) = fields
        .entry(NAMES)
        .or_insert_with(|| json!({}))
        .as_object_mut()
    {
        names.insert(key.to_owned(), Value::String(name));
    }
}

/// Removes the offers from features that are written or handed out as they are.
pub(crate) fn drop_names(features: &mut [Value]) {
    for fields in features.iter_mut().filter_map(Value::as_object_mut) {
        fields.remove(NAMES);
    }
}

/// An offered name: the feature, its field, the name, and the number the field holds.
struct Offer {
    at: usize,
    key: String,
    name: Value,
    number: Value,
}

impl Offer {
    fn write(&self, history: &mut History, value: &Value) {
        if let Some(fields) = history
            .features
            .get_mut(self.at)
            .and_then(Value::as_object_mut)
        {
            fields.insert(self.key.clone(), value.clone());
        }
    }
}

fn offers(history: &History) -> Vec<Offer> {
    // A suppressed feature, or one past the rollback bar, is not rebuilt, so nothing there
    // can be compared.
    let built = history.marker.unwrap_or(history.features.len());
    let mut offers = Vec::new();
    for (at, feature) in history.features.iter().enumerate().take(built) {
        if feature.get("suppressed").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        for (key, name) in feature
            .get(NAMES)
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            if let Some(number) = feature.get(key) {
                offers.push(Offer {
                    at,
                    key: key.clone(),
                    name: name.clone(),
                    number: number.clone(),
                });
            }
        }
    }
    offers
}

/// Equal numbers replay to equal measures, so only rounding is allowed for. A wider margin
/// would pass a parameter that holds a slightly different value on a large part.
fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * a.abs().max(1.0)
}

/// Whether two replays give the same bodies: center, box, volume and face count of each.
/// Nothing compares where a measure is missing or there is no body.
fn same_bodies(number: &[Placed], named: &[Placed]) -> bool {
    let point = |a: Option<[f64; 3]>, b: Option<[f64; 3]>| match (a, b) {
        (Some(a), Some(b)) => a.into_iter().zip(b).all(|(a, b)| close(a, b)),
        _ => false,
    };
    !number.is_empty()
        && number.len() == named.len()
        && number.iter().zip(named).all(|(a, b)| {
            point(a.center, b.center)
                && point(a.lengths, b.lengths)
                && matches!((a.volume, b.volume), (Some(a), Some(b)) if close(a, b))
                && a.faces == b.faces
        })
}

/// The time all replays that try names share after a first one that took `took`.
pub(crate) fn names_time(took: Duration, ceiling: Duration) -> Duration {
    took.saturating_mul(REPLAY_MULTIPLE).min(ceiling)
}

/// What is left for the replays that try names.
struct Allowance {
    time: Duration,
    /// The replays left where the clock does not run (the wasm plugin), so time measures
    /// nothing.
    unmeasured: Option<u32>,
}

impl Allowance {
    /// After a replay with the numbers that took `took`: its multiple, and never more than
    /// `ceiling`, one replay's own timeout.
    fn after(took: Duration, ceiling: Duration) -> Self {
        if took.is_zero() {
            Allowance {
                time: ceiling,
                unmeasured: Some(REPLAY_MULTIPLE),
            }
        } else {
            Allowance {
                time: names_time(took, ceiling),
                unmeasured: None,
            }
        }
    }

    /// The timeout of the next replay, or `None` when the allowance has run out.
    fn next(&mut self) -> Option<Duration> {
        if self.time.is_zero() || self.unmeasured == Some(0) {
            return None;
        }
        if let Some(left) = &mut self.unmeasured {
            *left = left.saturating_sub(1);
        }
        Some(self.time)
    }
}

/// Writes the names of `group` if the history then rebuilds as with its numbers, on top of
/// the names already written.
fn try_names(
    history: &mut History,
    group: &[Offer],
    proves: &mut dyn FnMut(&History) -> bool,
) -> bool {
    for offer in group {
        offer.write(history, &offer.name);
    }
    let proven = proves(history);
    if !proven {
        for offer in group {
            offer.write(history, &offer.number);
        }
    }
    proven
}

/// Tries a `group` that does not rebuild as a whole by its halves, so one name that fails
/// costs few replays. Returns how many of its values keep their numbers.
fn by_halves(
    history: &mut History,
    group: &[Offer],
    proves: &mut dyn FnMut(&History) -> bool,
) -> usize {
    if group.len() < 2 {
        return group.len();
    }
    let (first, second) = group.split_at(group.len() / 2);
    let kept = if try_names(history, first, proves) {
        // The first half rebuilds, so the second is what fails: no replay of it as a whole.
        return by_halves(history, second, proves);
    } else {
        by_halves(history, first, proves)
    };
    if try_names(history, second, proves) {
        kept
    } else {
        kept.saturating_add(by_halves(history, second, proves))
    }
}

/// Writes each offered name that rebuilds as its number does. `rebuild` gives the bodies of
/// SolidCraft's replay of a history within a timeout, or `None` when it cannot replay it
/// without an error, and how long that took. The first replay, with the numbers, may take
/// `ceiling`; all that try names share an [`Allowance`], and a name not proven within it
/// keeps its number. Returns how many offered values keep their number.
pub(crate) fn settle(
    history: &mut History,
    ceiling: Duration,
    mut rebuild: impl FnMut(&History, Duration) -> (Option<Vec<Placed>>, Duration),
) -> usize {
    let offers = offers(history);
    if offers.is_empty() {
        return 0;
    }
    let (Some(number), took) = rebuild(history, ceiling) else {
        return offers.len();
    };
    let mut allowance = Allowance::after(took, ceiling);
    let mut proves = |history: &History| {
        let Some(timeout) = allowance.next() else {
            return false;
        };
        let (named, took) = rebuild(history, timeout);
        allowance.time = allowance.time.saturating_sub(took);
        named.is_some_and(|named| same_bodies(&number, &named))
    };
    if try_names(history, &offers, &mut proves) {
        0
    } else {
        by_halves(history, &offers, &mut proves)
    }
}

/// A feature value that can follow a parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Slot {
    FilletRadius,
    ChamferDistance,
    ShellThickness,
    RevolveAngle,
}

fn tag(value: &Value) -> Option<&str> {
    value.get("kind").and_then(Value::as_str)
}

/// The stored dimensions of `slot` in `operation`. A feature can state several: one per edge
/// group, or one per side.
fn dimensions(operation: &Value, slot: Slot) -> Vec<&Value> {
    let Some(value) = operation.get("value") else {
        return Vec::new();
    };
    let expected = match slot {
        Slot::FilletRadius => "fillet",
        Slot::ChamferDistance => "chamfer",
        Slot::ShellThickness => "shell",
        Slot::RevolveAngle => "revolve",
    };
    if tag(operation) != Some(expected) {
        return Vec::new();
    }
    let sets = || {
        value
            .get("sets")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
    };
    match slot {
        Slot::FilletRadius => sets()
            .filter_map(|set| set.pointer("/section/size"))
            .filter(|size| tag(size) == Some("radius"))
            .filter_map(|size| size.get("value"))
            .collect(),
        Slot::ChamferDistance => sets()
            .filter_map(|set| set.get("size"))
            .filter(|size| tag(size) == Some("distance"))
            .filter_map(|size| size.get("value"))
            .collect(),
        Slot::ShellThickness => value
            .get("thickness")
            .and_then(|thickness| match tag(thickness) {
                Some("one_side") => thickness.pointer("/value/value"),
                Some("symmetric") => thickness.get("value"),
                _ => None,
            })
            .into_iter()
            .collect(),
        Slot::RevolveAngle => {
            let Some(span) = value.get("span") else {
                return Vec::new();
            };
            match tag(span) {
                Some("symmetric") => span.get("amount").into_iter().collect(),
                Some("between") => ["start", "end"]
                    .into_iter()
                    .filter_map(|side| span.get(side))
                    .filter(|limit| tag(limit) == Some("amount"))
                    .filter_map(|limit| limit.get("value"))
                    .collect(),
                _ => Vec::new(),
            }
        }
    }
}

/// A stored dimension: its value in design units (mm, radians), and the parameter it binds.
struct Stated<'a> {
    value: f64,
    bound: Option<(&'a Value, &'a str, bool)>,
}

fn stated<'a>(design: &'a Value, dimension: &'a Value) -> Option<Stated<'a>> {
    let payload = dimension.get("value")?;
    let negated = match dimension.get("kind")?.as_str()? {
        "literal" => {
            return Some(Stated {
                value: payload.as_f64()?,
                bound: None,
            })
        }
        "parameter" => false,
        "negated" => true,
        _ => return None,
    };
    let id = payload.as_str()?;
    let mut rows = design
        .get("parameters")?
        .as_array()?
        .iter()
        .filter(|row| row.get("id").and_then(Value::as_str) == Some(id));
    let (row, None) = (rows.next()?, rows.next()) else {
        return None;
    };
    let value = row.pointer("/value/value")?.as_f64()?;
    Some(Stated {
        value: if negated { -value } else { value },
        bound: Some((row, id, negated)),
    })
}

/// Whether the parameter `row` declares the quantity `slot` takes.
fn takes(row: &Value, slot: Slot) -> bool {
    let power = |name: &str| {
        row.pointer("/kind/value")
            .and_then(|quantity| quantity.get(name))
            .and_then(Value::as_i64)
            .unwrap_or(0)
    };
    let (length, angle) = match slot {
        Slot::RevolveAngle => (0, 1),
        _ => (1, 0),
    };
    row.pointer("/kind/kind").and_then(Value::as_str) == Some("quantity")
        && (
            power("length"),
            power("angle"),
            power("mass"),
            power("time"),
        ) == (length, angle, 0, 0)
}

/// The expression for `feature`'s `slot`, whose number is `magnitude` (mm or radians), where
/// the design binds that number to a parameter the history writes: the parameter's written
/// name, inside `abs()` when the parameter is signed, since the feature states its direction
/// separately. `None` keeps the number: a source [`writes_parameter_names`] leaves out, a full
/// turn (a later edit of it would take a side nothing has proven), no binding, a parameter left
/// out or holding another value, or a second dimension of the feature with this number and
/// another source.
pub(super) fn expression(
    ctx: &Context,
    feature: &Value,
    slot: Slot,
    magnitude: f64,
) -> Option<String> {
    let full_turn = slot == Slot::RevolveAngle && TAU - magnitude <= super::revolve::FULL_TURN;
    if full_turn || !follows_parameters(ctx) {
        return None;
    }
    let id = feature.get("id")?.as_str()?;
    let mut records = ctx
        .design
        .get("features")?
        .as_array()?
        .iter()
        .filter(|record| record.get("id").and_then(Value::as_str) == Some(id));
    let (record, None) = (records.next()?, records.next()) else {
        return None;
    };
    let operation = record.pointer("/definition/operation")?;
    let mut found = None;
    for dimension in dimensions(operation, slot) {
        // A dimension that cannot be read could be the one this number came from.
        let stated = stated(ctx.design, dimension)?;
        if (stated.value.abs() - magnitude).abs() > 1e-9 * magnitude.max(1.0) {
            continue;
        }
        let (row, parameter, negated) = stated.bound?;
        if !takes(row, slot) {
            return None;
        }
        // The parameter's own sign, whichever way the dimension reads it.
        let signed = stated.value.is_sign_negative() != negated;
        if found.is_some_and(|other| other != (parameter, negated, signed)) {
            return None;
        }
        found = Some((parameter, negated, signed));
    }
    let (parameter, _, signed) = found?;
    let name = ctx.params.get(parameter)?;
    Some(if signed {
        format!("abs({name})")
    } else {
        name.clone()
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::collections::BTreeMap;
    use std::f64::consts::TAU;
    use std::io::Cursor;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use dutchman_core::Report;
    use serde_json::{json, Value};

    use super::{expression, settle, Slot, NAMES};
    use crate::history::{Context, History};
    use crate::verify::Placed;
    use crate::SolidCraftWriter;

    const SLOTS: [Slot; 4] = [
        Slot::FilletRadius,
        Slot::ChamferDistance,
        Slot::ShellThickness,
        Slot::RevolveAngle,
    ];

    fn bound(id: &str) -> Value {
        json!({"kind": "parameter", "value": id})
    }

    fn literal(value: f64) -> Value {
        json!({"kind": "literal", "value": value})
    }

    fn operation(slot: Slot, dimension: &Value) -> Value {
        match slot {
            Slot::FilletRadius => json!({"kind": "fillet", "value": {"sets": [
                {"kind": "edges", "section": {"size": {"kind": "radius", "value": dimension}}}]}}),
            Slot::ChamferDistance => json!({"kind": "chamfer", "value": {"sets": [
                {"size": {"kind": "distance", "value": dimension}}]}}),
            Slot::ShellThickness => json!({"kind": "shell", "value": {"thickness":
                {"kind": "one_side", "value": {"value": dimension}}}}),
            Slot::RevolveAngle => json!({"kind": "revolve", "value": {"span": {"kind": "between",
                "start": {"kind": "at_origin"},
                "end": {"kind": "amount", "value": dimension}}}}),
        }
    }

    fn parameter(id: &str, slot: Slot, value: f64) -> Value {
        let (length, angle) = match slot {
            Slot::RevolveAngle => (0, 1),
            _ => (1, 0),
        };
        json!({"id": id, "kind": {"kind": "quantity",
                "value": {"length": length, "mass": 0, "angle": angle, "time": 0}},
            "value": {"kind": "number", "value": value}})
    }

    /// The expression of `slot` for a feature whose operation is `operation`, in a history
    /// that wrote the parameters `written` under the names given.
    fn written(
        slot: Slot,
        operation: &Value,
        parameters: Vec<Value>,
        written: &[(&str, &str)],
        magnitude: f64,
    ) -> Option<String> {
        let design = json!({"features": [{"id": "f", "definition": {"operation": operation}}],
            "parameters": parameters});
        let wire = json!({});
        let creo = crate::testing::from_format("creo");
        let mut ctx = Context::new(&wire);
        ctx.source = Some(&creo);
        ctx.design = &design;
        ctx.params = written
            .iter()
            .map(|(id, name)| ((*id).to_owned(), (*name).to_owned()))
            .collect::<BTreeMap<_, _>>();
        expression(&ctx, &json!({"id": "f"}), slot, magnitude)
    }

    #[test]
    fn each_feature_value_is_written_as_its_parameter() {
        for slot in SLOTS {
            let found = written(
                slot,
                &operation(slot, &bound("p")),
                vec![parameter("p", slot, 2.0)],
                &[("p", "d5")],
                2.0,
            );
            assert_eq!(found.as_deref(), Some("d5"), "{slot:?}");
        }
    }

    #[test]
    fn a_renamed_parameter_is_written_by_its_new_name() {
        let slot = Slot::FilletRadius;
        let found = written(
            slot,
            &operation(slot, &bound("p")),
            vec![parameter("p", slot, 2.0)],
            &[("p", "p_mm")],
            2.0,
        );
        assert_eq!(found.as_deref(), Some("p_mm"));
    }

    #[test]
    fn a_signed_parameter_gives_its_magnitude() {
        let slot = Slot::RevolveAngle;
        let found = written(
            slot,
            &operation(slot, &bound("p")),
            vec![parameter("p", slot, -1.0)],
            &[("p", "turn")],
            1.0,
        );
        assert_eq!(found.as_deref(), Some("abs(turn)"));
    }

    #[test]
    fn a_number_stays_a_number() {
        for slot in SLOTS {
            let held = vec![parameter("p", slot, 2.0)];
            let names = [("p", "d5")];
            let stated = operation(slot, &literal(2.0));
            assert_eq!(written(slot, &stated, held.clone(), &names, 2.0), None);
            let follows = operation(slot, &bound("p"));
            // The parameter was left out of the history.
            assert_eq!(written(slot, &follows, held.clone(), &[], 2.0), None);
            // The feature's number is not the parameter's.
            assert_eq!(written(slot, &follows, held, &names, 3.0), None);
        }
    }

    #[test]
    fn a_second_dimension_with_the_same_number_keeps_the_number() {
        let slot = Slot::FilletRadius;
        let mut stated = operation(slot, &bound("p"));
        let other = json!({"kind": "edges",
            "section": {"size": {"kind": "radius", "value": literal(2.0)}}});
        stated["value"]["sets"].as_array_mut().unwrap().push(other);
        let held = vec![parameter("p", slot, 2.0)];
        assert_eq!(written(slot, &stated, held, &[("p", "d5")], 2.0), None);
    }

    #[test]
    fn a_parameter_of_another_quantity_keeps_the_number() {
        let slot = Slot::ShellThickness;
        let held = vec![parameter("p", Slot::RevolveAngle, 2.0)];
        let stated = operation(slot, &bound("p"));
        assert_eq!(written(slot, &stated, held, &[("p", "d5")], 2.0), None);
    }

    #[test]
    fn a_full_turn_keeps_the_number() {
        let slot = Slot::RevolveAngle;
        let held = vec![parameter("p", slot, TAU)];
        let stated = operation(slot, &bound("p"));
        assert_eq!(written(slot, &stated, held, &[("p", "turn")], TAU), None);
    }

    const CEILING: Duration = Duration::from_secs(120);
    const TOOK: Duration = Duration::from_secs(1);

    /// Two fillets whose radii are offered the names `a` and `b`.
    fn offered() -> History {
        History {
            features: [(1, "a"), (2, "b")]
                .map(|(id, name)| json!({"id": id, "radius": "2 mm", NAMES: {"radius": name}}))
                .to_vec(),
            ..History::default()
        }
    }

    /// A replay whose volume is the radii's sum, where `a` is `value` mm and `b` is 2 mm,
    /// and which refuses the history when `a` has no value.
    fn replay(history: &History, value: Option<f64>) -> Option<Vec<Placed>> {
        let mut volume = 0.0;
        for feature in &history.features {
            volume += match feature["radius"].as_str()? {
                "a" => value?,
                _ => 2.0,
            };
        }
        Some(vec![Placed {
            lengths: Some([1.0; 3]),
            center: Some([0.0; 3]),
            size: None,
            volume: Some(volume),
            faces: Some(6),
        }])
    }

    fn radii(history: &History) -> Vec<&str> {
        history
            .features
            .iter()
            .filter_map(|feature| feature["radius"].as_str())
            .collect()
    }

    #[test]
    fn a_name_is_written_where_it_rebuilds_as_its_number_does() {
        let mut history = offered();
        assert_eq!(
            settle(&mut history, CEILING, |h, _| (replay(h, Some(2.0)), TOOK)),
            0
        );
        assert_eq!(radii(&history), ["a", "b"]);
    }

    #[test]
    fn a_refused_or_differing_name_keeps_its_number_alone() {
        for value in [None, Some(3.0)] {
            let mut history = offered();
            assert_eq!(
                settle(&mut history, CEILING, |h, _| (replay(h, value), TOOK)),
                1
            );
            assert_eq!(radii(&history), ["2 mm", "b"]);
        }
    }

    #[test]
    fn a_slightly_different_value_on_a_large_part_keeps_its_number() {
        // A fillet 0.01 mm off changes about 0.2 mm3 of a part of a million.
        let large = |history: &History, value: f64| {
            let mut bodies = replay(history, Some(value))?;
            for body in &mut bodies {
                body.volume = body.volume.map(|radii| 1e6 + 20.0 * (radii - 4.0));
            }
            Some(bodies)
        };
        let mut history = offered();
        assert_eq!(
            settle(&mut history, CEILING, |h, _| (large(h, 2.01), TOOK)),
            1
        );
        assert_eq!(radii(&history), ["2 mm", "b"]);
    }

    /// Stands in for SolidCraft: each fillet adds to the volume by its radius, where `d5` is
    /// 2 mm and `d6` is 3 mm. It refuses a design that still carries the offered names. The
    /// first replay sleeps `first`, later ones `later`.
    #[derive(Debug, Default)]
    struct Host {
        first: Duration,
        later: Duration,
        calls: AtomicUsize,
    }

    impl crate::SolidCraftEvaluator for Host {
        fn evaluate(&self, design: &[u8], _: Duration, _: &str) -> Result<Value, String> {
            let call = self.calls.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(if call == 0 { self.first } else { self.later });
            let mut archive =
                zip::ZipArchive::new(Cursor::new(design)).map_err(|e| e.to_string())?;
            let doc: Value = serde_json::from_reader(
                archive
                    .by_name("document.json")
                    .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            let mut volume = 0.0;
            for fillet in doc["features"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|row| row["type"] == "fillet")
            {
                if fillet.get(NAMES).is_some() {
                    return Err("the design carries the offered names".to_owned());
                }
                volume += match fillet["radius"].as_str() {
                    Some("2 mm" | "d5") => 10.0,
                    _ => 11.0,
                };
            }
            Ok(json!({"bodies": [{"volume_mm3": volume, "faces": 7,
                "bbox": {"min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 1.0]}}], "timeline": []}))
        }

        fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
            Err("no commands expected".to_owned())
        }
    }

    /// Settles one 2 mm fillet for each of `names` through the writer on `host`: the radii
    /// written and the number of notes.
    fn written_on(host: &Arc<Host>, timeout: Duration, names: &[&str]) -> (Vec<String>, usize) {
        let model = crate::testing::from_format("creo");
        let step = crate::step::restate_for_imports(&model, &mut Report::default()).unwrap();
        let writer = SolidCraftWriter::default()
            .evaluator(host.clone())
            .timeout(timeout);
        let mut history = History {
            features: (1_u64..)
                .zip(names)
                .map(|(id, name)| {
                    json!({"id": id, "name": format!("Round{id}"), "type": "fillet",
                        "suppressed": false, "radius": "2 mm", NAMES: {"radius": name}})
                })
                .collect(),
            next_id: 100,
            ..History::default()
        };
        let mut report = Report::default();
        writer.settle_names(&model, &mut history, &step, None, &mut report);
        let written = radii(&history).into_iter().map(str::to_owned).collect();
        (written, report.losses().len())
    }

    #[test]
    fn the_writer_keeps_a_name_only_where_its_replay_matches() {
        for (name, written, notes) in [("d5", "d5", 0), ("d6", "2 mm", 1)] {
            let found = written_on(&Arc::default(), CEILING, &[name]);
            assert_eq!(found, (vec![written.to_owned()], notes), "{name}");
        }
    }

    /// A host whose first replay is slow enough that the later ones fit their allowance.
    fn steady() -> Arc<Host> {
        Arc::new(Host {
            first: Duration::from_millis(100),
            ..Host::default()
        })
    }

    #[test]
    fn names_that_all_match_take_one_replay() {
        let host = steady();
        let (written, notes) = written_on(&host, CEILING, &["d5"; 16]);
        assert_eq!((written, notes), (vec!["d5".to_owned(); 16], 0));
        assert_eq!(host.calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn one_failing_name_among_many_is_found_by_halves() {
        let host = steady();
        let mut names = ["d5"; 16];
        names[5] = "d6";
        let mut expected = vec!["d5".to_owned(); 16];
        expected[5] = "2 mm".to_owned();
        assert_eq!(written_on(&host, CEILING, &names), (expected, 1));
        // The numbers, all names, then six groups.
        assert_eq!(host.calls.load(Ordering::SeqCst), 8);
    }

    #[test]
    fn names_not_proven_within_the_allowance_stay_numbers() {
        // The replay of all names outlasts one replay's timeout, so no half is tried.
        let host = Arc::new(Host {
            later: Duration::from_millis(150),
            ..Host::default()
        });
        let found = written_on(&host, Duration::from_millis(100), &["d5", "d6", "d5"]);
        assert_eq!(found, (vec!["2 mm".to_owned(); 3], 1));
        assert_eq!(host.calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn the_allowance_is_a_multiple_of_the_first_replay_up_to_one_timeout() {
        for (took, allowed) in [(1, 12), (60, 120)] {
            let mut timeouts = Vec::new();
            settle(&mut offered(), CEILING, |h, timeout| {
                timeouts.push(timeout);
                (replay(h, Some(2.0)), Duration::from_secs(took))
            });
            assert_eq!(timeouts, [CEILING, Duration::from_secs(allowed)]);
        }
        // With no clock the replays are counted instead.
        let mut history = History {
            features: (0..64)
                .map(|id| json!({"id": id, "radius": "2 mm", NAMES: {"radius": "a"}}))
                .collect(),
            ..History::default()
        };
        let mut calls = 0;
        let kept = settle(&mut history, CEILING, |h, _| {
            calls += 1;
            (replay(h, Some(3.0)), Duration::ZERO)
        });
        assert_eq!((kept, calls), (64, 13));
    }

    #[test]
    fn nothing_that_is_not_compared_takes_a_name() {
        let mut history = offered();
        assert_eq!(settle(&mut history, CEILING, |_, _| (None, TOOK)), 2);
        assert_eq!(radii(&history), ["2 mm", "2 mm"]);

        history.marker = Some(1);
        assert_eq!(
            settle(&mut history, CEILING, |h, _| (replay(h, Some(2.0)), TOOK)),
            0
        );
        assert_eq!(radii(&history), ["a", "2 mm"]);
    }
}
