//! Sketch text: what the design states about its letters, and whether a step can take them.
//!
//! The writer sets the letters from their content, font, height, and position. A text that
//! leaves one of these out is not written, and a step that takes its letters is refused with
//! the missing field named. No font is read here.
use super::super::json::{kind, payload, rows, text};
use super::Sketches;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The last part of the native form of a curve that draws a piece of a letter.
const OUTLINE: &str = "text_outline";

/// What becomes of a sketch text.
pub(in super::super) enum Fate {
    /// Its letters are set from this geometry. `notes` says what the row cannot carry, and
    /// `differs` why the letters are not certain to have the source's exact shape.
    Set {
        geometry: Value,
        notes: Vec<&'static str>,
        differs: Option<&'static str>,
    },
    /// The source draws its letters as curves of the sketch, which are used instead.
    Drawn,
    /// It has no row, for this reason.
    LeftOut(String),
}

fn form(entity: &Value) -> Option<&Value> {
    let definition = entity.get("definition")?;
    (kind(definition) == Some("defined")).then(|| payload(definition).get("form"))?
}

fn native_form(entity: &Value) -> Option<&str> {
    let form = form(entity)?;
    (kind(form) == Some("native")).then(|| payload(form).as_str())?
}

/// Whether an entity is a text, in the neutral form or the native one a source without a
/// complete text states.
pub(super) fn is_text(entity: &Value) -> bool {
    form(entity).and_then(kind) == Some("text") || native_form(entity) == Some("sldprt:text")
}

/// The family, bold and italic of a font. A font can be named by its file, as
/// `Family-Style.ttf`; SolidCraft finds an installed family by its name, spaces aside, and
/// reads a name with a font file extension as a path.
fn face(font: &str) -> Option<(&str, bool, bool)> {
    let Some((stem, extension)) = font.rsplit_once('.') else {
        return Some((font, false, false));
    };
    if !["ttf", "otf"]
        .iter()
        .any(|known| extension.eq_ignore_ascii_case(known))
    {
        return Some((font, false, false));
    }
    if stem.contains(['/', '\\']) {
        return None;
    }
    let Some((family, style)) = stem.rsplit_once('-') else {
        return Some((stem, false, false));
    };
    match style {
        "Regular" => Some((family, false, false)),
        "Bold" => Some((family, true, false)),
        "Italic" => Some((family, false, true)),
        "BoldItalic" => Some((family, true, true)),
        _ => None,
    }
}

fn solved(entity: &Value) -> Option<&Value> {
    let definition = entity.get("definition")?;
    match kind(definition)? {
        "free" => Some(payload(definition)),
        "defined" => payload(definition)
            .get("solved")
            .filter(|curve| !curve.is_null()),
        _ => None,
    }
}

fn construction(entity: &Value) -> bool {
    entity.get("construction").and_then(Value::as_bool) == Some(true)
}

/// The text a letter outline belongs to, the loop it is part of, and its place in that loop.
fn outline(entity: &Value) -> Option<(&str, u32, u32)> {
    if native_form(entity)?.rsplit(':').next() != Some(OUTLINE) {
        return None;
    }
    rows(entity, "roles").find_map(|row| {
        let role = row
            .get("role")
            .filter(|role| kind(role) == Some("native"))?;
        let mut parts = payload(role).as_str()?.rsplit(':');
        let step = parts.next()?.parse().ok()?;
        let ring = parts.next()?.parse().ok()?;
        (parts.next() == Some(OUTLINE)).then_some(())?;
        Some((text(row, "of")?, ring, step))
    })
}

/// A native option by the part of its name after the codec.
fn option<'a>(entity: &'a Value, name: &str) -> Option<&'a Value> {
    entity
        .get("native_options")?
        .as_object()?
        .iter()
        .find(|(key, _)| key.split_once(':').is_some_and(|(_, own)| own == name))
        .map(|(_, value)| value)
}

/// The numbers the design's parameters hold. A repeated id names none.
pub(super) fn numbers(design: &Value) -> BTreeMap<&str, Option<f64>> {
    let mut out = BTreeMap::new();
    for row in rows(design, "parameters") {
        let Some(id) = text(row, "id") else { continue };
        let number = row
            .get("value")
            .filter(|value| kind(value) == Some("number"))
            .and_then(|value| payload(value).as_f64())
            .filter(|value| value.is_finite());
        out.entry(id)
            .and_modify(|held| *held = None)
            .or_insert(number);
    }
    out
}

impl Sketches<'_> {
    fn dimension(&self, value: &Value) -> Option<f64> {
        match kind(value)? {
            "literal" => payload(value).as_f64().filter(|value| value.is_finite()),
            "parameter" => *self.numbers.get(payload(value).as_str()?)?,
            _ => None,
        }
    }

    fn members(&self, sketch: &str) -> &[&Value] {
        self.entities.get(sketch).map_or(&[][..], Vec::as_slice)
    }

    fn drawn(&self, id: &str, sketch: &str) -> bool {
        self.members(sketch)
            .iter()
            .any(|entity| outline(entity).is_some_and(|(owner, ..)| owner == id))
    }

    /// The one position the sketch states for a text: the point that anchors it.
    fn anchor(&self, id: &str, sketch: &str) -> Option<Value> {
        let mut points = self
            .members(sketch)
            .iter()
            .filter(|entity| {
                rows(entity, "roles").any(|row| {
                    text(row, "of") == Some(id) && row.get("role").and_then(kind) == Some("anchor")
                })
            })
            .filter_map(|entity| solved(entity))
            .filter(|curve| kind(curve) == Some("point"));
        let point = super::point(payload(points.next()?)).ok()?;
        points.next().is_none().then_some(point)
    }

    /// What becomes of the text `entity` of `sketch`.
    pub(super) fn text_fate(&self, entity: &Value, sketch: &str) -> Fate {
        let left_out = |reason: &str| Fate::LeftOut(reason.to_owned());
        let Some(id) = text(entity, "id") else {
            return left_out("has no id");
        };
        if self.drawn(id, sketch) {
            return Fate::Drawn;
        }
        if construction(entity) {
            return left_out("is construction, which SolidCraft's text has no setting for");
        }
        let Some(stated) = form(entity).filter(|form| kind(form) == Some("text")) else {
            // The native form stands for a text without content or without a position.
            let content = option(entity, "text_content").and_then(kind) == Some("text");
            return left_out(if content {
                "states no position"
            } else {
                "states no content"
            });
        };
        let stated = payload(stated);
        let content = stated.get("text").unwrap_or(&Value::Null);
        let named = |key: &str| text(content, key).filter(|value| !value.trim().is_empty());
        let Some(letters) = named("content") else {
            return left_out("states no content");
        };
        if stated.pointer("/layout/kind").and_then(Value::as_str) == Some("path") {
            return left_out("runs along a curve, which is not supported yet");
        }
        let Some(anchor) = self.anchor(id, sketch) else {
            return left_out("states no position");
        };
        let Some(font) = named("font") else {
            return left_out("states no font");
        };
        let Some((family, bold, italic)) = face(font) else {
            return left_out(
                "names its font by a file whose family and style can't be told, so it is not \
                 supported yet",
            );
        };
        let mut notes = Vec::new();
        let mut differs = None;
        let nominal = option(entity, "text_height")
            .filter(|value| kind(value) == Some("length"))
            .map(payload);
        let stored = content.get("height").filter(|value| !value.is_null());
        let Some(height) = stored
            .or(nominal)
            .and_then(|height| self.dimension(height))
            .filter(|height| *height > 0.0)
        else {
            return left_out("states no height");
        };
        if stored.is_none() {
            let why = "its height is the font's nominal height, not that of its capitals, so \
                       the letters can differ in size";
            notes.push(why);
            differs = Some(why);
        }
        if stored.or(nominal).and_then(kind) == Some("parameter") {
            notes.push("its height no longer follows its parameter");
        }
        let mut rotation = 0.0;
        if let Some(angle) = content.get("angle").filter(|value| !value.is_null()) {
            let Some(angle) = self.dimension(angle) else {
                return left_out("states no resolved angle");
            };
            rotation = angle;
        }
        let mut geometry = json!({"kind": "text", "text": letters, "font_family": family,
            "height": height, "placement": {"anchor": anchor, "rotation": rotation}});
        let mut put = |key: &str, value: Value| {
            if let Some(fields) = geometry.as_object_mut() {
                fields.insert(key.to_owned(), value);
            }
        };
        if bold {
            put("font_weight", json!(700));
        }
        if italic {
            put("italic", json!(true));
        }
        if let Some(factor) = content.get("width_factor").filter(|value| !value.is_null()) {
            let factor = self.dimension(factor);
            if let Some(factor) = factor {
                put("width_factor", json!(factor));
            } else {
                notes.push("its width scaling has no resolved value");
            }
            if factor.is_none_or(|factor| (factor - 1.0).abs() > 1e-9) {
                differs = Some("its width scaling is not carried");
            }
        }
        if let Some(weight) = option(entity, "font_weight")
            .map(payload)
            .and_then(|weight| self.dimension(weight))
        {
            put("font_weight", json!(weight));
            if weight > 450.0 && weight < 700.0 {
                differs = Some("its medium weight is not carried");
            }
        }
        for (key, note) in [
            ("tracking", "its letter spacing is not carried"),
            ("oblique", "its slant is not carried"),
        ] {
            let value = content.get(key).filter(|value| !value.is_null());
            if value.is_some_and(|value| self.dimension(value) != Some(0.0)) {
                notes.push(note);
                differs = Some(note);
            }
        }
        if let Some(filled) = content.get("filled").filter(|value| !value.is_null()) {
            if payload(filled).as_bool() != Some(true) {
                let note = "its letters are outlines without an inside, but are set filled";
                notes.push(note);
                differs = Some(note);
            }
        }
        let align = |key: &str| content.get(key).and_then(kind);
        if let Some(side) = align("horizontal") {
            let side = match side {
                "start" => "left",
                "center" => "center",
                "end" => "right",
                _ => {
                    differs = Some("its horizontal alignment is not known");
                    "native"
                }
            };
            put("horizontal_alignment", json!({"kind": side}));
        }
        let capitals = text(content, "vertical_box") == Some("cap_height");
        let side = match align("vertical") {
            None | Some("baseline") => None,
            Some("start") if capitals => None,
            Some("center") => Some("middle"),
            Some(end @ ("start" | "end")) => {
                if !capitals {
                    differs = Some("its top or bottom anchoring can sit differently");
                }
                Some(if end == "end" { "top" } else { "bottom" })
            }
            Some(_) => {
                differs = Some("its vertical alignment is not known");
                Some("native")
            }
        };
        if let Some(side) = side {
            put("vertical_alignment", json!({"kind": side}));
        }
        Fate::Set {
            geometry,
            notes,
            differs,
        }
    }

    /// The model row of a text whose letters are set.
    pub(super) fn text_row(&self, entity: &Value, sketch: &str) -> Option<Value> {
        let Fate::Set { geometry, .. } = self.text_fate(entity, sketch) else {
            return None;
        };
        Some(
            json!({"id": entity.get("id"), "sketch": sketch, "endpoint_refs": [],
            "geometry": geometry, "construction": false}),
        )
    }

    /// Every text of a sketch, by id, with what becomes of it.
    pub(in super::super) fn texts(&self, sketch: &str) -> Vec<(String, Fate)> {
        self.members(sketch)
            .iter()
            .filter(|entity| is_text(entity))
            .map(|entity| {
                (
                    text(entity, "id").unwrap_or("(no id)").to_owned(),
                    self.text_fate(entity, sketch),
                )
            })
            .collect()
    }

    /// The solid entities of a sketch that can bound a region: everything but points.
    fn solid(&self, sketch: &str) -> Vec<&Value> {
        self.members(sketch)
            .iter()
            .copied()
            .filter(|entity| !construction(entity))
            .filter(|entity| solved(entity).and_then(kind) != Some("point"))
            .collect()
    }

    fn solid_texts(&self, sketch: &str) -> Vec<&Value> {
        let mut solid = self.solid(sketch);
        solid.retain(|entity| is_text(entity));
        solid
    }

    /// The loops of the letters the source draws, when they are all the sketch draws. The
    /// source numbers the loops and the curves along each, so nothing is matched by position.
    pub(super) fn letter_loops(&self, sketch: &str) -> Option<Vec<Value>> {
        let mut loops: BTreeMap<(&str, u32), BTreeMap<u32, &str>> = BTreeMap::new();
        for entity in self.solid(sketch) {
            let id = text(entity, "id")?;
            if is_text(entity) {
                if !self.drawn(id, sketch) {
                    return None;
                }
                continue;
            }
            let (owner, ring, step) = outline(entity)?;
            solved(entity)?;
            if loops
                .entry((owner, ring))
                .or_default()
                .insert(step, id)
                .is_some()
            {
                return None;
            }
        }
        if loops.is_empty() {
            return None;
        }
        loops
            .into_values()
            .map(|ring| {
                // A gap in the numbers is a curve that was not read.
                let whole = ring.keys().copied().eq(0..u32::try_from(ring.len()).ok()?);
                whole.then(|| {
                    json!(ring
                        .into_values()
                        .map(|entity| json!({"entity": entity, "reversed": false}))
                        .collect::<Vec<_>>())
                })
            })
            .collect()
    }

    /// Why a pick the source names only natively is refused beside a text that has no row: it
    /// could be the letters, and the writer sees no text there to refuse it for.
    pub(super) fn unwritten_letters(&self, sketch: &str) -> Option<String> {
        self.solid_texts(sketch).into_iter().find_map(|entity| {
            let Fate::LeftOut(reason) = self.text_fate(entity, sketch) else {
                return None;
            };
            let id = text(entity, "id").unwrap_or("(no id)");
            Some(format!(
                "its profile is a pick cadmpeg does not resolve, in a sketch with the text {id}, \
                 which {reason}: it could be the letters"
            ))
        })
    }

    /// Whether a pick of the whole sketch is a pick of letters and nothing else. A pick that
    /// takes letters in any other way is refused: letters that are missing or differ beside
    /// other curves can change a body by less than the check against the original allows.
    pub(super) fn takes_letters(&self, sketch: &str) -> Result<bool, String> {
        let texts = self.solid_texts(sketch);
        if texts.is_empty() {
            return Ok(false);
        }
        if self.letter_loops(sketch).is_some() {
            return Ok(true);
        }
        for entity in &texts {
            let id = text(entity, "id").unwrap_or("(no id)");
            let why = match self.text_fate(entity, sketch) {
                Fate::LeftOut(reason) => format!("which {reason}"),
                Fate::Set {
                    differs: Some(why), ..
                } => format!("but {why}"),
                Fate::Drawn => {
                    return Err(format!(
                        "its profile takes the drawn letters of the sketch text {id} with other \
                         curves, or one of their loops is incomplete; this is not supported yet"
                    ))
                }
                Fate::Set { .. } => continue,
            };
            return Err(format!(
                "its profile takes the letters of the sketch text {id}, {why}"
            ));
        }
        if self.solid(sketch).len() != texts.len() {
            return Err(
                "its profile takes the letters of a sketch text together with other curves; the \
                 check against the original could miss missing letters, so this is not supported \
                 yet"
                .into(),
            );
        }
        Ok(true)
    }

    /// Whether picked entities are exactly the letters the whole sketch draws.
    pub(super) fn picks_all_letters(&self, sketch: &str, picks: &[Value]) -> Result<bool, String> {
        let picked: BTreeSet<&str> = picks
            .iter()
            .filter_map(|pick| pick.pointer("/target/value").and_then(Value::as_str))
            .filter_map(|id| text(self.entity(id)?, "id"))
            .collect();
        let is_picked = |entity: &&Value| text(entity, "id").is_some_and(|id| picked.contains(id));
        let texts = self.solid_texts(sketch);
        if !texts.iter().any(is_picked) {
            return Ok(false);
        }
        if picked.len() != texts.len() || !texts.iter().all(is_picked) {
            return Err(
                "it picks the letters of a sketch text, but not everything its sketch draws; \
                 this is not supported yet"
                    .into(),
            );
        }
        self.takes_letters(sketch)
    }
}

#[cfg(test)]
#[path = "sketch_text_tests.rs"]
mod tests;
