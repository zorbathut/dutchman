//! Compares the bodies of a replay with the bodies the source stores after the same feature:
//! both corners of every box, the face count, and the volume where the source's was measured.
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
    pub(crate) volume: f64,
    pub(crate) area: Option<f64>,
    pub(crate) centroid: Option<[f64; 3]>,
    /// It has flat faces only, which SolidCraft's mesh follows exactly.
    pub(crate) flat: bool,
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
    /// Nothing conflicts, but one replayed body holds several of the stored ones, and only those
    /// taken together agree with it. That confirms neither this step nor a later one: an error
    /// that moves material between the bodies hardly shows.
    Together {
        /// How many it holds.
        why: String,
        /// What tells the two apart when the bodies are counted.
        apart: String,
    },
    /// What tells the two apart.
    Differs(String),
}

impl Agreement {
    /// Whether anything was compared and nothing conflicts.
    fn agrees(&self) -> bool {
        matches!(
            self,
            Self::Compatible | Self::Matches { .. } | Self::Together { .. }
        )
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
/// `budget`: from the last step back while they agree. Once one differs for certain, or agrees
/// only with several bodies taken together, the steps before it are halved instead, to find the last
/// one that agrees by itself: the history may have to stop there. `short`: see [`standing`].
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
        let ends = match agreement {
            Agreement::Differs(_) => !short(at),
            Agreement::Together { .. } => true,
            _ => false,
        };
        found.push((at, agreement));
        if ends {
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
        if agreement.agrees() && !matches!(agreement, Agreement::Together { .. }) {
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
            let own_way = ["other", "mesh"].into_iter().any(|kind| {
                row.get("face_types")
                    .and_then(|kinds| kinds.get(kind))
                    .and_then(Value::as_u64)
                    .is_some_and(|count| count > 0)
            });
            Some(Replayed {
                bounds: body.bounds?,
                faces: body.faces.filter(|_| !own_way),
                volume: body.volume,
                area: body.area,
                centroid: super::evidence::vector(row.get("center_of_mass")),
                flat: row
                    .get("face_types")
                    .and_then(Value::as_object)
                    .is_some_and(|kinds| {
                        kinds.contains_key("plane")
                            && kinds
                                .iter()
                                .all(|(kind, count)| kind == "plane" || count.as_u64() == Some(0))
                    }),
            })
        })
        .collect()
}

/// The bodies of `design` as SolidCraft replays it, or why it can't say.
pub(crate) fn replay(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    design: &[u8],
) -> Result<Vec<Replayed>, String> {
    match evaluate(cli, timeout, "prefix", design)? {
        Evaluation::Done(eval) => read(&eval).ok_or_else(|| unread(&eval)),
        Evaluation::Failed(why) => Err(why),
    }
}

/// Why [`read`] gives no bodies: the feature that failed, or a body without measurements.
fn unread(eval: &Eval) -> String {
    if let Some(Outcome::Differs(why) | Outcome::Unverified(why)) = timeline_outcome(eval) {
        return why;
    }
    let unmeasured = "SolidCraft could not measure every body";
    let rows = eval.raw.get("bodies").and_then(Value::as_array);
    let error = rows.into_iter().flatten().find_map(|row| {
        let why = row.get("error").and_then(Value::as_str)?;
        (!why.is_empty()).then_some(why)
    });
    error.map_or_else(
        || unmeasured.to_owned(),
        |why| format!("{unmeasured}: {why}"),
    )
}

/// How far a box corner may be off: the allowance for a box the source states exactly.
fn allowance(bounds: Corners) -> f64 {
    let (minimum, share) = crate::tolerances::STORED_EXACT;
    (diagonal(bounds) * share).max(minimum)
}

/// The stored box, when it is known closely enough to prove where the body is: the box around
/// the body and the box it reaches are the same within the allowance.
pub(crate) fn exact_box(stored: &StoredBox) -> Option<Corners> {
    let inner = stored.inner?;
    let gap = furthest(stored.outer, inner);
    (gap <= allowance(stored.outer)).then_some(stored.outer)
}

/// Whether a stored volume is known well enough to decide how a step is written: its whole error
/// is within what two volumes of one shape may differ by. A looser one can still refute.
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

/// How much of a stored volume the file may leave open for it still to confirm a shape. On small
/// and thin bodies the tolerances Fusion states come to between 1e-4 and 3.4e-4.
const OPEN_VOLUME: f64 = 1e-3;

/// Whether the two agree in every measure of their shape, all of them known closely enough.
fn same_shape(want: &MeasuredBody, got: &Replayed) -> bool {
    let faces = match (want.faces, got.faces) {
        (Some((joined, stored)), Some(faces)) => (joined..=stored).contains(&faces),
        _ => true,
    };
    // The mesh's own allowance is right to refute with. On a thin part it is larger than a hole,
    // so only measures that agree as closely as those of a whole replay confirm. The shape is
    // compared as it is stored: what the file leaves open about it only has to stay small, so
    // that a badly closed body confirms nothing.
    let volume = want.volume.is_some_and(|(volume, error)| {
        let most = VOLUME_TOLERANCE * volume.abs().max(got.volume.abs());
        within(want.volume_computing, most)
            && within(error, OPEN_VOLUME * volume.abs())
            && within((volume - got.volume).abs(), most)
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
        (Ok(want), Ok(got)) => equal_solids(&want, &got),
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

/// How far the replay may be off in what a step changes, as a share of that change: with flat
/// faces only, and with others, which SolidCraft's mesh follows less closely.
const CHANGE_SHARE: (f64, f64) = (1e-3, 1e-2);

/// The smallest change that shows, as a share of the volume of the bodies.
const LEAST_CHANGE: f64 = 1e-9;

/// What the bodies stored after a step say of the replay's there.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Verdict {
    Confirms,
    /// They aren't known closely enough, or may not be all that the step left.
    Silent,
    Refutes(String),
}

/// What was there before a step.
pub(crate) enum Before<'a> {
    /// No body: it is the first step.
    Nothing,
    Stored(&'a StoredStep),
    /// The bodies the replay has there.
    Replayed(&'a [Replayed]),
}

/// The volume of a body and its center.
type Solid = (f64, [f64; 3]);

/// Several bodies taken together: their volume, that times the distance of their center from a
/// fixed point, and how far the volume may be off by the way it was computed.
#[derive(Clone, Copy)]
struct Sums {
    volume: f64,
    moment: [f64; 3],
    loose: f64,
}

fn sums(bodies: &[Solid], loose: f64, from: [f64; 3]) -> Sums {
    let mut all = Sums {
        volume: 0.0,
        moment: [0.0; 3],
        loose,
    };
    for (volume, center) in bodies {
        all.volume += volume;
        for ((sum, at), from) in all.moment.iter_mut().zip(center).zip(from) {
            *sum += volume * (at - from);
        }
    }
    all
}

/// The volume and the center of every body of a state that is certain to be whole, and how far
/// the volumes may be off by the way they were computed. `None` when one isn't known closely.
fn known(step: &StoredStep) -> Option<(Vec<Solid>, f64)> {
    if !step.complete || step.may_be_short || step.bodies.len() > MAX_BODIES {
        return None;
    }
    let mut loose = 0.0;
    let bodies = step
        .bodies
        .iter()
        .map(|body| {
            let size = diagonal(exact_box(body.bounds.as_ref()?)?);
            let (volume, open) = body.volume?;
            let (center, off) = body.centroid?;
            loose += body.volume_computing.max(0.0);
            (within(open, OPEN_VOLUME * volume.abs()) && within(off, position_allowance(size)))
                .then_some((volume, center))
        })
        .collect::<Option<Vec<_>>>()?;
    Some((bodies, loose))
}

/// Whether a state can say anything of a replay: it is certain to be whole, and every body in it
/// is known closely.
pub(crate) fn usable(step: &StoredStep) -> bool {
    !step.bodies.is_empty() && known(step).is_some()
}

fn measured(replayed: &[Replayed]) -> Option<Vec<Solid>> {
    replayed
        .iter()
        .map(|body| Some((body.volume, body.centroid?)))
        .collect()
}

/// Whether both sides count as many faces, as far as both do.
fn same_faces(stored: &StoredStep, replayed: &[Replayed]) -> bool {
    let of = |body: &MeasuredBody| body.faces;
    let stored = stored.bodies.iter().map(of).collect::<Option<Vec<_>>>();
    let got = replayed.iter().map(|body| body.faces);
    match (stored, got.collect::<Option<Vec<_>>>()) {
        (Some(stored), Some(got)) => {
            let sum = |counts: Vec<u64>| counts.into_iter().fold(0, u64::saturating_add);
            let (joined, single): (Vec<u64>, Vec<u64>) = stored.into_iter().unzip();
            (sum(joined)..=sum(single)).contains(&sum(got))
        }
        _ => true,
    }
}

/// The part of a [`Verdict`] that needs no look at what a step changes: `None` when nothing tells
/// the two apart, and both have the same number of bodies.
fn apart(after: &StoredStep, replayed: &[Replayed]) -> Option<Verdict> {
    // A state that may lack the step's last changes doesn't count against it either.
    if after.may_be_short {
        return Some(Verdict::Silent);
    }
    match compare(after, replayed) {
        Agreement::Differs(why) => Some(Verdict::Refutes(why)),
        Agreement::Matches { .. } if !usable(after) => Some(Verdict::Silent),
        Agreement::Matches { .. } if after.bodies.len() != replayed.len() => {
            Some(Verdict::Refutes(
                "the replay has more bodies than the file stores after the step".to_owned(),
            ))
        }
        Agreement::Matches { .. } => None,
        Agreement::Unknown | Agreement::Compatible | Agreement::Together { .. } => {
            Some(Verdict::Silent)
        }
    }
}

/// Whether the replay leaves what the source stores after a step, held against what the step
/// changes. On a large body a small cut in the wrong place is within what [`compare`] allows for
/// the whole body. The change is taken in volume, and in volume times distance, which moves with
/// its center. Both are sums, so a change that is wrong by the same on two opposite sides doesn't
/// show.
pub(crate) fn judge(before: &Before, after: &StoredStep, replayed: &[Replayed]) -> Verdict {
    if let Some(verdict) = apart(after, replayed) {
        return verdict;
    }
    let old = match before {
        Before::Nothing => Some((Vec::new(), 0.0)),
        Before::Stored(step) => known(step),
        Before::Replayed(bodies) => measured(bodies).map(|bodies| (bodies, 0.0)),
    };
    let (Some(old), Some(new), Some(got)) = (old, known(after), measured(replayed)) else {
        return Verdict::Silent;
    };
    // Distances count from the first body after the step, so that where the design lies in space
    // doesn't matter.
    let Some(from) = new.0.first().map(|(_, center)| *center) else {
        return Verdict::Silent;
    };
    let size = after
        .bodies
        .iter()
        .filter_map(|body| Some(diagonal(body.bounds.as_ref()?.outer)))
        .fold(0.0, f64::max);
    let old = sums(&old.0, old.1, from);
    let new = sums(&new.0, new.1, from);
    let got = sums(&got, 0.0, from);
    let length = |a: [f64; 3], b: [f64; 3]| diagonal((a, b));
    let change = (new.volume - old.volume).abs() * size + length(new.moment, old.moment);
    let whole = new.volume.abs().max(old.volume.abs()) * size;
    if within(change, LEAST_CHANGE * whole) {
        return Verdict::Refutes(
            "the step changes too little for the comparison to show it".to_owned(),
        );
    }
    let (flat, curved) = CHANGE_SHARE;
    let share = if replayed.iter().all(|body| body.flat) {
        flat
    } else {
        curved
    };
    let most = share * change;
    if !within((old.loose + new.loose) * size, most) {
        return Verdict::Silent;
    }
    let agrees = within((got.volume - new.volume).abs() * size, most)
        && within(length(got.moment, new.moment), most);
    if !agrees {
        Verdict::Refutes("the change the step makes differs from the one between the bodies the file stores before and after it".to_owned())
    } else if same_faces(after, replayed) {
        Verdict::Confirms
    } else {
        Verdict::Silent
    }
}

/// Whether the replay leaves what the source stores after a later step. That speaks for all the
/// steps up to there together.
pub(crate) fn judge_later(after: &StoredStep, replayed: &[Replayed]) -> Verdict {
    if let Some(verdict) = apart(after, replayed) {
        return verdict;
    }
    match compare(after, replayed) {
        Agreement::Matches { shape: true } => Verdict::Confirms,
        // Both sides are exact here, so what is off is no matter of measuring.
        _ if same_faces(after, replayed) && replayed.iter().all(|body| body.flat) => {
            Verdict::Refutes(
                "a body's volume or center of mass differs from the one the file stores there"
                    .to_owned(),
            )
        }
        _ => Verdict::Silent,
    }
}

/// Compares the bodies the source stores after a step with the replay's there. The source's
/// list can leave bodies out, so a replay with more is no difference. One with fewer is, unless
/// the number of stored bodies is no evidence. A stored body of several pieces can be several
/// bodies in the replay, since STEP brings each piece in by itself, so no difference is certain
/// with one. A state that may be short of its last changes excuses a difference already, so there
/// the bodies are only counted, and never taken together.
pub(crate) fn compare(stored: &StoredStep, replayed: &[Replayed]) -> Agreement {
    match compare_whole(stored, replayed) {
        Agreement::Differs(_) | Agreement::Together { .. }
            if stored.bodies.iter().any(|body| body.pieces > 1) =>
        {
            Agreement::Unknown
        }
        Agreement::Together { apart, .. } if stored.may_be_short => Agreement::Differs(apart),
        agreement => agreement,
    }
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
        let apart = format!(
            "the retained features give {} where the source has {} at the same point",
            count(replayed.len()),
            count(bodies.len())
        );
        return match held_together(bodies, replayed) {
            Some(held) => Agreement::Together {
                why: format!(
                    "one rebuilt body holds {} separate bodies of the source, which agree with it \
                     only taken together",
                    held.bodies.len()
                ),
                apart,
            },
            None => Agreement::Differs(apart),
        };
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
        return Agreement::Unknown;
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

/// Several stored bodies that one replayed body holds.
struct Held<'a> {
    bodies: Vec<&'a MeasuredBody>,
    /// Their measures taken together.
    whole: MeasuredBody,
    got: &'a Replayed,
}

/// The several of `bodies` that one body of `replayed` holds, when each other one has a replayed
/// body of its own. A join in SolidCraft keeps what it adds in the body it joins, also where the
/// two don't touch; Fusion stores a body for each. `None` unless every box is known, and the
/// volumes and centers of mass of those held together too, on both sides, and all of that agrees.
/// A body with a replayed one of its own is compared as ever: a volume or a center not known there
/// is no conflict.
fn held_together<'a>(bodies: &'a [MeasuredBody], replayed: &'a [Replayed]) -> Option<Held<'a>> {
    // A body without an exact box would fit anywhere.
    let known = |body: &MeasuredBody| {
        body.bounds
            .as_ref()
            .is_some_and(|bounds| exact_box(bounds).is_some())
    };
    if !bodies.iter().all(known) {
        return None;
    }
    let mut taken: Vec<Option<usize>> = vec![None; replayed.len()];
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
    let mut rest = Vec::new();
    for (index, want) in bodies.iter().enumerate() {
        if !place(index, &fits, &mut taken, &mut vec![false; replayed.len()]) {
            rest.push(want);
        }
    }
    let mut free = taken
        .iter()
        .zip(replayed)
        .filter(|(holder, _)| holder.is_none())
        .map(|(_, got)| got);
    let (Some(got), None) = (free.next(), free.next()) else {
        return None;
    };
    got.centroid?;
    let whole = together(&rest)?;
    conflict(&whole, got).is_none().then_some(Held {
        bodies: rest,
        whole,
        got,
    })
}

/// The measures of one of several bodies, each volume and center with its error.
struct Part {
    bounds: Corners,
    volume: (f64, f64),
    center: ([f64; 3], f64),
}

/// Several separate bodies measured as one. `None` for fewer than two, when a measure of one isn't
/// known closely, or when two of their boxes overlap: the bodies then may as well, and their
/// volumes don't add up.
fn together(bodies: &[&MeasuredBody]) -> Option<MeasuredBody> {
    let (mut low, mut high) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    let (mut volume, mut volume_error, mut volume_computing) = (0.0, 0.0, 0.0);
    let mut parts: Vec<Part> = Vec::new();
    for body in bodies {
        let bounds = exact_box(body.bounds.as_ref()?)?;
        if parts.iter().any(|other| overlap(other.bounds, bounds)) {
            return None;
        }
        let measured = body
            .volume
            .filter(|measured| measured.0 > 0.0 && exact_volume(*measured))?;
        let (center, center_error) = body
            .centroid
            .filter(|(_, error)| within(*error, position_allowance(diagonal(bounds))))?;
        for (side, at) in low.iter_mut().zip(bounds.0) {
            *side = side.min(at);
        }
        for (side, at) in high.iter_mut().zip(bounds.1) {
            *side = side.max(at);
        }
        volume += measured.0;
        volume_error += measured.1.max(0.0);
        volume_computing += body.volume_computing.max(0.0);
        parts.push(Part {
            bounds,
            volume: measured,
            center: (center, center_error.max(0.0)),
        });
    }
    if parts.len() < 2 || !volume.is_finite() {
        return None;
    }
    let mut center = [0.0; 3];
    for part in &parts {
        for (sum, at) in center.iter_mut().zip(part.center.0) {
            *sum += at * part.volume.0 / volume;
        }
    }
    // Each body moves the common center by its share of the volume, and by what its own volume
    // may be off, at its distance from there.
    let center_error: f64 = parts
        .iter()
        .map(|part| {
            let ((own, error), (at, at_error)) = (part.volume, part.center);
            (own * at_error + error.max(0.0) * super::center_distance(&at, &center)) / volume
        })
        .sum();
    Some(MeasuredBody {
        id: String::new(),
        bounds: Some(StoredBox {
            outer: (low, high),
            inner: Some((low, high)),
        }),
        faces: None,
        volume: Some((volume, volume_error)),
        centroid: Some((center, center_error)),
        volume_computing,
        pieces: bodies.iter().map(|body| body.pieces).sum(),
        as_it_ends: false,
    })
}

/// Whether two boxes share more than a side.
fn overlap(a: Corners, b: Corners) -> bool {
    let most = crate::tolerances::POSITION_MIN_MM;
    a.0.iter()
        .zip(a.1)
        .zip(b.0.iter().zip(b.1))
        .all(|((a_low, a_high), (b_low, b_high))| a_high.min(b_high) - a_low.max(*b_low) > most)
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
    // A replayed body that holds several stored ones shows a change of one in its whole volume.
    let held = (before.stored.bodies.len() > before.replayed.len())
        .then(|| held_together(&before.stored.bodies, before.replayed))
        .flatten();
    let nearer =
        |got: &Replayed, old: f64, new: f64| (got.volume - old).abs() < (got.volume - new).abs();
    changed(before.stored, after.stored)
        .find(|(was, old, new)| {
            // The replay has to hold the body as it was. One it holds as the step leaves it
            // already has the change, from an earlier feature.
            before
                .replayed
                .iter()
                .any(|got| conflict(was, got).is_none() && nearer(got, *old, *new))
                || held.as_ref().is_some_and(|held| {
                    let whole = held.whole.volume.map(|(volume, _)| volume);
                    held.bodies.iter().any(|body| body.id == was.id)
                        && whole.is_some_and(|whole| nearer(held.got, whole, whole - old + new))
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
fn unchanged(before: &[Replayed], after: &[Replayed]) -> bool {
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

    /// A block of 300 x 300 x 260 mm and a step that takes 10,000 mm³ from it.
    #[test]
    fn a_small_change_in_the_wrong_place_of_a_large_body_is_told() {
        let bounds = ([0.0; 3], [300.0, 300.0, 260.0]);
        let whole = 300.0 * 300.0 * 260.0;
        let block = |volume: f64, x: f64| MeasuredBody {
            bounds: Some(StoredBox {
                outer: bounds,
                inner: Some(bounds),
            }),
            volume: Some((volume, 0.0)),
            centroid: Some(([x, 150.0, 130.0], 0.0)),
            ..cube_at(0.0).0
        };
        let step = |body: MeasuredBody| StoredStep {
            bodies: vec![body],
            counted: true,
            complete: true,
            may_be_short: false,
        };
        // Where the center lies once 10,000 mm³ around `x` are gone.
        let left = whole - 10_000.0;
        let center = |x: f64| (whole * 150.0 - 10_000.0 * x) / left;
        let got = |x: f64| {
            [Replayed {
                bounds,
                faces: Some(6),
                volume: left,
                area: None,
                centroid: Some([center(x), 150.0, 130.0]),
                flat: true,
            }]
        };
        let (before, after) = (step(block(whole, 150.0)), step(block(left, center(50.0))));
        let judged = |before: &StoredStep, x: f64| judge(&Before::Stored(before), &after, &got(x));
        assert_eq!(judged(&before, 50.0), Verdict::Confirms);
        // For the body as a whole, a cut 50 mm away is still the same shape.
        let same = Agreement::Matches { shape: true };
        assert_eq!(compare(&after, &got(100.0)), same);
        assert_eq!(judge_later(&after, &got(100.0)), Verdict::Confirms);
        for wrong in [40.0, 55.0, 100.0] {
            assert!(matches!(judged(&before, wrong), Verdict::Refutes(_)));
        }
        // A state before that may lack its last changes, or bodies, shows no change.
        let mut short = before.clone();
        short.may_be_short = true;
        let mut open = before.clone();
        open.complete = false;
        for before in [short.clone(), open] {
            assert_eq!(judged(&before, 50.0), Verdict::Silent);
        }
        // Nor does one after it speak for or against the step.
        for x in [50.0, 100.0] {
            assert_eq!(judge(&Before::Nothing, &short, &got(x)), Verdict::Silent);
        }
        let why = format!("{:?}", judged(&after, 50.0));
        assert!(why.contains("changes too little"), "{why}");
        assert_eq!(
            judge(&Before::Nothing, &after, &got(50.0)),
            Verdict::Confirms
        );
    }

    /// A plate of 400 x 200 x 10 mm and what a pocket of `volume` mm³ around `x` leaves of it, as
    /// stored and as SolidCraft measures it, with the plate's area.
    fn pocketed(volume: f64, x: f64) -> (MeasuredBody, Replayed) {
        let bounds = ([0.0; 3], [400.0, 200.0, 10.0]);
        let left = 800_000.0 - volume;
        let center = [(800_000.0 * 200.0 - volume * x) / left, 100.0, 5.0];
        let (body, replayed) = cube_at(0.0);
        (
            MeasuredBody {
                bounds: Some(StoredBox {
                    outer: bounds,
                    inner: Some(bounds),
                }),
                volume: Some((left, 0.0)),
                centroid: Some((center, 0.0)),
                ..body
            },
            Replayed {
                bounds,
                volume: left,
                area: Some(172_000.0),
                centroid: Some(center),
                ..replayed
            },
        )
    }

    #[test]
    fn a_step_is_held_against_its_own_change_and_not_the_size_of_the_body() {
        let step = |body: &MeasuredBody| StoredStep {
            bodies: vec![body.clone()],
            counted: true,
            complete: true,
            may_be_short: false,
        };
        let whole = pocketed(0.0, 0.0);
        let before = step(&whole.0);
        // Far less than what the mesh of such a plate may be off by, and more than that is.
        for volume in [40.0, 1_000.0, 20_000.0] {
            let after = step(&pocketed(volume, 100.0).0);
            let judged = |replayed: Replayed| judge(&Before::Stored(&before), &after, &[replayed]);
            assert_eq!(judged(pocketed(volume, 100.0).1), Verdict::Confirms);
            for wrong in [pocketed(volume * 2.0, 100.0), pocketed(volume, 120.0)] {
                let verdict = judged(wrong.1);
                assert!(
                    matches!(verdict, Verdict::Refutes(_)),
                    "{volume}: {verdict:?}"
                );
            }
            // The replay's own body before the step does as well as a stored one.
            let replayed = Before::Replayed(&[whole.1]);
            let own = judge(&replayed, &after, &[pocketed(volume, 100.0).1]);
            assert_eq!(own, Verdict::Confirms);
            // A mesh misses a little of a round wall.
            let round = |share: f64| Replayed {
                flat: false,
                ..pocketed(volume * share, 100.0).1
            };
            assert_eq!(judged(round(1.004)), Verdict::Confirms);
            assert!(matches!(judged(round(1.1)), Verdict::Refutes(_)));
            // What isn't known speaks neither for the step nor against it.
            let mut unmeasured = after.clone();
            unmeasured.bodies[0].volume = None;
            let mut open = before.clone();
            open.bodies[0].centroid = None;
            // Wrong for the change, and yet within what is allowed for the whole body.
            let got = [pocketed(volume * 1.01, 100.0).1];
            assert!(matches!(
                judge(&Before::Stored(&before), &after, &got),
                Verdict::Refutes(_)
            ));
            assert_eq!(
                judge(&Before::Stored(&before), &unmeasured, &got),
                Verdict::Silent
            );
            assert_eq!(judge(&Before::Stored(&open), &after, &got), Verdict::Silent);
            assert!(usable(&after) && !usable(&unmeasured) && !usable(&open));
        }
        // After a later step the whole body is compared, exactly where both sides are flat.
        let after = step(&pocketed(20_000.0, 100.0).0);
        let later = |replayed: Replayed| judge_later(&after, &[replayed]);
        assert_eq!(later(pocketed(20_000.0, 100.0).1), Verdict::Confirms);
        let off = pocketed(21_000.0, 100.0).1;
        assert!(matches!(later(off), Verdict::Refutes(_)));
        assert_eq!(later(Replayed { flat: false, ..off }), Verdict::Silent);
        // One body more than a list that is certain to be whole.
        let two = [pocketed(20_000.0, 100.0).1, cube_at(900.0).1];
        assert!(matches!(judge_later(&after, &two), Verdict::Refutes(_)));
    }

    fn cube_at(x: f64) -> (MeasuredBody, Replayed) {
        let bounds = ([x, 0.0, 0.0], [x + 10.0, 10.0, 10.0]);
        (
            MeasuredBody {
                volume_computing: 0.0,
                id: format!("synthetic:body#{x}"),
                bounds: Some(StoredBox {
                    outer: bounds,
                    inner: Some(bounds),
                }),
                faces: Some((6, 6)),
                volume: Some((1000.0, 0.001)),
                centroid: Some(([x + 5.0, 5.0, 5.0], 1e-6)),
                pieces: 1,
                as_it_ends: false,
            },
            Replayed {
                bounds,
                faces: Some(6),
                volume: 1000.0,
                area: Some(600.0),
                centroid: Some([x + 5.0, 5.0, 5.0]),
                flat: true,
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
            volume_computing: 0.0,
            id: "synthetic:body#unmeasured".to_owned(),
            bounds: None,
            faces: None,
            volume: None,
            centroid: None,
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
    fn one_body_that_holds_several_stored_ones_agrees_with_them_together() {
        // The cubes at 0 and 50 mm, kept in one body by a join.
        let (first, one) = cube_at(0.0);
        let (second, _) = cube_at(50.0);
        let joined = Replayed {
            bounds: ([0.0; 3], [60.0, 10.0, 10.0]),
            faces: Some(12),
            volume: 2000.0,
            area: Some(1200.0),
            centroid: Some([30.0, 5.0, 5.0]),
            flat: true,
        };
        let stored = [first.clone(), second.clone()];
        let together = |stored: &[MeasuredBody], replayed: &[Replayed]| {
            let agreement = against(stored, replayed);
            assert!(!proves_holes(
                &StoredStep {
                    bodies: stored.to_vec(),
                    counted: true,
                    complete: true,
                    may_be_short: false,
                },
                replayed
            ));
            matches!(agreement, Agreement::Together { ref why, ref apart }
                if why.contains("holds 2 separate") && apart.contains("where the source has"))
        };
        assert!(together(&stored, &[joined]));
        // Beside a body of its own, in any order.
        let (third, alone) = cube_at(200.0);
        let three = [third.clone(), first.clone(), second.clone()];
        assert!(together(&three, &[joined, alone]));
        assert!(together(&three, &[alone, joined]));
        // Not when that one differs, nor when two bodies each hold several.
        let (_, elsewhere) = cube_at(300.0);
        why(against(&three, &[joined, elsewhere]));

        let differs = |got: Replayed| {
            let why = why(against(&stored, &[got]));
            assert!(
                why.contains("1 body where the source has 2 bodies"),
                "{why}"
            );
        };
        differs(Replayed {
            volume: 1900.0,
            ..joined
        });
        // The same box and volume, but the second cube's material is nearer the first.
        differs(Replayed {
            centroid: Some([25.0, 5.0, 5.0]),
            ..joined
        });
        differs(Replayed {
            bounds: ([0.0; 3], [60.0, 10.0, 14.0]),
            ..joined
        });
        differs(Replayed {
            centroid: None,
            ..joined
        });
        differs(one);
    }

    #[test]
    fn several_stored_bodies_need_every_measure_and_room_of_their_own() {
        let (first, _) = cube_at(0.0);
        let (second, _) = cube_at(50.0);
        let joined = Replayed {
            bounds: ([0.0; 3], [60.0, 10.0, 10.0]),
            faces: Some(12),
            volume: 2000.0,
            area: Some(1200.0),
            centroid: Some([30.0, 5.0, 5.0]),
            flat: true,
        };
        let with = |change: fn(&mut MeasuredBody)| {
            let mut second = second.clone();
            change(&mut second);
            against(&[first.clone(), second], &[joined])
        };
        assert!(matches!(with(|_| {}), Agreement::Together { .. }));
        why(with(|body| body.bounds = None));
        why(with(|body| body.volume = None));
        why(with(|body| body.centroid = None));
        // Known, but not closely.
        why(with(|body| body.volume = Some((1000.0, 100.0))));
        why(with(|body| body.centroid = Some(([55.0, 5.0, 5.0], 5.0))));
        why(with(|body| {
            if let Some(bounds) = &mut body.bounds {
                bounds.inner = None;
            }
        }));
        // Two bodies that share half their room: the volumes add up to more than there is, also
        // when the replay weighs as much.
        let (near, _) = cube_at(5.0);
        let doubled = Replayed {
            bounds: ([0.0; 3], [15.0, 10.0, 10.0]),
            centroid: Some([7.5, 5.0, 5.0]),
            ..joined
        };
        why(against(&[first.clone(), near], &[doubled]));
        // Two that only touch are separate.
        let (beside, _) = cube_at(10.0);
        let touching = Replayed {
            bounds: ([0.0; 3], [20.0, 10.0, 10.0]),
            centroid: Some([10.0, 5.0, 5.0]),
            ..joined
        };
        assert!(matches!(
            against(&[first, beside], &[touching]),
            Agreement::Together { .. }
        ));
    }

    #[test]
    fn bodies_are_only_counted_where_the_state_is_no_firm_evidence() {
        let (first, _) = cube_at(0.0);
        let (second, _) = cube_at(50.0);
        let joined = Replayed {
            bounds: ([0.0; 3], [60.0, 10.0, 10.0]),
            faces: Some(12),
            volume: 2000.0,
            area: Some(1200.0),
            centroid: Some([30.0, 5.0, 5.0]),
            flat: true,
        };
        let mut step = StoredStep {
            bodies: vec![first, second],
            counted: true,
            complete: true,
            may_be_short: false,
        };
        assert!(matches!(
            compare(&step, &[joined]),
            Agreement::Together { .. }
        ));
        // A pattern whose stored state can lack its last changes: the difference is excused.
        step.may_be_short = true;
        assert!(why(compare(&step, &[joined])).contains("1 body where the source has 2 bodies"));
        // One stored body of two pieces makes the number of bodies no evidence at all.
        for may_be_short in [false, true] {
            step.may_be_short = may_be_short;
            if let Some(body) = step.bodies.last_mut() {
                body.pieces = 2;
            }
            assert_eq!(compare(&step, &[joined]), Agreement::Unknown);
        }
    }

    #[test]
    fn a_step_compared_together_lets_the_history_go_on() {
        let together = Agreement::Together {
            why: "two".to_owned(),
            apart: "1 of 2".to_owned(),
        };
        let steps = |last: Agreement| [SHAPE, together.clone(), last];
        assert_eq!(cut(&steps(SHAPE), |_| false, |_| false), None);
        // What follows is compared as ever, and stops the history after that step.
        assert_eq!(
            cut(
                &steps(Agreement::Differs("wrong".to_owned())),
                |_| false,
                |_| false
            ),
            Some(Cut {
                before: 2,
                differs: 2
            })
        );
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
    fn a_little_that_the_file_leaves_open_does_not_keep_a_shape_from_being_confirmed() {
        // A 0.6 x 0.6 x 6 mm pin: moving its faces by 5e-5 mm changes the volume by 3e-4 of it.
        let (mut want, mut got) = cube_at(0.0);
        let bounds = ([0.0; 3], [0.6, 0.6, 6.0]);
        want.bounds = Some(StoredBox {
            outer: bounds,
            inner: Some(bounds),
        });
        want.volume = Some((2.16, 7e-4));
        want.centroid = Some(([0.3, 0.3, 3.0], 8e-4));
        (got.bounds, got.volume, got.area) = (bounds, 2.16, Some(15.12));
        got.centroid = Some([0.3, 0.3, 3.0]);
        assert_eq!(against(std::slice::from_ref(&want), &[got]), SHAPE);
        // The volumes still have to agree to 1e-4, inside that margin too.
        let mut other = got;
        other.volume = 2.1604;
        assert_eq!(against(std::slice::from_ref(&want), &[other]), PLACE);
        // One that was not computed closely, or that the file leaves too open, confirms nothing.
        let mut loose = want.clone();
        loose.volume_computing = 7e-4;
        assert_eq!(against(&[loose], &[got]), PLACE);
        want.volume = Some((2.16, 0.003));
        assert_eq!(against(&[want], &[got]), PLACE);
    }

    #[test]
    fn a_volume_with_a_large_error_refutes_but_never_confirms() {
        let (mut want, mut got) = cube_at(0.0);
        want.faces = None;
        want.volume = Some((1000.0, 100.0));
        // Close enough for its error, which is far above 1e-4 of the volume.
        for volume in [950.0, 1000.0] {
            got.volume = volume;
            assert_eq!(against(std::slice::from_ref(&want), &[got]), PLACE);
        }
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
        assert_eq!(bodies(serde_json::json!([cube])).unwrap()[0].faces, Some(6));
        let mut free_form = cube.clone();
        free_form["face_types"] = serde_json::json!({"plane": 5, "other": 1});
        assert_eq!(
            bodies(serde_json::json!([free_form])).unwrap()[0].faces,
            None
        );
        let mut boxless = cube.clone();
        boxless.as_object_mut().unwrap().remove("bbox");
        assert!(bodies(serde_json::json!([cube, boxless])).is_none());
        let mut failed = cube.clone();
        failed["error"] = serde_json::json!("nonpositive mass or volume");
        assert!(bodies(serde_json::json!([cube, failed])).is_none());
    }

    #[test]
    fn a_step_that_changes_nothing_shows_in_a_body_that_holds_several() {
        let (first, _) = cube_at(0.0);
        let (second, _) = cube_at(50.0);
        let joined = Replayed {
            bounds: ([0.0; 3], [60.0, 10.0, 10.0]),
            faces: Some(12),
            volume: 2000.0,
            area: Some(1200.0),
            centroid: Some([30.0, 5.0, 5.0]),
            flat: true,
        };
        // Far too small a change for the allowances of a volume.
        let mut cut = first.clone();
        cut.volume = Some((999.99, 0.001));
        let before = [first.clone(), second.clone()];
        let idle = |after: &[MeasuredBody], replayed: [&[Replayed]; 2]| {
            idle_between([&before, after], replayed, false)
        };
        let after = [cut.clone(), second];
        assert_eq!(idle(&after, [&[joined], &[joined]]), Some((1000.0, 999.99)));
        // Also where the step leaves one body, and the replay lacks the change.
        assert_eq!(idle(&[cut], [&[joined], &[joined]]), Some((1000.0, 999.99)));
        // The replay had the change before, or makes it now.
        let done = Replayed {
            volume: 1999.99,
            ..joined
        };
        assert_eq!(idle(&after, [&[done], &[done]]), None);
        assert_eq!(idle(&after, [&[joined], &[done]]), None);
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
    fn a_search_finds_the_last_step_before_bodies_taken_together() {
        let together = || Agreement::Together {
            why: "two".to_owned(),
            apart: "1 of 2".to_owned(),
        };
        // A join whose pieces stay apart from there to the end, or for the last steps but two.
        for (first, connected) in [(4, 40), (30, 40), (0, 40), (4, 38)] {
            let launch = |at: usize| {
                if (first..connected).contains(&at) {
                    together()
                } else {
                    SHAPE
                }
            };
            let found = search(40, 16, |_| false, launch);
            assert!(found.len() <= 16);
            let last = found
                .iter()
                .filter(|(at, agreement)| *at < connected && *agreement == SHAPE)
                .map(|(at, _)| at + 1)
                .max();
            assert_eq!(last.unwrap_or(0), first);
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
}
