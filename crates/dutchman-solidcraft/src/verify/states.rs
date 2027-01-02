//! Compares the bodies of a replay with the bodies the source stores after the same feature:
//! both corners of every box, the face count, and the volume where the source's was measured.
//! Where a stored body has neither box nor volume, its area can still show that it is the same.
//! What either side doesn't say is unknown. It never counts as a match, nor as a difference.
use super::*;
use dutchman_core::design_history::states::measures::{
    Corners, MeasuredBody, StoredBox, StoredStep,
};

/// The most bodies of a step to pair up; a step with more is unknown.
const MAX_BODIES: usize = 256;

/// One body of a replay rolled to a step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Replayed {
    pub(crate) bounds: Corners,
    /// The faces, with pieces of one surface counted once. `None` for a body with free-form or
    /// mesh faces, whose pieces SolidCraft and the source cut in their own ways.
    pub(crate) faces: Option<u64>,
    /// The faces of a body without mesh faces, counted the same way. SolidCraft gives a torus
    /// the same name as a free-form surface, so this is compared only with a stored count that
    /// knows tori ([`same_area`]).
    pub(crate) all_faces: Option<u64>,
    pub(crate) volume: f64,
    pub(crate) area: Option<f64>,
    pub(crate) centroid: Option<[f64; 3]>,
}

/// What comparing a step with the source's own state says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Agreement {
    /// Nothing was compared.
    Unknown,
    /// Something was compared and nothing conflicts, but not every body is known well enough to
    /// say that they are the same.
    Compatible,
    /// Every stored body has a replayed body of its own in the same place. `shape`: the replay has
    /// no other body, the source's list is complete, and each agrees closely in its volume and
    /// center of mass as well, and in its face count where both are known. A box alone says nothing about a pocket's depth or place.
    Matches { shape: bool },
    /// What tells the two apart.
    Differs(String),
}

impl Agreement {
    /// Whether anything was compared and nothing conflicts.
    fn agrees(&self) -> bool {
        matches!(self, Self::Compatible | Self::Matches { .. })
    }
}

/// Where a history has to stop, as positions in its steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cut {
    /// The first step to give up: the one after the last step that was compared and didn't
    /// conflict. The difference may already be in the steps between, which nothing checked.
    pub(crate) before: usize,
    /// The step that differs.
    pub(crate) differs: usize,
}

/// Which of `steps` differ for certain. A later step that agrees doesn't excuse a difference: a
/// wrong depth can be trimmed away afterwards and still be wrong. The exception is a step whose
/// stored state may be `short` of its last changes without saying so. There a difference counts
/// only when it is still there at the next step compared.
fn standing(steps: &[Agreement], short: impl Fn(usize) -> bool) -> Vec<bool> {
    let mut standing = vec![false; steps.len()];
    // Whether the next step that says anything differs for certain.
    let mut next = None;
    for (at, step) in steps.iter().enumerate().rev() {
        let differs = match step {
            Agreement::Unknown => continue,
            Agreement::Differs(_) => !short(at) || next == Some(true),
            _ => false,
        };
        if let Some(entry) = standing.get_mut(at) {
            *entry = differs;
        }
        // A difference that doesn't count says nothing about the step before it either.
        if differs || step.agrees() {
            next = Some(differs);
        }
    }
    standing
}

/// Where the history whose steps compare as `steps` has to stop, when one of them differs. An
/// import is the source's own body, so `import` steps are never given up as merely unchecked.
/// `short`: see [`standing`].
pub(crate) fn cut(
    steps: &[Agreement],
    short: impl Fn(usize) -> bool,
    import: impl Fn(usize) -> bool,
) -> Option<Cut> {
    let differs = standing(steps, short).iter().position(|differs| *differs)?;
    let before = steps
        .iter()
        .enumerate()
        .take(differs)
        .rev()
        .find(|(_, step)| step.agrees())
        .map_or(0, |(at, _)| at.saturating_add(1));
    let before = (before..differs).find(|at| !import(*at)).unwrap_or(differs);
    Some(Cut { before, differs })
}

/// Compares some of `count` steps, each at the price of one `launch`, of which there are
/// `budget`: from the last step back while they agree. Once one differs for certain, the steps
/// before it are halved instead, to find the last one that agrees. `short`: see [`standing`].
pub(crate) fn search(
    count: usize,
    budget: usize,
    short: impl Fn(usize) -> bool,
    mut launch: impl FnMut(usize) -> Agreement,
) -> Vec<(usize, Agreement)> {
    let mut found = Vec::new();
    let mut end = None;
    for at in (0..count).rev().take(budget) {
        let agreement = launch(at);
        let differs = matches!(agreement, Agreement::Differs(_)) && !short(at);
        found.push((at, agreement));
        if differs {
            end = Some(at);
            break;
        }
    }
    let (mut from, mut to) = (0, end.unwrap_or(0));
    while from < to && found.len() < budget {
        let middle = from.midpoint(to);
        let agreement = launch(middle);
        // A step that says nothing is left behind like one that differs: only a step that
        // agrees lets the history go on past it.
        if agreement.agrees() {
            from = middle.saturating_add(1);
        } else {
            to = middle;
        }
        found.push((middle, agreement));
    }
    found
}

/// The bodies of an evaluated replay. `None` when any of them could not be measured, or a
/// feature failed.
pub(super) fn read(eval: &Eval) -> Option<Vec<Replayed>> {
    if timeline_outcome(eval).is_some() {
        return None;
    }
    let rows = eval.raw.get("bodies")?.as_array()?;
    if rows.len() != eval.bodies.len() {
        return None;
    }
    rows.iter()
        .zip(&eval.bodies)
        .map(|(row, body)| {
            if row
                .get("error")
                .and_then(Value::as_str)
                .is_some_and(|why| !why.is_empty())
            {
                return None;
            }
            let holds = |kind: &str| {
                row.get("face_types")
                    .and_then(|kinds| kinds.get(kind))
                    .and_then(Value::as_u64)
                    .is_some_and(|count| count > 0)
            };
            Some(Replayed {
                bounds: body.bounds?,
                faces: body.faces.filter(|_| !holds("other") && !holds("mesh")),
                all_faces: body.faces.filter(|_| !holds("mesh")),
                volume: body.volume,
                area: body.area,
                centroid: super::evidence::vector(row.get("center_of_mass")),
            })
        })
        .collect()
}

/// The bodies of `design` as SolidCraft replays it; `None` when it can't say.
pub(crate) fn replay(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    design: &[u8],
) -> Option<Vec<Replayed>> {
    match evaluate(cli, timeout, "prefix", design) {
        Ok(Evaluation::Done(eval)) => read(&eval),
        _ => None,
    }
}

/// How far a box corner may be off: the allowance for a box the source states exactly.
fn allowance(bounds: Corners) -> f64 {
    let (minimum, share) = crate::tolerances::STORED_EXACT;
    (diagonal(bounds) * share).max(minimum)
}

/// What tells the box around all `replayed` bodies apart from the box the file stores for a
/// step, if anything does.
pub(crate) fn step_box_differs(stored: Corners, replayed: &[Replayed]) -> Option<String> {
    let around = replayed.iter().map(|body| body.bounds).reduce(
        |(mut low, mut high), (other_low, other_high)| {
            for (value, other) in low.iter_mut().zip(other_low) {
                *value = value.min(other);
            }
            for (value, other) in high.iter_mut().zip(other_high) {
                *value = value.max(other);
            }
            (low, high)
        },
    );
    let differs = around.is_none_or(|around| furthest(stored, around) > allowance(stored));
    differs.then(|| {
        "the box of its rebuilt body is not the box the file stores for this step".to_owned()
    })
}

/// The stored box, when it is known closely enough to prove where the body is: the box around
/// the body and the box it reaches are the same within the allowance.
pub(crate) fn exact_box(stored: &StoredBox) -> Option<Corners> {
    let inner = stored.inner?;
    let gap = furthest(stored.outer, inner);
    (gap <= allowance(stored.outer)).then_some(stored.outer)
}

/// Whether a stored volume is known well enough to confirm a shape: its own error is within
/// what two volumes of one shape may differ by. A looser one can still refute.
pub(crate) fn exact_volume((volume, error): (f64, f64)) -> bool {
    within(error, VOLUME_TOLERANCE * volume.abs())
}

/// The largest distance between matching sides of two boxes.
fn furthest(a: Corners, b: Corners) -> f64 {
    a.0.iter()
        .chain(&a.1)
        .zip(b.0.iter().chain(&b.1))
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f64::max)
}

/// How far the replayed box lies outside what the stored box allows. The body reaches at least
/// `inner` and stays inside `outer`, so each side has to lie between the two.
fn box_miss(stored: &StoredBox, replayed: Corners) -> f64 {
    let (outer_low, outer_high) = stored.outer;
    // With no inner box only a replay that reaches too far is known to be wrong.
    let (inner_low, inner_high) = stored
        .inner
        .unwrap_or(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]));
    let low = replayed
        .0
        .iter()
        .zip(outer_low.iter().zip(inner_low))
        .map(|(at, (outer, inner))| (outer - at).max(at - inner));
    let high = replayed
        .1
        .iter()
        .zip(outer_high.iter().zip(inner_high))
        .map(|(at, (outer, inner))| (at - outer).max(inner - at));
    low.chain(high).fold(0.0, f64::max)
}

/// Why a replayed body can't be a stored one.
struct Conflict {
    /// How far its box is off.
    miss: f64,
    why: String,
}

/// Why `got` can't be the stored body `want`; `None` when nothing both sides measured tells
/// them apart.
fn conflict(want: &MeasuredBody, got: &Replayed) -> Option<Conflict> {
    let miss = want
        .bounds
        .as_ref()
        .map_or(0.0, |bounds| box_miss(bounds, got.bounds));
    let conflict = |why: String| Some(Conflict { miss, why });
    if !within(miss, allowance(got.bounds)) {
        let why =
            format!("a retained body's box is {miss:.1} mm off the source's at the same point");
        return conflict(why);
    }
    if let Some((volume, error)) = want.volume {
        let allowed = volume_allowance(volume, got) + error.max(0.0);
        if !within((volume - got.volume).abs(), allowed) {
            let why = format!(
                "a retained body's volume is {:.6} mm³, the source's {volume:.6} mm³ at the same \
                 point",
                got.volume
            );
            return conflict(why);
        }
        if let (Some((at, error)), Some(to)) = (want.centroid, got.centroid) {
            let off = super::center_distance(&at, &to);
            if !within(off, centroid_allowance(volume, got) + error.max(0.0)) {
                let why = format!(
                    "a retained body's center of mass is {off:.2} mm off the source's at the \
                     same point"
                );
                return conflict(why);
            }
        }
    }
    None
}

/// How far two volumes of one shape may differ. SolidCraft's mesh misses at most its area times
/// a chord.
fn volume_allowance(volume: f64, got: &Replayed) -> f64 {
    let chord = (MESH_CHORD * diagonal(got.bounds)).max(MESH_CHORD_FLOOR);
    let mesh = got.area.map_or(0.0, |area| area.abs() * chord);
    (VOLUME_TOLERANCE * volume.abs().max(got.volume.abs())).max(mesh)
}

/// How far two centers of mass of one shape may be apart: the allowance for a position, and
/// what the volume two measures of one shape may differ by can shift the center, at most
/// across the whole body.
fn centroid_allowance(volume: f64, got: &Replayed) -> f64 {
    let size = diagonal(got.bounds);
    let share = volume_allowance(volume, got) / volume.abs().max(f64::MIN_POSITIVE);
    position_allowance(size) + share * size
}

/// How far a point of one shape may be off, as the check of a whole replay allows.
fn position_allowance(size: f64) -> f64 {
    (crate::tolerances::POSITION_DIAGONAL_RELATIVE * size).max(crate::tolerances::POSITION_MIN_MM)
}

/// Whether the two agree in every measure of their shape, all of them known closely enough.
fn same_shape(want: &MeasuredBody, got: &Replayed) -> bool {
    let faces = match (want.faces, got.faces) {
        (Some((joined, stored)), Some(faces)) => (joined..=stored).contains(&faces),
        _ => true,
    };
    // The mesh's own allowance is right to refute with. On a thin part it is larger than a hole,
    // so only measures that agree as closely as those of a whole replay confirm.
    let volume = want.volume.is_some_and(|(volume, error)| {
        let most = VOLUME_TOLERANCE * volume.abs().max(got.volume.abs());
        exact_volume((volume, error)) && within((volume - got.volume).abs(), most)
    });
    // A stored center that is known only loosely can refute, not confirm.
    let center = match (want.centroid, got.centroid) {
        (Some((at, error)), Some(to)) => {
            let allowed = position_allowance(diagonal(got.bounds));
            within(error, allowed) && within(super::center_distance(&at, &to), allowed)
        }
        _ => false,
    };
    faces && volume && center
}

/// Whether a stored body without a volume agrees in its area, its face count, and its box: equal
/// areas alone would also fit a body in another place. What doesn't agree says nothing: it can
/// rest on a face whose direction nothing confirms.
fn same_area(want: &MeasuredBody, got: &Replayed) -> bool {
    let (Some(area), Some(replayed)) = (want.area, got.area) else {
        return false;
    };
    let faces = match (area.faces, got.all_faces) {
        (Some((joined, stored)), Some(faces)) => (joined..=stored).contains(&faces),
        _ => false,
    };
    let place = area
        .bounds
        .is_some_and(|bounds| within(furthest(bounds, got.bounds), allowance(got.bounds)));
    let share = crate::tolerances::STORED_AREA_RELATIVE * area.value.max(replayed);
    faces && place && area.value > 0.0 && within((area.value - replayed).abs(), share)
}

/// Whether every stored body has a replayed body of its own that nothing tells apart from it,
/// and those without a volume agree in area, at least one of them.
fn areas_agree(bodies: &[MeasuredBody], replayed: &[Replayed]) -> bool {
    if bodies.iter().all(|want| want.volume.is_some()) {
        return false;
    }
    let fits: Vec<Vec<usize>> = bodies
        .iter()
        .map(|want| {
            replayed
                .iter()
                .enumerate()
                .filter(|(_, got)| {
                    conflict(want, got).is_none() && (want.volume.is_some() || same_area(want, got))
                })
                .map(|(slot, _)| slot)
                .collect()
        })
        .collect();
    let mut taken: Vec<Option<usize>> = vec![None; replayed.len()];
    (0..bodies.len()).all(|index| place(index, &fits, &mut taken, &mut vec![false; replayed.len()]))
}

fn diagonal((low, high): Corners) -> f64 {
    low.iter()
        .zip(high)
        .map(|(low, high)| (high - low).powi(2))
        .sum::<f64>()
        .sqrt()
}

/// Whether the stored state proves that no hole was filled: every body agrees in shape, and
/// both sides say its face count. A filled hole can be too small a volume to see. A count the
/// source gives only as a range proves nothing: the missing face can be the hole's.
pub(crate) fn proves_holes(stored: &StoredStep, replayed: &[Replayed]) -> bool {
    stored
        .bodies
        .iter()
        .all(|body| body.faces.is_some_and(|(joined, stored)| joined == stored))
        && replayed.iter().all(|body| body.faces.is_some())
        && compare(stored, replayed) == Agreement::Matches { shape: true }
}

/// As [`proves_holes`] for a finished history, against the source's own geometry as SolidCraft
/// evaluates it: the same bodies, each with the same known face count, volume and box.
pub(crate) fn same_solids(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    history: &[u8],
    original: &[u8],
) -> bool {
    match (
        replay(cli, timeout, original),
        replay(cli, timeout, history),
    ) {
        (Some(want), Some(got)) => equal_solids(&want, &got),
        _ => false,
    }
}

fn equal_solids(want: &[Replayed], got: &[Replayed]) -> bool {
    if want.is_empty() || want.len() != got.len() || want.len() > MAX_BODIES {
        return false;
    }
    let mut free: Vec<&Replayed> = got.iter().collect();
    want.iter().all(|want| {
        let found = free.iter().position(|got| {
            let most = VOLUME_TOLERANCE * want.volume.abs().max(got.volume.abs());
            want.faces.is_some()
                && got.faces == want.faces
                && want.volume.abs() > 0.0
                && within((want.volume - got.volume).abs(), most)
                && furthest(want.bounds, got.bounds) <= allowance(want.bounds)
        });
        found.map(|index| free.swap_remove(index)).is_some()
    })
}

/// Compares the bodies the source stores after a step with the replay's there. The source's
/// list can leave bodies out, so a replay with more is no difference. One with fewer is, unless
/// the number of stored bodies is no evidence. A stored body of several pieces can be several
/// bodies in the replay, since STEP brings each piece in by itself, so no difference is certain
/// with one.
pub(crate) fn compare(stored: &StoredStep, replayed: &[Replayed]) -> Agreement {
    match compare_whole(stored, replayed) {
        Agreement::Differs(_) if stored.bodies.iter().any(|body| body.pieces > 1) => {
            Agreement::Unknown
        }
        agreement => agreement,
    }
}

/// Whether comparing a replay with `stored` can show that a split cut one of its pieces `made`
/// too far: the state holds the step's own changes, and each piece is known well enough to see
/// that the replay's is smaller. A box the body only stays inside never shows that. Where the
/// state does not hold every piece by its id, all of its bodies have to be known that well.
pub(crate) fn can_differ(stored: &StoredStep, made: &std::collections::BTreeSet<String>) -> bool {
    let shows_less = |body: &MeasuredBody| {
        let reached = body.bounds.as_ref().is_some_and(|b| b.inner.is_some());
        reached || body.volume.is_some()
    };
    let bodies = &stored.bodies;
    let is_piece = |body: &&MeasuredBody| made.contains(&body.id);
    // One id alone is not both sides of a split.
    let held = made.len() > 1 && bodies.iter().filter(is_piece).count() == made.len();
    !stored.may_be_short
        && !bodies.is_empty()
        && bodies.len() <= MAX_BODIES
        && bodies.iter().all(|body| body.pieces <= 1)
        && bodies
            .iter()
            .filter(|body| !held || is_piece(body))
            .all(shows_less)
}

fn compare_whole(stored: &StoredStep, replayed: &[Replayed]) -> Agreement {
    let bodies = &stored.bodies;
    if bodies.is_empty() || bodies.len().max(replayed.len()) > MAX_BODIES {
        return Agreement::Unknown;
    }
    let count = |count: usize| format!("{count} bod{}", if count == 1 { "y" } else { "ies" });
    if bodies.len() > replayed.len() {
        if !stored.counted {
            return Agreement::Unknown;
        }
        return Agreement::Differs(format!(
            "the retained features give {} where the source has {} at the same point",
            count(replayed.len()),
            count(bodies.len())
        ));
    }
    let fits: Vec<Vec<usize>> = bodies
        .iter()
        .map(|want| {
            replayed
                .iter()
                .enumerate()
                .filter(|(_, got)| conflict(want, got).is_none())
                .map(|(slot, _)| slot)
                .collect()
        })
        .collect();
    // Give each stored body a replayed body of its own. Taking the nearest one in turn could
    // report a difference where another pairing agrees.
    let mut taken: Vec<Option<usize>> = vec![None; replayed.len()];
    for (index, want) in bodies.iter().enumerate() {
        if place(index, &fits, &mut taken, &mut vec![false; replayed.len()]) {
            continue;
        }
        let nearest = replayed
            .iter()
            .filter_map(|got| conflict(want, got))
            .min_by(|a, b| a.miss.total_cmp(&b.miss));
        return Agreement::Differs(nearest.map_or_else(
            || "two of the source's bodies match only one retained body".to_owned(),
            |conflict| conflict.why,
        ));
    }
    let mut boxes = bodies.iter().map(|body| body.bounds.as_ref());
    if !boxes.clone().any(|bounds| bounds.is_some()) {
        // Never a match: the step stays, but nothing says that its shape was checked.
        return if areas_agree(bodies, replayed) {
            Agreement::Compatible
        } else {
            Agreement::Unknown
        };
    }
    if !boxes.all(|bounds| bounds.is_some_and(|bounds| exact_box(bounds).is_some())) {
        return Agreement::Compatible;
    }
    // A replayed body the source's list doesn't have may be one it leaves out, or one the step
    // should not have made. And a list that may lack a body can't show that the step made it.
    let shape = stored.complete
        && bodies.len() == replayed.len()
        && taken
            .iter()
            .zip(replayed)
            .filter_map(|(index, got)| Some((bodies.get((*index)?)?, got)))
            .all(|(want, got)| same_shape(want, got));
    Agreement::Matches { shape }
}

/// Whether the replay holds exactly the bodies the source shows here, each the same in box, volume
/// and center, and in faces where both sides know them, though the source's list may lack one. Such a body would be missing from both, so
/// nothing the replay holds is wrong. It is no proof that the history is whole.
pub(crate) fn shows_the_same(stored: &StoredStep, replayed: &[Replayed]) -> bool {
    let listed = StoredStep {
        complete: true,
        ..stored.clone()
    };
    !stored.may_be_short && compare(&listed, replayed) == Agreement::Matches { shape: true }
}

/// The bodies on both sides of a step: the ones the source stores and the ones the replay has.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Side<'a> {
    pub(crate) stored: &'a StoredStep,
    pub(crate) replayed: &'a [Replayed],
}

/// The volume of a stored body before and after a step that changed it in the source and
/// changed nothing in the replay. `None` when either is not certain. Each side is compared with
/// itself, so this sees a change too small to tell the replay from the source by.
pub(crate) fn idle(before: Side<'_>, after: Side<'_>) -> Option<(f64, f64)> {
    if !unchanged(before.replayed, after.replayed) {
        return None;
    }
    changed(before.stored, after.stored)
        .find(|(was, old, new)| {
            // The replay has to hold the body as it was. One it holds as the step leaves it
            // already has the change, from an earlier feature.
            before.replayed.iter().any(|got| {
                conflict(was, got).is_none() && (got.volume - old).abs() < (got.volume - new).abs()
            })
        })
        .map(|(_, old, new)| (old, new))
}

/// The bodies a step changes for certain in the source, with their volumes before and after it.
pub(crate) fn changed<'a>(
    before: &'a StoredStep,
    after: &'a StoredStep,
) -> impl Iterator<Item = (&'a MeasuredBody, f64, f64)> {
    // A state short of the last changes of the step before would show them as this step's.
    let bodies: &[MeasuredBody] = if before.may_be_short {
        &[]
    } else {
        before.bodies.as_slice()
    };
    bodies.iter().filter_map(move |was| {
        // A body only one side holds may be one the reader left out of the other.
        let is = after.bodies.iter().find(|is| is.id == was.id)?;
        let ((old, old_error), (new, new_error)) = (was.volume?, is.volume?);
        let least = old_error.max(0.0)
            + new_error.max(0.0)
            + crate::tolerances::STEP_CHANGE_RELATIVE * old.abs().max(new.abs());
        ((old - new).abs() > least).then_some((was, old, new))
    })
}

/// Whether two measurements of a replay show the same bodies.
pub(crate) fn unchanged(before: &[Replayed], after: &[Replayed]) -> bool {
    let (share, distance) = crate::tolerances::STEP_IDLE;
    !before.is_empty()
        && before.len() == after.len()
        && before.iter().zip(after).all(|(a, b)| {
            let most = share * a.volume.abs().max(b.volume.abs());
            within((a.volume - b.volume).abs(), most)
                && within(furthest(a.bounds, b.bounds), distance)
        })
}

/// Finds stored body `index` a free replayed body it fits, moving earlier ones to other bodies
/// they fit when that frees one.
fn place(
    index: usize,
    fits: &[Vec<usize>],
    taken: &mut [Option<usize>],
    seen: &mut [bool],
) -> bool {
    for slot in fits.get(index).into_iter().flatten() {
        match seen.get_mut(*slot) {
            Some(seen) if !*seen => *seen = true,
            _ => continue,
        }
        let holder = taken.get(*slot).copied().flatten();
        if holder.is_none_or(|holder| place(holder, fits, taken, seen)) {
            if let Some(entry) = taken.get_mut(*slot) {
                *entry = Some(index);
            }
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
    use super::*;
    use dutchman_core::design_history::states::measures::StoredArea;

    const PLACE: Agreement = Agreement::Matches { shape: false };
    const SHAPE: Agreement = Agreement::Matches { shape: true };

    #[test]
    fn a_filled_hole_too_small_to_weigh_shows_in_the_face_count() {
        // A 100 by 100 mm plate with a 1 mm hole, filled by the replay.
        let (mut stored, mut replayed) = cube_at(0.0);
        stored.volume = Some((99_999.2, 0.001));
        replayed.volume = 100_000.0;
        stored.faces = Some((7, 7));
        let state = |body: &MeasuredBody| StoredStep {
            bodies: vec![body.clone()],
            counted: true,
            complete: true,
            may_be_short: false,
        };
        assert!(!proves_holes(&state(&stored), &[replayed]));
        assert!(!equal_solids(
            &[Replayed {
                faces: Some(7),
                ..replayed
            }],
            &[replayed]
        ));
        assert!(equal_solids(&[replayed], &[replayed]));
        // A face count either side doesn't say proves nothing.
        let unknown = Replayed {
            faces: None,
            ..replayed
        };
        assert!(!equal_solids(&[unknown], &[replayed]));
        assert!(!equal_solids(&[replayed], &[unknown]));
        stored.faces = None;
        assert!(!proves_holes(&state(&stored), &[replayed]));
        stored.faces = Some((6, 7));
        assert!(!proves_holes(&state(&stored), &[replayed]));
        stored.faces = Some((6, 6));
        assert!(proves_holes(&state(&stored), &[replayed]));
    }

    #[test]
    fn a_pattern_of_unknown_compute_option_stays_only_where_a_stored_state_bears_it_out() {
        // A through-all bolt circle is row 2, written as the pattern with id 7.
        let mut history = crate::history::History::default();
        history
            .copies_unknown
            .insert(7, "f3d:design:feature#3".to_owned());
        history.sources.insert(7, 2);
        let (stored, replayed) = cube_at(0.0);
        let step = StoredStep {
            bodies: vec![stored],
            counted: true,
            complete: true,
            may_be_short: false,
        };
        let proven = |replay: &[Replayed]| -> std::collections::BTreeSet<usize> {
            proves_holes(&step, replay)
                .then_some(2)
                .into_iter()
                .collect()
        };
        assert!(history.unproven_copies(&proven(&[replayed])).is_empty());
        // A to-next seed that ends elsewhere per instance leaves another volume.
        let differs = Replayed {
            volume: 900.0,
            ..replayed
        };
        assert_eq!(
            history.unproven_copies(&proven(&[differs])),
            ["f3d:design:feature#3"]
        );
        // No state is stored after the step.
        assert_eq!(
            history.unproven_copies(&Default::default()),
            ["f3d:design:feature#3"]
        );
    }

    fn cube_at(x: f64) -> (MeasuredBody, Replayed) {
        let bounds = ([x, 0.0, 0.0], [x + 10.0, 10.0, 10.0]);
        (
            MeasuredBody {
                id: format!("synthetic:body#{x}"),
                bounds: Some(StoredBox {
                    outer: bounds,
                    inner: Some(bounds),
                }),
                faces: Some((6, 6)),
                volume: Some((1000.0, 0.001)),
                centroid: Some(([x + 5.0, 5.0, 5.0], 1e-6)),
                area: Some(StoredArea {
                    value: 600.0,
                    declared: false,
                    bounds: Some(bounds),
                    faces: Some((6, 6)),
                }),
                pieces: 1,
                as_it_ends: false,
            },
            Replayed {
                bounds,
                faces: Some(6),
                all_faces: Some(6),
                volume: 1000.0,
                area: Some(600.0),
                centroid: Some([x + 5.0, 5.0, 5.0]),
            },
        )
    }

    fn against(stored: &[MeasuredBody], replayed: &[Replayed]) -> Agreement {
        let step = StoredStep {
            bodies: stored.to_vec(),
            counted: true,
            complete: true,
            may_be_short: false,
        };
        compare(&step, replayed)
    }

    fn why(agreement: Agreement) -> String {
        match agreement {
            Agreement::Differs(why) => why,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_box_with_the_same_center_and_another_size_differs() {
        let (want, got) = cube_at(0.0);
        assert_eq!(against(std::slice::from_ref(&want), &[got]), SHAPE);
        // The center comparison alone let this pass.
        let mut taller = got;
        taller.bounds = ([0.0, 0.0, -5.0], [10.0, 10.0, 15.0]);
        assert!(why(against(&[want], &[taller])).contains("box is 5.0 mm off"));
    }

    #[test]
    fn a_loose_stored_box_refutes_but_never_confirms() {
        let (mut want, got) = cube_at(0.0);
        // The body is somewhere inside a larger box and reaches at least a smaller one.
        want.bounds = Some(StoredBox {
            outer: ([-5.0; 3], [15.0; 3]),
            inner: Some(([2.0; 3], [8.0; 3])),
        });
        let stored = [want];
        assert_eq!(against(&stored, &[got]), Agreement::Compatible);
        let mut outside = got;
        outside.bounds = ([0.0; 3], [10.0, 10.0, 30.0]);
        assert!(why(against(&stored, &[outside])).contains("15.0 mm off"));
        let mut short = got;
        short.bounds = ([0.0; 3], [10.0, 10.0, 4.0]);
        assert!(why(against(&stored, &[short])).contains("4.0 mm off"));
    }

    #[test]
    fn an_unmeasured_stored_body_is_counted_but_never_a_match() {
        let (want, got) = cube_at(0.0);
        let unmeasured = MeasuredBody {
            id: "synthetic:body#unmeasured".to_owned(),
            bounds: None,
            faces: None,
            volume: None,
            centroid: None,
            area: None,
            pieces: 1,
            as_it_ends: false,
        };
        let (_, far) = cube_at(50.0);
        let stored = [want, unmeasured.clone()];
        assert_eq!(against(&stored, &[got, far]), Agreement::Compatible);
        assert!(why(against(&stored, &[got])).contains("1 body where the source has 2 bodies"));
        // The measured body still has to be there.
        assert!(why(against(&stored, &[far, far])).contains("mm off"));
        // With nothing measured, nothing was compared.
        assert_eq!(against(&[unmeasured], &[got]), Agreement::Unknown);
    }

    #[test]
    fn a_count_the_reader_calls_incomplete_is_no_difference() {
        let (want, got) = cube_at(0.0);
        let (other, _) = cube_at(50.0);
        let mut step = StoredStep {
            bodies: vec![want, other],
            counted: false,
            complete: false,
            may_be_short: false,
        };
        assert_eq!(compare(&step, &[got]), Agreement::Unknown);
        step.bodies.pop();
        // What both sides hold is still compared, but the step may have made the missing body.
        assert_eq!(compare(&step, &[got]), PLACE);
        // The same where only what the count proves is known.
        step.counted = true;
        assert_eq!(compare(&step, &[got]), PLACE);
        step.complete = true;
        assert_eq!(compare(&step, &[got]), SHAPE);
    }

    #[test]
    fn more_replayed_bodies_than_stored_ones_neither_differ_nor_confirm() {
        let (want, got) = cube_at(0.0);
        let (_, far) = cube_at(50.0);
        assert_eq!(against(&[want], &[far, got]), PLACE);
        assert_eq!(against(&[], &[got]), Agreement::Unknown);
    }

    #[test]
    fn a_face_count_can_withhold_a_match_but_not_refute() {
        // Two kernels can cut one shape into faces in their own ways, so with the box, the volume
        // and the center of mass alike a count proves no difference.
        let (mut want, mut got) = cube_at(0.0);
        got.faces = Some(9);
        assert_eq!(against(std::slice::from_ref(&want), &[got]), PLACE);
        // Nine stored faces, two of them pieces of one surface, count as eight or nine.
        want.faces = Some((8, 9));
        assert_eq!(against(std::slice::from_ref(&want), &[got]), SHAPE);
        // A free-form face leaves the count unknown.
        got.faces = None;
        assert_eq!(against(&[want], &[got]), SHAPE);
    }

    #[test]
    fn a_pocket_of_the_wrong_depth_or_in_the_wrong_place_differs() {
        // A 4 x 4 mm pocket in the cube, 6 mm deep in the source: box and face count say nothing
        // about its depth or its place.
        let pocket = |x: f64, depth: f64| {
            let gone = 16.0 * depth;
            let volume = 1000.0 - gone;
            let center = |whole: f64, at: f64| (1000.0 * whole - gone * at) / volume;
            (
                volume,
                [center(5.0, x), 5.0, center(5.0, 10.0 - depth / 2.0)],
            )
        };
        let (mut want, mut got) = cube_at(0.0);
        want.faces = Some((11, 11));
        got.faces = Some(11);
        let (volume, center) = pocket(5.0, 6.0);
        want.volume = Some((volume, 0.001));
        want.centroid = Some((center, 1e-6));
        let mut with = |x: f64, depth: f64| {
            let (volume, center) = pocket(x, depth);
            got.volume = volume;
            got.centroid = Some(center);
            against(std::slice::from_ref(&want), &[got])
        };
        assert_eq!(with(5.0, 6.0), SHAPE);
        assert!(why(with(5.0, 3.0)).contains("volume is 952.000000 mm³"));
        assert!(why(with(3.0, 6.0)).contains("center of mass is 0.21 mm off"));
        // Without a center of mass on both sides the place of the pocket stays unproven.
        got.volume = volume;
        got.centroid = None;
        assert_eq!(against(&[want], &[got]), PLACE);
    }

    #[test]
    fn a_stored_body_of_several_pieces_is_never_a_certain_difference() {
        let (mut want, left) = cube_at(0.0);
        let (_, right) = cube_at(50.0);
        let both = ([0.0; 3], [60.0, 10.0, 10.0]);
        want.bounds = Some(StoredBox {
            outer: both,
            inner: Some(both),
        });
        want.volume = Some((2000.0, 0.001));
        want.centroid = Some(([30.0, 5.0, 5.0], 1e-6));
        want.pieces = 2;
        // STEP brings the two pieces in as bodies of their own.
        assert_eq!(against(&[want.clone()], &[left, right]), Agreement::Unknown);
        let mut one = left;
        one.bounds = both;
        one.volume = 2000.0;
        one.faces = Some(6);
        one.centroid = Some([30.0, 5.0, 5.0]);
        assert_eq!(against(&[want], &[one]), SHAPE);
    }

    #[test]
    fn material_a_fillet_deletes_inside_the_box_differs_by_volume() {
        let (mut want, mut got) = cube_at(0.0);
        // Free-form faces, so the counts can't tell; the box is unchanged.
        want.faces = None;
        want.volume = Some((995.0, 0.001));
        got.volume = 700.0;
        let differs = why(against(std::slice::from_ref(&want), &[got]));
        assert!(differs.contains("volume is 700.000000 mm³, the source's 995.000000 mm³"));
        // Within the mesh's own error.
        got.volume = 995.05;
        assert_eq!(against(&[want], &[got]), SHAPE);
    }

    #[test]
    fn a_hole_in_the_wrong_place_of_a_thin_plate_is_not_confirmed() {
        // A 300 x 200 x 3 mm plate with a 10 mm hole. The mesh's allowance is larger than the
        // hole, so neither its place nor its size can refute.
        let gone = std::f64::consts::PI * 25.0 * 3.0;
        let bounds = ([0.0; 3], [300.0, 200.0, 3.0]);
        let plate = |x: f64, gone: f64| {
            let volume = 180_000.0 - gone;
            let at = (180_000.0 * 150.0 - gone * x) / volume;
            (volume, [at, 100.0, 1.5])
        };
        let (mut want, mut got) = cube_at(0.0);
        want.bounds = Some(StoredBox {
            outer: bounds,
            inner: Some(bounds),
        });
        want.faces = Some((7, 7));
        got.bounds = bounds;
        got.faces = Some(7);
        got.area = Some(122_937.2);
        let (volume, center) = plate(100.0, gone);
        want.volume = Some((volume, 0.001));
        want.centroid = Some((center, 1e-6));
        let mut with = |x: f64, gone: f64| {
            let (volume, center) = plate(x, gone);
            got.volume = volume;
            got.centroid = Some(center);
            against(std::slice::from_ref(&want), &[got])
        };
        assert_eq!(with(100.0, gone), SHAPE);
        assert_eq!(with(200.0, gone), PLACE);
        // A hole half as deep, in the right place.
        assert_eq!(with(100.0, gone / 2.0), PLACE);
    }

    #[test]
    fn a_volume_with_a_large_error_refutes_but_never_confirms() {
        let (mut want, mut got) = cube_at(0.0);
        want.faces = None;
        want.volume = Some((1000.0, 100.0));
        // Close enough for its error, which is far above 1e-4 of the volume.
        got.volume = 950.0;
        assert_eq!(against(std::slice::from_ref(&want), &[got]), PLACE);
        got.volume = 500.0;
        assert!(why(against(&[want], &[got])).contains("volume is 500.000000"));
        assert!(exact_volume((1000.0, 0.1)) && !exact_volume((1000.0, 0.2)));
        assert!(!exact_volume((1000.0, f64::NAN)));
    }

    #[test]
    fn bodies_with_one_box_are_paired_by_what_tells_them_apart() {
        // Two bodies share a box. The first stored one fits both replayed bodies, the second
        // only one: pairing in order would leave it none.
        let (mut any, first) = cube_at(0.0);
        any.volume = None;
        any.centroid = None;
        let (six, _) = cube_at(0.0);
        let mut second = first;
        second.volume = 900.0;
        assert_eq!(against(&[any, six.clone()], &[first, second]), PLACE);
        why(against(&[six.clone(), six], &[first, second]));
    }

    #[test]
    fn a_replayed_body_solidcraft_could_not_measure_leaves_the_step_unknown() {
        let cube = serde_json::json!({"name": "Cube", "volume_mm3": 1000.0, "area_mm2": 600.0,
            "faces": 6, "bbox": {"min": [0, 0, 0], "max": [10, 10, 10]}});
        let bodies = |rows: Value| {
            let value = serde_json::json!({"bodies": rows, "timeline": []});
            parse(&value).ok().and_then(|eval| read(&eval))
        };
        let counted = |rows: Value| {
            let body = bodies(rows).unwrap()[0];
            (body.faces, body.all_faces)
        };
        assert_eq!(counted(serde_json::json!([cube])), (Some(6), Some(6)));
        let mut free_form = cube.clone();
        free_form["face_types"] = serde_json::json!({"plane": 5, "other": 1});
        // SolidCraft names a torus so as well, and still counts its pieces once.
        assert_eq!(counted(serde_json::json!([free_form])), (None, Some(6)));
        let mut mesh = cube.clone();
        mesh["face_types"] = serde_json::json!({"mesh": 6});
        assert_eq!(counted(serde_json::json!([mesh])), (None, None));
        let mut boxless = cube.clone();
        boxless.as_object_mut().unwrap().remove("bbox");
        assert!(bodies(serde_json::json!([cube, boxless])).is_none());
        let mut failed = cube.clone();
        failed["error"] = serde_json::json!("nonpositive mass or volume");
        assert!(bodies(serde_json::json!([cube, failed])).is_none());
    }

    /// A stored body with a face whose direction nothing confirms, and the replayed body it is:
    /// a torus among its six faces, and an area of `area` mm².
    fn unconfirmed(area: f64) -> (MeasuredBody, Replayed) {
        let (want, got) = cube_at(0.0);
        (
            MeasuredBody {
                id: format!("synthetic:body#{area}"),
                bounds: None,
                faces: None,
                volume: None,
                centroid: None,
                area: Some(StoredArea {
                    value: area,
                    declared: true,
                    bounds: Some(got.bounds),
                    faces: Some((5, 6)),
                }),
                ..want
            },
            Replayed {
                faces: None,
                area: Some(area),
                ..got
            },
        )
    }

    #[test]
    fn an_area_that_agrees_keeps_a_step_and_never_confirms_it() {
        let (want, got) = unconfirmed(600.0);
        let stored = [want];
        assert_eq!(against(&stored, &[got]), Agreement::Compatible);
        // Compared without conflict, so the steps up to there stay.
        let steps = [
            against(&stored, &[got]),
            against(&stored, &[got]),
            differs(),
            SHAPE,
        ];
        assert_eq!(cut_of(&steps, &[]), Some((2, 2)));
        let step = StoredStep {
            bodies: stored.to_vec(),
            counted: true,
            complete: true,
            may_be_short: false,
        };
        assert!(!shows_the_same(&step, &[got]) && !proves_holes(&step, &[got]));
    }

    #[test]
    fn an_area_that_does_not_agree_says_nothing() {
        let (want, got) = unconfirmed(600.0);
        let with = |change: &dyn Fn(&mut Replayed)| {
            let mut got = got;
            change(&mut got);
            against(std::slice::from_ref(&want), &[got])
        };
        // Within a millionth, and a ten-thousandth off.
        assert_eq!(
            with(&|got| got.area = Some(600.0005)),
            Agreement::Compatible
        );
        assert_eq!(with(&|got| got.area = Some(600.06)), Agreement::Unknown);
        assert_eq!(with(&|got| got.area = Some(f64::NAN)), Agreement::Unknown);
        assert_eq!(with(&|got| got.area = None), Agreement::Unknown);
        // As many faces as the source has with or without the pieces of one surface joined.
        assert_eq!(with(&|got| got.all_faces = Some(5)), Agreement::Compatible);
        assert_eq!(with(&|got| got.all_faces = Some(4)), Agreement::Unknown);
        assert_eq!(with(&|got| got.all_faces = Some(7)), Agreement::Unknown);
        assert_eq!(with(&|got| got.all_faces = None), Agreement::Unknown);
        // The same shape in another place, and one whose place isn't known.
        assert_eq!(
            with(&|got| got.bounds = cube_at(30.0).1.bounds),
            Agreement::Unknown
        );
        let mut placeless = want.clone();
        placeless.area.as_mut().unwrap().bounds = None;
        assert_eq!(against(&[placeless], &[got]), Agreement::Unknown);
        let mut unread = want;
        unread.area.as_mut().unwrap().faces = None;
        assert_eq!(against(&[unread], &[got]), Agreement::Unknown);
    }

    #[test]
    fn each_body_agrees_in_area_with_a_replayed_body_of_its_own() {
        let (small, one) = unconfirmed(600.0);
        let (large, two) = unconfirmed(700.0);
        let stored = [small.clone(), large];
        assert_eq!(against(&stored, &[two, one]), Agreement::Compatible);
        // One replayed body doesn't stand for two stored ones.
        assert_eq!(
            against(&[small.clone(), small], &[one, two]),
            Agreement::Unknown
        );
    }

    #[test]
    fn every_body_without_a_box_has_to_agree_in_what_is_known_of_it() {
        // One body has a volume and no box, the other only an area.
        let (sound, far) = cube_at(50.0);
        let sound = MeasuredBody {
            bounds: None,
            centroid: None,
            ..sound
        };
        let (open, got) = unconfirmed(700.0);
        let replay = [got, far];
        // The first fits both replayed bodies, and has to leave the one the second needs.
        assert_eq!(
            against(&[sound.clone(), open.clone()], &replay),
            Agreement::Compatible
        );
        // The area of one body doesn't excuse the volume of another.
        let mut other = sound.clone();
        other.volume = Some((900.0, 0.001));
        assert!(why(against(&[other, open.clone()], &replay)).contains("volume is 1000"));
        // Nor does it stand for a body of which nothing is known, or whose own area is off.
        let mut unknown = open.clone();
        unknown.area = None;
        assert_eq!(
            against(&[open.clone(), unknown], &replay),
            Agreement::Unknown
        );
        let (off, _) = unconfirmed(650.0);
        assert_eq!(against(&[open, off], &replay), Agreement::Unknown);
    }

    #[test]
    fn a_stored_volume_decides_without_the_area() {
        let (mut want, mut got) = unconfirmed(600.0);
        want.volume = Some((900.0, 0.001));
        assert!(why(against(std::slice::from_ref(&want), &[got])).contains("volume is 1000"));
        // A volume that agrees without a box or a center has never been enough.
        want.volume = Some((1000.0, 0.001));
        assert_eq!(
            against(std::slice::from_ref(&want), &[got]),
            Agreement::Unknown
        );
        // With the box, an area that is off changes nothing.
        let (whole, _) = cube_at(0.0);
        got.area = Some(700.0);
        got.faces = Some(6);
        assert_eq!(against(&[whole], &[got]), SHAPE);
    }

    /// [`idle`] for a step that takes `stored` and `replayed` from their first to their second.
    fn idle_between(
        stored: [&[MeasuredBody]; 2],
        replayed: [&[Replayed]; 2],
        short: bool,
    ) -> Option<(f64, f64)> {
        let [before, after] = stored.map(|bodies| StoredStep {
            bodies: bodies.to_vec(),
            counted: true,
            complete: true,
            may_be_short: false,
        });
        let before = StoredStep {
            may_be_short: short,
            ..before
        };
        let [was, is] = replayed;
        idle(
            Side {
                stored: &before,
                replayed: was,
            },
            Side {
                stored: &after,
                replayed: is,
            },
        )
    }

    #[test]
    fn a_step_that_changes_only_the_source_is_idle() {
        let (first, one) = cube_at(0.0);
        let (second, two) = cube_at(50.0);
        let mut cut = first.clone();
        // Far below what tells a replayed volume from a stored one.
        cut.volume = Some((999.99, 0.001));
        let before = [first.clone(), second.clone()];
        let after = [cut, second.clone()];
        let replay = [one, two];
        assert_eq!(against(&after, &replay), SHAPE);
        let found = idle_between([&before, &after], [&replay, &replay], false);
        assert_eq!(found, Some((1000.0, 999.99)));
        // The source changes nothing either.
        assert_eq!(
            idle_between([&before, &before], [&replay, &replay], false),
            None
        );
        // The replay changes a body, right or wrong: the other comparison judges that.
        let mut other = two;
        other.volume = 999.99;
        assert_eq!(
            idle_between([&before, &after], [&replay, &[one, other]], false),
            None
        );
        // The state before may lack the last changes of the step before.
        assert_eq!(
            idle_between([&before, &after], [&replay, &replay], true),
            None
        );
    }

    #[test]
    fn what_is_not_certain_makes_no_step_idle() {
        let (was, got) = cube_at(0.0);
        let with = |volume: Option<(f64, f64)>| MeasuredBody {
            volume,
            ..was.clone()
        };
        let idle_with = |is: MeasuredBody, got: Replayed| {
            idle_between([std::slice::from_ref(&was), &[is]], [&[got], &[got]], false)
        };
        assert!(idle_with(with(Some((900.0, 0.001))), got).is_some());
        // Not measured, or within the errors stated for the two volumes.
        assert_eq!(idle_with(with(None), got), None);
        assert_eq!(idle_with(with(Some((999.0, 1.0))), got), None);
        assert_eq!(idle_with(with(Some((f64::NAN, 0.0))), got), None);
        // A body with another id may be another body.
        let mut renamed = with(Some((900.0, 0.001)));
        renamed.id = "synthetic:body#renamed".to_owned();
        assert_eq!(idle_with(renamed, got), None);
        // The replay had the change before the step.
        let mut early = got;
        early.volume = 999.95;
        assert_eq!(idle_with(with(Some((999.95, 0.001))), early), None);
        // The replay doesn't hold the body at all.
        let (_, far) = cube_at(50.0);
        assert_eq!(idle_with(with(Some((900.0, 0.001))), far), None);
    }

    fn differs() -> Agreement {
        Agreement::Differs("synthetic".to_owned())
    }

    /// Where `steps` have to stop, with those at `short` possibly short of their last changes.
    fn cut_of(steps: &[Agreement], short: &[usize]) -> Option<(usize, usize)> {
        cut(steps, |at| short.contains(&at), |_| false).map(|cut| (cut.before, cut.differs))
    }

    #[test]
    fn a_history_stops_after_the_last_step_that_was_compared() {
        use Agreement::{Compatible, Unknown};
        assert_eq!(cut_of(&[SHAPE, Unknown, Compatible], &[]), None);
        assert_eq!(cut_of(&[SHAPE, SHAPE, differs()], &[]), Some((2, 2)));
        // Nothing checked the steps in between: the difference may already be in them.
        let unchecked = [SHAPE, Unknown, Unknown, differs()];
        assert_eq!(cut_of(&unchecked, &[]), Some((1, 3)));
        assert_eq!(cut_of(&[Unknown, differs()], &[]), Some((0, 1)));
        // Compared without conflict is enough to keep a step.
        let compared = [Unknown, Compatible, Unknown, differs()];
        assert_eq!(cut_of(&compared, &[]), Some((2, 3)));
        // An import is the source's own body.
        let steps = [Unknown, Unknown, differs()];
        let import = cut(&steps, |_| false, |at| at == 0).unwrap();
        assert_eq!((import.before, import.differs), (1, 2));
    }

    #[test]
    fn a_later_step_that_agrees_does_not_excuse_a_difference() {
        // The source extrudes 10 mm and the replay 14 mm, and a cut trims both to 8 mm: the
        // finished body agrees, and the depth is still wrong.
        assert_eq!(cut_of(&[SHAPE, differs(), SHAPE], &[]), Some((1, 1)));
        assert_eq!(
            cut_of(&[differs(), Agreement::Unknown, SHAPE], &[]),
            Some((0, 0))
        );
    }

    #[test]
    fn a_difference_at_a_state_that_may_be_short_needs_the_next_step_to_agree_with_it() {
        use Agreement::Unknown;
        // A pattern whose stored state lacks its last instance: gone at the next step.
        assert_eq!(cut_of(&[SHAPE, differs(), SHAPE], &[1]), None);
        // Still there at the next step that says anything.
        assert_eq!(cut_of(&[SHAPE, differs(), differs()], &[1]), Some((1, 1)));
        let later = [SHAPE, differs(), Unknown, differs()];
        assert_eq!(cut_of(&later, &[1]), Some((1, 1)));
        // Nothing after it says anything.
        assert_eq!(cut_of(&[SHAPE, differs()], &[1]), None);
        assert_eq!(cut_of(&[SHAPE, differs(), Unknown], &[1]), None);
        // Two in a row settle nothing between themselves.
        assert_eq!(cut_of(&[SHAPE, differs(), differs()], &[1, 2]), None);
        let settled = [SHAPE, differs(), differs(), differs()];
        assert_eq!(cut_of(&settled, &[1, 2]), Some((1, 1)));
        // One that doesn't count leaves the later ones as they are.
        let mixed = [SHAPE, differs(), SHAPE, differs(), Unknown, differs()];
        assert_eq!(cut_of(&mixed, &[1]), Some((3, 3)));
    }

    /// The steps `search` launches for a replay that agrees everywhere, in order.
    fn launched(count: usize, budget: usize) -> Vec<usize> {
        let found = search(count, budget, |_| false, |_| SHAPE);
        found.into_iter().map(|(at, _)| at).collect()
    }

    #[test]
    fn single_launches_look_for_the_last_step_that_agrees() {
        // While the last steps agree, they are taken in turn.
        assert_eq!(launched(3, 16), [2, 1, 0]);
        assert_eq!(launched(100, 4), [99, 98, 97, 96]);
        assert_eq!(launched(0, 16), Vec::<usize>::new());
        // From the first that differs on, the rest is halved. Where the replay went wrong is
        // found far beyond the last 16 steps.
        for wrong in 0..200 {
            let found = search(
                200,
                16,
                |_| false,
                |at| if at >= wrong { differs() } else { SHAPE },
            );
            assert!(found.len() <= 16);
            let mut steps = vec![Agreement::Unknown; 200];
            for (at, agreement) in found {
                steps[at] = agreement;
            }
            assert_eq!(cut_of(&steps, &[]), Some((wrong, wrong)));
        }
    }

    #[test]
    fn a_search_leaves_steps_behind_that_say_nothing() {
        // Step 3 can't be measured, so the cut goes before it although step 4 is the wrong one.
        let launch = |at: usize| match at {
            0..=2 => SHAPE,
            3 => Agreement::Unknown,
            _ => differs(),
        };
        let mut steps = vec![Agreement::Unknown; 8];
        for (at, agreement) in search(8, 16, |_| false, launch) {
            steps[at] = agreement;
        }
        assert_eq!(cut_of(&steps, &[]).map(|(before, _)| before), Some(3));
        // A last step that may be short doesn't start the halving: the one before it is next.
        let short = search(8, 2, |at| at == 7, |_| differs());
        let order: Vec<usize> = short.into_iter().map(|(at, _)| at).collect();
        assert_eq!(order, [7, 6]);
    }

    #[test]
    fn a_search_keeps_the_steps_that_agree_only_in_area() {
        let (want, got) = unconfirmed(600.0);
        let stored = [want];
        // The first step that differs is found by halving, over steps no volume is known for.
        for wrong in 0..40 {
            let found = search(
                40,
                16,
                |_| false,
                |at| {
                    if at >= wrong {
                        differs()
                    } else {
                        against(&stored, &[got])
                    }
                },
            );
            let mut steps = vec![Agreement::Unknown; 40];
            for (at, agreement) in found {
                steps[at] = agreement;
            }
            assert_eq!(cut_of(&steps, &[]), Some((wrong, wrong)));
        }
    }
}
