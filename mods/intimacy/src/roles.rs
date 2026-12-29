//! F2 (trío, additive) — pure anchor→(N, roles) classification and per-slot role resolution.
//!
//! This module is ADDITIVE and side-effect free. It introduces NO behavior change for the
//! existing 2-actor path:
//!
//!   * `resolve_actor_role` returns the CURRENT index-based role when `n_actors == 2` — `rig_kind`
//!     is NOT consulted — and only derives the role from `rig_kind` per slot when `n_actors == 3`
//!     (REVIEW §2.3 conservative alternative, mandated by the F2 brief). The live hot path in
//!     `skeleton.rs:1976-1978` (`i == 0` => penis chain, `i == 1` => breast+butt rig) is left
//!     untouched; this function mirrors it and is proven equivalent for every reachable 2-actor
//!     clip by the tests below (all stock + foot clips are rig pattern `(0,1)`).
//!
//!   * `anchor_reachable` only ever filters OUT the new trio/pair anchors; every stock/unknown
//!     anchor stays reachable, so the gate is a strict no-op for all shipping content (invariant
//!     I1 — unreachability of new content while its flag is off).
//!
//! Evidence (verified OFFLINE only — never in game): `rig_kind` 0 = male (penis chain),
//! 1 = female (breast + butt rig). Re-parsed from the user's `.panim` files:
//! stock 142/142 = `(0,1)`; foot_* = `(0,1)`; pair_ff = `(1,1)`; trio_fff = `(1,1,1)`;
//! trio_mff = `(0,1,1)`; trio_mmf = `(0,1,0)`. The `.panim` orders trio_mmf PER SLOT as
//! `(0,1,0)` (M,F,M) — the role is per slot, never inferred from the pack name or a fixed position.

#![allow(dead_code)] // F2 is additive: the N==3 path and casting helpers are exercised by tests
                     // and consumed by later phases (F4/F5), not yet wired into the live engine.

use crate::pack::PanimClip;

/// Anatomical role of one actor slot. Decides which rigs are resolved for that skeleton.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActorRole {
    /// `rig_kind == 0`: resolves the penis chain (today: slot `i == 0`).
    Male,
    /// `rig_kind == 1`: resolves the breast + butt rigs (today: slot `i == 1`).
    Female,
}

impl ActorRole {
    /// Maps a `.panim` `rig_kind` to a role: `0` => Male, anything else => Female.
    /// All shipping data uses only `0` and `1` (see tests); the `else` is defensive.
    #[inline]
    pub const fn from_rig_kind(rig_kind: u16) -> ActorRole {
        if rig_kind == 0 {
            ActorRole::Male
        } else {
            ActorRole::Female
        }
    }
}

/// The CURRENT 2-actor role mapping, by slot index, exactly as `skeleton.rs:1976-1978` does it
/// today: slot `0` => Male (penis), any other slot => Female (breast + butt). This is the behavior
/// F2 must keep bit-identical for `n_actors == 2`.
#[inline]
pub const fn role_by_index(slot: usize) -> ActorRole {
    if slot == 0 {
        ActorRole::Male
    } else {
        ActorRole::Female
    }
}

/// Conservative role resolution (REVIEW §2.3 alternative, mandated by the F2 brief):
///
///   * `n_actors == 2`: returns the CURRENT index role; `rig_kind` is IGNORED. The 2-actor hot
///     path is therefore unchanged by construction.
///   * `n_actors == 3`: derives the role from this slot's `rig_kind`.
///   * any other count: falls back to the index mapping (defensive; unreachable in F2).
#[inline]
pub fn resolve_actor_role(slot: usize, rig_kind: u16, n_actors: usize) -> ActorRole {
    if n_actors == 3 {
        ActorRole::from_rig_kind(rig_kind)
    } else {
        role_by_index(slot)
    }
}

/// Gating class of an anchor — which feature flag (if any) must be on for it to be selectable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorClass {
    /// Shipping 2-actor anchors (bed/couch/chair/table/wall/car_*) and any unknown string.
    /// Always reachable; never gated.
    Stock,
    /// New 3-actor anchors (trio_fff / trio_mff / trio_mmf). Gated behind `enable_trio`.
    Trio,
    /// New 2-actor female+female anchor (pair_ff). Gated behind `enable_pair_ff` (F3; not wired in F2).
    PairFf,
}

/// Static anchor spec: actor count, the authoritative PER-SLOT roles (== the clip's `rig_kind`
/// pattern), and the gating class. Stock anchors are `(2, [Male, Female])`. The `trio_mmf` entry
/// is PER SLOT `(Male, Female, Male)` == rig `(0,1,0)`, NOT the human label "M,M,F".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnchorSpec {
    pub n_actors: usize,
    pub roles: &'static [ActorRole],
    pub class: AnchorClass,
}

use ActorRole::{Female as F, Male as M};

const STOCK_2: AnchorSpec = AnchorSpec { n_actors: 2, roles: &[M, F], class: AnchorClass::Stock };

/// `anchor_type` string → `(N, per-slot roles, gating class)`. Pure; no state.
///
/// Known stock anchors and any unrecognized string classify as the current `(2, [M, F])` so the
/// gate and the resolver stay a no-op for all shipping/foot content. Case-insensitive to mirror
/// `pack_matches_anchor`.
pub fn anchor_spec(anchor_type: &str) -> AnchorSpec {
    let a = anchor_type;
    if a.eq_ignore_ascii_case("trio_fff") {
        AnchorSpec { n_actors: 3, roles: &[F, F, F], class: AnchorClass::Trio }
    } else if a.eq_ignore_ascii_case("trio_mff") {
        AnchorSpec { n_actors: 3, roles: &[M, F, F], class: AnchorClass::Trio }
    } else if a.eq_ignore_ascii_case("trio_mmf") {
        // Per-slot (0,1,0) — M,F,M — from the .panim, NOT the "M,M,F" label.
        AnchorSpec { n_actors: 3, roles: &[M, F, M], class: AnchorClass::Trio }
    } else if a.eq_ignore_ascii_case("pair_ff") {
        AnchorSpec { n_actors: 2, roles: &[F, F], class: AnchorClass::PairFf }
    } else {
        // bed / couch / chair / table / wall / car_front / car_rear / "" / unknown.
        STOCK_2
    }
}

/// Feature flags consulted by the reachability gate. Kept explicit (not read from globals here)
/// so the gate logic is pure and directly unit-testable; the live wiring in `lib.rs` supplies the
/// real values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnchorFlags {
    pub enable_trio: bool,
    pub enable_pair_ff: bool,
}

impl AnchorFlags {
    /// All new content off — the F2 default (everything new is unreachable).
    pub const OFF: AnchorFlags = AnchorFlags { enable_trio: false, enable_pair_ff: false };
}

/// True if a pack with this `anchor_type` may be selected given the feature flags.
///
/// Stock/unknown anchors are always reachable (the gate is a no-op for them). Trio anchors need
/// `enable_trio`; `pair_ff` needs `enable_pair_ff`. This is the single chokepoint that the
/// selection path (`pack_matches_anchor`) consults so new content stays unreachable while its flag
/// is off (invariant I1).
#[inline]
pub fn anchor_reachable(anchor_type: &str, flags: AnchorFlags) -> bool {
    match anchor_spec(anchor_type).class {
        AnchorClass::Stock => true,
        AnchorClass::Trio => flags.enable_trio,
        AnchorClass::PairFf => flags.enable_pair_ff,
    }
}

/// Per-slot roles for an already-parsed clip, resolved for its own actor count (point 3: reads
/// `ActorClip.rig_kind` and exposes it to resolution). For a 2-actor clip this is the index
/// mapping; for a 3-actor clip it is the per-slot `rig_kind` mapping.
pub fn roles_for_clip(clip: &PanimClip) -> Vec<ActorRole> {
    let n = clip.actors.len();
    clip.actors.iter().enumerate().map(|(slot, a)| resolve_actor_role(slot, a.rig_kind, n)).collect()
}

/// The raw per-slot `rig_kind` pattern of a clip (point 3: expose `rig_kind` to resolution/casting).
pub fn rig_kinds(clip: &PanimClip) -> Vec<u16> {
    clip.actors.iter().map(|a| a.rig_kind).collect()
}

// ============================================================================
// F5 (trío), R1 — who fits, who goes where, and when a scene is for three
// ============================================================================
//
// Pure rules only: nothing here reads the game, takes a lock or looks for anybody. Nothing calls them yet.
// The age check is NOT made here and is not replaced by anything here: whoever ends up in a scene goes
// through `adult.rs` in the callers, as always. The other protagonist is even refused here without it
// (`PartnerReading::adult_ok`).

use crate::furniture_catalog::FurnitureKind;

/// How near the one beside the player has to be for a scene of three to start.
pub const TRIO_START_DIST_M: f32 = 6.0;
/// How far the other one may be then, on foot and on the same floor: the scene puts her in her place when it starts.
/// Beyond it, nothing starts ("Bring both of them closer."), as before.
pub const TRIO_GATHER_DIST_M: f32 = 15.0;
/// The most height between the player and someone on the same floor: the same as in the search for the other
/// protagonist (`bootycall::tick_frame`).
pub const TRIO_SAME_FLOOR_DZ_M: f32 = 2.2;
/// Beyond this the other protagonist is not with the player, whatever the game says.
pub const PARTNER_MAX_DIST_M: f32 = 30.0;
/// The readings in favour have to last this long before the other protagonist counts.
pub const PARTNER_JOIN_MS: u64 = 500;
/// The readings against have to last this long before they stop counting.
pub const PARTNER_LEAVE_MS: u64 = 300;
/// How long the last answer is kept while there is none.
pub const PARTNER_UNREAD_MS: u64 = 2_000;

/// The animations for three that are installed. Three women is not here: not in this version.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrioPacks {
    pub mff: bool,
    pub mmf: bool,
}

impl TrioPacks {
    /// From the `anchor_type` of every loaded pack.
    pub fn from_anchors<'a>(anchors: impl IntoIterator<Item = &'a str>) -> Self {
        let mut has = Self::default();
        for a in anchors {
            has.mff |= a.eq_ignore_ascii_case("trio_mff");
            has.mmf |= a.eq_ignore_ascii_case("trio_mmf");
        }
        has
    }

    pub fn has(self, filter: &str) -> bool {
        match filter {
            "trio_mff" => self.mff,
            "trio_mmf" => self.mmf,
            _ => false,
        }
    }
}

/// What every rule needs to know besides the people.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrioRules {
    /// `intimacy.enable_trio`.
    pub enabled: bool,
    /// Jason is `Male`, Lucia is `Female`.
    pub player: ActorRole,
    pub packs: TrioPacks,
}

/// What someone is to the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// From Fappages, Strangers or Pester.
    Companion,
    /// The other protagonist. Goes in the party only while `PartnerWatch::counts`.
    Partner,
    Mandy,
    /// Someone who pays Lucia. In a group of three they are a man like any other; what is different is who pays,
    /// and that is not decided here.
    Client,
    /// Any other character of the story.
    Story,
}

impl Kind {
    /// Never in a group of three. Mandy is a companion like any other.
    pub const fn excluded(self) -> bool {
        matches!(self, Kind::Story)
    }
}

/// How far along someone is: `bootycall::Phase` without its data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Idle,
    /// `ApproachingPickup` and `StreamingModel`, and whoever is accepted but still in the queue.
    Coming,
    PickupWait,
    /// `Following`; also the other protagonist who counts.
    With,
    InScene,
    Dismissing,
}

impl Stage {
    /// Who goes first of two companions: the higher one.
    pub const fn rank(self) -> u8 {
        match self {
            Stage::With | Stage::InScene => 4,
            Stage::PickupWait => 3,
            Stage::Coming => 2,
            Stage::Dismissing => 1,
            Stage::Idle => 0,
        }
    }

    /// Whether someone in this stage takes up a place.
    pub const fn takes_place(self) -> bool {
        !matches!(self, Stage::Idle | Stage::Dismissing)
    }
}

/// Whether the two companions have to change places. With the same rank nobody moves.
pub const fn second_goes_first(front: Stage, second: Stage) -> bool {
    second.rank() > front.rank()
}

/// Where a new companion goes: the free place, or else that of whoever is leaving. 0 is the front.
pub fn place_for_new(front: Stage, second: Stage) -> Option<usize> {
    let both = [front, second];
    both.iter().position(|&s| s == Stage::Idle).or_else(|| both.iter().position(|&s| s == Stage::Dismissing))
}

/// One ped, and not another one that got the same address later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PedId {
    pub ped: usize,
    pub handle: u32,
}

/// Someone who is with the player, on the way, or asked to come.
///
/// It does not say whether they are alive or passed the age check, and no rule here can tell. The caller puts in
/// only people who are alive and passed `adult.rs` NOW: a dead one in `Stage::With` would count.
///
/// `bootycall.rs` gives the kind: `is_mandy_bootycall` is `Mandy`, `is_paying_client` is `Client`, and the men of
/// the story, who have no mark in `CompanionSpec`, are the ones in `phone::story_males()`. One of the
/// story passed as `Companion` could end up in a scene for three.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Member<'a> {
    pub kind: Kind,
    pub sex: ActorRole,
    pub stage: Stage,
    pub name: &'a str,
    /// `CompanionSpec::model_key`, 0 if not known.
    pub model: u64,
    /// `None` until there is a ped.
    pub id: Option<PedId>,
}

/// Names that `flirt.rs` gives to anybody when there is no contact for her: two people can have them.
pub fn is_shared_name(name: &str) -> bool {
    matches!(name, "Vice City Date" | "Club Date")
}

/// With two peds, only the ped says it. If one has none yet (invited by phone), the model and the name do.
pub fn same_person(a: &Member, b: &Member) -> bool {
    match (a.id, b.id) {
        (Some(a), Some(b)) => a == b,
        _ => a.model != 0 && a.model == b.model && a.name == b.name && !is_shared_name(a.name),
    }
}

/// The animations for the player and these two, whoever they are. `None`: there are none in this version.
///
/// Only a man with two women and a woman with two men. `trio_fff` is never given.
pub const fn trio_filter(player: ActorRole, a: ActorRole, b: ActorRole) -> Option<&'static str> {
    match (player, a, b) {
        (M, F, F) => Some("trio_mff"),
        (F, M, M) => Some("trio_mmf"),
        _ => None,
    }
}

/// The three in the order of the animation: `(filter, [actor0, actor1, actor2])`. `with` is who the player
/// chose and `other` the one who comes along, each with their sex. Made for `adult::Person`, or anything else.
pub fn cast_trio<T>(
    player: (ActorRole, T),
    with: (ActorRole, T),
    other: (ActorRole, T),
) -> Option<(&'static str, [T; 3])> {
    let filter = trio_filter(player.0, with.0, other.0)?;
    Some((filter, if player.0 == M { [player.1, with.1, other.1] } else { [with.1, player.1, other.1] }))
}

/// When `may_join` is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinWhen {
    /// Before the message is sent. The other protagonist takes up a place.
    Sending,
    /// The answer was yes. The place is theirs, even if the other protagonist came along since.
    Accepted,
}

/// Why someone cannot join.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinNo<'a> {
    Full,
    SamePerson,
    /// One of the two is not for groups; this one has to go home first.
    SendHomeFirst(&'a str),
    ThreeMen,
    NoScenes,
    NoPack,
}

impl JoinNo<'_> {
    /// What the player is told. `name` is who was going to be invited.
    pub fn notice(self, name: &str) -> String {
        match self {
            JoinNo::Full => "You already have two people with you.".into(),
            JoinNo::SamePerson => format!("{name} is already with you."),
            JoinNo::SendHomeFirst(who) => format!("Send {who} home first."),
            JoinNo::ThreeMen => format!("No scenes for three men. {name} was not invited."),
            JoinNo::NoScenes => format!("No scenes for this group. {name} was not invited."),
            JoinNo::NoPack => "The animations for this trio are not installed.".into(),
        }
    }
}

/// Whether `candidate` can join. `party` is everybody else: with the player, on the way, and the other
/// protagonist if they count; and of those accepted and still in the queue, only the ones AHEAD of `candidate`.
/// With the ones behind, the first to come would be refused and the last one let in. Whoever is leaving takes
/// up no place.
///
/// Yes means that there is room, not that this person is allowed: the caller asks `adult.rs` about them.
///
/// With the option off, or with nobody else, always yes: today's rules decide.
pub fn may_join<'a>(
    rules: TrioRules,
    when: JoinWhen,
    party: &[Member<'a>],
    candidate: &Member,
) -> Result<(), JoinNo<'a>> {
    if !rules.enabled {
        return Ok(());
    }
    // Without the animations for the player's own group there is no scene for three with the other protagonist,
    // so they are not in the way of anybody: it is as if only the companions were there.
    let own_pack = if rules.player == M { rules.packs.mff } else { rules.packs.mmf };
    let partner_counts = when == JoinWhen::Sending && own_pack;
    let mut there = party.iter().filter(|m| m.stage.takes_place() && (m.kind != Kind::Partner || partner_counts));
    let Some(first) = there.next() else { return Ok(()) };
    if there.next().is_some() {
        return Err(JoinNo::Full);
    }
    if same_person(first, candidate) {
        return Err(JoinNo::SamePerson);
    }
    if first.kind.excluded() || candidate.kind.excluded() || candidate.kind == Kind::Partner {
        // The other protagonist cannot be sent home, and never was in the way of the story.
        return if first.kind == Kind::Partner { Ok(()) } else { Err(JoinNo::SendHomeFirst(first.name)) };
    }
    match trio_filter(rules.player, first.sex, candidate.sex) {
        Some(filter) if rules.packs.has(filter) => Ok(()),
        Some(_) => Err(JoinNo::NoPack),
        None if (rules.player, first.sex, candidate.sex) == (M, M, M) => Err(JoinNo::ThreeMen),
        None => Err(JoinNo::NoScenes),
    }
}

/// The two who are with the player when a scene is for three.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrioGroup {
    pub two: [PedId; 2],
    /// `"trio_mff"` or `"trio_mmf"`: what `start_scene` needs as its filter, also on a bed.
    pub filter: &'static str,
}

impl TrioGroup {
    /// Who comes along if the player chooses `who`. `None` if `who` is not one of the two.
    pub fn other_than(&self, who: PedId) -> Option<PedId> {
        match self.two {
            [a, b] if a == who => Some(b),
            [a, b] if b == who => Some(a),
            _ => None,
        }
    }
}

/// THE rule for "you are three": texts, places, right click and start all ask here, so they agree.
///
/// Two companions who are with the player, or else one and the other protagonist. Who is on the way or
/// leaving is not with the player yet, or any more. With `None` everything is as with one person.
/// How far away they are and the place are for `start_decision`.
pub fn trio_group(rules: TrioRules, party: &[Member]) -> Option<TrioGroup> {
    if !rules.enabled {
        return None;
    }
    let with_player = |partner: bool| {
        party.iter().filter(move |m| m.stage == Stage::With && (m.kind == Kind::Partner) == partner)
    };
    let mut two = with_player(false).chain(with_player(true));
    let (a, b) = (two.next()?, two.next()?);
    if a.kind.excluded() || b.kind.excluded() {
        return None;
    }
    let filter = trio_filter(rules.player, a.sex, b.sex).filter(|f| rules.packs.has(f))?;
    let two = [a.id?, b.id?];
    (two[0].ped != two[1].ped).then_some(TrioGroup { two, filter })
}

/// Furniture that can be offered. For three only a real bed: the back of a truck has the same `"bed"`
/// animations, so the kind is what tells. For two, everything, as ever.
pub const fn furniture_fits(kind: FurnitureKind, for_three: bool) -> bool {
    !for_three || matches!(kind, FurnitureKind::Bed)
}

/// Where the scene would be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// `clear`: level, and with room for three (`furniture.rs`).
    Floor { clear: bool },
    Furniture(FurnitureKind),
    /// The player is in a vehicle.
    InVehicle,
}

pub const fn place_for_three(place: Place) -> bool {
    match place {
        Place::Floor { clear } => clear,
        Place::Furniture(kind) => furniture_fits(kind, true),
        Place::InVehicle => false,
    }
}

/// Where someone is, seen from the player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    pub on_foot: bool,
    pub dist_m: f32,
    /// Height between the two, either sign.
    pub dz_m: f32,
}

impl Reach {
    /// Near enough to start. A distance that is not a number is not near.
    pub fn near(self) -> bool {
        self.on_foot && self.dist_m < TRIO_START_DIST_M && self.dz_m.abs() <= TRIO_SAME_FLOOR_DZ_M
    }

    /// Near enough to be put in her place when the scene starts: on foot, on the same floor and within
    /// `TRIO_GATHER_DIST_M`. A distance that is not a number is not near.
    pub fn gatherable(self) -> bool {
        self.on_foot && self.dist_m <= TRIO_GATHER_DIST_M && self.dz_m.abs() <= TRIO_SAME_FLOOR_DZ_M
    }
}

/// Whether the two of a scene for three are where it can start: one of them beside the player (`near`), the other
/// close enough to be brought (`gatherable`). Whoever asks, the same answer: the prompts, the rows and the start.
pub fn trio_reach_ok(a: Reach, b: Reach) -> bool {
    (a.near() && b.gatherable()) || (b.near() && a.gatherable())
}

/// Who the question, or the row of the right click, was about. Made when it is SHOWN, never when it is answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asked {
    pub with: PedId,
    pub other: Option<PedId>,
}

/// What to ask when the player chooses `with`. The other one comes along if they are three.
pub fn ask(rules: TrioRules, party: &[Member], with: PedId) -> Asked {
    Asked { with, other: trio_group(rules, party).and_then(|g| g.other_than(with)) }
}

/// What to do with the answer.
///
/// These are peds, not people who may be in a scene. Before `Trio` or `Pair` starts, the caller takes the
/// `adult::Person` of each one it names and needs `.still()` to be yes for all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// The two-person start of today with `Asked::with`, and today's checks.
    AsToday,
    /// One of the two is gone: two people, with this one.
    Pair(PedId),
    /// `cast_trio` gives the order.
    Trio { with: PedId, other: PedId, filter: &'static str },
    TooFar,
    NoRoom,
    /// Nobody who was asked for is left, or the one who is left is not here.
    Nobody,
}

impl Start {
    /// What the player is told when nothing starts.
    pub const fn notice(self) -> Option<&'static str> {
        match self {
            Start::TooFar => Some("Bring both of them closer."),
            Start::NoRoom => Some("No room for three here. Try a bed or open floor."),
            _ => None,
        }
    }
}

/// The start, with the people as they are NOW and who was asked for THEN.
///
/// Who came after the question is not in it. With both still there it is three or nothing, never quietly two;
/// unless the group itself is no longer possible (the option was switched off), which is as today.
pub fn start_decision(
    rules: TrioRules,
    party: &[Member],
    asked: Asked,
    place: Place,
    reach: impl Fn(PedId) -> Reach,
) -> Start {
    let Some(other) = asked.other else { return Start::AsToday };
    let now = |who: PedId| party.iter().find(|m| m.id == Some(who) && m.stage == Stage::With);
    let (a, b) = match (now(asked.with), now(other)) {
        (Some(a), Some(b)) => (*a, *b),
        (None, None) => return Start::Nobody,
        (a, _) => {
            let left = if a.is_some() { asked.with } else { other };
            return if reach(left).near() { Start::Pair(left) } else { Start::Nobody };
        }
    };
    // Only the two who were asked for: a third one who came since must not take the place of either.
    let Some(group) = trio_group(rules, &[a, b]) else { return Start::AsToday };
    if !trio_reach_ok(reach(asked.with), reach(other)) {
        Start::TooFar
    } else if !place_for_three(place) {
        Start::NoRoom
    } else {
        Start::Trio { with: asked.with, other, filter: group.filter }
    }
}

/// Whether the other protagonist can count, by the mission. `flag` is `rva::mission_flag()` as it is: not
/// being able to read it is not a no. (`rva::is_on_mission()` always says no and must not be used.)
pub const fn no_mission(flag: Option<bool>) -> bool {
    matches!(flag, Some(false))
}

/// One look at the other protagonist.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartnerReading {
    pub id: PedId,
    /// Whether the game says that they go together. `None`: could not be read, or the player has no group, which
    /// is not the same as being out of it.
    pub together: Option<bool>,
    /// `rva::mission_flag()`.
    pub mission: Option<bool>,
    pub alive: bool,
    /// What `adult::ok` said about this ped for this look. Never a fixed `true`.
    pub adult_ok: bool,
    pub dist_m: f32,
    /// A scene is on: `together` is not looked at, since posing them can change it.
    pub in_scene: bool,
}

/// Whether the other protagonist goes with the player, from one reading to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PartnerWatch {
    id: Option<PedId>,
    together: bool,
    /// The last look, and the last one that could be read.
    last_ms: u64,
    read_ms: u64,
    /// Since when the readings say the opposite of `together`.
    against_since: Option<u64>,
    counts: bool,
}

impl PartnerWatch {
    pub const fn new() -> Self {
        Self { id: None, together: false, last_ms: 0, read_ms: 0, against_since: None, counts: false }
    }

    /// Who counts as being with the player, as of the LAST look. It does not run out by itself: without looks it
    /// says the same for ever. So the caller keeps looking while someone counts, and calls `forget` when the
    /// search finds nobody, when the option is switched off and when another protagonist is played.
    pub fn counts(&self) -> Option<PedId> {
        self.id.filter(|_| self.counts)
    }

    /// Nobody was found, the option is off, or another protagonist is played: start again.
    pub fn forget(&mut self) {
        *self = Self::new();
    }

    /// Takes one look into account; gives `counts()`.
    pub fn look(&mut self, now_ms: u64, r: PartnerReading) -> Option<PedId> {
        if self.id != Some(r.id) || !r.alive || !r.adult_ok || now_ms < self.last_ms {
            self.forget();
            if !r.alive || !r.adult_ok {
                return None;
            }
            self.id = Some(r.id);
        }
        self.last_ms = now_ms;
        if r.in_scene {
            // As it was: the time in the scene does not count for or against.
            self.read_ms = now_ms;
            self.against_since = None;
        } else if let Some(together) = r.together {
            self.read_ms = now_ms;
            if together == self.together {
                self.against_since = None;
            } else {
                let since = *self.against_since.get_or_insert(now_ms);
                let needed = if together { PARTNER_JOIN_MS } else { PARTNER_LEAVE_MS };
                if now_ms - since >= needed {
                    self.together = together;
                    self.against_since = None;
                }
            }
        } else {
            if !self.together {
                self.against_since = None; // The ones in favour have to be in a row.
            }
            if now_ms - self.read_ms > PARTNER_UNREAD_MS {
                self.together = false;
                self.against_since = None;
            }
        }
        self.counts = self.together && no_mission(r.mission) && r.dist_m < PARTNER_MAX_DIST_M;
        self.counts()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Vec3;
    use crate::pack::{ActorClip, PanimClip};

    fn clip_with_rigs(rigs: &[u16]) -> PanimClip {
        PanimClip {
            fps: 30.0,
            frame_count: 1,
            looping: true,
            duration: 0.0,
            actors: rigs
                .iter()
                .map(|&rk| ActorClip { root_offset: Vec3::ZERO, root_yaw: 0.0, rig_kind: rk, butt_jiggle_limit_pct: None, tracks: Vec::new() })
                .collect(),
        }
    }

    /// Test (a) — EQUIVALENCE: for the only pattern reachable with flags off (`(0,1)`, i.e. all
    /// stock + foot data — re-parsed: 142/142 stock + 7 foot clips), the role resolution for N==2
    /// equals the current index mapping, and the rig_kind mapping agrees with it. This pins
    /// invariants I2 + I5 and guarantees the 2-actor path is unchanged.
    #[test]
    fn n2_role_resolution_equals_index_mapping_for_stock_and_foot() {
        // The single reachable pattern. role_by_index is the live `i==0`/`i==1` mapping.
        let pattern = [0u16, 1u16];
        for slot in 0..2 {
            let rig = pattern[slot];
            // Conservative contract: N==2 uses the index role and ignores rig_kind entirely.
            assert_eq!(resolve_actor_role(slot, rig, 2), role_by_index(slot));
            // Deeper equivalence (I5): for (0,1), the rig_kind mapping agrees with the index role,
            // so even a future switch to rig-based resolution would be a no-op on stock+foot.
            assert_eq!(ActorRole::from_rig_kind(rig), role_by_index(slot));
        }
        // slot0 => Male (penis), slot1 => Female (breast+butt) — matches skeleton.rs:1976-1978.
        assert_eq!(role_by_index(0), ActorRole::Male);
        assert_eq!(role_by_index(1), ActorRole::Female);

        // rig_kind is genuinely IGNORED for N==2 (prove the hot-path contract, not a coincidence):
        // even a "wrong" rig at a slot still yields the index role.
        assert_eq!(resolve_actor_role(0, 1, 2), ActorRole::Male);   // slot0 stays Male
        assert_eq!(resolve_actor_role(1, 0, 2), ActorRole::Female); // slot1 stays Female
        assert_eq!(resolve_actor_role(0, 7, 2), ActorRole::Male);

        // And via a parsed 2-actor clip, roles are the index mapping regardless of rig values.
        assert_eq!(roles_for_clip(&clip_with_rigs(&[0, 1])), vec![ActorRole::Male, ActorRole::Female]);
        assert_eq!(roles_for_clip(&clip_with_rigs(&[1, 0])), vec![ActorRole::Male, ActorRole::Female]);
    }

    /// Test (b) — anchor→(N, roles) table, including trio_mmf = (0,1,0) by rig_kind.
    #[test]
    fn anchor_table_counts_and_per_slot_roles() {
        // Stock anchors: (2, [M, F]).
        for a in ["bed", "couch", "chair", "table", "wall", "car_front", "car_rear", "", "hot_tub"] {
            assert_eq!(anchor_spec(a), STOCK_2, "stock/unknown anchor {a:?}");
        }
        // New anchors (per-slot roles == rig_kind pattern, re-parsed from the user's .panim).
        assert_eq!(anchor_spec("trio_fff"), AnchorSpec { n_actors: 3, roles: &[F, F, F], class: AnchorClass::Trio });
        assert_eq!(anchor_spec("trio_mff"), AnchorSpec { n_actors: 3, roles: &[M, F, F], class: AnchorClass::Trio });
        // The load-bearing one: trio_mmf is PER SLOT (0,1,0) = M,F,M, not M,M,F.
        assert_eq!(anchor_spec("trio_mmf"), AnchorSpec { n_actors: 3, roles: &[M, F, M], class: AnchorClass::Trio });
        assert_eq!(anchor_spec("pair_ff"), AnchorSpec { n_actors: 2, roles: &[F, F], class: AnchorClass::PairFf });
        // Case-insensitive, like pack_matches_anchor.
        assert_eq!(anchor_spec("TRIO_MMF").roles, &[M, F, M]);

        // rig_kind derivation through a parsed 3-actor clip: trio_mmf (0,1,0) => [M, F, M];
        // the two males land in slots 0 and 2, the female in slot 1.
        let mmf = roles_for_clip(&clip_with_rigs(&[0, 1, 0]));
        assert_eq!(mmf, vec![ActorRole::Male, ActorRole::Female, ActorRole::Male]);
        assert_eq!(rig_kinds(&clip_with_rigs(&[0, 1, 0])), vec![0, 1, 0]);
        assert_eq!(roles_for_clip(&clip_with_rigs(&[1, 1, 1])), vec![ActorRole::Female; 3]);
        assert_eq!(roles_for_clip(&clip_with_rigs(&[0, 1, 1])), vec![ActorRole::Male, ActorRole::Female, ActorRole::Female]);
    }

    /// Invariant I1 — reachability gate. New anchors are unreachable with flags off; stock is a
    /// strict no-op. (The live `pack_matches_anchor` wiring enforces this in selection.)
    #[test]
    fn gate_hides_new_anchors_when_flags_off() {
        let off = AnchorFlags::OFF;
        // Stock stays reachable regardless of flags (no-op for shipping/foot content).
        for a in ["bed", "couch", "chair", "table", "wall", "car_front", "car_rear", ""] {
            assert!(anchor_reachable(a, off), "stock anchor {a:?} must stay reachable");
        }
        // Trio + pair unreachable with everything off.
        for a in ["trio_fff", "trio_mff", "trio_mmf", "pair_ff"] {
            assert!(!anchor_reachable(a, off), "new anchor {a:?} must be gated off");
        }
        // enable_trio opens only trio anchors; pair_ff still needs its own (F3) flag.
        let trio_on = AnchorFlags { enable_trio: true, enable_pair_ff: false };
        assert!(anchor_reachable("trio_mmf", trio_on));
        assert!(anchor_reachable("trio_fff", trio_on));
        assert!(!anchor_reachable("pair_ff", trio_on));
        // enable_pair_ff opens pair_ff without exposing trio.
        let pair_on = AnchorFlags { enable_trio: false, enable_pair_ff: true };
        assert!(anchor_reachable("pair_ff", pair_on));
        assert!(!anchor_reachable("trio_mmf", pair_on));
    }

    /// Invariant I5 — the N==3 rig_kind resolution derives role per slot.
    #[test]
    fn n3_role_resolution_is_per_slot_rig_kind() {
        assert_eq!(resolve_actor_role(0, 0, 3), ActorRole::Male);
        assert_eq!(resolve_actor_role(1, 1, 3), ActorRole::Female);
        assert_eq!(resolve_actor_role(2, 0, 3), ActorRole::Male); // trio_mmf slot 2 is male
    }
}

#[cfg(test)]
mod trio_rules_tests {
    use super::*;

    const ALL: TrioPacks = TrioPacks { mff: true, mmf: true };
    const JASON: TrioRules = TrioRules { enabled: true, player: M, packs: ALL };
    const LUCIA: TrioRules = TrioRules { enabled: true, player: F, packs: ALL };
    const STAGES: [Stage; 6] =
        [Stage::Idle, Stage::Coming, Stage::PickupWait, Stage::With, Stage::InScene, Stage::Dismissing];
    const EXCLUDED: [Kind; 1] = [Kind::Story];

    fn id(n: usize) -> PedId {
        PedId { ped: 0x1000 * n, handle: n as u32 }
    }
    /// Someone with the player. The number is the ped, the model and the handle.
    fn at<'a>(name: &'a str, sex: ActorRole, n: usize) -> Member<'a> {
        Member { kind: Kind::Companion, sex, stage: Stage::With, name, model: n as u64, id: Some(id(n)) }
    }
    /// Someone being invited by phone: no ped yet.
    fn call<'a>(name: &'a str, sex: ActorRole, n: usize) -> Member<'a> {
        Member { stage: Stage::Coming, id: None, ..at(name, sex, n) }
    }
    fn partner(sex: ActorRole) -> Member<'static> {
        Member { kind: Kind::Partner, ..at(if sex == F { "Lucia" } else { "Jason" }, sex, 9) }
    }
    fn send<'a>(rules: TrioRules, party: &[Member<'a>], c: &Member) -> Result<(), JoinNo<'a>> {
        may_join(rules, JoinWhen::Sending, party, c)
    }
    const NEAR: Reach = Reach { on_foot: true, dist_m: 2.0, dz_m: 0.0 };
    const FLOOR: Place = Place::Floor { clear: true };

    #[test]
    fn filters_and_order_match_the_animations() {
        assert_eq!(trio_filter(M, F, F), Some("trio_mff"));
        assert_eq!(trio_filter(F, M, M), Some("trio_mmf"));
        for (p, a, b) in [(M, M, M), (M, M, F), (M, F, M), (F, F, F), (F, F, M), (F, M, F)] {
            assert_eq!(trio_filter(p, a, b), None, "{p:?} {a:?} {b:?}");
            assert_eq!(cast_trio((p, 0), (a, 1), (b, 2)), None);
        }
        assert_eq!(cast_trio((M, "Jason"), (F, "A"), (F, "Lucia")), Some(("trio_mff", ["Jason", "A", "Lucia"])));
        assert_eq!(cast_trio((M, "Jason"), (F, "Lucia"), (F, "A")), Some(("trio_mff", ["Jason", "Lucia", "A"])));
        assert_eq!(cast_trio((F, "Lucia"), (M, "B"), (M, "Jason")), Some(("trio_mmf", ["B", "Lucia", "Jason"])));
        assert_eq!(cast_trio((F, "Lucia"), (M, "Jason"), (M, "B")), Some(("trio_mmf", ["Jason", "Lucia", "B"])));
        // Everybody is where the animation has a body of that sex.
        for (p, o) in [(M, F), (F, M)] {
            let (filter, order) = cast_trio((p, p), (o, o), (o, o)).unwrap();
            let spec = anchor_spec(filter);
            assert_eq!((spec.class, spec.n_actors, spec.roles), (AnchorClass::Trio, 3, &order[..]));
        }
    }

    #[test]
    fn new_packs_have_a_matching_rig_for_every_manifest_stage() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../release/intimacy/packs");
        for (dir, anchor, count) in [
            ("foot_balance", "bed", 14),
            ("foot_edge", "table", 1),
            ("foot_furniture", "couch", 1),
            ("foot_pleasure", "bed", 3),
            ("foot_tandem", "pair_ff", 1),
            ("foot_worship", "bed", 3),
            ("pair_ff", "pair_ff", 2),
            ("threesome_fff", "trio_fff", 3),
            ("threesome_mff", "trio_mff", 23),
            ("threesome_mmf", "trio_mmf", 3),
        ] {
            let pack = crate::pack::load_pack_dir(&root.join(dir)).unwrap();
            assert_eq!(pack.anchor_type, anchor, "{dir}");
            assert_eq!(pack.stages.len(), count, "{dir}");
            let spec = anchor_spec(anchor);
            let expected: Vec<u16> = spec.roles.iter().map(|&role| u16::from(role == F)).collect();
            for stage in &pack.stages {
                assert_eq!(rig_kinds(&stage.clip), expected, "{dir}/{}", stage.id);
                assert!(stage.clip.actors.iter().all(|a| !a.tracks.is_empty()), "{dir}/{}", stage.id);
                assert!(stage.clip.duration.is_finite() && stage.clip.duration > 0.0, "{dir}/{}", stage.id);
            }
        }
    }

    #[test]
    fn packs_are_told_by_their_anchor() {
        assert_eq!(TrioPacks::from_anchors(["bed", "", "trio_fff", "pair_ff"]), TrioPacks::default());
        assert_eq!(TrioPacks::from_anchors(["bed", "TRIO_MFF"]), TrioPacks { mff: true, mmf: false });
        assert_eq!(TrioPacks::from_anchors(["trio_mmf", "trio_mff"]), ALL);
        assert!(ALL.has("trio_mff") && ALL.has("trio_mmf"));
        assert!(!ALL.has("trio_fff") && !ALL.has("bed") && !ALL.has(""));
        assert!(!TrioPacks { mff: true, mmf: false }.has("trio_mmf"));
    }

    #[test]
    fn who_goes_first_and_where_a_new_one_goes() {
        assert_eq!(STAGES.map(Stage::rank), [0, 2, 3, 4, 4, 1]);
        assert_eq!(STAGES.map(Stage::takes_place), [false, true, true, true, true, false]);
        for a in STAGES {
            assert!(!second_goes_first(a, a), "{a:?}: the same rank does not move anyone");
            for b in STAGES {
                assert_eq!(second_goes_first(a, b), b.rank() > a.rank());
                assert!(!(second_goes_first(a, b) && second_goes_first(b, a)));
                let place = place_for_new(a, b);
                match place {
                    Some(i) => assert!(![a, b][i].takes_place(), "{a:?} {b:?}: nobody is thrown out"),
                    None => assert!(a.takes_place() && b.takes_place(), "{a:?} {b:?}"),
                }
            }
        }
        assert!(second_goes_first(Stage::PickupWait, Stage::With));
        assert!(!second_goes_first(Stage::With, Stage::InScene));
        assert_eq!(place_for_new(Stage::Idle, Stage::Idle), Some(0));
        assert_eq!(place_for_new(Stage::With, Stage::Idle), Some(1));
        assert_eq!(place_for_new(Stage::Dismissing, Stage::Idle), Some(1), "a free one before one who is leaving");
        assert_eq!(place_for_new(Stage::With, Stage::Dismissing), Some(1));
        assert_eq!(place_for_new(Stage::Dismissing, Stage::With), Some(0));
    }

    #[test]
    fn the_same_person_is_told_apart() {
        let a = at("Ana", F, 1);
        assert!(same_person(&a, &call("Ana", F, 1)), "invited again by phone");
        assert!(!same_person(&a, &call("Bea", F, 1)), "two contacts with one model");
        assert!(!same_person(&a, &call("Ana", F, 2)));
        assert!(same_person(&a, &Member { name: "Vice City Date", ..a }), "the same ped, whatever the name");
        let reused = Member { id: Some(PedId { handle: 77, ..id(1) }), ..a };
        assert!(!same_person(&a, &reused), "somebody else at the same address");
        // Two women from the street without a contact, with the same body.
        for name in ["Vice City Date", "Club Date"] {
            let (x, y) = (at(name, F, 3), at(name, F, 4));
            let y = Member { model: x.model, ..y };
            assert!(!same_person(&x, &y) && !same_person(&x, &Member { id: None, ..y }));
        }
        let unknown = call("Ana", F, 0);
        assert!(!same_person(&unknown, &unknown), "no model, no proof");
        // The shared names are the ones in `flirt.rs`.
        let flirt = include_str!("flirt.rs");
        assert!(["\"Vice City Date\"", "\"Club Date\""].iter().all(|n| flirt.contains(n)));
        assert!(is_shared_name("Vice City Date") && is_shared_name("Club Date") && !is_shared_name("Ana"));
    }

    #[test]
    fn who_may_join() {
        let (a, b, c) = (at("Ana", F, 1), at("Bea", F, 2), call("Cleo", F, 3));
        let (x, y) = (at("Xavi", M, 5), call("Yago", M, 6));
        assert_eq!(send(JASON, &[], &c), Ok(()));
        assert_eq!(send(JASON, &[a], &c), Ok(()));
        assert_eq!(send(LUCIA, &[x], &y), Ok(()));
        assert_eq!(send(JASON, &[a, b], &c), Err(JoinNo::Full));
        assert_eq!(send(JASON, &[a], &call("Ana", F, 1)), Err(JoinNo::SamePerson));
        assert_eq!(send(JASON, &[x], &y), Err(JoinNo::ThreeMen));
        assert_eq!(send(JASON, &[x], &c), Err(JoinNo::NoScenes));
        assert_eq!(send(JASON, &[a], &y), Err(JoinNo::NoScenes));
        assert_eq!(send(LUCIA, &[a], &c), Err(JoinNo::NoScenes), "three women are for later");
        assert_eq!(send(LUCIA, &[x], &c), Err(JoinNo::NoScenes));
        let without = |mff, mmf| TrioPacks { mff, mmf };
        assert_eq!(send(TrioRules { packs: without(false, true), ..JASON }, &[a], &c), Err(JoinNo::NoPack));
        assert_eq!(send(TrioRules { packs: without(true, false), ..LUCIA }, &[x], &y), Err(JoinNo::NoPack));
        assert_eq!(send(TrioRules { packs: without(true, false), ..JASON }, &[a], &c), Ok(()));
    }

    #[test]
    fn who_is_on_the_way_counts_and_who_is_leaving_does_not() {
        let (a, b, c) = (at("Ana", F, 1), at("Bea", F, 2), call("Cleo", F, 3));
        for stage in STAGES {
            let r = send(JASON, &[a, Member { stage, ..b }], &c);
            assert_eq!(r, if stage.takes_place() { Err(JoinNo::Full) } else { Ok(()) }, "{stage:?}");
        }
        assert_eq!(send(JASON, &[call("Ana", F, 1), call("Bea", F, 2)], &c), Err(JoinNo::Full));
        let leaving = Member { stage: Stage::Dismissing, ..a };
        assert_eq!(send(JASON, &[leaving], &call("Ana", F, 1)), Ok(()), "she can be asked back");
        let mandy_leaving = Member { kind: Kind::Mandy, ..leaving };
        assert_eq!(send(JASON, &[mandy_leaving, b], &c), Ok(()));
    }

    #[test]
    fn the_excluded_ones_do_not_join_and_are_not_joined() {
        let (a, c) = (at("Ana", F, 1), call("Cleo", F, 3));
        for kind in EXCLUDED {
            assert!(kind.excluded());
            let one = Member { kind, name: "Dora", ..at("", F, 2) };
            assert_eq!(send(JASON, &[one], &c), Err(JoinNo::SendHomeFirst("Dora")));
            assert_eq!(send(JASON, &[a], &one), Err(JoinNo::SendHomeFirst("Ana")), "who is there has to go");
            // Alone they come as ever, also with the other protagonist around.
            assert_eq!(send(JASON, &[], &one), Ok(()));
            assert_eq!(send(JASON, &[partner(F)], &one), Ok(()));
            // The reason is not the pack or the group.
            let none = TrioRules { packs: TrioPacks::default(), ..LUCIA };
            assert_eq!(send(none, &[one], &c), Err(JoinNo::SendHomeFirst("Dora")));
        }
        assert!([Kind::Companion, Kind::Partner, Kind::Client, Kind::Mandy].iter().all(|k| !k.excluded()));
    }

    /// Mandy takes one of the two places, first or second, and makes three like anybody else.
    #[test]
    fn mandy_is_a_companion_like_any_other() {
        let mandy = |m: Member<'static>| Member { kind: Kind::Mandy, name: "Mandy", ..m };
        let (here, comes) = (mandy(at("", F, 7)), mandy(call("", F, 7)));
        let (a, b, c) = (at("Ana", F, 1), at("Bea", F, 2), call("Cleo", F, 3));
        for when in [JoinWhen::Sending, JoinWhen::Accepted] {
            for there in [here, comes] {
                assert_eq!(may_join(JASON, when, &[there], &c), Ok(()), "{when:?}: she is first");
                for party in [[there, a], [a, there]] {
                    assert_eq!(may_join(JASON, when, &party, &c), Err(JoinNo::Full), "{when:?}: a third one");
                }
                assert_eq!(may_join(JASON, when, &[there], &comes), Err(JoinNo::SamePerson));
            }
            for there in [a, call("Ana", F, 1)] {
                assert_eq!(may_join(JASON, when, &[there], &comes), Ok(()), "{when:?}: she is second");
            }
            assert_eq!(may_join(JASON, when, &[a, b], &comes), Err(JoinNo::Full), "{when:?}: she is the third");
        }
        // The rules of everybody: no scenes with a man too, no animations, and the other protagonist's place.
        assert_eq!(send(JASON, &[here], &call("Yago", M, 6)), Err(JoinNo::NoScenes));
        assert_eq!(send(TrioRules { packs: TrioPacks::default(), ..JASON }, &[here], &c), Err(JoinNo::NoPack));
        assert_eq!(send(JASON, &[partner(F)], &comes), Ok(()));
        assert_eq!(send(JASON, &[a, partner(F)], &comes), Err(JoinNo::Full));
        for party in [[here, a], [a, here], [here, partner(F)]] {
            assert_eq!(trio_group(JASON, &party).map(|g| g.filter), Some("trio_mff"));
        }
        // The story stays out, with her too.
        let story = Member { kind: Kind::Story, ..call("Dora", F, 8) };
        assert_eq!(send(JASON, &[here], &story), Err(JoinNo::SendHomeFirst("Mandy")));
        assert_eq!(trio_group(JASON, &[here, Member { kind: Kind::Story, ..a }]), None);
    }

    #[test]
    fn the_other_protagonist_takes_a_place_only_when_sending() {
        let (a, c) = (at("Ana", F, 1), call("Cleo", F, 3));
        assert_eq!(send(JASON, &[partner(F)], &c), Ok(()));
        assert_eq!(send(JASON, &[a, partner(F)], &c), Err(JoinNo::Full));
        assert_eq!(may_join(JASON, JoinWhen::Accepted, &[a, partner(F)], &c), Ok(()));
        assert_eq!(send(LUCIA, &[partner(M)], &call("Yago", M, 6)), Ok(()));
        assert_eq!(send(JASON, &[partner(F)], &call("Yago", M, 6)), Err(JoinNo::NoScenes));
        assert_eq!(may_join(JASON, JoinWhen::Accepted, &[partner(F)], &call("Yago", M, 6)), Ok(()));
        // Accepting does not make room for a third companion.
        let b = at("Bea", F, 2);
        assert_eq!(may_join(JASON, JoinWhen::Accepted, &[a, b], &c), Err(JoinNo::Full));
    }

    /// Going with the other protagonist and without the animations for three: someone can still be invited, and
    /// every scene is for two, with whoever is chosen.
    #[test]
    fn without_the_animations_the_other_protagonist_is_not_in_the_way() {
        for (rules, sex) in [(JASON, F), (LUCIA, M)] {
            // None at all, or only those of the other group.
            for packs in [TrioPacks::default(), TrioPacks { mff: sex == M, mmf: sex == F }] {
                let rules = TrioRules { packs, ..rules };
                let (l, invited) = (partner(sex), call("Ana", sex, 1));
                for when in [JoinWhen::Sending, JoinWhen::Accepted] {
                    assert_eq!(may_join(rules, when, &[l], &invited), Ok(()), "{sex:?} {when:?}");
                }
                // A companion is a different matter: that would be the third person of a group without scenes.
                assert_eq!(send(rules, &[at("Bea", sex, 2)], &invited), Err(JoinNo::NoPack));
                // On the way, and then with the player.
                for party in [[l, invited], [l, at("Ana", sex, 1)]] {
                    assert_eq!(trio_group(rules, &party), None);
                    for who in [id(1), id(9)] {
                        let asked = ask(rules, &party, who);
                        assert_eq!(asked, Asked { with: who, other: None });
                        for place in [FLOOR, Place::InVehicle, Place::Furniture(FurnitureKind::Couch)] {
                            for reach in [NEAR, Reach { on_foot: false, dist_m: 50.0, dz_m: 5.0 }] {
                                assert_eq!(start_decision(rules, &party, asked, place, |_| reach), Start::AsToday);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Without the animations the other protagonist changes nothing of what is said about anybody else.
    #[test]
    fn without_the_animations_only_the_companions_are_counted() {
        let (ana, bea, cleo) = (at("Ana", F, 1), at("Bea", F, 2), call("Cleo", F, 3));
        let (xavi, yago) = (at("Xavi", M, 5), call("Yago", M, 6));
        for (rules, l, one, two, three, odd) in [
            (JASON, partner(F), ana, bea, cleo, yago),
            (LUCIA, partner(M), xavi, at("Zeno", M, 7), yago, cleo),
        ] {
            for packs in [TrioPacks::default(), TrioPacks { mff: l.sex == M, mmf: l.sex == F }] {
                let none = TrioRules { packs, ..rules };
                // Someone who would make no group: as ever.
                assert_eq!(send(none, &[l], &odd), Ok(()));
                // With a companion too, the reason is the animations and not the number.
                for party in [[one, l], [l, one]] {
                    assert_eq!(send(none, &party, &three), Err(JoinNo::NoPack));
                }
                // Two companions are two.
                assert_eq!(send(none, &[one, two, l], &three), Err(JoinNo::Full));
            }
            // With the animations of this group, the other protagonist is in the way as before.
            let only_own = TrioRules { packs: TrioPacks { mff: l.sex == F, mmf: l.sex == M }, ..rules };
            for rules in [rules, only_own] {
                assert_eq!(send(rules, &[l], &odd), Err(JoinNo::NoScenes));
                assert_eq!(send(rules, &[one, l], &three), Err(JoinNo::Full));
                assert_eq!(send(rules, &[l], &three), Ok(()));
            }
        }
        // Jason and two men: never, whatever is installed and whoever else is there.
        for packs in [ALL, TrioPacks { mff: true, mmf: false }, TrioPacks::default()] {
            assert_eq!(send(TrioRules { packs, ..JASON }, &[xavi], &yago), Err(JoinNo::ThreeMen));
        }
        assert_eq!(send(TrioRules { packs: TrioPacks::default(), ..JASON }, &[xavi, partner(F)], &yago), Err(JoinNo::ThreeMen));
    }

    /// A client of Lucia's.
    fn client<'a>(name: &'a str, n: usize) -> Member<'a> {
        Member { kind: Kind::Client, ..at(name, M, n) }
    }

    /// Lucia with a client and the other protagonist, a hired man or another client: three, from either of them.
    #[test]
    fn a_client_is_one_of_three_like_any_man() {
        let c = client("Carl", 5);
        for other in [partner(M), at("Xavi", M, 6), client("Dean", 7)] {
            let (ci, oi) = (c.id.unwrap(), other.id.unwrap());
            for party in [[c, other], [other, c]] {
                assert_eq!(trio_group(LUCIA, &party).map(|g| g.filter), Some("trio_mmf"), "{other:?}");
                for (with, along) in [(ci, oi), (oi, ci)] {
                    let asked = ask(LUCIA, &party, with);
                    assert_eq!(asked, Asked { with, other: Some(along) });
                    let go = |place, reach| start_decision(LUCIA, &party, asked, place, |_| reach);
                    let trio = Start::Trio { with, other: along, filter: "trio_mmf" };
                    assert_eq!(go(FLOOR, NEAR), trio);
                    assert_eq!(go(Place::Furniture(FurnitureKind::Bed), NEAR), trio);
                    assert_eq!(go(Place::Furniture(FurnitureKind::Couch), NEAR), Start::NoRoom);
                    assert_eq!(go(FLOOR, Reach { dist_m: 20.0, ..NEAR }), Start::TooFar);
                    // One of them goes away before the answer.
                    for left in party {
                        let r = start_decision(LUCIA, &[left], asked, FLOOR, |_| NEAR);
                        assert_eq!(r, Start::Pair(left.id.unwrap()));
                    }
                }
            }
            // Asked while alone with the client: whoever comes later is not in it.
            assert_eq!(start_decision(LUCIA, &[c, other], ask(LUCIA, &[c], ci), FLOOR, |_| NEAR), Start::AsToday);
        }
        // Alone, with the other one only near (not in the party), on the way or leaving: as today.
        assert_eq!(ask(LUCIA, &[c], id(5)).other, None);
        for stage in [Stage::Coming, Stage::PickupWait, Stage::Dismissing] {
            assert_eq!(trio_group(LUCIA, &[c, Member { stage, ..client("Dean", 7) }]), None, "{stage:?}");
        }
    }

    #[test]
    fn a_client_joins_and_is_joined_like_any_man() {
        let (carl, xavi, dean) = (client("Carl", 5), at("Xavi", M, 6), client("Dean", 7));
        let call = |m: Member<'static>| Member { stage: Stage::Coming, id: None, ..m };
        for (there, comes) in [(carl, xavi), (xavi, carl), (carl, dean)] {
            for when in [JoinWhen::Sending, JoinWhen::Accepted] {
                assert_eq!(may_join(LUCIA, when, &[there], &call(comes)), Ok(()));
                assert_eq!(may_join(LUCIA, when, &[call(there)], &call(comes)), Ok(()), "on the way too");
            }
        }
        assert_eq!(send(LUCIA, &[partner(M)], &call(carl)), Ok(()));
        assert_eq!(send(LUCIA, &[carl, partner(M)], &call(dean)), Err(JoinNo::Full));
        assert_eq!(send(LUCIA, &[carl, xavi], &call(dean)), Err(JoinNo::Full));
        assert_eq!(send(LUCIA, &[carl], &call(carl)), Err(JoinNo::SamePerson));
        assert_eq!(send(LUCIA, &[carl], &call(at("Cleo", F, 3))), Err(JoinNo::NoScenes));
        // Who stays out still does, with a client too.
        for kind in EXCLUDED {
            let one = Member { kind, ..at("Raul", M, 8) };
            assert_eq!(send(LUCIA, &[carl], &call(one)), Err(JoinNo::SendHomeFirst("Carl")));
            assert_eq!(send(LUCIA, &[one], &call(carl)), Err(JoinNo::SendHomeFirst("Raul")));
            assert_eq!(trio_group(LUCIA, &[carl, one]), None);
        }
    }

    #[test]
    fn a_client_without_the_animations_or_with_the_option_off() {
        let (carl, xavi, dean) = (client("Carl", 5), at("Xavi", M, 6), client("Dean", 7));
        let off = TrioRules { enabled: false, ..LUCIA };
        let bare = TrioRules { packs: TrioPacks::default(), ..LUCIA };
        let only_mff = TrioRules { packs: TrioPacks { mff: true, mmf: false }, ..LUCIA };
        for rules in [off, bare, only_mff] {
            for other in [partner(M), xavi, dean] {
                let party = [carl, other];
                assert_eq!(trio_group(rules, &party), None);
                for who in party.map(|m| m.id.unwrap()) {
                    let asked = ask(rules, &party, who);
                    assert_eq!(asked, Asked { with: who, other: None });
                    for place in [FLOOR, Place::Furniture(FurnitureKind::Couch), Place::InVehicle] {
                        assert_eq!(start_decision(rules, &party, asked, place, |_| NEAR), Start::AsToday);
                    }
                }
            }
            // The other protagonist is not in the way; a second man is told what is missing, or comes if off.
            assert_eq!(send(rules, &[partner(M)], &carl), Ok(()));
            let second = if rules.enabled { Err(JoinNo::NoPack) } else { Ok(()) };
            for (there, comes) in [(carl, xavi), (xavi, carl), (carl, dean)] {
                assert_eq!(send(rules, &[there], &comes), second);
            }
        }
    }

    #[test]
    fn notices_say_what_the_design_says() {
        for (no, text) in [
            (JoinNo::Full, "You already have two people with you."),
            (JoinNo::SamePerson, "Cleo is already with you."),
            (JoinNo::ThreeMen, "No scenes for three men. Cleo was not invited."),
            (JoinNo::NoScenes, "No scenes for this group. Cleo was not invited."),
            (JoinNo::NoPack, "The animations for this trio are not installed."),
            (JoinNo::SendHomeFirst("Ana"), "Send Ana home first."),
        ] {
            assert_eq!(no.notice("Cleo"), text);
        }
        assert_eq!(Start::TooFar.notice(), Some("Bring both of them closer."));
        assert_eq!(Start::NoRoom.notice(), Some("No room for three here. Try a bed or open floor."));
        for quiet in [Start::AsToday, Start::Pair(id(1)), Start::Nobody] {
            assert_eq!(quiet.notice(), None);
        }
    }

    #[test]
    fn off_nothing_changes() {
        let off = TrioRules { enabled: false, ..JASON };
        let (a, b, m) = (at("Ana", F, 1), at("Bea", F, 2), at("Xavi", M, 5));
        for party in [&[][..], &[a], &[a, b], &[a, partner(F)], &[m, m]] {
            for c in [call("Cleo", F, 3), call("Ana", F, 1), call("Yago", M, 6)] {
                assert_eq!(send(off, party, &c), Ok(()));
            }
            assert_eq!(trio_group(off, party), None);
            let asked = ask(off, party, id(1));
            assert_eq!(asked, Asked { with: id(1), other: None });
            for place in [FLOOR, Place::InVehicle, Place::Furniture(FurnitureKind::Couch)] {
                let far = Reach { on_foot: false, dist_m: 400.0, dz_m: 9.0 };
                assert_eq!(start_decision(off, party, asked, place, |_| far), Start::AsToday);
            }
        }
    }

    #[test]
    fn you_are_three_with_two_who_are_with_you() {
        let (a, b, x, y) = (at("Ana", F, 1), at("Bea", F, 2), at("Xavi", M, 5), at("Yago", M, 6));
        let mff = |p: [usize; 2]| Some(TrioGroup { two: p.map(id), filter: "trio_mff" });
        assert_eq!(trio_group(JASON, &[a, b]), mff([1, 2]));
        assert_eq!(trio_group(JASON, &[a, partner(F)]), mff([1, 9]));
        assert_eq!(trio_group(JASON, &[partner(F), a]), mff([1, 9]), "whatever the order");
        assert_eq!(trio_group(JASON, &[partner(F), a, b]), mff([1, 2]), "two companions leave no room");
        assert_eq!(trio_group(LUCIA, &[x, y]), Some(TrioGroup { two: [id(5), id(6)], filter: "trio_mmf" }));
        assert_eq!(trio_group(LUCIA, &[x, partner(M)]), Some(TrioGroup { two: [id(5), id(9)], filter: "trio_mmf" }));
        // One, or nobody.
        for party in [&[][..], &[a], &[partner(F)]] {
            assert_eq!(trio_group(JASON, party), None);
        }
        // Groups without animations here, and without the pack.
        for (rules, party) in [(JASON, [a, x]), (JASON, [x, y]), (LUCIA, [a, b]), (LUCIA, [a, x])] {
            assert_eq!(trio_group(rules, &party), None);
        }
        let no_mff = TrioRules { packs: TrioPacks { mff: false, mmf: true }, ..JASON };
        assert_eq!(trio_group(no_mff, &[a, b]), None);
        assert_eq!(trio_group(no_mff, &[a, partner(F)]), None);
    }

    #[test]
    fn you_are_not_three_with_anyone_else() {
        let (a, b) = (at("Ana", F, 1), at("Bea", F, 2));
        for stage in STAGES {
            let r = trio_group(JASON, &[a, Member { stage, ..b }]);
            assert_eq!(r.is_some(), stage == Stage::With, "{stage:?}");
        }
        for kind in EXCLUDED {
            let one = Member { kind, ..b };
            assert_eq!(trio_group(JASON, &[a, one]), None);
            assert_eq!(trio_group(JASON, &[one, partner(F)]), None, "{kind:?} and the other protagonist");
        }
        // While a second companion is on the way, the one here and the other protagonist are two.
        let coming = Member { stage: Stage::PickupWait, ..b };
        assert_eq!(trio_group(JASON, &[a, coming, partner(F)]).unwrap().two, [id(1), id(9)]);
        // Without a ped, or twice the same one, there is no second person.
        assert_eq!(trio_group(JASON, &[a, Member { id: None, ..b }]), None);
        assert_eq!(trio_group(JASON, &[a, a]), None);
        assert_eq!(trio_group(JASON, &[a, Member { id: Some(PedId { handle: 5, ..id(1) }), ..b }]), None);
    }

    #[test]
    fn either_of_the_two_brings_the_other() {
        let party = [at("Ana", F, 1), partner(F)];
        assert_eq!(ask(JASON, &party, id(1)), Asked { with: id(1), other: Some(id(9)) });
        assert_eq!(ask(JASON, &party, id(9)), Asked { with: id(9), other: Some(id(1)) });
        assert_eq!(ask(JASON, &party, id(4)), Asked { with: id(4), other: None }, "somebody else on the street");
        let stale = PedId { handle: 8, ..id(1) };
        assert_eq!(ask(JASON, &party, stale).other, None);
        // Only near, so not in the party: two people.
        assert_eq!(ask(JASON, &party[..1], id(1)).other, None);
    }

    #[test]
    fn places_for_three() {
        use FurnitureKind::*;
        assert!(place_for_three(FLOOR) && !place_for_three(Place::Floor { clear: false }));
        assert!(!place_for_three(Place::InVehicle));
        let mut seen = 0;
        for kind in (0..=u8::MAX).filter_map(FurnitureKind::from_tag) {
            seen += 1;
            assert!(furniture_fits(kind, false), "{kind:?}: two people as ever");
            assert_eq!(furniture_fits(kind, true), kind == Bed, "{kind:?}");
            assert_eq!(place_for_three(Place::Furniture(kind)), kind == Bed, "{kind:?}");
        }
        assert_eq!(seen, 12);
        assert_eq!(TruckBed.anchor_type(), Bed.anchor_type(), "why the kind is asked and not the anchor");
    }

    #[test]
    fn how_near_is_near() {
        assert!(NEAR.near());
        assert!(Reach { dist_m: 5.99, dz_m: -2.2, ..NEAR }.near());
        for far in [
            Reach { on_foot: false, ..NEAR },
            Reach { dist_m: TRIO_START_DIST_M, ..NEAR },
            Reach { dist_m: f32::NAN, ..NEAR },
            Reach { dz_m: 2.3, ..NEAR },
            Reach { dz_m: -2.3, ..NEAR },
            Reach { dz_m: f32::NAN, ..NEAR },
        ] {
            assert!(!far.near(), "{far:?}");
        }
    }

    /// The one beside the player and the other one up to 15 m away: the scene starts and puts her in her place. Not
    /// farther, not in a car, not on another floor; and one of the two always beside him.
    #[test]
    fn the_other_one_may_be_a_few_steps_away() {
        let at = |dist_m| Reach { dist_m, ..NEAR };
        assert_eq!(TRIO_GATHER_DIST_M, 15.0);
        for d in [2.0, 6.0, 10.0, 12.0, 15.0] {
            assert!(at(d).gatherable(), "{d}");
            assert!(trio_reach_ok(NEAR, at(d)) && trio_reach_ok(at(d), NEAR), "{d}: whichever of the two is beside him");
        }
        for bad in [
            at(15.01),
            at(20.0),
            at(f32::NAN),
            Reach { on_foot: false, ..at(12.0) },
            Reach { dz_m: 2.3, ..at(12.0) },
            Reach { dz_m: f32::NAN, ..at(12.0) },
        ] {
            assert!(!bad.gatherable(), "{bad:?}");
            assert!(!trio_reach_ok(NEAR, bad) && !trio_reach_ok(bad, NEAR), "{bad:?}");
        }
        // Nobody beside him: both a few steps away is not enough.
        assert!(!trio_reach_ok(at(7.0), at(12.0)) && !trio_reach_ok(at(6.0), at(6.0)));
        // The one beside him in a car does not count either.
        assert!(!trio_reach_ok(Reach { on_foot: false, ..NEAR }, at(12.0)));
    }

    #[test]
    fn three_start_together_or_not_at_all() {
        let party = [at("Ana", F, 1), at("Bea", F, 2)];
        for (with, other) in [(1, 2), (2, 1)] {
            let asked = ask(JASON, &party, id(with));
            let go = |place, reach: &dyn Fn(PedId) -> Reach| start_decision(JASON, &party, asked, place, reach);
            let trio = Start::Trio { with: id(with), other: id(other), filter: "trio_mff" };
            assert_eq!(go(FLOOR, &|_| NEAR), trio);
            assert_eq!(go(Place::Furniture(FurnitureKind::Bed), &|_| NEAR), trio);
            for place in [
                Place::Floor { clear: false },
                Place::InVehicle,
                Place::Furniture(FurnitureKind::Couch),
                Place::Furniture(FurnitureKind::TruckBed),
            ] {
                assert_eq!(go(place, &|_| NEAR), Start::NoRoom, "{place:?}");
            }
            // Either of them far away or in a car.
            for who in [1, 2] {
                let r = go(FLOOR, &|p| if p == id(who) { Reach { dist_m: 12.0, ..NEAR } } else { NEAR });
                assert_eq!(r, trio, "12 m away: put in her place when it starts");
                for bad in [Reach { dist_m: 20.0, ..NEAR }, Reach { on_foot: false, ..NEAR }] {
                    let r = go(FLOOR, &|p| if p == id(who) { bad } else { NEAR });
                    assert_eq!(r, Start::TooFar);
                }
            }
            assert_eq!(go(Place::InVehicle, &|_| Reach { dist_m: 20.0, ..NEAR }), Start::TooFar);
        }
        let party = [at("Xavi", M, 5), partner(M)];
        let asked = ask(LUCIA, &party, id(9));
        let r = start_decision(LUCIA, &party, asked, FLOOR, |_| NEAR);
        assert_eq!(r, Start::Trio { with: id(9), other: id(5), filter: "trio_mmf" });
    }

    #[test]
    fn changes_between_the_question_and_the_answer() {
        let (a, b, l) = (at("Ana", F, 1), at("Bea", F, 2), partner(F));
        let go = |rules, party: &[Member], asked| start_decision(rules, party, asked, FLOOR, |_| NEAR);
        let both = Asked { with: id(1), other: Some(id(2)) };
        // One left, was lost, or somebody else is at the address.
        assert_eq!(go(JASON, &[a], both), Start::Pair(id(1)));
        assert_eq!(go(JASON, &[b], both), Start::Pair(id(2)));
        assert_eq!(go(JASON, &[a, Member { stage: Stage::Dismissing, ..b }], both), Start::Pair(id(1)));
        let changed = Member { id: Some(PedId { handle: 50, ..id(2) }), ..b };
        assert_eq!(go(JASON, &[a, changed], both), Start::Pair(id(1)));
        assert_eq!(go(JASON, &[], both), Start::Nobody);
        // The one who is left has to be here.
        let far = |_| Reach { dist_m: 300.0, ..NEAR };
        assert_eq!(start_decision(JASON, &[a], both, FLOOR, far), Start::Nobody);
        // Two people can use what three cannot.
        let couch = Place::Furniture(FurnitureKind::Couch);
        assert_eq!(start_decision(JASON, &[a], both, couch, |_| NEAR), Start::Pair(id(1)));
        // The other protagonist left the group.
        let with_l = ask(JASON, &[a, l], id(9));
        assert_eq!(go(JASON, &[a], with_l), Start::Pair(id(1)));
        // Somebody came: the scene is with who was asked for.
        assert_eq!(go(JASON, &[a, b], ask(JASON, &[a], id(1))), Start::AsToday);
        assert_eq!(go(JASON, &[a, b, l], with_l), Start::Trio { with: id(9), other: id(1), filter: "trio_mff" });
        let mandy = Member { kind: Kind::Mandy, ..at("Mandy", F, 3) };
        let r = go(JASON, &[mandy, a, l], with_l);
        assert_eq!(r, Start::Trio { with: id(9), other: id(1), filter: "trio_mff" }, "whoever it is who came");
        // Switched off in between, with both still there: as today, with who was chosen.
        assert_eq!(go(TrioRules { enabled: false, ..JASON }, &[a, b], both), Start::AsToday);
    }

    // ---- the other protagonist -------------------------------------------------------------------

    const GOES: PartnerReading = PartnerReading {
        id: PedId { ped: 0x9000, handle: 9 },
        together: Some(true),
        mission: Some(false),
        alive: true,
        adult_ok: true,
        dist_m: 3.0,
        in_scene: false,
    };
    const ALONE: PartnerReading = PartnerReading { together: Some(false), ..GOES };
    const UNREAD: PartnerReading = PartnerReading { together: None, ..GOES };

    /// One who counts since 1500.
    fn joined() -> PartnerWatch {
        let mut w = PartnerWatch::new();
        assert_eq!(w.look(1_000, GOES), None);
        assert_eq!(w.look(1_500, GOES), Some(GOES.id));
        w
    }

    #[test]
    fn being_near_is_not_being_together() {
        let mut w = PartnerWatch::new();
        assert_eq!(w.counts(), None);
        for t in 0..100 {
            assert_eq!(w.look(t * 100, PartnerReading { dist_m: 0.5, ..ALONE }), None);
        }
    }

    #[test]
    fn it_takes_two_readings_half_a_second_apart() {
        let mut w = PartnerWatch::new();
        for t in [0, 100, 200, 300, 400, 499] {
            assert_eq!(w.look(t, GOES), None, "{t}");
        }
        assert_eq!(w.look(500, GOES), Some(GOES.id));
        // In a row: one against, or one that cannot be read, starts it again.
        for broken in [ALONE, UNREAD] {
            let mut w = PartnerWatch::new();
            w.look(0, GOES);
            w.look(400, broken);
            assert_eq!(w.look(600, GOES), None);
            assert_eq!(w.look(1_099, GOES), None);
            assert_eq!(w.look(1_100, GOES), Some(GOES.id));
        }
    }

    #[test]
    fn one_reading_against_does_not_end_it() {
        let mut w = joined();
        assert!(w.look(1_600, ALONE).is_some());
        assert!(w.look(1_700, GOES).is_some());
        assert!(w.look(1_950, ALONE).is_some(), "the one before does not add up");
        assert!(w.look(2_249, ALONE).is_some());
        assert_eq!(w.look(2_250, ALONE), None);
        assert_eq!(w.look(2_300, GOES), None, "and back needs the half second again");
        assert!(w.look(2_800, GOES).is_some());
    }

    #[test]
    fn unread_keeps_the_last_answer_for_two_seconds() {
        let mut w = joined();
        assert!(w.look(2_000, UNREAD).is_some());
        assert!(w.look(3_500, UNREAD).is_some());
        assert_eq!(w.look(3_501, UNREAD), None);
        assert_eq!(w.look(3_600, GOES), None, "from the start");
        assert!(w.look(4_100, GOES).is_some());
        // It does not hide that they parted.
        let mut w = joined();
        w.look(1_600, ALONE);
        assert!(w.look(1_700, UNREAD).is_some());
        assert_eq!(w.look(1_900, ALONE), None);
        assert_eq!(PartnerWatch::new().look(0, UNREAD), None);
    }

    #[test]
    fn only_when_the_game_says_there_is_no_mission() {
        assert!(no_mission(Some(false)) && !no_mission(Some(true)) && !no_mission(None));
        for mission in [Some(true), None] {
            let mut w = joined();
            assert_eq!(w.look(1_600, PartnerReading { mission, ..GOES }), None, "{mission:?}: at once");
            assert!(w.look(1_700, GOES).is_some());
            let mut w = PartnerWatch::new();
            for t in 0..50 {
                assert_eq!(w.look(t * 100, PartnerReading { mission, ..GOES }), None);
            }
        }
    }

    #[test]
    fn dead_refused_far_or_somebody_else_does_not_count() {
        for bad in [
            PartnerReading { alive: false, ..GOES },
            PartnerReading { adult_ok: false, ..GOES },
            PartnerReading { adult_ok: false, in_scene: true, ..GOES },
            PartnerReading { id: PedId { handle: 10, ..GOES.id }, ..GOES },
        ] {
            let mut w = joined();
            assert_eq!(w.look(1_600, bad), None, "{bad:?}");
            assert_eq!(w.look(1_700, GOES), None, "{bad:?}: all from the start");
            assert_eq!(w.look(2_200, GOES), Some(GOES.id));
        }
        // Never, however long it goes on.
        let mut w = PartnerWatch::new();
        for t in 0..50 {
            assert_eq!(w.look(t * 100, PartnerReading { adult_ok: false, ..GOES }), None);
        }
        let mut w = joined();
        for dist_m in [PARTNER_MAX_DIST_M, 200.0, f32::NAN] {
            assert_eq!(w.look(1_600, PartnerReading { dist_m, ..GOES }), None);
        }
        assert!(w.look(1_700, PartnerReading { dist_m: 29.9, ..GOES }).is_some());
        w.forget();
        assert_eq!(w, PartnerWatch::new());
        // The clock went back (a save was loaded).
        let mut w = joined();
        assert_eq!(w.look(100, GOES), None);
    }

    #[test]
    fn a_scene_does_not_undo_it() {
        let mut w = joined();
        for t in 16..200 {
            let r = PartnerReading { in_scene: true, together: Some(false), ..GOES };
            assert!(w.look(t * 100, r).is_some(), "{t}");
        }
        // Afterwards it counts from then on.
        assert!(w.look(20_000, UNREAD).is_some());
        assert!(w.look(20_100, ALONE).is_some());
        assert_eq!(w.look(20_400, ALONE), None);
        // Nor does it make them be together.
        let mut w = PartnerWatch::new();
        for t in 0..50 {
            assert_eq!(w.look(t * 100, PartnerReading { in_scene: true, ..GOES }), None);
        }
        assert_eq!(joined().look(1_600, PartnerReading { in_scene: true, alive: false, ..GOES }), None);
    }
}
