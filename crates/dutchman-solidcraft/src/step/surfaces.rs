//! Restate chosen solids of an encoded STEP as separate open surfaces, without changing any
//! point, curve or surface.
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use super::split::{references, statements};

/// The start of the name a marked item is given, so that the body SolidCraft makes of it can
/// be told from the others.
pub(crate) const MARK: &str = "dutchman-item-";

const SOLIDS: [&str; 3] = ["MANIFOLD_SOLID_BREP", "BREP_WITH_VOIDS", "FACETED_BREP"];
const SURFACES: &str = "SHELL_BASED_SURFACE_MODEL";
/// The records of one face that faces of a solid share: each surface gets its own.
const TOPOLOGY: [&str; 7] = [
    "FACE_BOUND",
    "FACE_OUTER_BOUND",
    "EDGE_LOOP",
    "VERTEX_LOOP",
    "ORIENTED_EDGE",
    "EDGE_CURVE",
    "VERTEX_POINT",
];
const MAX_RECORDS: usize = 1_000_000;

/// One solid or surface model of a STEP, each of which SolidCraft imports as a body.
pub(crate) struct Item {
    pub id: u64,
    pub name: String,
    pub faces: usize,
    /// Written as a solid, not already as surfaces.
    pub solid: bool,
}

struct Record<'a> {
    at: Range<usize>,
    text: &'a str,
}

impl Record<'_> {
    fn kind(&self) -> &str {
        self.text
            .split_once('(')
            .map_or("", |(kind, _)| kind.trim())
    }

    fn refs(&self) -> Vec<u64> {
        references(self.text)
            .into_iter()
            .flatten()
            .map(|(_, id)| id)
            .collect()
    }

    fn is_item(&self) -> bool {
        SOLIDS.contains(&self.kind()) || self.kind() == SURFACES
    }
}

struct Step<'a> {
    records: BTreeMap<u64, Record<'a>>,
    /// Where `ENDSEC` closes the data.
    end: usize,
}

fn parse(text: &str) -> Option<Step<'_>> {
    if text.len() > super::MAX_STEP_BYTES {
        return None;
    }
    let mut records = BTreeMap::new();
    let mut end = None;
    for range in statements(text)? {
        let raw = text.get(range.clone())?;
        let mut statement = raw.trim();
        while let Some(comment) = statement.strip_prefix("/*") {
            statement = comment.split_once("*/")?.1.trim_start();
        }
        if statement.eq_ignore_ascii_case("ENDSEC") {
            end = Some(range.start);
        }
        let Some(entity) = statement.strip_prefix('#') else {
            continue;
        };
        let (id, definition) = entity.split_once('=')?;
        let definition = definition.trim();
        let start = range
            .start
            .checked_add(raw.trim_end().len())?
            .checked_sub(definition.len())?;
        records.insert(
            id.trim().parse::<u64>().ok()?,
            Record {
                at: start..start.checked_add(definition.len())?,
                text: definition,
            },
        );
        if records.len() > MAX_RECORDS {
            return None;
        }
    }
    Some(Step { records, end: end? })
}

impl Step<'_> {
    /// The faces of the shells of item `id`, in order.
    fn faces(&self, id: u64) -> Vec<u64> {
        let of_kind = |id: &u64, kinds: &[&str]| {
            self.records
                .get(id)
                .filter(|record| kinds.contains(&record.kind()))
        };
        let mut shells = Vec::new();
        for shell in self.records.get(&id).map(Record::refs).unwrap_or_default() {
            match of_kind(&shell, &["ORIENTED_CLOSED_SHELL"]) {
                Some(oriented) => shells.extend(oriented.refs()),
                None => shells.push(shell),
            }
        }
        let mut seen = BTreeSet::new();
        shells
            .iter()
            .filter_map(|shell| of_kind(shell, &["CLOSED_SHELL", "OPEN_SHELL"]))
            .flat_map(Record::refs)
            .filter(|face| of_kind(face, &["ADVANCED_FACE", "FACE_SURFACE"]).is_some())
            .filter(|face| seen.insert(*face))
            .collect()
    }
}

/// The solids and surface models of `text`, in the order of their ids.
pub(crate) fn items(text: &str) -> Option<Vec<Item>> {
    let step = parse(text)?;
    Some(
        step.records
            .iter()
            .filter(|(_, record)| record.is_item())
            .map(|(id, record)| Item {
                id: *id,
                name: quoted(record.text)
                    .and_then(|at| record.text.get(at))
                    .unwrap_or_default()
                    .replace("''", "'"),
                faces: step.faces(*id).len(),
                solid: record.kind() != SURFACES,
            })
            .collect(),
    )
}

/// Whether `text` holds an empty list closing a record, as a shell or surface model without
/// faces does.
fn closes_an_empty_list(text: &str) -> bool {
    text.match_indices('(').any(|(at, _)| {
        text.get(at..)
            .and_then(|rest| rest.strip_prefix('('))
            .and_then(|rest| rest.trim_start().strip_prefix(')'))
            .is_some_and(|rest| rest.trim_start().starts_with(')'))
    })
}

/// The solids and surface models of `text` that hold no face: each of their shells is there and
/// lists nothing. A face of a kind this module does not know still counts as one.
pub(crate) fn bare_items(text: &str) -> BTreeSet<u64> {
    // Most files have no empty list at all, and need no parsing.
    if !closes_an_empty_list(text) {
        return BTreeSet::new();
    }
    let Some(step) = parse(text) else {
        return BTreeSet::new();
    };
    let bare_shell = |id: &u64| {
        step.records.get(id).is_some_and(|shell| {
            ["CLOSED_SHELL", "OPEN_SHELL"].contains(&shell.kind())
                && shell.refs().is_empty()
                && closes_an_empty_list(shell.text)
        })
    };
    step.records
        .iter()
        .filter(|(_, record)| record.is_item())
        .filter(|(_, record)| {
            let shells = record.refs();
            if shells.is_empty() {
                return closes_an_empty_list(record.text);
            }
            shells.iter().all(|shell| match step.records.get(shell) {
                Some(oriented) if oriented.kind() == "ORIENTED_CLOSED_SHELL" => {
                    oriented.refs().iter().all(bare_shell)
                }
                _ => bare_shell(shell),
            })
        })
        .map(|(id, _)| *id)
        .collect()
}

/// Records that carry a shape without being a solid or a surface model of [`items`].
const OTHER_GEOMETRY: [&str; 10] = [
    "TESSELLATED_",
    "TRIANGULATED_",
    "COMPLEX_TRIANGULATED",
    "CUBIC_BEZIER_TRIANGULATED",
    "FACE_BASED_SURFACE_MODEL",
    "GEOMETRIC_SET",
    "GEOMETRIC_CURVE_SET",
    "EDGE_BASED_WIREFRAME_MODEL",
    "SHELL_BASED_WIREFRAME_MODEL",
    "MAPPED_ITEM",
];

/// Whether `text` may hold a shape: an item, another kind of geometry, or anything but
/// placements listed by a shape representation. In doubt it does.
pub(crate) fn holds_geometry(text: &str) -> bool {
    let Some(step) = parse(text) else {
        return true;
    };
    let places = |id: &u64| {
        step.records.get(id).is_some_and(|record| {
            ["AXIS2_PLACEMENT_3D", "CARTESIAN_POINT", "DIRECTION"].contains(&record.kind())
        })
    };
    step.records.values().any(|record| {
        let kind = record.kind();
        if record.is_item() || OTHER_GEOMETRY.iter().any(|other| kind.starts_with(other)) {
            return true;
        }
        // A complex instance has no one kind.
        if kind.is_empty() {
            return record.text.contains("SHAPE_REPRESENTATION(");
        }
        // A context dependent one places a component: it lists a relationship, no geometry.
        if !kind.ends_with("SHAPE_REPRESENTATION")
            || kind == "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION"
        {
            return false;
        }
        // The last reference is the context, not an item.
        let listed = record.refs();
        listed
            .split_last()
            .is_some_and(|(_, items)| !items.iter().all(places))
    })
}

/// The inside of the first string of `definition`.
fn quoted(definition: &str) -> Option<Range<usize>> {
    let start = definition.find('\'')?.checked_add(1)?;
    let mut chars = definition.get(start..)?.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        if ch == '\'' && chars.next_if(|(_, next)| *next == '\'').is_none() {
            return Some(start..start.checked_add(at)?);
        }
    }
    None
}

/// `definition` with each reference that `new` renames pointing at its new record.
fn repoint(definition: &str, new: &BTreeMap<u64, u64>) -> Option<String> {
    let mut result = String::new();
    let mut at = 0;
    for (range, id) in references(definition)? {
        let Some(id) = new.get(&id) else {
            continue;
        };
        result.push_str(definition.get(at..range.start)?);
        result.push_str(&format!("#{id}"));
        at = range.end;
    }
    result.push_str(definition.get(at..)?);
    Some(result)
}

/// `definition` without its list entry `#id`.
fn unlist(definition: &str, id: u64) -> Option<String> {
    let (range, _) = references(definition)?
        .into_iter()
        .find(|(_, found)| *found == id)?;
    let before = definition.get(..range.start)?.trim_end();
    let after = definition.get(range.end..)?.trim_start();
    Some(match (before.strip_suffix(','), after.strip_prefix(',')) {
        (_, Some(after)) => format!("{before}{after}"),
        (Some(before), None) => format!("{before}{}", definition.get(range.end..)?),
        (None, None) => format!("{before}{after}"),
    })
}

/// `text` with each item of `surfaces` written as one open shell per face, each with edges and
/// vertices of its own, and each item of `remove` left out. With `mark`, every item is named
/// after its id ([`MARK`]).
pub(crate) fn restate_items(
    text: &str,
    surfaces: &BTreeSet<u64>,
    remove: &BTreeSet<u64>,
    mark: bool,
) -> Option<String> {
    let step = parse(text)?;
    let mut last = step.records.keys().next_back().copied().unwrap_or(0);
    let mut fresh = || -> Option<u64> {
        last = last.checked_add(1)?;
        Some(last)
    };
    let mut changed: BTreeMap<u64, String> = BTreeMap::new();
    let mut added = String::new();
    for (id, record) in step.records.iter().filter(|(_, record)| record.is_item()) {
        if remove.contains(id) {
            // Styles may still refer to the id; a point is no body.
            changed.insert(*id, "CARTESIAN_POINT('',(0.,0.,0.))".to_owned());
            continue;
        }
        let name = if mark {
            format!("{MARK}{id}")
        } else {
            quoted(record.text)
                .and_then(|at| record.text.get(at))
                .unwrap_or_default()
                .to_owned()
        };
        if !surfaces.contains(id) {
            if mark {
                let at = quoted(record.text)?;
                let mut definition = record.text.to_owned();
                definition.replace_range(at, &name);
                changed.insert(*id, definition);
            }
            continue;
        }
        let mut shells = Vec::new();
        for face in step.faces(*id) {
            let definition = step.records.get(&face)?.text;
            // Walk the face's own topology; points, curves and surfaces stay shared.
            let mut own = BTreeMap::new();
            let mut pending = step.records.get(&face)?.refs();
            while let Some(next) = pending.pop() {
                let Some(found) = step.records.get(&next) else {
                    continue;
                };
                if own.contains_key(&next) || !TOPOLOGY.contains(&found.kind()) {
                    continue;
                }
                own.insert(next, fresh()?);
                pending.extend(found.refs());
            }
            for (old, new) in &own {
                let definition = repoint(step.records.get(old)?.text, &own)?;
                added.push_str(&format!("\n#{new} = {definition};"));
                if added.len() > super::MAX_STEP_BYTES {
                    return None;
                }
            }
            changed.insert(face, repoint(definition, &own)?);
            let shell = fresh()?;
            added.push_str(&format!("\n#{shell} = OPEN_SHELL('',(#{face}));"));
            shells.push(format!("#{shell}"));
        }
        if shells.is_empty() {
            return None;
        }
        changed.insert(*id, format!("{SURFACES}('{name}',({}))", shells.join(",")));
    }
    // A representation of solids may no longer hold what it is named for.
    for (id, record) in &step.records {
        if !record.kind().ends_with("SHAPE_REPRESENTATION") {
            continue;
        }
        let listed = record.refs();
        if !listed
            .iter()
            .any(|item| surfaces.contains(item) || remove.contains(item))
        {
            continue;
        }
        let mut definition = record.text.to_owned();
        for item in listed.iter().filter(|item| remove.contains(*item)) {
            definition = unlist(&definition, *item)?;
        }
        let (_, arguments) = definition.split_once('(')?;
        let kind = match record.kind() {
            "ADVANCED_BREP_SHAPE_REPRESENTATION" | "FACETED_BREP_SHAPE_REPRESENTATION" => {
                "SHAPE_REPRESENTATION"
            }
            kind => kind,
        };
        changed.insert(*id, format!("{kind}({arguments}"));
    }
    added.push('\n');
    let mut replacements: Vec<(Range<usize>, String)> = Vec::new();
    for (id, definition) in changed {
        replacements.push((step.records.get(&id)?.at.clone(), definition));
    }
    replacements.push((step.end..step.end, added));
    replacements.sort_by_key(|(range, _)| range.start);
    let mut result = String::new();
    let mut at = 0;
    for (range, replacement) in replacements {
        result.push_str(text.get(at..range.start)?);
        result.push_str(&replacement);
        at = range.end;
        if result.len() > super::MAX_STEP_BYTES {
            return None;
        }
    }
    result.push_str(text.get(at..)?);
    (result.len() <= super::MAX_STEP_BYTES).then_some(result)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    const TWO_FACES: &str =
        "ISO-10303-21;DATA;#1=VERTEX_POINT('',#20);#2=EDGE_CURVE('',#1,#1,#21,.T.);\
#3=ORIENTED_EDGE('',*,*,#2,.T.);#4=ORIENTED_EDGE('',*,*,#2,.F.);#5=EDGE_LOOP('',(#3));\
#6=EDGE_LOOP('',(#4));#7=FACE_BOUND('',#5,.T.);#8=FACE_BOUND('',#6,.T.);\
#9=ADVANCED_FACE('',(#7),#22,.T.);#10=ADVANCED_FACE('',(#8),#23,.T.);\
#11=CLOSED_SHELL('',(#9,#10));#12=MANIFOLD_SOLID_BREP('Lid''s',#11);\
#13=ADVANCED_BREP_SHAPE_REPRESENTATION('',(#12,#24),#25);ENDSEC;END-ISO-10303-21;";

    #[test]
    fn each_face_of_a_chosen_solid_gets_its_own_shell_and_edges() {
        let found = items(TWO_FACES).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].id, found[0].faces), (12, 2));
        assert_eq!(found[0].name, "Lid's");
        let surfaces =
            restate_items(TWO_FACES, &BTreeSet::from([12]), &BTreeSet::new(), false).unwrap();
        assert!(surfaces.contains("#12=SHELL_BASED_SURFACE_MODEL('Lid''s',(#"));
        assert!(surfaces.contains("#13=SHAPE_REPRESENTATION('',(#12,#24),#25)"));
        assert_eq!(surfaces.matches("OPEN_SHELL('',(#").count(), 2);
        // The one edge and its vertex are written once for each face.
        assert_eq!(surfaces.matches("= EDGE_CURVE('',#").count(), 2);
        assert_eq!(surfaces.matches("= VERTEX_POINT('',#20)").count(), 2);
        assert_eq!(items(&surfaces).unwrap()[0].faces, 2);
    }

    #[test]
    fn only_an_item_whose_shells_list_nothing_is_bare() {
        assert!(bare_items(TWO_FACES).is_empty());
        let text = TWO_FACES.replace(
            "ENDSEC;END",
            "#30=CLOSED_SHELL('',());#31=MANIFOLD_SOLID_BREP('None',#30);\
#32=SHELL_BASED_SURFACE_MODEL('Nothing',( ));#33=OPEN_SHELL('',(#40));\
#34=SHELL_BASED_SURFACE_MODEL('Unknown face',(#33));#35=MANIFOLD_SOLID_BREP('Gone',#99);\
ENDSEC;END",
        );
        assert_eq!(bare_items(&text), BTreeSet::from([31, 32]));
    }

    #[test]
    fn tessellated_surface_and_curve_geometry_count_as_geometry() {
        let empty = "DATA;#1=AXIS2_PLACEMENT_3D('',#2,$,$);\
#3=SHAPE_REPRESENTATION('',(#1),#9);#6=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#7,#8);ENDSEC;";
        assert!(!holds_geometry(empty));
        for other in [
            "#4=TESSELLATED_SOLID('',(#5),$);",
            "#4=FACE_BASED_SURFACE_MODEL('',(#5));",
            "#4=GEOMETRIC_CURVE_SET('',(#5));",
            "#4=SHAPE_REPRESENTATION('',(#1,#5),#9);",
        ] {
            assert!(
                holds_geometry(&empty.replace("ENDSEC", &format!("{other}ENDSEC"))),
                "{other}"
            );
        }
    }

    #[test]
    fn a_removed_item_is_unlisted_and_a_marked_one_keeps_its_shape() {
        let removed =
            restate_items(TWO_FACES, &BTreeSet::new(), &BTreeSet::from([12]), false).unwrap();
        assert!(items(&removed).unwrap().is_empty());
        assert!(removed.contains("SHAPE_REPRESENTATION('',(#24),#25)"));
        let marked = restate_items(TWO_FACES, &BTreeSet::new(), &BTreeSet::new(), true).unwrap();
        assert!(marked.contains("MANIFOLD_SOLID_BREP('dutchman-item-12',#11)"));
    }
}
