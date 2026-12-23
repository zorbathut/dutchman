//! One source sweep over several whole sketches, or a cut from several open chains of one
//! sketch, written as one sweep for each sketch or chain.
use dutchman_core::{Report, Severity};
use serde_json::{json, Value};

use super::{
    describe, extrude, name, next_end, note_earlier_removal, open_region, operation,
    operation_enum, operation_kind, profile, revolve, Context,
};

const MAX_SWEEPS: usize = 256;
const ONE_SIDE: &str = "it states one material side for all its sketches; Dutchman used that side for each open sketch, and the areas of all sketches are taken together";
const EACH_CHAIN: &str = "its profile holds separate open lines or chains: Dutchman cuts each one along its own extension on the stated side, and the cuts are taken together";
const AREAS_ADDED: &str = "its profile is several whole sketches: Dutchman sweeps each one and adds their areas together, also where one sketch lies inside another";

/// `feature` with one sweep for each open chain, when it is a cut whose one sketch holds
/// several. Each chain cuts along its own extensions, so the chains share no region.
pub(super) fn one_sweep_per_chain(feature: &Value, ctx: &Context) -> Option<Value> {
    let source = feature.pointer("/definition/value")?;
    if feature.pointer("/definition/kind").and_then(Value::as_str) != Some("operation")
        || source.pointer("/value/additional_sweeps").is_some()
    {
        return None;
    }
    let mut chains = by_chain(source, ctx).into_iter();
    let mut first = chains.next()?;
    let more: Vec<Value> = chains.collect();
    if more.is_empty() {
        return None;
    }
    first
        .get_mut("value")?
        .as_object_mut()?
        .insert("additional_sweeps".to_owned(), Value::Array(more));
    let mut split = feature.clone();
    *split.pointer_mut("/definition/value")? = first;
    Some(split)
}

/// The recipe of each open chain of an extruded cut; any other recipe stays as it is.
fn by_chain(recipe: &Value, ctx: &Context) -> Vec<Value> {
    let stated = |field: &str| recipe.get("value").and_then(|value| value.get(field));
    let whole = recipe.get("kind").and_then(Value::as_str) == Some("extrude")
        && stated("op").and_then(Value::as_str) == Some("cut")
        && stated("open_side").is_some()
        && stated("open_chain").is_none();
    let chains = whole
        .then(|| sketch_entities(recipe, ctx))
        .flatten()
        .and_then(|entities| open_region::separate_chains(&entities))
        .unwrap_or_default();
    let split: Vec<Value> = chains
        .into_iter()
        .filter_map(|chain| {
            let mut recipe = recipe.clone();
            recipe
                .get_mut("value")?
                .as_object_mut()?
                .insert("open_chain".to_owned(), Value::Array(chain));
            Some(recipe)
        })
        .collect();
    if split.is_empty() {
        vec![recipe.clone()]
    } else {
        split
    }
}

/// Maps the row and each of its `additional_sweeps`. The last sweep is returned and keeps the
/// source name; the others go to `ctx.extra`, which is written before it.
pub(super) fn map(
    feature: &Value,
    ctx: &mut Context,
    report: &mut Report,
    preceding: &[Value],
) -> Result<Value, String> {
    // The end-cap proof compares one profile with the whole final body, so it cannot judge
    // one sketch of several. Without it the replay must confirm the shape.
    let sole = std::mem::replace(&mut ctx.sole_builder, false);
    let built = sweeps(feature, ctx, report, preceding);
    ctx.sole_builder = sole;
    built
}

/// The recipe of every sweep, in source order.
fn recipes(feature: &Value, ctx: &Context) -> Result<Vec<Value>, String> {
    let malformed = "its sweeps of several sketches are malformed";
    let family = operation_kind(feature).ok_or(malformed)?;
    let mut first = operation_enum(feature).clone();
    let more = first
        .get_mut("value")
        .and_then(Value::as_object_mut)
        .and_then(|fields| fields.remove("additional_sweeps"))
        .ok_or(malformed)?;
    let Value::Array(more) = more else {
        return Err(malformed.into());
    };
    if more.is_empty() || more.len() >= MAX_SWEEPS {
        return Err("its number of whole-sketch profiles is not supported yet".into());
    }
    let mut recipes = vec![first];
    recipes.extend(more);
    let mut recipes: Vec<Value> = recipes
        .iter()
        .flat_map(|recipe| by_chain(recipe, ctx))
        .collect();
    if recipes.len() > MAX_SWEEPS {
        return Err("its number of whole-sketch profiles is not supported yet".into());
    }
    for recipe in &recipes {
        if recipe.get("kind").and_then(Value::as_str) != Some(family) {
            return Err(malformed.into());
        }
        // Everything outside each sketch in turn also takes the inside of the others.
        if recipe.get("value").is_some_and(extrude::cuts_outside) {
            return Err("a cut of everything outside several sketches is not supported yet: one cut for each sketch would also remove the inside of the others".into());
        }
    }
    // The stated side belongs to the open profiles; a closed sketch beside one is swept inside
    // its loops. When every sketch is closed the side has no known meaning and stays stated.
    let closed: Vec<bool> = recipes
        .iter()
        .map(|recipe| closed_sketch(recipe, ctx))
        .collect();
    if closed.iter().any(|closed| !closed) {
        for (recipe, _) in recipes.iter_mut().zip(closed).filter(|(_, closed)| *closed) {
            if let Some(fields) = recipe.get_mut("value").and_then(Value::as_object_mut) {
                fields.remove("open_side");
            }
        }
    }
    Ok(recipes)
}

/// Whether the recipe takes a whole sketch that holds closed loops only.
fn closed_sketch(recipe: &Value, ctx: &Context) -> bool {
    sketch_entities(recipe, ctx).is_some_and(|entities| open_region::only_closed(&entities))
}

/// The rows of the whole sketch that the recipe takes; `None` for another profile.
fn sketch_entities(recipe: &Value, ctx: &Context) -> Option<Vec<Value>> {
    let sketch = recipe
        .pointer("/value/profile")
        .map(profile::planar)
        .filter(|profile| profile.get("kind").and_then(Value::as_str) == Some("sketch"))?
        .get("value")?
        .as_str()?;
    Some(
        ctx.arena("sketch_entities")
            .iter()
            .filter(|row| row.get("sketch").and_then(Value::as_str) == Some(sketch))
            .cloned()
            .collect(),
    )
}

fn sweeps(
    feature: &Value,
    ctx: &mut Context,
    report: &mut Report,
    preceding: &[Value],
) -> Result<Value, String> {
    let malformed = "its sweeps of several sketches are malformed";
    if feature.pointer("/definition/kind").and_then(Value::as_str) != Some("operation") {
        return Err("sweeps of several sketches with a later correction of the result are not supported yet".into());
    }
    let family = operation_kind(feature).ok_or(malformed)?;
    let mut recipes = recipes(feature, ctx)?;
    // Written as through all, the cuts give one result in any order.
    let to_next = family == "extrude" && next_end::group_as_through_all(&mut recipes, ctx)?;
    let label = name(feature).unwrap_or("Sweep");
    let chained = recipes
        .iter()
        .any(|recipe| recipe.pointer("/value/open_chain").is_some());
    let part = if chained { "profile" } else { "sketch" };
    let earlier_bodies = ctx.builds;
    let mut prefix = preceding.to_vec();
    // The names of the body that the first sweep makes: `None` when it makes no body.
    let mut made: Option<Option<Value>> = None;
    let mut proven = Proven::default();
    for (index, recipe) in recipes.iter().enumerate() {
        let definition = recipe.get("value").ok_or(malformed)?;
        let mut source = feature.clone();
        *source.pointer_mut("/definition/value").ok_or(malformed)? = recipe.clone();
        let earlier_proofs = ctx.blends.len();
        let earlier_rows = ctx.extra.len();
        let mut sweep = match family {
            "extrude" => extrude::map(&source, definition, ctx, &prefix)?,
            "revolve" => revolve::map(&source, definition, ctx)?,
            _ => return Err(malformed.into()),
        };
        // The other half of a sweep to both sides names its sketch too.
        for half in ctx.extra.iter_mut().skip(earlier_rows) {
            if half.get("type").and_then(Value::as_str) == Some("extrude") {
                if let Some(fields) = half.as_object_mut() {
                    fields.insert(
                        "name".to_owned(),
                        json!(format!("{label} ({part} {}, first side)", index + 1)),
                    );
                }
            }
        }
        // The first sweep makes the body and the others join it. A join with no target can
        // also take a body that an earlier step made, so then the new body must have a name.
        if index == 0 {
            made = (sweep.get("operation").and_then(Value::as_str) == Some("new_body"))
                .then(|| sweep.get("body_names").cloned());
        } else if let Some(names) = made.as_ref().filter(|_| earlier_bodies) {
            let names = names
                .clone()
                .filter(|_| family == "extrude")
                .ok_or("a new body from several sketches beside earlier bodies is not supported yet: its later sweeps cannot name the body they join")?;
            if let Some(fields) = sweep.as_object_mut() {
                fields.insert("targets".to_owned(), names);
            }
        }
        note_earlier_removal(feature, &mut sweep, report);
        let last = index.saturating_add(1) == recipes.len();
        proven.sweep(&mut sweep, ctx, earlier_proofs, last)?;
        if last {
            if let Some(fields) = sweep.as_object_mut().filter(|_| to_next) {
                fields.insert(next_end::NEXT_RESULT.to_owned(), json!(true));
            }
            let sided = recipes
                .iter()
                .any(|recipe| recipe.pointer("/value/open_side").is_some());
            report.push(
                Severity::Info,
                describe(feature),
                match (chained, sided) {
                    (true, _) => EACH_CHAIN,
                    (false, true) => ONE_SIDE,
                    (false, false) => AREAS_ADDED,
                },
            );
            return Ok(sweep);
        }
        if let Some(fields) = sweep.as_object_mut() {
            fields.insert(
                "name".to_owned(),
                json!(format!("{label} ({part} {})", index + 1)),
            );
        }
        prefix.push(sweep.clone());
        // Written at once: a region sketch of a later sweep comes after this sweep.
        ctx.extra.push(sweep);
    }
    Err(malformed.into())
}

/// What the sweeps so far leave for the last one to prove.
#[derive(Default)]
struct Proven {
    /// A sweep cuts a region, which is checked against the body before that sweep.
    region: bool,
    /// An earlier sweep joins a region. Only the result of the whole step can prove it.
    joined: bool,
}

impl Proven {
    /// Places the proofs of `sweep`, those in `ctx.blends` from `earlier` on. Each region is
    /// checked on the input body of its own sweep. The source states a result only after all
    /// sweeps, so the last one carries that check.
    fn sweep(
        &mut self,
        sweep: &mut Value,
        ctx: &mut Context,
        earlier: usize,
        last: bool,
    ) -> Result<(), String> {
        let cut = sweep.get("operation").and_then(Value::as_str) == Some("cut");
        let fields = sweep
            .as_object_mut()
            .ok_or("its sweeps of several sketches are malformed")?;
        let region = fields.contains_key(extrude::OUTSIDE_RESULT);
        if fields.contains_key(extrude::BASE_FACE_RESULT)
            || (fields.contains_key(extrude::SHAPE_RESULT) && !region)
        {
            return Err("a sweep of several sketches from a face is not supported yet: its result is known only after all of them".into());
        }
        self.region |= region && cut;
        if last {
            if !region && (self.region || self.joined) {
                fields.insert(extrude::OUTSIDE_RESULT.to_owned(), json!(true));
                fields.insert(extrude::SHAPE_RESULT.to_owned(), json!(true));
                ctx.blends.push(extrude::result_only());
            }
            // A join has no region proof to fall back on: it always needs the recorded result.
            if self.region {
                fields.insert(extrude::SEVERAL_RESULT.to_owned(), json!(true));
            }
            return Ok(());
        }
        if region && cut {
            // No result is recorded between the sweeps: the region must hold the input body.
            fields.insert(extrude::SHAPE_RESULT.to_owned(), json!(false));
        } else if region {
            self.joined = true;
            fields.remove(extrude::OUTSIDE_RESULT);
            fields.remove(extrude::SHAPE_RESULT);
            fields.remove(extrude::OUTSIDE_TARGETS);
            let own = ctx.blends.split_off(earlier.min(ctx.blends.len()));
            ctx.blends
                .extend(own.into_iter().filter(|pending| !pending.result_only()));
        }
        let proofs = earlier..ctx.blends.len();
        extrude::prove_next_extra(ctx, proofs);
        Ok(())
    }
}

/// Records the names of every sweep in `written`, the features written for `feature`, so that
/// a pattern of the source feature repeats all of them.
pub(super) fn note(feature: &Value, written: &[Value], ctx: &mut Context) {
    let Some(id) = feature.get("id").and_then(Value::as_str) else {
        return;
    };
    let names = written
        .iter()
        .filter(|row| row.get("type").and_then(Value::as_str) != Some("sketch"))
        .filter_map(|row| row.get("name").and_then(Value::as_str).map(str::to_owned))
        .collect();
    ctx.pattern_features.insert(id.to_owned(), names);
    ctx.composite_sweeps.insert(id.to_owned());
}

/// Refuses a feature that names a source feature of several sweeps and is not a pattern. It
/// would reach only the last of the sweeps.
pub(super) fn refuse_dependent(feature: &Value, ctx: &Context) -> Result<(), String> {
    if ctx.composite_sweeps.is_empty() || operation_kind(feature) == Some("pattern") {
        return Ok(());
    }
    if names_one(operation(feature), ctx) {
        return Err("a step that uses a feature made from several sketches is not supported yet; only patterns and mirrors of the whole feature are".into());
    }
    Ok(())
}

fn names_one(value: &Value, ctx: &Context) -> bool {
    match value {
        Value::String(text) => ctx.composite_sweeps.contains(text),
        Value::Array(values) => values.iter().any(|value| names_one(value, ctx)),
        Value::Object(fields) => fields.values().any(|value| names_one(value, ctx)),
        _ => false,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn rectangle(sketch: &str, left: f64) -> Vec<Value> {
        let corners = [
            [left, 0.0],
            [left + 2.0, 0.0],
            [left + 2.0, 2.0],
            [left, 2.0],
        ];
        (0..4)
            .map(|k| {
                let ([u, v], [x, y]) = (corners[k], corners[(k + 1) % 4]);
                json!({"id":format!("{sketch}-{k}"),"sketch":sketch,"construction":false,
                    "geometry":{"kind":"line","start":{"u":u,"v":v},"end":{"u":x,"v":y}}})
            })
            .collect()
    }

    fn model() -> Value {
        let row = |id: &str| {
            json!({"id":id,"profiles":[],"placement":{"kind":"resolved","frame":{
                "origin":{"x":0.0,"y":0.0,"z":0.0},"u_axis":{"x":1.0,"y":0.0,"z":0.0},
                "normal":{"x":0.0,"y":0.0,"z":1.0}}}})
        };
        let mut entities = rectangle("a", 0.0);
        entities.extend(rectangle("b", 5.0));
        json!({"sketches":[row("a"),row("b")],"sketch_entities":entities,"features":[]})
    }

    fn context(model: &Value) -> Context<'_> {
        let mut ctx = Context::testing(model);
        let frame = ([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        for (id, sketch, left) in [(1, "a", 0.0), (2, "b", 5.0)] {
            let (_, mapped) =
                super::super::sketch::synthesized(id, sketch, frame, &rectangle(sketch, left))
                    .unwrap();
            ctx.sketches.insert(sketch.into(), mapped);
        }
        ctx
    }

    fn sweep(ops: [&str; 2]) -> Value {
        let recipe = |sketch: &str, op: &str| {
            json!({"kind":"extrude","value":{
                "profile":{"kind":"planar","value":{"kind":"sketch","value":sketch}},
                "op":op,"solid":true,"start":{"kind":"profile_plane"},
                "direction":{"kind":"profile_normal"},
                "extent":{"kind":"one_sided","side":{"termination":{"kind":"blind","length":4.0}}}}})
        };
        let mut row = recipe("a", ops[0]);
        row["value"]["additional_sweeps"] = json!([recipe("b", ops[1])]);
        json!({"id":"source","name":"Ribs","ordinal":1,
            "definition":{"kind":"operation","value":row}})
    }

    fn map_quietly(step: &Value, ctx: &mut Context) -> Result<Value, String> {
        map(step, ctx, &mut Report::default(), &[])
    }

    #[test]
    fn each_sketch_gets_its_own_sweep_and_the_last_keeps_the_name() {
        let model = model();
        let mut ctx = context(&model);
        ctx.sole_builder = true;
        let last = map_quietly(&sweep(["new_body", "join"]), &mut ctx).unwrap();
        assert!(ctx.sole_builder && ctx.profile_unverified);
        assert_eq!(ctx.extra.len(), 1);
        let first = &ctx.extra[0];
        assert_eq!(first["name"], "Ribs (sketch 1)");
        assert_eq!(first["operation"], "new_body");
        assert_eq!(last["name"], "Ribs");
        assert_eq!(last["operation"], "join");
        assert!(last.get("targets").is_none());
        assert_ne!(first["sketch"], last["sketch"]);
        assert_eq!(first["extent"], last["extent"]);
    }

    /// Two cuts whose sketches both have the ends of `extent`, after a body.
    fn next_step(extent: &Value, op: &str) -> Value {
        let mut step = sweep([op, op]);
        let first = &mut step["definition"]["value"]["value"];
        first["extent"] = extent.clone();
        first["additional_sweeps"][0]["value"]["extent"] = extent.clone();
        step
    }

    #[test]
    fn cuts_to_the_next_face_run_through_all_and_are_proven_after_the_last() {
        let mut model = model();
        // A stored input gives no proof for the step as a whole, so it changes nothing.
        model["feature_input_topologies"] = json!([{"id":"input","input_of":"source"}]);
        let seed = [json!({"type":"extrude","operation":"new_body","name":"Seed"})];
        let next = json!({"termination":{"kind":"through_next"}});
        let both = json!({"kind":"two_sided","first":next,"second":next});
        let one = json!({"kind":"one_sided","side":next});
        for (extent, names) in [
            (
                &both,
                &[
                    "Ribs (sketch 1, first side)",
                    "Ribs (sketch 1)",
                    "Ribs (sketch 2, first side)",
                    "Ribs",
                ][..],
            ),
            (&one, &["Ribs (sketch 1)", "Ribs"]),
        ] {
            let mut ctx = context(&model);
            ctx.builds = true;
            let step = next_step(extent, "cut");
            let last = map(&step, &mut ctx, &mut Report::default(), &seed).unwrap();
            let mut rows = ctx.extra.clone();
            rows.push(last);
            let found: Vec<_> = rows.iter().map(|row| row["name"].clone()).collect();
            assert_eq!(found, names);
            for (at, row) in rows.iter().enumerate() {
                assert_eq!(row["operation"], "cut");
                assert_eq!(row["extent"]["through_all"], true);
                let marked = row.get(next_end::NEXT_RESULT).is_some();
                assert_eq!(marked, at + 1 == rows.len());
            }
        }
        let mut ctx = context(&model);
        ctx.builds = true;
        let why = map(
            &next_step(&both, "join"),
            &mut ctx,
            &mut Report::default(),
            &seed,
        )
        .unwrap_err();
        assert!(why.contains("a join of several sketches"), "{why}");
        ctx.target_version = "0.68.0".parse().unwrap();
        let step = next_step(&both, "cut");
        let why = map(&step, &mut ctx, &mut Report::default(), &seed).unwrap_err();
        assert!(why.contains("requires SolidCraft 0.69"), "{why}");
    }

    #[test]
    fn the_report_says_that_the_areas_are_added() {
        let model = model();
        let mut ctx = context(&model);
        let mut report = Report::default();
        map(&sweep(["cut", "cut"]), &mut ctx, &mut report, &[]).unwrap();
        assert_eq!(report.losses()[0].detail, AREAS_ADDED);
    }

    #[test]
    fn a_new_body_beside_earlier_bodies_needs_a_name() {
        let model = model();
        let mut ctx = context(&model);
        ctx.builds = true;
        let why = map_quietly(&sweep(["new_body", "join"]), &mut ctx).unwrap_err();
        assert!(why.contains("beside earlier bodies"), "{why}");
        // A cut makes no body, so it needs no name.
        let mut ctx = context(&model);
        ctx.builds = true;
        let last = map_quietly(&sweep(["cut", "cut"]), &mut ctx).unwrap();
        assert_eq!(last["operation"], "cut");
        assert_eq!(ctx.extra[0]["operation"], "cut");
    }

    #[test]
    fn only_a_pattern_can_use_the_whole_feature() {
        let model = model();
        let mut ctx = context(&model);
        let written = [
            json!({"type":"sketch","name":"Helper"}),
            json!({"type":"extrude","name":"Ribs (sketch 1)"}),
            json!({"type":"extrude","name":"Ribs"}),
        ];
        note(&json!({"id":"source"}), &written, &mut ctx);
        assert_eq!(ctx.pattern_features["source"], ["Ribs (sketch 1)", "Ribs"]);
        let step = |kind: &str| {
            json!({"definition":{"kind":"operation","value":{"kind":kind,
                "value":{"seeds":[{"kind":"feature","value":"source"}]}}}})
        };
        assert!(refuse_dependent(&step("pattern"), &ctx).is_ok());
        assert!(refuse_dependent(&step("shell"), &ctx)
            .unwrap_err()
            .contains("several sketches"));
    }

    const FRAME: ([f64; 3], [f64; 3], [f64; 3]) = ([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);

    fn segment(sketch: &str, [u, v]: [f64; 2], [x, y]: [f64; 2]) -> Vec<Value> {
        vec![
            json!({"id":format!("{sketch}-0"),"sketch":sketch,"construction":false,
            "geometry":{"kind":"line","start":{"u":u,"v":v},"end":{"u":x,"v":y}}}),
        ]
    }

    /// A 4 mm block around the origin, and the sketches "a" and "b" on the plane through it.
    fn block_model(a: &[Value], b: &[Value]) -> Value {
        let mut model = model();
        model["sketch_entities"] = json!([a, b].concat());
        model["features"] = json!([{"id":"base","ordinal":0,"definition":{"kind":"operation",
            "value":{"kind":"block","value":{"dimensions":[4.0,4.0,4.0],"placement":[
                [1.0,0.0,0.0,-2.0],[0.0,1.0,0.0,-2.0],[0.0,0.0,1.0,-2.0]]}}}}]);
        model
    }

    /// Maps a step that states an open side over the sketches `a` and `b`, which are the
    /// written sketches 1 and 2.
    fn open_step<'a>(
        model: &'a Value,
        a: &[Value],
        b: &[Value],
        op: &str,
    ) -> (Context<'a>, Result<Value, String>, Report) {
        let mut ctx = Context::testing(model);
        for (id, sketch, entities) in [(1, "a", a), (2, "b", b)] {
            let (_, mapped) =
                super::super::sketch::synthesized(id, sketch, FRAME, entities).unwrap();
            ctx.sketches.insert(sketch.into(), mapped);
        }
        ctx.builds = true;
        let mut step = sweep([op, op]);
        let first = &mut step["definition"]["value"]["value"];
        first["open_side"] = json!("left");
        first["additional_sweeps"][0]["value"]["open_side"] = json!("left");
        let mut report = Report::default();
        let last = map(&step, &mut ctx, &mut report, &[]);
        (ctx, last, report)
    }

    fn matches() -> Result<super::super::infer::Fit, String> {
        Ok(super::super::infer::Fit::Matches(
            super::super::infer::Measure {
                against: dutchman_core::InferredAgainst::StoredBodies,
                deviation: None,
            },
        ))
    }

    /// Places the written rows and their proofs as the history mapper does, and proves them
    /// with `result`. Gives the rows that stay.
    fn prove(
        ctx: &mut Context,
        last: Value,
        result: impl FnMut(
            &mut super::super::History,
            u64,
            bool,
            bool,
        ) -> Result<super::super::infer::Fit, String>,
    ) -> Vec<Value> {
        proved(ctx, last, result).unwrap()
    }

    /// [`prove`], or why no history stays at all.
    fn proved(
        ctx: &mut Context,
        last: Value,
        mut result: impl FnMut(
            &mut super::super::History,
            u64,
            bool,
            bool,
        ) -> Result<super::super::infer::Fit, String>,
    ) -> Result<Vec<Value>, String> {
        let mut features = std::mem::take(&mut ctx.extra);
        features.push(last);
        let main = features.len() - 1;
        let mut blends = std::mem::take(&mut ctx.blends);
        for pending in &mut blends {
            pending.feature = pending.extra.unwrap_or(main);
        }
        let mut mapping = super::super::Mapping {
            notes: Default::default(),
            result: Ok(super::super::History {
                features,
                blends,
                ..Default::default()
            }),
            features: Vec::new(),
            references: Default::default(),
            keep_sketches: true,
            withdrawn: Vec::new(),
        };
        super::super::prove_blends(
            &mut mapping,
            |_, _, _| Err("no replay is needed".to_owned()),
            |_, _| super::super::infer::Fit::Unknown,
            |history, id, last, check| {
                result(
                    history,
                    id,
                    last,
                    check == super::super::ResultCheck::Outside,
                )
            },
            |_, _, _| Ok(super::super::infer::Fit::Unknown),
            |_, _| Err(String::new()),
        );
        let rows = mapping.result?.features;
        for row in &rows {
            let fields = row.as_object().unwrap();
            assert!(fields.keys().all(|key| !key.starts_with('_')), "{row}");
        }
        Ok(rows)
    }

    fn extrudes(rows: &[Value]) -> Vec<&Value> {
        rows.iter().filter(|row| row["type"] == "extrude").collect()
    }

    #[test]
    fn two_open_cuts_are_each_proven_on_their_own_region() {
        // The lines cross, so the two cut areas overlap: together they give the union.
        let (a, b) = (
            segment("a", [-1.0, 0.0], [1.0, 0.0]),
            segment("b", [0.0, -1.0], [0.0, 1.0]),
        );
        let model = block_model(&a, &b);
        let (mut ctx, last, report) = open_step(&model, &a, &b, "cut");
        let last = last.unwrap();
        assert!(format!("{report:?}").contains("one material side for all its sketches"));
        let kinds: Vec<_> = ctx.extra.iter().map(|row| row["type"].clone()).collect();
        assert_eq!(kinds, ["sketch", "extrude", "sketch"]);
        let first = ctx.extra[1].clone();
        assert_eq!(first["sketch"], ctx.extra[0]["id"]);
        assert_eq!(last["sketch"], ctx.extra[2]["id"]);
        assert_eq!([&first["operation"], &last["operation"]], ["cut", "cut"]);
        let mut checked = Vec::new();
        let rows = prove(
            &mut ctx,
            last.clone(),
            |history, id, final_state, outside| {
                let row = history.features.iter().find(|row| row["id"] == id).unwrap();
                assert!(row.get(extrude::OUTSIDE_BOUNDS).is_some());
                checked.push((json!(id), final_state, outside));
                matches()
            },
        );
        // Only the last sweep is compared with the result of the source step.
        assert_eq!(
            checked,
            [
                (first["id"].clone(), false, true),
                (last["id"].clone(), true, true)
            ]
        );
        assert_eq!(extrudes(&rows).len(), 2);
    }

    /// Maps one cut whose sketch "a" holds the two lines `lines`, to `extent`.
    fn two_line_cut(
        model: &Value,
        lines: &[Value],
        side: &str,
        extent: &Value,
    ) -> (Vec<Value>, Report) {
        let mut ctx = Context::testing(model);
        let (_, mapped) = super::super::sketch::synthesized(1, "a", FRAME, lines).unwrap();
        ctx.sketches.insert("a".into(), mapped);
        ctx.builds = true;
        let mut step = sweep(["cut", "cut"]);
        let recipe = step["definition"]["value"]["value"]
            .as_object_mut()
            .unwrap();
        recipe.remove("additional_sweeps");
        recipe.insert("open_side".to_owned(), json!(side));
        recipe.insert("extent".to_owned(), extent.clone());
        let split = one_sweep_per_chain(&step, &ctx).unwrap();
        assert!(one_sweep_per_chain(&split, &ctx).is_none());
        let mut report = Report::default();
        let last = map(&split, &mut ctx, &mut report, &[]).unwrap();
        let mut rows = std::mem::take(&mut ctx.extra);
        rows.push(last);
        (rows, report)
    }

    #[test]
    fn each_open_line_of_one_sketch_gets_its_own_cut() {
        // The extensions of the two lines cross inside the block.
        let mut lines = segment("a", [-1.0, -2.0], [-1.0, -1.0]);
        let mut second = segment("a", [0.0, 1.0], [2.0, 1.0]);
        second[0]["id"] = json!("a-1");
        lines.extend(second);
        let model = block_model(&lines, &[]);
        let blind = json!({"termination":{"kind":"blind","length":4.0}});
        let one = json!({"kind":"one_sided","side":blind});
        let two = json!({"kind":"two_sided","first":blind,"second":blind});
        for side in ["left", "right"] {
            let (rows, report) = two_line_cut(&model, &lines, side, &one);
            assert_eq!(report.losses()[0].detail, EACH_CHAIN);
            let cuts = extrudes(&rows);
            let names: Vec<_> = cuts.iter().map(|row| row["name"].clone()).collect();
            assert_eq!(names, ["Ribs (profile 1)", "Ribs"]);
            for (cut, line) in cuts.iter().zip(&lines) {
                assert_eq!(cut["operation"], "cut");
                let bounds = &cut[extrude::OUTSIDE_BOUNDS];
                assert_eq!(bounds["open_side"], side);
                assert_eq!(bounds["entities"], json!([line]));
            }
            assert_ne!(cuts[0]["sketch"], cuts[1]["sketch"]);
        }
        let (rows, _) = two_line_cut(&model, &lines, "left", &two);
        // Two set distances stay in one extrude, so each line still gets one cut.
        let cuts = extrudes(&rows);
        assert_eq!(cuts.len(), 2);
        for cut in cuts {
            assert_eq!(
                [&cut["distance"], &cut["distance2"]],
                ["4 mm", "4 mm"],
                "{cut}"
            );
        }
    }

    #[test]
    fn only_an_open_cut_is_split_by_its_chains() {
        let mut lines = segment("a", [-1.0, 0.0], [1.0, 0.0]);
        let model = block_model(&lines, &[]);
        let ctx = Context::testing(&model);
        let mut step = sweep(["cut", "cut"]);
        let recipe = step["definition"]["value"]["value"]
            .as_object_mut()
            .unwrap();
        recipe.remove("additional_sweeps");
        recipe.insert("open_side".to_owned(), json!("left"));
        assert!(one_sweep_per_chain(&step, &ctx).is_none());
        let mut second = segment("a", [-1.0, 1.0], [1.0, 1.0]);
        second[0]["id"] = json!("a-1");
        lines.extend(second);
        let model = block_model(&lines, &[]);
        let ctx = Context::testing(&model);
        assert!(one_sweep_per_chain(&step, &ctx).is_some());
        let mut join = step.clone();
        join["definition"]["value"]["value"]["op"] = json!("join");
        assert!(one_sweep_per_chain(&join, &ctx).is_none());
    }

    #[test]
    fn a_closed_sketch_beside_an_open_one_is_cut_inside_its_loop() {
        let open = |sketch: &str| segment(sketch, [-1.0, 0.0], [1.0, 0.0]);
        for closed_last in [true, false] {
            let (a, b) = if closed_last {
                (open("a"), rectangle("b", -1.0))
            } else {
                (rectangle("a", -1.0), open("b"))
            };
            let model = block_model(&a, &b);
            let (mut ctx, last, _) = open_step(&model, &a, &b, "cut");
            let last = last.unwrap();
            let first = ctx
                .extra
                .iter()
                .find(|row| row["type"] == "extrude")
                .unwrap()
                .clone();
            let (closed, region) = if closed_last {
                (&last, &first)
            } else {
                (&first, &last)
            };
            assert_eq!(closed["sketch"], if closed_last { 2 } else { 1 });
            assert!(closed.get(extrude::OUTSIDE_BOUNDS).is_none());
            assert!(region.get(extrude::OUTSIDE_BOUNDS).is_some());
            // The last sweep always carries the check of the step.
            assert_eq!(last[extrude::SEVERAL_RESULT], true);
            let mut checked = Vec::new();
            let rows = prove(&mut ctx, last.clone(), |_, id, final_state, outside| {
                checked.push((json!(id), final_state, outside));
                matches()
            });
            let mut expected = vec![(last["id"].clone(), true, true)];
            if closed_last {
                expected.insert(0, (first["id"].clone(), false, true));
            }
            assert_eq!(checked, expected);
            assert_eq!(extrudes(&rows).len(), 2);
        }
    }

    #[test]
    fn a_region_grows_for_its_own_sweep_only() {
        let (a, b) = (
            segment("a", [-1.0, 0.0], [1.0, 0.0]),
            segment("b", [0.0, -1.0], [0.0, 1.0]),
        );
        let model = block_model(&a, &b);
        let (mut ctx, last, _) = open_step(&model, &a, &b, "cut");
        let before = ctx.extra.clone();
        let first = before[1]["id"].as_u64().unwrap();
        let mut bounds = Value::Null;
        let rows = prove(&mut ctx, last.unwrap(), |history, id, _, _| {
            if id == first {
                let at = history
                    .features
                    .iter()
                    .position(|row| row["id"] == id)
                    .unwrap();
                let body = crate::verify::Placed {
                    center: Some([0.0; 3]),
                    lengths: Some([100.0; 3]),
                    size: None,
                    volume: None,
                    faces: None,
                };
                extrude::rebuild_outside(history, at, &[body])?;
                bounds = history.features[at][extrude::OUTSIDE_BOUNDS].clone();
            }
            matches()
        });
        assert!(bounds["high"][0].as_f64().unwrap() > 50.0, "{bounds}");
        assert_ne!(rows[0]["sketch"], before[0]["sketch"]);
        assert_eq!(rows[2]["sketch"], before[2]["sketch"]);
        assert_eq!(extrudes(&rows).len(), 2);
    }

    #[test]
    fn a_wrong_first_region_refuses_the_whole_step() {
        let (a, b) = (
            segment("a", [-1.0, 0.0], [1.0, 0.0]),
            segment("b", [0.0, -1.0], [0.0, 1.0]),
        );
        let model = block_model(&a, &b);
        let (mut ctx, last, _) = open_step(&model, &a, &b, "cut");
        let first = ctx.extra[1]["id"].as_u64().unwrap();
        // The last sweep agrees with the source, and still cannot keep the step.
        // These rows hold no earlier step, so refusing this one leaves no history.
        let reason = proved(&mut ctx, last.unwrap(), |_, id, _, _| {
            if id == first {
                return Err("the region does not hold the body".to_owned());
            }
            matches()
        })
        .unwrap_err();
        assert!(
            reason.contains("the region does not hold the body"),
            "{reason}"
        );
    }

    #[test]
    fn a_cut_outside_several_sketches_is_refused() {
        let model = model();
        let mut ctx = context(&model);
        let mut step = sweep(["cut", "cut"]);
        step["definition"]["value"]["value"]["outside"] = json!(true);
        let why = map_quietly(&step, &mut ctx).unwrap_err();
        assert!(why.contains("inside of the others"), "{why}");
    }

    #[test]
    fn a_stated_side_with_closed_sketches_only_is_not_ignored() {
        let (a, b) = (rectangle("a", -1.0), rectangle("b", -1.0));
        let model = block_model(&a, &b);
        let (_, last, _) = open_step(&model, &a, &b, "cut");
        assert!(last.unwrap_err().contains("closed loop"));
    }

    #[test]
    fn earlier_joined_regions_wait_for_the_result_of_the_step() {
        let model = model();
        let mut ctx = context(&model);
        let mut proven = Proven::default();
        let mut row = json!({"type":"extrude","operation":"join",
            (extrude::OUTSIDE_RESULT):true, (extrude::SHAPE_RESULT):true});
        ctx.blends.push(extrude::result_only());
        proven.sweep(&mut row, &mut ctx, 0, false).unwrap();
        assert_eq!(row, json!({"type":"extrude","operation":"join"}));
        assert!(ctx.blends.is_empty());
        let mut last = json!({"type":"extrude","operation":"join"});
        proven.sweep(&mut last, &mut ctx, 0, true).unwrap();
        // Without a region, only a recorded result can prove it.
        assert_eq!(last[extrude::SHAPE_RESULT], true);
        assert_eq!(last[extrude::OUTSIDE_RESULT], true);
        assert!(last.get(extrude::SEVERAL_RESULT).is_none());
        assert_eq!(ctx.blends.len(), 1);
    }
}
