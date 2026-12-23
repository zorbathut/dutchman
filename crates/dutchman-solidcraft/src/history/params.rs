//! Design parameters, as SolidCraft parameters.

use std::collections::{BTreeMap, BTreeSet};

use crate::source_params::{DesignParameter, ParameterValue, UNIT_MISSING};
use dutchman_core::{Report, Severity};
use serde_json::{json, Value};

mod expression;
use expression::validate;

/// Units SolidCraft's expressions accept.
const UNITS: [&str; 14] = [
    "mm", "cm", "m", "um", "µm", "in", "inch", "ft", "yd", "km", "mil", "nm", "deg", "rad",
];

/// Functions SolidCraft's expressions accept.
const FUNCTIONS: [&str; 23] = [
    "sin", "cos", "tan", "asin", "acos", "atan", "atan2", "sqrt", "abs", "min", "max", "floor",
    "ceil", "round", "exp", "ln", "log", "log10", "sign", "hypot", "pow", "trunc", "mod",
];

/// Constants SolidCraft's expressions accept.
const CONSTANTS: [&str; 2] = ["pi", "PI"];

const MAX_EXPRESSION_BYTES: usize = 65_536;

/// Parameters named in the note on those left out.
const NAMED_UNHELD: usize = 20;

/// The model's parameters as SolidCraft `params`, in source order, and the SolidCraft name of
/// each one written, by CADIR parameter id. A parameter renamed (a name SolidCraft cannot use,
/// or one another parameter already has, as when merged designs each have a `d1`) is renamed in
/// the expressions that depend on it. An expression SolidCraft could not read the same way, or
/// that names a parameter it cannot tell apart from another of that name, is replaced by the
/// parameter's evaluated value.
pub(crate) fn map(
    model: &dutchman_core::Model,
    report: &mut Report,
) -> (Vec<Value>, BTreeMap<String, String>) {
    let parameters = crate::source_params::of(model);
    let unheld = dutchman_core::design_history::unheld_parameters(&model.ir);
    if !unheld.is_empty() {
        let more = if unheld.len() > NAMED_UNHELD {
            ", ..."
        } else {
            ""
        };
        report.push(
            Severity::Dropped,
            "parameters",
            format!(
                "{} left out, because their kind of value was not read or cannot be carried: {}{more}",
                unheld.len(),
                unheld
                    .iter()
                    .take(NAMED_UNHELD)
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        );
    }
    let owners: BTreeMap<&str, &str> = parameters
        .iter()
        .filter_map(|p| Some((p.owner.as_ref()?.as_str(), p.owner_name.as_deref()?)))
        .collect();
    let cells: BTreeMap<&str, String> = parameters
        .iter()
        .filter_map(|p| Some((p.id.as_str(), p.cell.clone()?)))
        .collect();
    let mut ordered: Vec<&DesignParameter> = parameters.iter().collect();
    ordered.sort_by_key(|p| (p.owner.is_some(), p.ordinal));
    // Text and empty spreadsheet cells are layout, not lost design parameters.
    ordered.retain(|p| {
        !cells.contains_key(p.id.as_str())
            || !matches!(
                p.value,
                Some(ParameterValue::String(_)) | Some(ParameterValue::Boolean(_))
            ) && (p
                .expression
                .trim_start()
                .strip_prefix('=')
                .is_some_and(|expr| !expr.trim_start().starts_with(['\'', '"']))
                || p.value.as_ref().and_then(literal).is_some())
    });

    let mut names = BTreeSet::new();
    let mut renamed = Vec::with_capacity(ordered.len());
    for parameter in &ordered {
        let source = cells
            .get(parameter.id.as_str())
            .filter(|address| *address == &parameter.name || parameter.name.trim().is_empty())
            .map(|address| {
                parameter
                    .owner
                    .as_ref()
                    .and_then(|id| owners.get(id.as_str()))
                    .map_or_else(|| address.clone(), |owner| format!("{owner}.{address}"))
            })
            .unwrap_or_else(|| parameter.name.clone());
        let name = usable_name(&source, &names);
        report.saw(&name);
        if name != source || source != parameter.name {
            let (severity, why) = if source != parameter.name {
                (Severity::Info, "spreadsheet cell name includes its sheet")
            } else if usable_name(&source, &BTreeSet::new()) == source {
                (Severity::Info, "another parameter already has that name")
            } else {
                (Severity::Degraded, "SolidCraft cannot use that name")
            };
            report.push(
                severity,
                format!("parameter {}", parameter.name),
                format!("renamed to {name}: {why}"),
            );
        }
        names.insert(name.clone());
        renamed.push(name);
    }
    let bindings = Bindings::new(&ordered, &renamed, &owners, &cells);
    let mut expressions: Vec<Result<String, String>> = ordered
        .iter()
        .map(|parameter| {
            if parameter.properties.contains_key(UNIT_MISSING) {
                return Err("it states neither a unit nor a value".to_owned());
            }
            bindings.bind(parameter)
        })
        .collect();
    let references: Vec<BTreeSet<String>> =
        ordered.iter().map(|p| bindings.references(p)).collect();
    let used: BTreeSet<&str> = references.iter().flatten().map(String::as_str).collect();
    // Inspect feature strings conservatively, including decoded parameter-id bindings.
    // Keeping a possible reference preserves the numeric guard's refusal.
    let feature_data = serde_json::to_value(&model.ir.design.features).ok();
    let mut feature_names = BTreeSet::new();
    if let Some(value) = &feature_data {
        reference_words(value, &mut feature_names);
    }
    let units = settle(&ordered, &renamed, &references, &mut expressions);
    let mut out = Vec::with_capacity(ordered.len());
    let mut written = BTreeMap::new();
    for ((parameter, name), expression) in ordered.iter().zip(&renamed).zip(expressions) {
        let expr = match expression {
            Ok(expression) => expression,
            Err(why) => {
                if let Some(value) = parameter.value.as_ref().and_then(literal) {
                    report.push(
                        Severity::Degraded,
                        format!("parameter {name}"),
                        format!(
                            "expression `{}` kept as its value {value}: {why}",
                            parameter.expression
                        ),
                    );
                    value
                } else {
                    report.push(
                        Severity::Dropped,
                        format!("parameter {name}"),
                        format!(
                            "expression `{}` has no value SolidCraft can hold: {why}",
                            parameter.expression
                        ),
                    );
                    continue;
                }
            }
        };
        if cells.contains_key(parameter.id.as_str()) && !used.contains(parameter.id.as_str()) {
            report.push(
                Severity::Info,
                format!("parameter {name}"),
                "numeric spreadsheet cell kept as an unused parameter",
            );
        }
        let unit =
            display_unit(parameter).unwrap_or_else(|| units.get(name).map_or("", String::as_str));
        let expr = match rounded_display_number(parameter, &expr, unit) {
            Some(value) => {
                report.push(
                    Severity::Info,
                    format!("parameter {name}"),
                    format!(
                        "expression `{}` is a rounded display number, not the value {value}; \
                         kept as its value",
                        parameter.expression.trim()
                    ),
                );
                value
            }
            None => expr,
        };
        let source_expr = Value::String(parameter.expression.clone());
        let outside_range =
            crate::container::validate_numbers(&source_expr, "parameter", "expr").is_err();
        let referenced = ordered.iter().zip(&references).any(|(other, refs)| {
            other.id != parameter.id
                && (refs.contains(parameter.id.as_str())
                    || other.dependencies.iter().any(|id| id == &parameter.id))
        }) || feature_data.is_none()
            || feature_names.contains(parameter.name.as_str())
            || feature_names.contains(name.as_str())
            || feature_names.contains(parameter.id.as_str());
        if outside_range && !referenced {
            report.push(
                Severity::Dropped,
                format!("parameter {name}"),
                "was left out: its value is outside the range SolidCraft stores",
            );
            continue;
        }
        written.insert(parameter.id.as_str().to_owned(), name.clone());
        out.push(json!({"name": name, "expr": expr,
            "unit": unit,
            "model": parameter.owner.is_some() && !cells.contains_key(parameter.id.as_str())
                || inventor_model_parameter(parameter),
        }));
    }
    (out, written)
}

/// Collect whole names rather than substrings (for example, `width2` is not `width`).
fn reference_words(value: &Value, names: &mut BTreeSet<String>) {
    match value {
        Value::String(text) => {
            names.insert(text.clone());
            names.extend(words(text).into_iter().map(|(_, _, word)| word.to_owned()));
        }
        Value::Array(items) => {
            for item in items {
                reference_words(item, names);
            }
        }
        Value::Object(fields) => {
            for item in fields.values() {
                reference_words(item, names);
            }
        }
        _ => {}
    }
}

/// The parameter's value as an expression when its expression is only a bare number that does
/// not give that value in the unit it is written in: a decoder that keeps a dimension's
/// display text (a length shown rounded in the document's inches) leaves a number that
/// SolidCraft would read in `unit`, not the length the design holds.
fn rounded_display_number(parameter: &DesignParameter, expr: &str, unit: &str) -> Option<String> {
    let number: f64 = expr.trim().parse().ok()?;
    let value = parameter.value.as_ref()?;
    let expected = match (value, unit) {
        (ParameterValue::Length(length), "mm") => length.get(),
        (ParameterValue::Length(length), "cm") => length.get() / 10.0,
        (ParameterValue::Length(length), "m") => length.get() / 1000.0,
        (ParameterValue::Length(length), "in") => length.get() / 25.4,
        (ParameterValue::Length(length), "ft") => length.get() / 304.8,
        (ParameterValue::Angle(angle), "deg") => angle.get().to_degrees(),
        (ParameterValue::Angle(angle), "rad") => angle.get(),
        // A bare number in a unitless parameter is its value; a source that caches a
        // different value (an internal variable mid-update) leaves the stale expression.
        (ParameterValue::Real(real), _) => real.get(),
        (ParameterValue::Integer(integer), _) => *integer as f64,
        _ => return None,
    };
    ((number - expected).abs() > 1e-9 * expected.abs().max(1.0)).then(|| literal(value))?
}

/// Inventor names the parameters its features and sketch dimensions create `d0`, `d1`, ...;
/// the parameters a user adds carry the names the user gave them.
fn inventor_model_parameter(parameter: &DesignParameter) -> bool {
    parameter
        .id
        .as_str()
        .starts_with("inventor:design:parameter#")
        && parameter
            .name
            .strip_prefix('d')
            .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

/// A neutral parameter may retain a preferred display unit independently of its
/// canonical evaluated value. Admit only units of the same dimension.
fn display_unit(parameter: &DesignParameter) -> Option<&str> {
    let unit = parameter.properties.get("display_unit")?.as_str();
    match (&parameter.value, unit) {
        (Some(ParameterValue::Length(_)), "mm" | "cm" | "m" | "in" | "ft") => Some(unit),
        // The floor returns angular parameter values in the display unit;
        // newer engines return degrees. A degree display makes both comparable
        // without guessing which numeric convention an evaluator uses.
        (Some(ParameterValue::Angle(_)), "deg" | "rad") => Some("deg"),
        _ => None,
    }
}

/// Axis dimensions in SolidCraft measure magnitudes. Keep a signed source parameter
/// unchanged for its other uses, and drive the magnitude with its negation on the
/// negative branch. The solved points retain which side of the axis they occupy.
///
/// A distance marked `half_of` a source parameter (an Inventor dimension measured to an axis
/// line, whose parameter is twice the distance) is driven the same way, by a parameter that
/// holds half the source. The marker is always removed; a source that is not one of the
/// design's parameters leaves the distance at its measured value.
pub(super) fn unsigned_dimensions(history: &mut super::History, ctx: &super::Context<'_>) {
    let negative: BTreeSet<&str> = ctx
        .arena("parameters")
        .iter()
        .filter(|row| {
            row.pointer("/value/kind").and_then(Value::as_str) == Some("length")
                && row
                    .pointer("/value/value")
                    .and_then(Value::as_f64)
                    .is_some_and(|value| value < 0.0)
        })
        .filter_map(|row| row.get("id").and_then(Value::as_str))
        .filter_map(|id| ctx.params.get(id).map(String::as_str))
        .collect();
    let mut names: BTreeSet<String> = history
        .params
        .iter()
        .filter_map(|row| row.get("name").and_then(Value::as_str))
        .map(str::to_owned)
        .collect();
    let mut magnitudes = BTreeMap::new();
    let mut halves = BTreeMap::new();
    for feature in &mut history.features {
        let Some(constraints) = feature
            .pointer_mut("/sketch/constraints")
            .and_then(Value::as_array_mut)
        else {
            continue;
        };
        for constraint in constraints {
            let half_of = constraint
                .as_object_mut()
                .and_then(|fields| fields.remove("half_of"));
            if let Some(source) = half_of.as_ref().and_then(Value::as_str) {
                if !names.contains(source) {
                    continue;
                }
                let half = halves.entry(source.to_owned()).or_insert_with(|| {
                    let name = usable_name(&format!("{source}_half"), &names);
                    names.insert(name.clone());
                    history.params.push(json!({
                        "name": name,
                        "expr": format!("({source}) / 2"),
                        "unit": "mm",
                        "model": true,
                    }));
                    name
                });
                if let Some(fields) = constraint.as_object_mut() {
                    fields.insert("param".to_owned(), json!(half));
                }
                continue;
            }
            if !matches!(
                constraint.get("type").and_then(Value::as_str),
                Some("distance_x" | "distance_y")
            ) {
                continue;
            }
            let Some(source) = constraint.get("param").and_then(Value::as_str) else {
                continue;
            };
            if !negative.contains(source) {
                continue;
            }
            let magnitude = magnitudes.entry(source.to_owned()).or_insert_with(|| {
                let name = usable_name(&format!("{source}_magnitude"), &names);
                names.insert(name.clone());
                history.params.push(json!({
                    "name": name,
                    "expr": format!("-({source})"),
                    "unit": "mm",
                    "model": true,
                }));
                name
            });
            if let Some(fields) = constraint.as_object_mut() {
                fields.insert("param".to_owned(), json!(magnitude));
            }
        }
    }
}

/// Remove cycles and propagate unavailable formula-only parameters through their users.
fn settle(
    parameters: &[&DesignParameter],
    names: &[String],
    references: &[BTreeSet<String>],
    expressions: &mut [Result<String, String>],
) -> BTreeMap<String, String> {
    let known: BTreeSet<String> = names.iter().cloned().collect();
    let mut units: BTreeMap<String, String> = parameters
        .iter()
        .zip(names)
        .filter(|(p, _)| p.value.as_ref().and_then(literal).is_some())
        .map(|(p, name)| (name.clone(), unit(p.value.as_ref()).to_owned()))
        .collect();
    let positions: BTreeMap<&str, usize> = parameters
        .iter()
        .enumerate()
        .map(|(i, p)| (p.id.as_str(), i))
        .collect();
    let mut waiting = BTreeMap::new();
    let mut users: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, ((p, refs), expr)) in parameters
        .iter()
        .zip(references)
        .zip(expressions.iter())
        .enumerate()
    {
        let refs = if expr.is_ok() {
            refs.clone()
        } else {
            BTreeSet::new()
        };
        waiting.insert(p.id.as_str(), refs.len());
        for id in refs {
            if let Some((source, _)) = positions.get_key_value(id.as_str()) {
                users.entry(source).or_default().push(i);
            }
        }
    }
    let mut ready: Vec<&str> = waiting
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(id, _)| *id)
        .collect();
    while let Some(id) = ready.pop() {
        if let Some(i) = positions.get(id) {
            if let (Some(p), Some(name), Some(expr), Some(refs)) = (
                parameters.get(*i),
                names.get(*i),
                expressions.get_mut(*i),
                references.get(*i),
            ) {
                if p.value.is_none() && expr.is_ok() {
                    let missing = refs.iter().find_map(|id| {
                        positions.get(id.as_str()).and_then(|i| {
                            names
                                .get(*i)
                                .filter(|name| !units.contains_key(*name))
                                .zip(parameters.get(*i))
                        })
                    });
                    let inferred = if let Some((_, missing)) = missing {
                        Err(format!(
                            "reference to parameter {} not converted",
                            missing.name
                        ))
                    } else {
                        expr.as_ref()
                            .map_err(Clone::clone)
                            .and_then(|expr| expression::infer_unit(expr, &known, &units))
                    };
                    match inferred {
                        Ok(unit) => {
                            units.insert(name.clone(), unit);
                        }
                        Err(why) => {
                            *expr = Err(why);
                        }
                    }
                }
            }
        }
        for i in users.get(id).into_iter().flatten() {
            if let Some(p) = parameters.get(*i) {
                if let Some(count) = waiting.get_mut(p.id.as_str()) {
                    *count = count.saturating_sub(1);
                    if *count == 0 {
                        ready.push(p.id.as_str());
                    }
                }
            }
        }
    }
    for (p, expr) in parameters.iter().zip(expressions.iter_mut()) {
        if waiting.get(p.id.as_str()).is_some_and(|count| *count > 0) {
            *expr = Err("cyclic parameter dependency is not supported yet".to_owned());
        }
    }
    let mut unavailable: Vec<usize> = parameters
        .iter()
        .zip(expressions.iter())
        .enumerate()
        .filter(|(_, (p, expr))| expr.is_err() && p.value.as_ref().and_then(literal).is_none())
        .map(|(i, _)| i)
        .collect();
    while let Some(i) = unavailable.pop() {
        let Some(p) = parameters.get(i) else { continue };
        for user in users.get(p.id.as_str()).into_iter().flatten() {
            let Some(expr) = expressions.get_mut(*user).filter(|expr| expr.is_ok()) else {
                continue;
            };
            *expr = Err(format!("reference to parameter {} not converted", p.name));
            if parameters
                .get(*user)
                .is_some_and(|p| p.value.as_ref().and_then(literal).is_none())
            {
                unavailable.push(*user);
            }
        }
    }
    units
}

struct Bindings<'a> {
    parameters: BTreeMap<&'a str, (&'a DesignParameter, &'a str)>,
    aliases: BTreeMap<(Option<&'a str>, String), BTreeSet<&'a str>>,
    names: BTreeSet<String>,
    objects: BTreeSet<String>,
}

impl<'a> Bindings<'a> {
    fn new(
        parameters: &[&'a DesignParameter],
        names: &'a [String],
        owners: &BTreeMap<&str, &str>,
        cells: &BTreeMap<&str, String>,
    ) -> Self {
        let mut out = Self {
            parameters: BTreeMap::new(),
            aliases: BTreeMap::new(),
            names: names.iter().cloned().collect(),
            objects: owners.values().map(|name| (*name).to_owned()).collect(),
        };
        for (p, name) in parameters.iter().zip(names) {
            out.parameters.insert(p.id.as_str(), (p, name));
            let owner = p.owner.as_ref().map(|id| id.as_str());
            let mut aliases = BTreeSet::from([p.name.clone()]);
            for key in ["source_name", "reference_name"] {
                if let Some(source) = p.properties.get(key) {
                    aliases.insert(source.clone());
                }
            }
            if let Some(address) = cells.get(p.id.as_str()) {
                aliases.insert(address.clone());
            }
            for alias in aliases {
                let local = alias.trim_start_matches('.');
                out.aliases
                    .entry((owner, local.to_owned()))
                    .or_default()
                    .insert(p.id.as_str());
                out.aliases
                    .entry((None, alias.clone()))
                    .or_default()
                    .insert(p.id.as_str());
                if let Some(object) = owner.and_then(|id| owners.get(id)) {
                    out.aliases
                        .entry((None, format!("{object}.{local}")))
                        .or_default()
                        .insert(p.id.as_str());
                }
                if let Some(label) = p.properties.get("owner_label") {
                    out.objects.insert(format!("<<{label}>>"));
                    out.aliases
                        .entry((None, format!("<<{label}>>.{local}")))
                        .or_default()
                        .insert(p.id.as_str());
                }
            }
        }
        out
    }

    fn resolve(&self, p: &DesignParameter, word: &str) -> Result<(&'a str, &'a str), String> {
        let owner = p.owner.as_ref().map(|id| id.as_str());
        let local = self
            .aliases
            .get(&(owner, word.trim_start_matches('.').to_owned()));
        let global = self.aliases.get(&(None, word.to_owned()));
        let candidates = local.or(global);
        let Some(candidates) = candidates else {
            let separator = if word.starts_with("<<") {
                word.find(">>.").map(|i| i + 2)
            } else {
                word.find('.')
            };
            return Err(
                if let Some(object) = separator.and_then(|i| word.get(..i)) {
                    if object.is_empty() || self.objects.contains(object) {
                        format!("reference to property {word} has no converted numeric parameter")
                    } else {
                        format!("reference to object {object} not converted: property {word} has no parameter")
                    }
                } else {
                    format!("reference to parameter {word} not converted")
                },
            );
        };
        // An explicit decoded dependency identifies the source even when a local
        // property has the same name. Scope is the fallback when no id disambiguates it.
        let mut matching = p
            .dependencies
            .iter()
            .map(|id| id.as_str())
            .filter(|id| candidates.contains(id) || global.is_some_and(|all| all.contains(id)));
        let first = matching.next();
        // A Creo parameter that was left out is still named by those that depend on it; a
        // parameter of the same name elsewhere is not it.
        let left_out = p.dependencies.iter().any(|id| {
            id.as_str().starts_with("creo:") && !self.parameters.contains_key(id.as_str())
        });
        let id = if matching.next().is_some() {
            None
        } else if first.is_some() {
            first
        } else if left_out {
            return Err(format!("reference to parameter {word} not converted"));
        } else if candidates.len() == 1 {
            candidates.first().copied()
        } else {
            None
        };
        let Some(id) = id else {
            return Err(format!("more than one parameter is named {word}"));
        };
        let (id, (_, name)) = self
            .parameters
            .get_key_value(id)
            .ok_or_else(|| format!("reference to parameter {word} not converted"))?;
        Ok((id, name))
    }

    fn references(&self, p: &DesignParameter) -> BTreeSet<String> {
        words(&p.expression)
            .into_iter()
            .filter(|(start, stop, word)| {
                quoted_at(&p.expression, *start)
                    || !p
                        .expression
                        .get(*stop..)
                        .is_some_and(|rest| rest.trim_start().starts_with('('))
                        && (!reserved(word)
                            || p.dependencies.iter().any(|id| {
                                self.parameters
                                    .get(id.as_str())
                                    .is_some_and(|(dependency, _)| dependency.name == *word)
                            }))
            })
            .filter_map(|(_, _, word)| self.resolve(p, word).ok().map(|(id, _)| id.to_owned()))
            .collect()
    }

    fn bind(&self, p: &DesignParameter) -> Result<String, String> {
        let degrees = p
            .expression
            .replace(" \u{b0}", " deg")
            .replace('\u{b0}', " deg");
        let expression = degrees.trim().strip_prefix('=').unwrap_or(degrees.trim());
        if expression.len() > MAX_EXPRESSION_BYTES {
            return Err("expression exceeds 65536 bytes".to_owned());
        }
        let append = |out: &mut String, text: &str| -> Result<(), String> {
            if text.len() > MAX_EXPRESSION_BYTES.saturating_sub(out.len()) {
                return Err("rewritten expression exceeds 65536 bytes".to_owned());
            }
            out.push_str(text);
            Ok(())
        };
        let mut out = String::with_capacity(expression.len());
        let mut end = 0;
        for (start, stop, word) in words(expression) {
            append(&mut out, expression.get(end..start).unwrap_or_default())?;
            if quoted_at(expression, start) {
                // A quoted name is always a reference, whatever the text inside says.
                let name = self.resolve(p, word).map_err(|e| {
                    let shown = expression.get(start..stop).unwrap_or(word);
                    e.replace(word, shown)
                })?;
                append(&mut out, name.1)?;
                end = stop;
                continue;
            }
            let call = expression
                .get(stop..)
                .is_some_and(|rest| rest.trim_start().starts_with('('));
            if call {
                if !FUNCTIONS.contains(&word) {
                    return Err(format!("unsupported function {word}"));
                }
                append(&mut out, word)?;
            } else if matches!(word, "ul" | "grad")
                && follows_number(expression, start)
                && !names_dependency(self, p, word)
            {
                if word == "grad" {
                    return Err("unit grad (gradians) has no SolidCraft unit".to_owned());
                }
                out.truncate(out.trim_end().len());
            } else if reserved(word)
                && (!names_dependency(self, p, word)
                    // `1 mm` stays a unit where a parameter is also named `mm`.
                    || UNITS.contains(&word) && follows_number(expression, start))
            {
                append(&mut out, word)?;
            } else {
                append(&mut out, self.resolve(p, word)?.1)?;
            }
            end = stop;
        }
        append(&mut out, expression.get(end..).unwrap_or_default())?;
        if out.contains('?') || out.contains(':') {
            return Err("conditional expressions are not supported yet".to_owned());
        }
        validate(&out, &self.names)?;
        Ok(out)
    }
}

/// Whether a unit word at `start` follows a number or a closing parenthesis, as in `2 ul`.
fn follows_number(expression: &str, start: usize) -> bool {
    expression
        .get(..start)
        .map(str::trim_end)
        .and_then(|before| before.chars().next_back())
        .is_some_and(|c| c.is_ascii_digit() || c == '.' || c == ')')
}

/// Whether `word` is the name of a parameter `p` depends on.
fn names_dependency(bindings: &Bindings<'_>, p: &DesignParameter, word: &str) -> bool {
    p.dependencies.iter().any(|id| {
        bindings
            .parameters
            .get(id.as_str())
            .is_some_and(|(dependency, _)| dependency.name == word)
    })
}

/// Whether the word at `start` is a quoted reference.
fn quoted_at(expression: &str, start: usize) -> bool {
    expression
        .get(start..)
        .is_some_and(|rest| rest.starts_with(['"', '\u{201c}']))
}

/// Whole identifiers, including qualified properties and label references. Numeric
/// exponents are consumed with their number, so `1e-3` never names a parameter `e`.
fn words(expression: &str) -> Vec<(usize, usize, &str)> {
    let mut out = Vec::new();
    let mut chars = expression.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        if c.is_ascii_digit() || c == '.' && chars.peek().is_some_and(|(_, c)| c.is_ascii_digit()) {
            while chars
                .peek()
                .is_some_and(|(_, c)| c.is_ascii_digit() || *c == '.')
            {
                chars.next();
            }
            if chars.peek().is_some_and(|(_, c)| *c == 'e' || *c == 'E') {
                chars.next();
                if chars.peek().is_some_and(|(_, c)| *c == '-' || *c == '+') {
                    chars.next();
                }
                while chars.peek().is_some_and(|(_, c)| c.is_ascii_digit()) {
                    chars.next();
                }
            }
            continue;
        }
        if c == '"' || c == '\u{201c}' {
            // A quoted reference, as SolidWorks equations write them: `"Port1 C"`, `"D1@Sketch1"`.
            let close = |q: char| if c == '"' { q == '"' } else { q == '\u{201d}' };
            let mut stop = None;
            for (i, q) in chars.by_ref() {
                if close(q) {
                    stop = Some(i + q.len_utf8());
                    break;
                }
            }
            if let Some(stop) = stop {
                let inner_start = start + c.len_utf8();
                let inner_stop = stop
                    - expression[..stop]
                        .chars()
                        .next_back()
                        .map_or(1, char::len_utf8);
                if let Some(word) = expression.get(inner_start..inner_stop) {
                    if !word.trim().is_empty() {
                        out.push((start, stop, word));
                    }
                }
            }
            continue;
        }
        if !(c.is_alphabetic()
            || c == '_'
            || c == '.'
            || c == '<' && chars.peek().is_some_and(|(_, c)| *c == '<'))
        {
            continue;
        }
        if c == '<' {
            chars.next();
            while let Some((_, c)) = chars.next() {
                if c == '>' && chars.peek().is_some_and(|(_, c)| *c == '>') {
                    chars.next();
                    break;
                }
            }
        }
        while chars
            .peek()
            .is_some_and(|(_, c)| c.is_alphanumeric() || *c == '_' || *c == '.')
        {
            chars.next();
        }
        let stop = chars.peek().map_or(expression.len(), |(i, _)| *i);
        if let Some(word) = expression.get(start..stop) {
            out.push((start, stop, word));
        }
    }
    out
}

/// `expression` with each parameter name in `renamed` replaced by its new name; numbers, units,
/// functions and everything else are kept as written.
pub(crate) fn rename_in(expression: &str, renamed: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(expression.len());
    let mut word = String::new();
    let mut in_number = false;
    let flush = |word: &mut String, out: &mut String| {
        if !word.is_empty() {
            out.push_str(
                renamed
                    .get(word.as_str())
                    .map_or(word.as_str(), String::as_str),
            );
            word.clear();
        }
    };
    for c in expression.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            if word.is_empty() && (c.is_ascii_digit() || in_number) {
                // A number, or a unit or exponent written against it (`10mm`, `1e-3`).
                in_number = true;
                out.push(c);
                continue;
            }
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            in_number = c == '.' && in_number;
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// The parameters of `params` (as [`map`] writes them) named in `used`, with every parameter
/// their expressions name in turn, in their order in `params`.
pub(crate) fn needed(params: Vec<Value>, mut used: BTreeSet<String>) -> Vec<Value> {
    let name = |param: &Value| param.get("name").and_then(Value::as_str).map(str::to_owned);
    let mut open: Vec<String> = used.iter().cloned().collect();
    while let Some(next) = open.pop() {
        let Some(expr) = params
            .iter()
            .find(|param| name(param).as_deref() == Some(next.as_str()))
            .and_then(|param| param.get("expr"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        let words = expr
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|word| word.chars().next().is_some_and(|c| !c.is_ascii_digit()));
        for word in words {
            if used.insert(word.to_owned()) {
                open.push(word.to_owned());
            }
        }
    }
    params
        .into_iter()
        .filter(|param| name(param).is_some_and(|name| used.contains(&name)))
        .collect()
}

/// SolidCraft's unit for a parameter holding `value`.
fn unit(value: Option<&ParameterValue>) -> &'static str {
    match value {
        Some(ParameterValue::Length(_)) => "mm",
        Some(ParameterValue::Angle(_)) => "deg",
        _ => "",
    }
}

/// The value as a SolidCraft expression: lengths in millimeters, angles in degrees.
/// The value of each parameter `map` writes, by its written name, as a quantity (`"40 mm"`,
/// `"90 deg"`, a plain number): for a writer whose target cannot evaluate the expressions.
pub(crate) fn values(model: &dutchman_core::Model) -> BTreeMap<String, String> {
    let (_, written) = map(model, &mut Report::default());
    crate::source_params::of(model)
        .iter()
        .filter_map(|parameter| {
            let name = written.get(parameter.id.as_str())?;
            Some((name.clone(), parameter.value.as_ref().and_then(literal)?))
        })
        .collect()
}

fn literal(value: &ParameterValue) -> Option<String> {
    match value {
        ParameterValue::Length(length) => {
            Some(format!("{} mm", super::helpers::clean(length.get())))
        }
        ParameterValue::Angle(angle) => Some(format!(
            "{} deg",
            super::helpers::clean(angle.get().to_degrees())
        )),
        ParameterValue::Real(real) => Some(super::helpers::clean(real.get())),
        ParameterValue::Integer(integer) => Some(integer.to_string()),
        ParameterValue::Boolean(_) | ParameterValue::String(_) => None,
    }
}

/// `name` if SolidCraft can use it as a parameter name and it is not taken, else a usable
/// variant of it.
pub(super) fn usable_name(name: &str, taken: &BTreeSet<String>) -> String {
    let mut base: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if base.is_empty() || base.starts_with(|c: char| c.is_ascii_digit()) || reserved(&base) {
        base = format!("p_{base}");
    }
    let mut candidate = base.clone();
    let mut n = 2u32;
    while taken.contains(&candidate) {
        candidate = format!("{base}_{n}");
        n = n.saturating_add(1);
    }
    candidate
}

/// A word SolidCraft's expressions already give a meaning.
fn reserved(word: &str) -> bool {
    UNITS.contains(&word) || FUNCTIONS.contains(&word) || CONSTANTS.contains(&word)
}

/// Whether SolidCraft reads `expression` as the source meant it: numbers, the arithmetic
/// operators, parentheses, and words that are units, functions, constants or `names`.
#[cfg(test)]
fn readable(expression: &str, names: &BTreeSet<String>) -> bool {
    validate(expression, names).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn reads_plain_and_parametric_expressions() {
        let known = names(&["width", "d1"]);
        for ok in [
            "10 mm",
            "width / 2",
            "2 * d1 + 5 mm",
            "sqrt(width^2 + 1)",
            "30 deg",
            "1.5e-3 m",
            "pi * 2",
            "min(1, 2, 3)",
            "0.0 °",
            "30°",
            "d1 * 2 °",
            "d1 °",
            "(width + 5)°",
        ] {
            assert!(readable(ok, &known), "{ok}");
        }
    }

    #[test]
    fn refuses_what_solidcraft_would_misread() {
        let known = names(&["width"]);
        for bad in [
            "",
            "height / 2",
            "width / (2",
            "width)",
            "if(width > 2; 1; 2)",
            "sqrt",
            "10 mm # note",
            "1.2.3 mm",
            "1e- mm",
            "width +",
            "sqrt(1, 2)",
            "pow(2)",
            "1 mm 2 mm",
            "°",
            "30 ° 2",
        ] {
            assert!(!readable(bad, &known), "{bad}");
        }
    }

    #[test]
    fn renaming_touches_parameter_names_only() {
        let renamed: BTreeMap<String, String> = [
            ("d1".to_owned(), "Block_d1".to_owned()),
            ("w".to_owned(), "Block_w".to_owned()),
        ]
        .into_iter()
        .collect();
        assert_eq!(
            rename_in("2 * d1 + w / 2", &renamed),
            "2 * Block_d1 + Block_w / 2"
        );
        assert_eq!(
            rename_in("sqrt(d1^2) + 10mm + 1e-3 m", &renamed),
            "sqrt(Block_d1^2) + 10mm + 1e-3 m"
        );
        assert_eq!(rename_in("d10 + xd1", &renamed), "d10 + xd1");
    }

    #[test]
    fn names_are_made_usable_and_unique() {
        let taken = names(&["width"]);
        assert_eq!(usable_name("d1", &taken), "d1");
        assert_eq!(usable_name("width", &taken), "width_2");
        assert_eq!(usable_name("2nd", &taken), "p_2nd");
        assert_eq!(usable_name("mm", &taken), "p_mm");
        assert_eq!(usable_name("hole Ø", &taken), "hole__");
    }
}

#[cfg(test)]
mod map_tests {
    use serde_json::json;

    use super::*;
    use crate::testing::{cube, design_parameter, designed, with, Amount};

    fn parameter(key: u32, name: &str, expression: &str, value: Value, owned: bool) -> Value {
        let mut row = json!({"id": format!("f3d:model:parameter#{key}"), "ordinal": key, "name": name, "expression": expression, "value": value, "dependencies": [], "properties": {}});
        if row["value"].is_null() {
            row.as_object_mut().unwrap().remove("value");
        }
        if owned {
            row["owner"] = json!("f3d:model:feature#1");
        }
        row
    }

    /// A Creo user parameter, or a dimension that a relation states over one.
    fn creo_parameter(key: u32, name: &str, amount: Amount, text: &str, over: &[u32]) -> Value {
        let mut row = design_parameter(key, Some(name), "", amount, None);
        row["id"] = json!(format!("creo:relsym:parameter#{key}"));
        let refs: Vec<Value> = over
            .iter()
            .map(|key| {
                json!({"target": {"kind": "parameter",
                    "value": format!("creo:relsym:parameter#{key}")}})
            })
            .collect();
        row["definition"] = json!({"kind": "expression", "value": {"kind": "neutral",
            "value": {"text": text, "refs": refs, "measures": []}}});
        if !over.is_empty() {
            row.as_object_mut().unwrap().remove("unit");
        }
        row
    }

    fn expressions(params: &[Value]) -> Vec<(&str, &str, &str)> {
        params
            .iter()
            .map(|p| {
                let field = |key: &str| p[key].as_str().unwrap();
                (field("name"), field("expr"), field("unit"))
            })
            .collect()
    }

    #[test]
    fn creo_relations_stay_formulas_over_their_user_parameters() {
        let rows = vec![
            creo_parameter(1, "plate_w", Amount::Real(40.0), "40", &[]),
            creo_parameter(2, "d1", Amount::Length(40.0), "$0 * 1[mm]", &[1]),
            creo_parameter(3, "d2", Amount::Length(20.0), "$0 / 2 * 1[mm]", &[1]),
            // Names that are units to SolidCraft, beside a literal of that unit.
            creo_parameter(4, "mm", Amount::Real(3.0), "3", &[]),
            creo_parameter(5, "d3", Amount::Length(3.0), "$0 * 1[mm]", &[4]),
        ];
        let model = designed(cube(), vec![], rows, vec![]);
        let (params, _) = map(&model, &mut Report::default());
        assert_eq!(
            expressions(&params),
            [
                ("plate_w", "40", ""),
                ("d1", "plate_w * 1 mm", "mm"),
                ("d2", "plate_w / 2 * 1 mm", "mm"),
                ("p_mm", "3", ""),
                ("d3", "p_mm * 1 mm", "mm"),
            ]
        );
    }

    #[test]
    fn a_creo_dimension_of_no_read_kind_does_not_take_the_formulas_with_it() {
        let mut unread = design_parameter(3, Some("d7"), "", Amount::None, None);
        unread["id"] = json!("creo:featdefs:parameter#917:7");
        unread.as_object_mut().unwrap().remove("kind");
        unread.as_object_mut().unwrap().remove("unit");
        let rows = vec![
            creo_parameter(1, "plate_w", Amount::Real(40.0), "40", &[]),
            creo_parameter(2, "d1", Amount::Length(40.0), "$0 * 1[mm]", &[1]),
            unread,
        ];
        let model = designed(cube(), vec![], rows, vec![]);
        let mut report = Report::default();
        let (params, _) = map(&model, &mut report);
        assert_eq!(
            expressions(&params),
            [("plate_w", "40", ""), ("d1", "plate_w * 1 mm", "mm")]
        );
        assert!(report.losses().iter().any(|loss| {
            loss.subject == "parameters"
                && loss.detail.starts_with("1 left out")
                && loss.detail.ends_with(": d7")
        }));
    }

    #[test]
    fn angular_display_units_are_degrees_on_every_engine() {
        let model = with(
            cube(),
            json!([]),
            json!([parameter(
                1,
                "slope",
                "90 deg",
                json!({"kind":"angle","value":std::f64::consts::FRAC_PI_2}),
                false,
            )]),
        );
        let (params, _) = map(&model, &mut Report::default());
        assert_eq!(params[0]["unit"], "deg");
        assert_eq!(params[0]["expr"], "90 deg");
    }

    #[test]
    fn a_demoted_angle_is_written_in_degrees() {
        let base = design_parameter(1, Some("base"), "3 mm", Amount::Length(3.0), None);
        let mut turn = design_parameter(2, Some("turn"), "", Amount::Angle(90.0), None);
        turn["definition"] = json!({"kind": "expression", "value": {"kind": "neutral",
            "value": {"text": "1[mm] + 1[deg]", "refs": [], "measures": []}}});
        let cube_with_history = dutchman_core::Model {
            ir: cadmpeg_ir::examples::unit_cube().unwrap().into(),
            ..cube()
        };
        let mut model = designed(cube_with_history, vec![], vec![base, turn], vec![]);
        // No step makes the cube, and a complete model says so.
        let bodies: Vec<_> = model
            .ir
            .geometry
            .bodies
            .iter()
            .map(|body| body.id.clone())
            .collect();
        for scope in &mut model.ir.design.scopes {
            scope.unproduced.extend(bodies.iter().cloned());
        }
        let mut checks = Report::default();
        dutchman_core::check_design(&mut model.ir, &mut checks).unwrap();
        assert!(checks.losses().iter().any(|loss| {
            loss.code.as_deref() == Some("history/parameter-expression-kept-as-value")
                && loss.subject == "parameter turn"
        }));
        let mut report = Report::default();
        let (params, _) = map(&model, &mut report);
        assert_eq!(
            params.iter().find(|param| param["name"] == "turn"),
            Some(&json!({"name": "turn", "expr": "90 deg", "unit": "deg", "model": false}))
        );
        assert!(report.losses().is_empty(), "{:?}", report.losses());
    }

    #[test]
    fn unused_unbounded_parameter_is_reported_and_design_saves() {
        for expr in ["1.7976931348623157e308", "9.999999999999999e308"] {
            let model = with(
                cube(),
                json!([]),
                json!([parameter(
                    1,
                    "unbounded",
                    expr,
                    json!({"kind": "real", "value": 1.7976931348623157e308}),
                    false
                )]),
            );
            let mut report = Report::default();
            let (params, names) = map(&model, &mut report);
            assert!(params.is_empty());
            assert!(names.is_empty());
            assert!(report
                .losses()
                .iter()
                .any(|loss| loss.subject == "parameter unbounded"
                    && loss.detail
                        == "was left out: its value is outside the range SolidCraft stores"));
            let doc = crate::document::parameters_design(&model, &params);
            assert!(crate::container::Container::empty().finish(&doc).is_ok());
        }
    }

    #[test]
    fn referenced_unbounded_parameter_still_refuses_to_save() {
        for feature_reference in [false, true] {
            let mut parameters = vec![parameter(
                1,
                "unbounded",
                "1.7976931348623157e308",
                json!({"kind": "real", "value": 1.7976931348623157e308}),
                false,
            )];
            let features = if feature_reference {
                let feature = crate::testing::feature(
                    1,
                    0,
                    "Plane",
                    json!({"kind": "datum_principal_plane", "value": {"plane": "top"}}),
                );
                json!([feature])
            } else {
                parameters.push(parameter(
                    2,
                    "half",
                    "unbounded / 2",
                    json!({"kind": "real", "value": 1.0}),
                    false,
                ));
                json!([])
            };
            let mut model = with(cube(), features, json!(parameters));
            if feature_reference {
                // State the reference in the design layer: `with` intentionally drops
                // legacy source properties when constructing its native feature.
                let mut wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
                wire["design"]["features"][0]["definition"]["operation"]["value"]
                    ["native_options"] = json!({"test:reference": {"kind": "integer", "value": {"kind": "parameter", "value": "f3d:model:parameter#1"}}});
                *model.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
            }
            let (params, _) = map(&model, &mut Report::default());
            assert!(params.iter().any(|p| p["name"] == "unbounded"));
            let doc = crate::document::parameters_design(&model, &params);
            let error = crate::container::Container::empty()
                .finish(&doc)
                .unwrap_err();
            assert!(error.to_string().contains("numeric-range guard"));
        }
    }

    #[test]
    fn extreme_decoded_parameter_cannot_be_saved() {
        let model = with(
            cube(),
            json!([]),
            json!([parameter(
                1,
                "width",
                "",
                json!({"kind": "length", "value": 1e170}),
                false
            )]),
        );
        let (params, _) = map(&model, &mut Report::default());
        assert!(!params.is_empty());
        let doc = crate::document::parameters_design(&model, &params);
        assert!(crate::container::Container::empty().finish(&doc).is_err());
    }

    #[test]
    fn parameters_keep_readable_expressions_and_fall_back_to_values() {
        let features = json!([crate::testing::feature(
            1,
            0,
            "XY",
            json!({"kind": "datum_principal_plane", "value": {"plane": "top"}})
        )]);
        let parameters = json!([
            parameter(
                1,
                "width",
                "40 mm",
                json!({"kind": "length", "value": 40.0}),
                false
            ),
            parameter(
                2,
                "d1",
                "width / 2",
                json!({"kind": "length", "value": 20.0}),
                true
            ),
            parameter(
                3,
                "d2",
                "iff(width > 1; 2; 3)",
                json!({"kind": "length", "value": 2.0}),
                true
            ),
            parameter(
                4,
                "a1",
                "tilt",
                json!({"kind": "angle", "value": std::f64::consts::FRAC_PI_2}),
                true
            ),
        ]);
        let model = with(cube(), features, parameters);
        let mut report = Report::default();
        let (params, names) = map(&model, &mut report);
        assert_eq!(
            names.get("f3d:model:parameter#2").map(String::as_str),
            Some("d1")
        );
        assert_eq!(
            params,
            [
                json!({"name": "width", "expr": "40 mm", "unit": "mm", "model": false}),
                json!({"name": "d1", "expr": "width / 2", "unit": "mm", "model": true}),
                json!({"name": "d2", "expr": "2 mm", "unit": "mm", "model": true}),
                json!({"name": "a1", "expr": "90 deg", "unit": "deg", "model": true}),
            ]
        );
        assert_eq!(report.losses().len(), 2, "{:?}", report.losses());
    }

    #[test]
    fn a_length_with_neither_unit_nor_value_is_left_out_with_its_reason() {
        let row = |key: u32, name: &str, text: &str, value: Option<f64>| {
            let mut row = design_parameter(
                key,
                Some(name),
                text,
                Amount::Length(value.unwrap_or(1.0)),
                None,
            );
            if value.is_none() {
                row.as_object_mut().unwrap().remove("value");
            }
            row
        };
        let model = designed(
            cube(),
            vec![],
            vec![
                row(1, "gap", "2", None),
                row(2, "slot", "2", Some(50.8)),
                row(3, "rim", "2 in", None),
            ],
            vec![],
        );
        let mut report = Report::default();
        let (params, _) = map(&model, &mut report);
        let written: Vec<(&str, &str)> = params
            .iter()
            .map(|p| (p["name"].as_str().unwrap(), p["expr"].as_str().unwrap()))
            .collect();
        assert_eq!(written, [("slot", "50.8 mm"), ("rim", "2 in")]);
        assert!(
            report
                .losses()
                .iter()
                .any(|loss| { loss.detail.contains("neither a unit nor a value") }),
            "{:?}",
            report.losses()
        );
    }

    #[test]
    fn a_rounded_display_number_gives_way_to_the_value() {
        let parameters = json!([
            parameter(
                1,
                "d1",
                "0.25",
                json!({"kind": "length", "value": 6.35}),
                true
            ),
            parameter(
                2,
                "d2",
                "6.35",
                json!({"kind": "length", "value": 6.35}),
                true
            ),
            parameter(
                3,
                "a1",
                "30",
                json!({"kind": "angle", "value": 45f64.to_radians()}),
                true
            ),
        ]);
        let model = with(cube(), json!([]), parameters);
        let mut report = Report::default();
        let (params, _) = map(&model, &mut report);
        assert_eq!(params[0]["expr"], json!("6.35 mm"));
        assert_eq!(params[1]["expr"], json!("6.35"));
        assert_eq!(params[2]["expr"], json!("45 deg"));
        assert_eq!(report.losses().len(), 2, "{:?}", report.losses());
    }

    #[test]
    fn degree_signs_keep_their_expressions_as_deg() {
        let angle = |deg: f64| json!({"kind": "angle", "value": deg.to_radians()});
        let parameters = json!([
            parameter(1, "d1", "15", json!({"kind": "real", "value": 15.0}), false),
            parameter(2, "a0", "0.0 °", angle(0.0), false),
            parameter(3, "a30", "30°", angle(30.0), false),
            depending(parameter(4, "a2", "d1 * 2 °", angle(30.0), false), &[1]),
        ]);
        let model = with(cube(), json!([]), parameters);
        let mut report = Report::default();
        let (params, _) = map(&model, &mut report);
        assert_eq!(
            params,
            [
                json!({"name": "d1", "expr": "15", "unit": "", "model": false}),
                json!({"name": "a0", "expr": "0.0 deg", "unit": "deg", "model": false}),
                json!({"name": "a30", "expr": "30 deg", "unit": "deg", "model": false}),
                json!({"name": "a2", "expr": "d1 * 2 deg", "unit": "deg", "model": false}),
            ]
        );
        assert!(report.losses().is_empty(), "{:?}", report.losses());
    }

    fn inventor(mut row: Value) -> Value {
        let key = row["ordinal"].as_u64().unwrap();
        row["id"] = json!(format!("inventor:design:parameter#{key}"));
        row["dependencies"] = json!(row["dependencies"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_str().unwrap().replace("f3d:model", "inventor:design"))
            .collect::<Vec<_>>());
        row
    }

    #[test]
    fn inventor_expressions_keep_their_graph_with_user_and_model_parameters() {
        let length = |v: f64| json!({"kind": "length", "value": v});
        let parameters = json!([
            inventor(parameter(1, "Width", "40 mm", length(40.0), false)),
            inventor(depending(
                parameter(2, "Height", "(Width) / (2 ul)", length(20.0), false),
                &[1]
            )),
            inventor(depending(
                parameter(3, "d0", "((Width) / (2 ul)) + (5 mm)", length(25.0), false),
                &[1]
            )),
            inventor(depending(
                parameter(4, "d1", "(Height) * (1.5 ul)", length(30.0), false),
                &[2]
            )),
            inventor(depending(
                parameter(5, "d2", "-(d1)", length(-30.0), false),
                &[4]
            )),
            inventor(depending(
                parameter(6, "d3", "(10 grad) + (d1)", length(30.0), false),
                &[4]
            )),
        ]);
        let model = with(cube(), json!([]), parameters);
        let mut report = Report::default();
        let (params, _) = map(&model, &mut report);
        let expr = |name: &str| {
            params
                .iter()
                .find(|p| p["name"] == name)
                .map(|p| (p["expr"].as_str().unwrap().to_owned(), p["model"].clone()))
        };
        assert_eq!(expr("Width"), Some(("40 mm".to_owned(), json!(false))));
        assert_eq!(
            expr("Height"),
            Some(("(Width) / (2)".to_owned(), json!(false)))
        );
        assert_eq!(
            expr("d0"),
            Some(("((Width) / (2)) + (5 mm)".to_owned(), json!(true)))
        );
        assert_eq!(
            expr("d1"),
            Some(("(Height) * (1.5)".to_owned(), json!(true)))
        );
        assert_eq!(expr("d2"), Some(("-(d1)".to_owned(), json!(true))));
        assert_eq!(expr("d3"), Some(("30 mm".to_owned(), json!(true))));
        let losses = report.losses();
        assert_eq!(losses.len(), 1, "{losses:?}");
        assert!(losses[0].detail.contains("gradians"), "{losses:?}");
    }

    fn depending(row: Value, on: &[u32]) -> Value {
        let mut row = row;
        row["dependencies"] = json!(on
            .iter()
            .map(|key| format!("f3d:model:parameter#{key}"))
            .collect::<Vec<_>>());
        row
    }

    #[test]
    fn merged_designs_sharing_names_keep_their_own_references() {
        let length = |v: f64| json!({"kind": "length", "value": v});
        // Two designs merged into one, each with its own d1 and a d2 that depends on it.
        let parameters = json!([
            parameter(1, "d1", "10 mm", length(10.0), false),
            depending(parameter(2, "d2", "d1 * 2", length(20.0), false), &[1]),
            parameter(3, "d1", "7 mm", length(7.0), false),
            depending(parameter(4, "d2", "d1 * 2", length(14.0), false), &[3]),
            // Naming a shared name without saying which is ambiguous.
            parameter(5, "d9", "d1 + 1 mm", length(11.0), false),
        ]);
        let model = with(cube(), json!([]), parameters);
        let mut report = Report::default();
        let (params, names) = map(&model, &mut report);
        let expr = |name: &str| {
            params
                .iter()
                .find(|p| p["name"] == name)
                .and_then(|p| p["expr"].as_str())
                .map(str::to_owned)
        };
        assert_eq!(expr("d2").as_deref(), Some("d1 * 2"));
        assert_eq!(expr("d2_2").as_deref(), Some("d1_2 * 2"));
        assert_eq!(expr("d9").as_deref(), Some("11 mm"));
        assert_eq!(
            names.get("f3d:model:parameter#3").map(String::as_str),
            Some("d1_2")
        );
        let clash = report
            .losses()
            .iter()
            .find(|loss| loss.subject == "parameter d1")
            .unwrap();
        assert_eq!(clash.severity, Severity::Info);
        assert_eq!(
            clash.detail,
            "renamed to d1_2: another parameter already has that name"
        );
        let shared = report
            .losses()
            .iter()
            .find(|loss| loss.subject == "parameter d9")
            .unwrap();
        assert_eq!(
            shared.detail,
            "expression `d1 + 1 mm` kept as its value 11 mm: more than one parameter is named d1"
        );
    }

    #[test]
    fn a_degree_sign_reads_as_deg() {
        let angle = |v: f64| json!({"kind": "angle", "value": v});
        let parameters = json!([
            parameter(1, "d98", "0.0 \u{b0}", angle(0.0), false),
            parameter(2, "d99", "118.0 \u{b0}", angle(118.0), false),
            parameter(3, "d100", "118\u{b0}", angle(118.0), false),
            depending(
                parameter(4, "d101", "d99 / 2 + 5\u{b0}", angle(64.0), false),
                &[2]
            ),
        ]);
        let model = with(cube(), json!([]), parameters);
        let mut report = Report::default();
        let (params, _) = map(&model, &mut report);
        let expr = |name: &str| {
            params
                .iter()
                .find(|p| p["name"] == name)
                .and_then(|p| p["expr"].as_str())
                .map(str::to_owned)
        };
        assert_eq!(expr("d98").as_deref(), Some("0.0 deg"));
        assert_eq!(expr("d99").as_deref(), Some("118.0 deg"));
        assert_eq!(expr("d100").as_deref(), Some("118 deg"));
        assert_eq!(expr("d101").as_deref(), Some("d99 / 2 + 5 deg"));
        assert!(report.losses().is_empty());
    }

    #[test]
    fn other_unknown_tokens_still_refuse() {
        assert_eq!(
            validate("5 #", &std::collections::BTreeSet::new()).unwrap_err(),
            "unsupported expression token #"
        );
    }

    #[test]
    fn a_name_solidcraft_cannot_use_is_renamed_where_it_is_used() {
        let length = |v: f64| json!({"kind": "length", "value": v});
        let parameters = json!([
            parameter(1, "pi", "5 mm", length(5.0), false),
            depending(parameter(2, "w", "pi * 3", length(15.0), false), &[1]),
        ]);
        let model = with(cube(), json!([]), parameters);
        let mut report = Report::default();
        let (params, _) = map(&model, &mut report);
        assert_eq!(params[0]["name"], "p_pi");
        assert_eq!(params[1]["expr"], "p_pi * 3");
        let renamed = &report.losses()[0];
        assert_eq!(renamed.severity, Severity::Degraded);
        assert_eq!(
            renamed.detail,
            "renamed to p_pi: SolidCraft cannot use that name"
        );
    }

    /// The cube with a design whose first feature is a spreadsheet: every parameter owned by
    /// it is a cell, in the order given, from `A1`, and a second feature, `Pad`, follows.
    fn sheets(parameters: Vec<Value>) -> dutchman_core::Model {
        use crate::testing::{
            design_feature, design_sheet, designed, native_operation, sheet_operation,
        };
        let owned = json!({"kind": "feature", "value": "test:design:feature#1"});
        let cells: Vec<(String, u32)> = parameters
            .iter()
            .filter(|p| p["owner"] == owned)
            .enumerate()
            .map(|(i, p)| {
                let key = p["id"].as_str().unwrap().rsplit('#').next().unwrap();
                (format!("A{}", i + 1), key.parse().unwrap())
            })
            .collect();
        let cells: Vec<(&str, u32)> = cells.iter().map(|(a, k)| (a.as_str(), *k)).collect();
        designed(
            cube(),
            vec![
                design_feature(1, "Sheet", sheet_operation(1)),
                design_feature(2, "Pad", native_operation()),
            ],
            parameters,
            vec![design_sheet(1, &cells)],
        )
    }

    fn cell(key: u32, name: &str, expression: &str, amount: Amount) -> Value {
        design_parameter(key, Some(name), expression, amount, Some(1))
    }

    #[test]
    fn qualified_sheet_references_keep_aliases_and_formula_only_cells_live() {
        let depth = design_parameter(
            4,
            Some("Length"),
            "Sheet.width / 2 + Sheet.A2",
            Amount::Length(20.0),
            Some(2),
        );
        let model = sheets(vec![
            cell(1, "width", "=20 mm", Amount::Length(20.0)),
            cell(2, "A2", "=width / 2", Amount::None),
            cell(3, "label", "'Width", Amount::Text("Width".into())),
            depth,
        ]);
        let mut report = Report::default();
        let (params, names) = map(&model, &mut report);
        assert_eq!(
            params
                .iter()
                .map(|p| (&p["name"], &p["expr"]))
                .collect::<Vec<_>>(),
            vec![
                (&json!("width"), &json!("20 mm")),
                (&json!("Sheet_A2"), &json!("width / 2")),
                (&json!("Length"), &json!("width / 2 + Sheet_A2"))
            ]
        );
        assert_eq!(params[0]["model"], false);
        assert_eq!(params[1]["unit"], "mm");
        assert!(report.names().contains("Sheet_A2"));
        assert!(!names.contains_key("test:design:parameter#3"));
        assert!(
            report
                .losses()
                .iter()
                .all(|loss| loss.severity == Severity::Info),
            "{:?}",
            report.losses()
        );
    }

    #[test]
    fn a_cell_with_no_alias_is_named_by_its_address_and_its_sheet() {
        let unnamed = design_parameter(1, None, "=20 mm", Amount::Length(20.0), Some(1));
        let model = sheets(vec![unnamed]);
        let mut report = Report::default();
        let (params, _) = map(&model, &mut report);
        assert_eq!(params.len(), 1, "{:?}", report.losses());
        assert_eq!(params[0]["name"], "Sheet_A1");
        assert_eq!(params[0]["expr"], "20 mm");
        assert!(report.losses().iter().any(|loss| loss
            .detail
            .contains("renamed to Sheet_A1: spreadsheet cell name includes its sheet")));
    }

    #[test]
    fn qualified_properties_do_not_bind_to_an_unrelated_global_name() {
        let model = sheets(vec![
            cell(1, "width", "=10 mm", Amount::Length(10.0)),
            cell(2, "result", "Other.width / 2", Amount::Length(10.0)),
        ]);
        let mut report = Report::default();
        let (params, _) = map(&model, &mut report);
        assert_eq!(params[1]["expr"], "10 mm");
        assert!(report.losses().iter().any(|loss| loss
            .detail
            .contains("reference to object Other not converted")));
    }

    #[test]
    fn unavailable_formula_only_dependencies_are_not_written_as_dangling_references() {
        let model = sheets(vec![
            cell(1, "a", "=cbrt(8)", Amount::None),
            cell(2, "b", "=a * 2", Amount::None),
            cell(3, "c", "=b * 2", Amount::Real(8.0)),
        ]);
        let mut report = Report::default();
        let (params, names) = map(&model, &mut report);
        assert_eq!(params.len(), 1);
        assert_eq!(params[0]["expr"], "8");
        assert_eq!(names.len(), 1);
        assert_eq!(
            report
                .losses()
                .iter()
                .filter(|l| l.severity == Severity::Dropped)
                .count(),
            2
        );
        assert!(report
            .losses()
            .iter()
            .any(|l| l.detail.ends_with("reference to parameter b not converted")));
    }

    #[test]
    fn text_and_empty_cells_are_silent() {
        let model = sheets(vec![
            cell(1, "caption", "'Width", Amount::Text("Width".into())),
            cell(2, "other", "Height", Amount::None),
            cell(3, "text_formula", "='caption'", Amount::None),
            cell(4, "empty", "", Amount::None),
        ]);
        let mut report = Report::default();
        let (params, names) = map(&model, &mut report);
        assert!(params.is_empty());
        assert!(names.is_empty());
        assert!(report.losses().is_empty());
    }

    #[test]
    fn feature_property_references_keep_their_owner_identity() {
        let depth = design_parameter(
            2,
            Some("Length"),
            "Sheet.width / 2",
            Amount::Length(10.0),
            Some(2),
        );
        let model = sheets(vec![
            cell(1, "width", "=20 mm", Amount::Length(10.0)),
            depth,
            cell(3, "result", "Pad.Length * 2", Amount::Length(10.0)),
        ]);
        let mut report = Report::default();
        let (params, _) = map(&model, &mut report);
        let expr = |name: &str| {
            params
                .iter()
                .find(|p| p["name"] == name)
                .map(|p| p["expr"].clone())
        };
        assert_eq!(expr("Length"), Some(json!("width / 2")));
        assert_eq!(expr("result"), Some(json!("Length * 2")));
        assert!(report.losses().iter().all(|l| l.severity == Severity::Info));
    }

    #[test]
    fn function_and_conditional_losses_name_the_gap() {
        let model = with(
            cube(),
            json!([]),
            json!([
                parameter(
                    1,
                    "w",
                    "cbrt(8)",
                    json!({"kind": "real", "value": 2.0}),
                    false
                ),
                parameter(
                    2,
                    "h",
                    "1 > 0 ? 3 : 4",
                    json!({"kind": "real", "value": 3.0}),
                    false
                ),
                parameter(
                    3,
                    "r",
                    "sqrt(4) + abs(-1) + min(2, 3) + max(2, 3) + sin(30) + pi",
                    Value::Null,
                    false
                ),
            ]),
        );
        let mut report = Report::default();
        let (params, _) = map(&model, &mut report);
        assert_eq!(params[0]["expr"], "2");
        assert_eq!(params[1]["expr"], "3");
        assert_eq!(
            params[2]["expr"],
            "sqrt(4) + abs(-1) + min(2, 3) + max(2, 3) + sin(30) + pi"
        );
        assert!(report.losses()[0]
            .detail
            .ends_with("unsupported function cbrt"));
        assert!(report.losses()[1]
            .detail
            .ends_with("conditional expressions are not supported yet"));
    }

    #[test]
    fn cyclic_formulas_use_values_without_leaving_a_live_cycle() {
        let value = json!({"kind": "real", "value": 1.0});
        let model = with(
            cube(),
            json!([]),
            json!([
                parameter(1, "a", "b + 1", value.clone(), false),
                parameter(2, "b", "a - 1", value, false),
            ]),
        );
        let mut report = Report::default();
        let (params, _) = map(&model, &mut report);
        assert!(params.iter().all(|p| p["expr"] == "1"));
        assert!(report
            .losses()
            .iter()
            .all(|l| l.detail.contains("cyclic parameter dependency")));
    }

    #[test]
    fn explicit_dependencies_take_precedence_over_a_shadowing_local_name() {
        let value = json!({"kind": "length", "value": 10.0});
        let model = with(
            cube(),
            json!([crate::testing::feature(
                1,
                0,
                "Feature",
                json!({"kind": "datum_principal_plane", "value": {"plane": "top"}})
            )]),
            json!([
                parameter(1, "width", "10 mm", value.clone(), false),
                depending(parameter(2, "width", "width * 2", value, true), &[1]),
            ]),
        );
        let mut report = Report::default();
        let (params, _) = map(&model, &mut report);
        assert_eq!(params[1]["name"], "width_2");
        assert_eq!(params[1]["expr"], "width * 2");
        assert!(report.losses().iter().all(|l| l.severity == Severity::Info));
    }

    #[test]
    fn signed_dimensions_share_a_magnitude_without_renaming_source_parameters() {
        let wire =
            json!({"parameters": [{"id": "negative", "value": {"kind": "length", "value": -3.0}}]});
        let mut ctx = super::super::Context::testing(&wire);
        ctx.params
            .insert("negative".to_owned(), "offset".to_owned());
        let mut history = super::super::History {
            params: vec![
                json!({"name": "offset", "expr": "-width", "unit": "mm", "model": true}),
                json!({"name": "width", "expr": "3 mm", "unit": "mm", "model": false}),
                json!({"name": "offset_magnitude", "expr": "7 mm", "unit": "mm", "model": false}),
            ],
            features: vec![json!({"sketch": {"constraints": [
                {"type": "distance_x", "p": 1, "q": 0, "value": 3.0, "param": "offset"},
                {"type": "distance_y", "p": 2, "q": 0, "value": 3.0, "param": "offset", "driven": true},
                {"type": "length", "l": 0, "value": 3.0, "param": "offset"},
                {"type": "distance_x", "p": 0, "q": 3, "value": 3.0, "param": "width"}
            ]}})],
            ..Default::default()
        };
        unsigned_dimensions(&mut history, &ctx);
        assert_eq!(history.params.len(), 4);
        assert_eq!(history.params[0]["expr"], "-width");
        assert_eq!(history.params[3]["name"], "offset_magnitude_2");
        assert_eq!(history.params[3]["expr"], "-(offset)");
        let constraints = &history.features[0]["sketch"]["constraints"];
        assert_eq!(constraints[0]["param"], "offset_magnitude_2");
        assert_eq!(constraints[1]["param"], "offset_magnitude_2");
        assert_eq!(constraints[1]["driven"], true);
        assert_eq!(constraints[0]["p"], 1);
        assert_eq!(constraints[0]["q"], 0);
        assert_eq!(constraints[2]["param"], "offset");
        assert_eq!(constraints[3]["param"], "width");
        let kept = needed(
            history.params,
            BTreeSet::from(["offset_magnitude_2".to_owned()]),
        );
        assert_eq!(kept.len(), 3);
        assert_eq!(kept[0]["name"], "offset");
        assert_eq!(kept[1]["name"], "width");
    }

    #[test]
    fn axis_distances_share_a_half_parameter_and_drop_the_marker() {
        let wire = json!({"parameters": []});
        let ctx = super::super::Context::testing(&wire);
        let mut history = super::super::History {
            params: vec![
                json!({"name": "diameter", "expr": "2 * radius", "unit": "mm", "model": true}),
                json!({"name": "radius", "expr": "10 mm", "unit": "mm", "model": false}),
                json!({"name": "diameter_half", "expr": "7 mm", "unit": "mm", "model": false}),
            ],
            features: vec![json!({"sketch": {"constraints": [
                {"type": "point_line_distance", "p": 1, "l": 0, "value": 10.0, "half_of": "diameter"},
                {"type": "point_line_distance", "p": 2, "l": 0, "value": 10.0, "half_of": "diameter", "driven": true},
                {"type": "point_line_distance", "p": 3, "l": 0, "value": 4.0, "half_of": "missing"},
                {"type": "length", "l": 0, "value": 20.0, "param": "diameter"}
            ]}})],
            ..Default::default()
        };
        unsigned_dimensions(&mut history, &ctx);
        assert_eq!(history.params.len(), 4);
        assert_eq!(history.params[3]["name"], "diameter_half_2");
        assert_eq!(history.params[3]["expr"], "(diameter) / 2");
        assert_eq!(history.params[3]["unit"], "mm");
        let constraints = &history.features[0]["sketch"]["constraints"];
        assert_eq!(constraints[0]["param"], "diameter_half_2");
        assert_eq!(constraints[1]["param"], "diameter_half_2");
        assert_eq!(constraints[1]["driven"], true);
        // A source the design doesn't have leaves the measured value, with no marker.
        assert!(constraints[2].get("param").is_none());
        assert_eq!(constraints[3]["param"], "diameter");
        for constraint in constraints.as_array().unwrap() {
            assert!(constraint.get("half_of").is_none(), "{constraint}");
        }
        // Running it again changes nothing.
        let before = history.features.clone();
        unsigned_dimensions(&mut history, &ctx);
        assert_eq!(history.features, before);
        assert_eq!(history.params.len(), 4);
        let kept = needed(
            history.params,
            BTreeSet::from(["diameter_half_2".to_owned()]),
        );
        let names: Vec<&str> = kept.iter().filter_map(|p| p["name"].as_str()).collect();
        assert_eq!(names, ["diameter", "radius", "diameter_half_2"]);
    }

    fn quoted_run(rows: Vec<Value>) -> (Vec<Value>, Report) {
        let model = with(cube(), json!([]), Value::Array(rows));
        let mut report = Report::default();
        let (params, _) = map(&model, &mut report);
        (params, report)
    }

    fn real(v: f64) -> Value {
        json!({"kind": "real", "value": v})
    }

    #[test]
    fn quoted_names_are_references() {
        let (params, report) = quoted_run(vec![
            parameter(1, "Port1 C", "3", real(3.0), false),
            parameter(2, "Lg (E)", "4", real(4.0), false),
            parameter(3, "sin angle", "5", real(5.0), false),
            parameter(4, "A", "6", real(6.0), false),
            parameter(5, "r1", "\"Port1 C\"", real(3.0), false),
            parameter(6, "r2", "\"Port1 C\" * 2", real(6.0), false),
            parameter(7, "r3", "\"Lg (E)\" + 1", real(5.0), false),
            parameter(8, "r4", "\"sin angle\" + 1", real(6.0), false),
            parameter(9, "r5", "\"A\" + 15\u{b0}", real(6.0), false),
            parameter(
                10,
                "r6",
                "\u{201c}Port1 C\u{201d} * 2 + \"Lg (E)\"",
                real(10.0),
                false,
            ),
            parameter(11, "r7", "Port1 + 1", real(1.0), false),
        ]);
        // Only the bare `Port1` (r7) is refused; the renames are reported as renames.
        let refused: Vec<_> = report
            .losses()
            .iter()
            .filter(|l| l.detail.contains("not converted"))
            .collect();
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert!(refused[0]
            .detail
            .ends_with("reference to parameter Port1 not converted"));
        let by = |n: &str| params.iter().find(|p| p["name"] == n).unwrap()["expr"].clone();
        assert_eq!(by("r1"), "Port1_C");
        assert_eq!(by("r2"), "Port1_C * 2");
        let lg = params[1]["name"].as_str().unwrap().to_owned();
        assert_eq!(by("r3"), format!("{lg} + 1"));
        assert_eq!(by("r4"), "sin_angle + 1");
        assert_eq!(by("r5"), "A + 15 deg");
        assert_eq!(by("r6"), format!("Port1_C * 2 + {lg}"));
    }

    #[test]
    fn unknown_quoted_name_is_reported_with_its_quotes() {
        let (params, report) =
            quoted_run(vec![parameter(1, "r", "\"No Such\" * 2", real(8.0), false)]);
        assert_eq!(params[0]["expr"], "8");
        assert!(report.losses()[0]
            .detail
            .ends_with("reference to parameter \"No Such\" not converted"));
    }
}
