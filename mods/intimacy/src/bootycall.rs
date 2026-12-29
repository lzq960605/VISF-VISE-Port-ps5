//! Mandy Bootycall Companion Spawner, Follower/Vehicle AI & Safehouse Hangout Controller
//! (Milestones 3 & 4 of `notes/mandy-bootycall-plan.md`).
//!
//! 100% native in-game integration — zero fake stand-ins, zero savegame mutation:
//! - Consumes `phone::take_invite_accepted()` after Jason texts Mandy via native WhatUp!.
//! - Streams `cs_mandy` (`0x9546_0BFD_B390_7738`) via 2-stage TLS-free `CModelRequest` + `strModelRequest`.
//! - Spawns `cs_mandy` in her stock default outfit via `CPedFactory::CreatePedDirect` (`[params+8] = 0x22`).
//! - Attaches a live native `CBlipManager` companion blip (`"Mandy"`, `blip_ambient_partner`) + GPS road route.
//! - **Mode A (Jason > 80 m from Key Lento Safehouse):** Mandy waits outside her Key Lento house
//!   (`[-2207.06, -5453.07, 3.82]`) with a GPS route; when Jason arrives within 28 m she joins Jason's
//!   native `PLAYER_GROUP` (`CPedGroup` + `CPedGroupIntelligence` + `CTaskFollowLeaderInFormation`) so the
//!   engine natively handles her on-foot navmesh following and vehicle boarding/exiting.
//! - **Mode B (Jason <= 80 m from Key Lento Safehouse):** Mandy spawns at ground level right at the foot
//!   of Jason's crib stairs (`[-2356.7, -5524.9, 3.0]`, falling back to the south yard `[-2343.5, -5542.8, 2.9]`
//!   if Jason is already standing downstairs near the stairs) and immediately joins Jason's native
//!   `PLAYER_GROUP` so she walks right up the stairs to him in ~5 seconds via navmesh.
//! - Inside Jason's Key Lento Safehouse (or any Leonida safehouse zone), displays the game's native
//!   bottom-right `CUiPrompt` prompts (`"Spend Time With Mandy"` `[Y/E]` and `"Send Mandy Home"` `[X/G]`).
//! - Launches the existing paired intimacy scene with `from_mandy_sink = false` (zero Pipework pause hooks),
//!   restores stock outfits atomically via `undress.rs`, and cleans up cleanly on dismissal or any abort.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::math::Vec3;
use crate::rva::{
    ActiveProtagonist, DEFAULT_NAVMESH_FINAL_HEADING, GroupId16, JASON_MODEL_KEY, LUCIA_MODEL_KEY, MANDY_MODEL_KEY,
    MANDY_PIPEWORK_OUTFIT_ID, MANDY_PROMPT_NAME_HASH, PinnedPedModelReq, TASK_ID_CONTROL_MOVEMENT, active_protagonist,
    add_native_blip_modifier_locked, clear_native_blip_route_locked,
    clear_ped_tasks_primary_locked, clear_ped_tasks_real_locked,
    configure_companion_ped_locked, create_native_blip_at_coords_locked, default_model_look,
    entity_handle, entity_world_pos, find_model_look_by_outfit, for_each_live_ped, get_interior_at_coords,
    get_ped_group_index_locked, has_look_loaded, interior_proxy_info, is_jason_ped, is_lucia_ped, is_on_mission,
    is_ped_dead_or_dying, is_ped_in_group_of_locked, is_ped_live, is_ped_model, is_ped_task_active,
    is_pipework_completed, local_player_ped, ped_current_vehicle, ped_model_key64, probe_floor_stand_pos,
    queue_destroy_entity_locked, remove_native_blip_locked, remove_ped_from_group_locked,
    scan_same_floor_doors, set_entity_coords_locked, set_group_formation_locked,
    set_group_separation_range_locked, set_native_blip_coords_locked, set_native_blip_route_locked,
    set_native_gps_blip_locked, set_ped_as_group_member_locked,
    set_ped_never_leaves_group_locked,
    set_ped_prompt_name_hash_locked, spawn_world_ped_stock_locked,
    task_follow_nav_mesh_to_coord_locked, task_leave_vehicle_locked, task_wander_standard_locked,
    unconfigure_companion_ped_locked,
};
use crate::roles::{ActorRole, Kind, Member, PedId, Stage};
use crate::undress::{FemaleNudeProfile, MaleNudeProfile};

/// Describes any companion summoned through VISF (Mandy, Story Males, Fappages strippers, or Pester dates).
#[derive(Clone, Copy, Debug)]
pub struct CompanionSpec {
    pub display_name: &'static str,
    pub model_key: u64,
    pub outfit_id: Option<u32>,
    pub prompt_name_hash: u32,
    pub pickup_pos: Vec3,
    pub pickup_area_name: &'static str,
    /// Fork: the picture in the phone, or 0.
    pub portrait_tex_id: u64,
    pub requires_pipework: bool,
    pub is_mandy_bootycall: bool,
    /// Cash fee in USD deducted from the player's real the Xbox title Green Wallet on dismissal (`0` for story/Pester),
    /// OR earned by Lucia when `is_paying_client == true`.
    pub rate_usd: u32,
    /// When `true`, this companion is a paying incall client booked via Lucia's reversed Fappages listing:
    /// completing a Pole Show, Private Couch Lap Dance, or Full VIP VISF session CREDITS real cash to Lucia,
    /// and `"Send Home"` NEVER deducts cash from Lucia.
    pub is_paying_client: bool,
    /// Optional preferred incall request type when `is_paying_client == true`.
    pub client_request_kind: Option<crate::fappages::ClientRequestKind>,
    pub nude_profile: FemaleNudeProfile,
    /// When `Some`, this companion is a male (`mr1`) ped and uses `MaleNudeProfile` instead of `nude_profile`.
    pub male_nude_profile: Option<MaleNudeProfile>,
}

impl CompanionSpec {
    #[inline]
    pub const fn is_male(&self) -> bool {
        self.male_nude_profile.is_some()
    }

    /// Mandy's exact verified Pipework / Key Lento Bootycall profile (100% preserved).
    pub const fn mandy() -> Self {
        Self {
            display_name: "Mandy",
            model_key: MANDY_MODEL_KEY,
            outfit_id: Some(MANDY_PIPEWORK_OUTFIT_ID),
            prompt_name_hash: MANDY_PROMPT_NAME_HASH,
            pickup_pos: MANDY_HOUSE_PICKUP_POS,
            pickup_area_name: "her place in Key Lento",
            portrait_tex_id: 0,
            requires_pipework: true,
            is_mandy_bootycall: true,
            rate_usd: 0,
            is_paying_client: false,
            client_request_kind: None,
            nude_profile: FemaleNudeProfile::mandy(),
            male_nude_profile: None,
        }
    }
}

/// Fork: what whoever is coming, or a client of Lucia's, says on the way.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Says {
    Agreed,
    NotNow,
    NotAtAll,
    Arrived { inside: bool },
    /// They meet. `home`: it is at home already.
    Joined { home: bool },
    LeftBehind,
    /// `paid`: the player just paid, which has a line of its own.
    GoesHome { happy: bool, paid: bool },
}

/// The words for the phone, without a price or what it is for, and the small line.
fn words(spec: &CompanionSpec, says: Says) -> (String, String) {
    let (n, usd) = (spec.display_name, spec.rate_usd);
    let (phone, small) = match (says, spec.is_paying_client) {
        (Says::Agreed, true) => ("See you at your place in Crosstown.".into(), format!("{n} will meet you at your place (+${usd})")),
        (Says::Agreed, false) => {
            let area = spec.pickup_area_name;
            let own = area.strip_prefix("her ").or(area.strip_prefix("his "));
            let mine = match own {
                Some(rest) => format!("at my {rest}"),
                None => format!("outside {}", area.replace("where you met", "where we met")),
            };
            // The map has the rest.
            let short = [" in ", " on "].iter().find_map(|s| area.split_once(s)).map_or(area, |a| a.0);
            (format!("I'm {mine}. Come pick me up."), format!("Pick up {n} at {short}"))
        }
        (Says::NotNow, _) => ("Sorry, can't make it. Try me again later.".into(), format!("{n} can't make it. Try again")),
        (Says::NotAtAll, _) => ("Sorry, I can't make it tonight.".into(), format!("{n} can't make it. Try someone else")),
        (Says::Arrived { .. }, true) => ("I just got to your place.".into(), format!("{n} is at your place (+${usd})")),
        (Says::Arrived { inside: true }, false) => ("I'm at your place, coming in.".into(), format!("{n} is at your place, coming in")),
        (Says::Arrived { inside: false }, false) => ("Just pulled up outside your place.".into(), format!("{n} just pulled up outside")),
        (Says::Joined { home: true }, true) => ("I'm here.".into(), format!("{n} is here (+${usd})")),
        (Says::Joined { home: false }, true) => ("I'm outside with you. Let's go in.".into(), format!("Take {n} inside (+${usd})")),
        (Says::Joined { .. }, false) => ("There you are. Let's go to your place.".into(), format!("Take {n} back to your place")),
        (Says::LeftBehind, _) => ("Where did you go? I'm heading home.".into(), format!("You left {n} behind")),
        (Says::GoesHome { happy: true, .. }, true) => ("That was great. See you soon.".into(), format!("{n} left happy")),
        (Says::GoesHome { .. }, true) => ("Heading home. Another time.".into(), format!("{n} went home")),
        (Says::GoesHome { paid, .. }, false) => {
            ("Heading home. Text me anytime.".into(), if paid { String::new() } else { format!("{n} is heading home") })
        }
    };
    (phone, small)
}

/// Every line there can be about whoever may come.
#[cfg(test)]
pub fn sim_lines() -> Vec<String> {
    let mut out = Vec::new();
    for spec in sim_specs() {
        for says in SAYS {
            out.push(words(&spec, says).1);
        }
        out.push(paid_line(&spec, i64::from(spec.rate_usd)));
        for is_tip in [true, false] {
            let c = PendingClientCredit { amount_usd: 750, toast_title: "", client_name: spec.display_name, is_tip, who: None };
            out.push(credit_line(&c, 99_999_999));
        }
    }
    out.retain(|l| !l.is_empty());
    out
}
/// The same for what they write.
#[cfg(test)]
pub fn sim_phone_lines() -> Vec<String> {
    sim_specs().iter().flat_map(|spec| SAYS.map(|says| words(spec, says).0)).collect()
}
#[cfg(test)]
const SAYS: [Says; 12] = [
    Says::Agreed,
    Says::NotNow,
    Says::NotAtAll,
    Says::Arrived { inside: true },
    Says::Arrived { inside: false },
    Says::Joined { home: true },
    Says::Joined { home: false },
    Says::LeftBehind,
    Says::GoesHome { happy: true, paid: false },
    Says::GoesHome { happy: false, paid: false },
    Says::GoesHome { happy: true, paid: true },
    Says::GoesHome { happy: false, paid: true },
];
#[cfg(test)]
fn sim_specs() -> Vec<CompanionSpec> {
    let mut v = vec![CompanionSpec::mandy()];
    v.extend(crate::fappages::FAPPAGES_ADS.iter().enumerate().map(|(i, a)| a.to_companion_spec(i)));
    v.extend((1..crate::fappages::AD_COUNT).map(|i| crate::fappages::lucia_client_ad_to_companion_spec(i, true)));
    v.extend(crate::pester::PESTER_PROFILES.iter().enumerate().map(|(i, p)| p.to_companion_spec(i)));
    v.extend(crate::phone::STORY_MALE_CONTACTS.iter().enumerate().map(|(i, p)| p.to_companion_spec(i)));
    v.push(CompanionSpec { pickup_area_name: "the spot where you met", ..v[1] });
    // The profile that is never shown is blank.
    v.retain(|s| !s.display_name.is_empty());
    v
}

fn tell(spec: &CompanionSpec, says: Says) {
    let (phone, small) = words(spec, says);
    let portrait = if spec.is_mandy_bootycall { crate::phone::mandy_avatar() } else { spec.portrait_tex_id };
    crate::notices::message(crate::notices::Message { name: spec.display_name, portrait, phone, small, tone: false });
}

/// The one who is with the player says each of these.
#[cfg(test)]
pub fn sim_tell_all() -> usize {
    let spec = STATE.lock().unwrap().active_spec;
    let all = [Says::Agreed, Says::NotNow, Says::NotAtAll, Says::Arrived { inside: false }, Says::Joined { home: false }, Says::LeftBehind, Says::GoesHome { happy: true, paid: false }];
    all.map(|s| tell(&spec, s)).len()
}
#[cfg(test)]
pub fn sim_tell(spec: &CompanionSpec) {
    tell(spec, Says::LeftBehind);
}

/// What the player paid, exactly.
fn paid_line(spec: &CompanionSpec, usd: i64) -> String {
    format!("You paid {} ${usd}. {} heading home", spec.display_name, if spec.is_male() { "He's" } else { "She's" })
}

fn credit_line(c: &PendingClientCredit, cash: i64) -> String {
    let did = if c.is_tip { "tipped" } else { "paid you" };
    format!("{} {did} ${} (cash ${cash})", c.client_name, c.amount_usd)
}

// ============================================================================
// Verified Landmarks & Player Safehouse Zones (`data.rpf/2e55b32423e42a7f.zmt`)
// ============================================================================

/// Mandy's Key Lento house exterior pickup spot (clear of porch walls).
pub const MANDY_HOUSE_PICKUP_POS: Vec3 = Vec3::new(-2207.06, -5453.07, 3.82);

/// Jason's Key Lento Safehouse primary interior center, safehouse east wing, and verified ground-level
/// navmesh walk-up / exit coordinates measured from live `CPedGroup` navmesh traversal around the crib.
pub const JASON_CRIB_CENTER: Vec3 = Vec3::new(-2350.60, -5530.50, 7.90);
pub const JASON_CRIB_EAST_DRIVEWAY: Vec3 = Vec3::new(-2325.00, -5529.00, 6.00);
pub const JASON_CRIB_STAIRS_FOOT: Vec3 = Vec3::new(-2356.70, -5524.90, 3.00);
pub const JASON_CRIB_SOUTH_YARD: Vec3 = Vec3::new(-2343.50, -5542.80, 2.90);
pub const JASON_CRIB_DISMISS_STREET: Vec3 = Vec3::new(-2324.80, -5517.50, 3.00);

/// Mode B threshold: if Jason is already within 80 m of his Key Lento Safehouse when texting Mandy,
/// she walks right up outside his crib instead of making him drive across Key Lento to pick her up.
pub const MODE_B_HOME_RADIUS_M: f32 = 80.0;

/// Distance at which Mandy switches from waiting at her house (Mode A) to actively following Jason.
const PICKUP_ENGAGE_DIST_M: f32 = 28.0;

/// Distance from Mandy's Key Lento house within which Mode A streams and spawns `cs_mandy` so
/// collision/population streaming around her house is guaranteed loaded first.
pub const PICKUP_SPAWN_RADIUS_M: f32 = 120.0;

/// Maximum time Jason has to arrive for a Mode A pickup before it expires cleanly (ms).
const PICKUP_TIMEOUT_MS: u64 = 20 * 60 * 1000;

/// Distance within which native crib `CUiPrompt`s appear when both Jason & Mandy are on foot in a safehouse.
const CRIB_PROMPT_DIST_M: f32 = 4.2;

/// Separation range set on Jason's `PLAYER_GROUP` (`CPedGroup + 0x101C`) before adding Mandy,
/// since `SET_PED_AS_GROUP_MEMBER` (`0x144BE21E0`) checks `IsWithinSeparationRange` (`0x144151920`).
const PLAYER_GROUP_SEPARATION_M: f32 = 250.0;

/// Abandon distance once Mandy is actively following Jason (meters).
const ABANDON_FOLLOW_DIST_M: f32 = 450.0;

/// Maximum wait for 2-stage model streaming before aborting cleanly (ms).
const MODEL_STREAM_TIMEOUT_MS: u64 = 15_000;

/// Maximum time Mandy walks away during dismissal before clean `QueueDestroy` (ms).
const DISMISS_MAX_MS: u64 = 25_000;

/// Distance Mandy walks away during dismissal before clean `QueueDestroy` (meters).
const DISMISS_DESPAWN_DIST_M: f32 = 38.0;

/// Verified player safehouses from `the Xbox title\data.rpf/2e55b32423e42a7f.zmt` (`map_interiors_attr`)
/// plus all 5 verified story safehouses from `levels.rpf` / `common.rpf`.
pub const PLAYER_SAFEHOUSE_ZONES: &[(&str, [f32; 3], f32)] = &[
    ("Jason's Key Lento Safehouse (Main)", [-2350.60, -5530.50, 7.90], 24.0),
    ("Jason's Key Lento Safehouse (East)", [-2325.00, -5529.00, 6.00], 14.0),
    ("Keys / Vice Safehouse #1", [-371.54, -1855.43, 5.74], 36.0),
    ("Northern Safehouse #2", [1388.97, 7072.27, 16.90], 32.0),
    ("Bayside Safehouse #3", [503.48, 1290.02, 2.00], 38.0),
    ("Upscale Safehouse #4", [-2159.74, -166.06, 4.15], 42.0),
    ("Apartment Safehouse #5", [-163.35, 1523.78, 2.17], 32.0),
    ("Port Gellhorn Safehouse #6", [-2884.47, 639.32, 3.95], 38.0),
    ("Keys Trailer Safehouse #7", [1582.48, -7247.69, 8.98], 35.0),
    ("Motel Safehouse #8", [606.45, -1418.48, 3.48], 32.0),
    ("The Y Hotel Safehouse (Lobby)", [1968.26, 1580.61, 3.60], 55.0),
    ("The Y Hotel Safehouse (2F Suite)", [1942.59, 1584.75, 72.03], 35.0),
    ("Starlet Motel Safehouse", [-5345.00, 3454.00, 65.80], 45.0),
    ("Billionaire Penthouse Safehouse", [0.47, -943.63, 183.33], 45.0),
    ("Crosstown Story Apartment (nm16)", [-475.00, 1232.06, 11.10], 28.0),
    // Room floor seen in play (elevator foyer at (1994.3, 1583.8, 25.7)); the lobby zone stops at z 19.6.
    ("The Y Hotel Safehouse (Room Floor)", [2003.00, 1592.00, 25.80], 30.0),
];

/// Exact 64-bit `CInteriorProxy[+0x00]` keys of player/story safehouses verified in `the Xbox title\levels.rpf`.
pub const KNOWN_SAFEHOUSE_ARCH_KEYS: &[u64] = &[
    0x4F1C_E0D3_E649_D2BA, // ky35_hse_1_gfa_bespoke (Jason's Key Lento Safehouse)
    0x1566_A508_06E7_DA39, // nb15b_hot_1_gfa_bespoke (The Y Hotel Safehouse Lobby)
    0xB47B_F322_4F31_31C0, // nb15b_hot_1_f2 (The Y Hotel Safehouse 2F Suite)
    0x2186_FA83_11CC_554B, // lo_int101_mot_1_gfa_bespoke (Starlet Motel Safehouse A)
    0x9696_5AA3_D1BF_2DA9, // lo_int101_mot_1_gfb_bespoke (Starlet Motel Safehouse B)
    0x11FF_7832_FCA6_0BC2, // bk04_apt_1_gfa_bespoke (Billionaire Penthouse Safehouse)
    0xAE53_9E55_AEBE_E456, // nm16_apt_1_gfa_bespoke (Crosstown Story Apartment)
];

/// Vertical half-range for Mode B safehouse matching so street level underneath a high-rise
/// penthouse (`Z = 183.33`) or 2F suite (`Z = 72.03`) never falsely matches the upper floor.
const MODE_B_VERTICAL_TOLERANCE_M: f32 = 24.0;

/// Duration (ms) a companion must remain stranded on a different floor/exterior while the player
/// is inside a multi-floor safehouse interior before Mode A elevator/stair catch-up brings them
/// to the floor's verified entrance doorway/foyer.
const ELEVATOR_CATCHUP_DELAY_MS: u64 = 4_000;

/// Maximum time (ms) a companion walks toward an apartment/hotel doorway during interior dismissal
/// before cleanly despawning out the door.
const INTERIOR_DISMISS_MAX_MS: u64 = 12_000;

#[inline]
pub fn is_known_safehouse_arch_key(arch_key: u64) -> bool {
    arch_key != 0 && KNOWN_SAFEHOUSE_ARCH_KEYS.contains(&arch_key)
}

/// Verified native in-game blip style, sprite & modifier hashes (`mod-burglary/src/burglary.rs` & `6d1cc0f2d54799bb.ztd`).
const BLIP_STYLE_OBJECTIVE: u32 = joaat_ci("BLIP_STYLE_OBJECTIVE");
const BLIP_SPRITE_PARTNER: u32 = joaat_ci("blip_ambient_partner");
const BLIP_MODIFIER_GPS_WAYPOINT: u32 = 0x17A6_64B2;

const fn joaat_ci(s: &str) -> u32 {
    let bytes = s.as_bytes();
    let mut h: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        let mut b = bytes[i];
        if b >= b'A' && b <= b'Z' {
            b += 32;
        }
        h = h.wrapping_add(b as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h = h.wrapping_add(h << 15);
    h
}

/// Returns true if `pos` is inside any verified Leonida player safehouse zone (including Jason's Key Lento Safehouse).
pub fn is_in_any_safehouse(pos: Vec3) -> bool {
    for &(_, c, rad) in PLAYER_SAFEHOUSE_ZONES {
        let dx = pos.x - c[0];
        let dy = pos.y - c[1];
        if dx * dx + dy * dy <= rad * rad && (pos.z - c[2]).abs() <= 16.0 {
            return true;
        }
    }
    false
}

/// Live-engine safehouse check combining the 16 static `PLAYER_SAFEHOUSE_ZONES` with live
/// `CInteriorProxy` archetype matching against all 7 `KNOWN_SAFEHOUSE_ARCH_KEYS`.
pub fn is_in_any_safehouse_live(pos: Vec3) -> bool {
    if is_in_any_safehouse(pos) {
        return true;
    }
    let h = get_interior_at_coords(pos);
    if h > 0 {
        if let Some((arch_key, _, _)) = interior_proxy_info(h) {
            if is_known_safehouse_arch_key(arch_key) {
                return true;
            }
        }
    }
    false
}

#[inline]
fn is_near_key_lento_crib(pos: Vec3) -> bool {
    pos.dist_2d(JASON_CRIB_CENTER).min(pos.dist_2d(JASON_CRIB_EAST_DRIVEWAY)) <= MODE_B_HOME_RADIUS_M
}

/// Returns true if `pos` is specifically inside Jason's Key Lento Safehouse (main stilt house or east wing).
#[cfg(test)]
pub fn is_in_jasons_key_lento_safehouse(pos: Vec3) -> bool {
    for &(_, c, rad) in &PLAYER_SAFEHOUSE_ZONES[..2] {
        let dx = pos.x - c[0];
        let dy = pos.y - c[1];
        if dx * dx + dy * dy <= rad * rad && (pos.z - c[2]).abs() <= 16.0 {
            return true;
        }
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnMode {
    /// Mode A: Player is away from home (> 80 m) -> companion waits at their pickup spot.
    PickupAtMandyHouse,
    /// Mode B: Player is already at/near a safehouse (<= 80 m) -> companion walks up to the crib/apartment.
    WalkUpAtJasonsCrib,
}

/// Pure helper selecting Mode A (pickup at companion's spot) vs Mode B (walk up at the player's
/// safehouse) across all 16 verified Leonida `PLAYER_SAFEHOUSE_ZONES` with vertical floor guard.
pub fn select_spawn_mode(player_pos: Vec3) -> SpawnMode {
    if is_near_key_lento_crib(player_pos) {
        return SpawnMode::WalkUpAtJasonsCrib;
    }
    for &(_, c, _) in &PLAYER_SAFEHOUSE_ZONES[2..] {
        let center = Vec3::new(c[0], c[1], c[2]);
        if player_pos.dist_2d(center) <= MODE_B_HOME_RADIUS_M
            && (player_pos.z - c[2]).abs() <= MODE_B_VERTICAL_TOLERANCE_M
        {
            return SpawnMode::WalkUpAtJasonsCrib;
        }
    }
    SpawnMode::PickupAtMandyHouse
}

/// Live-engine Mode A vs Mode B selector (covers all 16 `PLAYER_SAFEHOUSE_ZONES` plus any live
/// `CInteriorProxy` matching `KNOWN_SAFEHOUSE_ARCH_KEYS`).
pub fn select_spawn_mode_live(player_pos: Vec3) -> SpawnMode {
    if select_spawn_mode(player_pos) == SpawnMode::WalkUpAtJasonsCrib || is_in_any_safehouse_live(player_pos) {
        SpawnMode::WalkUpAtJasonsCrib
    } else {
        SpawnMode::PickupAtMandyHouse
    }
}

/// Returns `(blip_label, gps_coords)` for the nearest Leonida safehouse to `player_pos` for Mode A
/// post-pickup GPS routing. Uses `JASON_CRIB_DISMISS_STREET` for Jason's Key Lento Safehouse and
/// routes multi-floor hotel suites to their street-level lobby entrance.
pub fn nearest_safehouse_for_gps(player_pos: Vec3, owner: ActiveProtagonist) -> (&'static str, Vec3) {
    let mut best_dist = player_pos.dist_2d(JASON_CRIB_CENTER).min(player_pos.dist_2d(JASON_CRIB_EAST_DRIVEWAY));
    let mut best_label = match owner {
        ActiveProtagonist::Jason => "Jason's Place",
        ActiveProtagonist::Lucia => "Your Place",
    };
    let mut best_pos = JASON_CRIB_DISMISS_STREET;

    for &(name, c, _) in &PLAYER_SAFEHOUSE_ZONES[2..] {
        // Route arrivals at either upper floor to the same street-level lobby.
        if name.contains("2F Suite") || name.contains("Room Floor") {
            continue;
        }
        let target = Vec3::new(c[0], c[1], c[2]);
        let d = player_pos.dist_2d(target);
        if d < best_dist {
            best_dist = d;
            best_label = "Your Place";
            best_pos = target;
        }
    }
    (best_label, best_pos)
}

/// Pure helper picking a clean ground-level Mode B spawn point outside whichever Leonida safehouse
/// the player is currently at or near.
///
/// For Jason's Key Lento Safehouse (`zones[0..2]`): preserves the exact proven `JASON_CRIB_STAIRS_FOOT` /
/// `JASON_CRIB_SOUTH_YARD` logic. For any other verified Leonida safehouse (`zones[2..]`), prefers
/// zones on the player's vertical band (`|dz| <= 24 m`) and spawns ~15 m outside the safehouse center
/// opposite the player so the companion walks up cleanly out of view.
pub fn choose_mode_b_spawn(player_pos: Vec3) -> Vec3 {
    if is_near_key_lento_crib(player_pos) {
        let at_ground_level = (player_pos.z - JASON_CRIB_STAIRS_FOOT.z).abs() < 2.2;
        return if at_ground_level && player_pos.dist_2d(JASON_CRIB_STAIRS_FOOT) < 10.0 {
            JASON_CRIB_SOUTH_YARD
        } else {
            JASON_CRIB_STAIRS_FOOT
        };
    }
    let nearest = PLAYER_SAFEHOUSE_ZONES[2..]
        .iter()
        .filter(|&&(_, c, _)| (player_pos.z - c[2]).abs() <= MODE_B_VERTICAL_TOLERANCE_M)
        .min_by(|a, b| {
            let da = player_pos.dist_2d(Vec3::new(a.1[0], a.1[1], a.1[2]));
            let db = player_pos.dist_2d(Vec3::new(b.1[0], b.1[1], b.1[2]));
            da.total_cmp(&db)
        })
        .or_else(|| {
            PLAYER_SAFEHOUSE_ZONES[2..].iter().min_by(|a, b| {
                let da = player_pos.dist(Vec3::new(a.1[0], a.1[1], a.1[2]));
                let db = player_pos.dist(Vec3::new(b.1[0], b.1[1], b.1[2]));
                da.total_cmp(&db)
            })
        });
    if let Some((_, c, _)) = nearest {
        let center = Vec3::new(c[0], c[1], c[2]);
        let dx = center.x - player_pos.x;
        let dy = center.y - player_pos.y;
        let len = (dx * dx + dy * dy).sqrt();
        let (ux, uy) = if len > 1.0 { (dx / len, dy / len) } else { (1.0, 0.0) };
        let candidate = Vec3::new(center.x + ux * 15.0, center.y + uy * 15.0, c[2]);
        if candidate.dist_2d(player_pos) >= 12.0 {
            return candidate;
        }
        return Vec3::new(player_pos.x - ux * 15.0, player_pos.y - uy * 15.0, c[2]);
    }
    JASON_CRIB_STAIRS_FOOT
}

/// Crosstown Story Apartment (`nm16_apt_1_gfa_bespoke`, `arch_key = 0xAE53_9E55_AEBE_E456`)
/// verified inside open foyer/hallway spots (strictly on the INSIDE apartment side of the locked
/// front entrance door at `(-481.75, 1223.92, 7.09)`, proven by live companion walk paths).
const CROSSTOWN_APT_ARCH_KEY: u64 = 0xAE53_9E55_AEBE_E456;
const CROSSTOWN_APT_FOYER_INSIDE: Vec3 = Vec3::new(-479.40, 1227.70, 8.05);
const CROSSTOWN_APT_HALL_FALLBACK: Vec3 = Vec3::new(-475.00, 1232.00, 8.05);
const CROSSTOWN_APT_FRONT_DOOR: Vec3 = Vec3::new(-481.75, 1223.92, 7.09);

/// Pure geometric helper: returns `true` when candidate spawn `stand` is on the player-facing side
/// of `door_pos` (positive dot product along XY), preventing spawns on the locked/exterior/alcove
/// side behind a front door.
#[inline]
pub(crate) fn is_on_player_side_of_door(door_pos: Vec3, stand: Vec3, player_pos: Vec3) -> bool {
    let sx = stand.x - door_pos.x;
    let sy = stand.y - door_pos.y;
    let px = player_pos.x - door_pos.x;
    let py = player_pos.y - door_pos.y;
    sx * px + sy * py > 0.0
}

/// Finds a guaranteed open same-interior floor spot `2.5..5.5m` from `ppos` with unobstructed
/// chest-height line-of-sight (`probe_world_ray`), used for interior stuck-spawn auto-rescue.
fn resolve_open_same_room_spot(ppos: Vec3, player_int: i32) -> Option<Vec3> {
    if player_int <= 0 {
        return None;
    }
    let p_chest = Vec3::new(ppos.x, ppos.y, ppos.z + 0.35);
    let mut best: Option<(f32, Vec3)> = None;
    for &radius in &[5.5f32, 4.5, 3.5, 2.6] {
        for k in 0..16 {
            let ang = (k as f32) * (std::f32::consts::TAU / 16.0);
            let cx = ppos.x + ang.cos() * radius;
            let cy = ppos.y + ang.sin() * radius;
            if get_interior_at_coords(Vec3::new(cx, cy, ppos.z)) != player_int {
                continue;
            }
            let Some(stand) = probe_floor_stand_pos(cx, cy, ppos.z) else {
                continue;
            };
            if get_interior_at_coords(stand) != player_int || (stand.z - ppos.z).abs() > 1.2 {
                continue;
            }
            let s_chest = Vec3::new(stand.x, stand.y, stand.z + 0.35);
            if crate::rva::probe_world_ray(p_chest, s_chest, crate::rva::WORLD_PROBE_FLAGS_MAP).is_some() {
                continue;
            }
            let dist = stand.dist_2d(ppos);
            if dist >= 2.2 && best.map_or(true, |(bd, _)| dist > bd) {
                best = Some((dist, stand));
            }
        }
        if best.is_some() {
            break;
        }
    }
    best.map(|(_, pos)| pos)
}

/// Resolves a verified same-floor doorway/foyer spawn position inside `player_int` using live
/// `CDoorSystemData::sm_Pool` + `GetInteriorAtCoords` + `WorldProbe` floor/headroom validation:
/// 0. Verified Crosstown Story Apartment inside foyer (`(-479.40, 1227.70)` — strictly inside the
///    locked front entrance door so companions NEVER trap behind `(-480.80, 1222.97)`).
/// 1. Unlocked entrance door on the player's floor (one side inside `player_int`, opposite outside) ->
///    spawns on the verified player-facing inside foyer side (`1.25 m` in) so the companion walks straight in.
/// 2. Locked entrance/elevator door on the player's floor (e.g., high-rise penthouse elevator door) ->
///    spawns on the verified player-facing inside foyer side (`1.35 m` in) with unobstructed clearance.
/// 3. Any unlocked interior door on the player's floor (`>= 2.8 m` from player, preferring farther).
/// 4. Same-`CInteriorProxy` radial foyer scan (`10..2.4 m`, 16 directions, solid floor + clear headroom).
///
/// Returns `(spawn_pos, optional_exit_door_pos)` or `None` if no valid solid same-interior floor exists.
fn resolve_interior_entry_point(ppos: Vec3, player_int: i32) -> Option<(Vec3, Option<Vec3>)> {
    if player_int <= 0 {
        return None;
    }

    // Tier 0: Verified Crosstown Story Apartment inside foyer (strictly inside the locked front door).
    if let Some((arch_key, _, _)) = interior_proxy_info(player_int) {
        if arch_key == CROSSTOWN_APT_ARCH_KEY {
            let candidates = if ppos.dist_2d(CROSSTOWN_APT_FOYER_INSIDE) >= 3.0 {
                [CROSSTOWN_APT_FOYER_INSIDE, CROSSTOWN_APT_HALL_FALLBACK]
            } else {
                [CROSSTOWN_APT_HALL_FALLBACK, CROSSTOWN_APT_FOYER_INSIDE]
            };
            for cand in candidates {
                if let Some(stand) = probe_floor_stand_pos(cand.x, cand.y, ppos.z) {
                    if get_interior_at_coords(stand) == player_int && (stand.z - ppos.z).abs() <= 1.5 {
                        tracing::info!(
                            "intimacy/bootycall: interior entry resolved via verified Crosstown apartment foyer (int={player_int}, dist={:.1}m, pos=({:.2},{:.2},{:.2}))",
                            stand.dist_2d(ppos),
                            stand.x,
                            stand.y,
                            stand.z
                        );
                        return Some((stand, Some(CROSSTOWN_APT_FRONT_DOOR)));
                    }
                }
            }
        }
    }

    let doors = scan_same_floor_doors(ppos, 28.0, 2.4);
    let mut tier1_unlocked_entrance: Option<(f32, Vec3, Vec3)> = None;
    let mut tier2_locked_entrance: Option<(f32, Vec3, Vec3)> = None;
    let mut tier3_unlocked_interior: Option<(f32, Vec3, Vec3)> = None;

    for (dpos, fwd, locked) in doors {
        let right = Vec3::new(fwd.y, -fwd.x, 0.0);
        for axis in [fwd, right] {
            if axis.len_sq() < 0.25 {
                continue;
            }
            for sign in [1.0f32, -1.0f32] {
                let offset = if locked { 1.35 } else { 1.25 };
                let inside_xy = Vec3::new(dpos.x + axis.x * sign * offset, dpos.y + axis.y * sign * offset, ppos.z);
                let outside_probe = Vec3::new(dpos.x - axis.x * sign * 2.1, dpos.y - axis.y * sign * 2.1, ppos.z);
                if get_interior_at_coords(inside_xy) != player_int {
                    continue;
                }
                let Some(stand) = probe_floor_stand_pos(inside_xy.x, inside_xy.y, ppos.z) else {
                    continue;
                };
                if get_interior_at_coords(stand) != player_int {
                    continue;
                }
                // Never spawn on the closed/exterior/alcove side behind a locked entrance door!
                if locked && !is_on_player_side_of_door(dpos, stand, ppos) {
                    continue;
                }
                // Require at least 0.85m of unobstructed chest-height clearance toward the player
                // so the companion doesn't spawn pinned inside a doorframe or closet wall.
                let to_p = Vec3::new(ppos.x - stand.x, ppos.y - stand.y, 0.0);
                let to_p_len = to_p.len_sq().sqrt();
                if to_p_len > 1.0 {
                    let step = Vec3::new(
                        stand.x + (to_p.x / to_p_len) * 0.85,
                        stand.y + (to_p.y / to_p_len) * 0.85,
                        stand.z + 0.35,
                    );
                    let start = Vec3::new(stand.x, stand.y, stand.z + 0.35);
                    if crate::rva::probe_world_ray(start, step, crate::rva::WORLD_PROBE_FLAGS_MAP).is_some() {
                        continue;
                    }
                }
                let dist = stand.dist_2d(ppos);
                let is_entrance = get_interior_at_coords(outside_probe) != player_int;
                if is_entrance && dist >= 2.2 && dist <= 22.0 {
                    if !locked {
                        if tier1_unlocked_entrance.map_or(true, |(best_d, _, _)| dist > best_d) {
                            tier1_unlocked_entrance = Some((dist, stand, dpos));
                        }
                    } else if tier2_locked_entrance.map_or(true, |(best_d, _, _)| dist > best_d) {
                        tier2_locked_entrance = Some((dist, stand, dpos));
                    }
                } else if !locked && dist >= 2.8 && dist <= 18.0 {
                    if tier3_unlocked_interior.map_or(true, |(best_d, _, _)| dist > best_d) {
                        tier3_unlocked_interior = Some((dist, stand, dpos));
                    }
                }
            }
        }
    }

    if let Some((dist, stand, door)) = tier1_unlocked_entrance {
        tracing::info!(
            "intimacy/bootycall: interior entry resolved via unlocked entrance door (int={player_int}, dist={dist:.1}m, pos=({:.2},{:.2},{:.2}))",
            stand.x, stand.y, stand.z
        );
        return Some((stand, Some(door)));
    }
    if let Some((dist, stand, door)) = tier2_locked_entrance {
        tracing::info!(
            "intimacy/bootycall: interior entry resolved via elevator/front foyer door (int={player_int}, dist={dist:.1}m, pos=({:.2},{:.2},{:.2}))",
            stand.x, stand.y, stand.z
        );
        return Some((stand, Some(door)));
    }
    if let Some((dist, stand, door)) = tier3_unlocked_interior {
        tracing::info!(
            "intimacy/bootycall: interior entry resolved via same-floor interior door (int={player_int}, dist={dist:.1}m, pos=({:.2},{:.2},{:.2}))",
            stand.x, stand.y, stand.z
        );
        return Some((stand, Some(door)));
    }

    // Tier 4: No pooled doors matched — scan 16 radial directions inside the same CInteriorProxy
    // and pick the farthest verified solid floor with clear headroom.
    let mut best_ring: Option<(f32, Vec3)> = None;
    for &radius in &[10.0f32, 8.0, 6.0, 4.5, 3.2, 2.4] {
        for k in 0..16 {
            let ang = (k as f32) * (std::f32::consts::TAU / 16.0);
            let cx = ppos.x + ang.cos() * radius;
            let cy = ppos.y + ang.sin() * radius;
            if get_interior_at_coords(Vec3::new(cx, cy, ppos.z)) != player_int {
                continue;
            }
            let Some(stand) = probe_floor_stand_pos(cx, cy, ppos.z) else {
                continue;
            };
            if get_interior_at_coords(stand) != player_int {
                continue;
            }
            let dist = stand.dist_2d(ppos);
            if dist >= 2.2 && best_ring.map_or(true, |(best_d, _)| dist > best_d) {
                best_ring = Some((dist, stand));
            }
        }
        if best_ring.is_some() {
            break;
        }
    }
    if let Some((dist, stand)) = best_ring {
        tracing::info!(
            "intimacy/bootycall: interior entry resolved via same-CInteriorProxy foyer ring (int={player_int}, dist={dist:.1}m, pos=({:.2},{:.2},{:.2}))",
            stand.x, stand.y, stand.z
        );
        return Some((stand, Some(stand)));
    }
    None
}

/// Live-engine Mode B spawn resolver:
/// - Preserves Jason's Key Lento Safehouse outdoor stairs walk-up unchanged.
/// - Inside any other safehouse interior (`player_int > 0`, including multi-floor apartments, Y Hotel
///   2F Suite, and Billionaire Penthouse), resolves a verified same-floor doorway/foyer spawn point.
/// - Outdoors near any other safehouse, picks the ground-level walk-up point and snaps Z to ground.
fn resolve_mode_b_spawn_live(ppos: Vec3) -> (Vec3, Option<Vec3>) {
    if is_near_key_lento_crib(ppos) {
        return (choose_mode_b_spawn(ppos), None);
    }
    let player_int = get_interior_at_coords(ppos);
    if player_int > 0 {
        if let Some(res) = resolve_interior_entry_point(ppos, player_int) {
            return res;
        }
        tracing::warn!(
            "intimacy/bootycall: inside safehouse interior {player_int} at ({:.2},{:.2},{:.2}) but no same-floor doorway/foyer resolved — falling back to zone spawn",
            ppos.x, ppos.y, ppos.z
        );
    }
    let fallback = choose_mode_b_spawn(ppos);
    let snapped = probe_floor_stand_pos(fallback.x, fallback.y, fallback.z).unwrap_or(fallback);
    (snapped, None)
}

/// Pure helper deciding whether Mode A (`PickupAtMandyHouse`) should defer streaming/spawning
/// until Jason approaches within `PICKUP_SPAWN_RADIUS_M` (120 m) of `pickup_pos` so world
/// collision and streaming are loaded around the pickup spot.
pub fn should_defer_pickup_spawn_for(mode: SpawnMode, player_pos: Vec3, pickup_pos: Vec3) -> bool {
    mode == SpawnMode::PickupAtMandyHouse && player_pos.dist_2d(pickup_pos) > PICKUP_SPAWN_RADIUS_M
}

/// Pure helper deciding whether Mode A (`PickupAtMandyHouse`) should defer streaming/spawning
/// `cs_mandy` until Jason approaches within `PICKUP_SPAWN_RADIUS_M` (120 m) of her house.
#[cfg(test)]
pub fn should_defer_pickup_spawn(mode: SpawnMode, player_pos: Vec3) -> bool {
    should_defer_pickup_spawn_for(mode, player_pos, MANDY_HOUSE_PICKUP_POS)
}

/// Pure helper deciding whether native bottom-right crib interaction prompts should be visible
/// when `at_safehouse` has already been evaluated (e.g. via `is_in_any_safehouse_live`).
pub fn should_show_crib_prompts_at(
    at_safehouse: bool,
    player_pos: Vec3,
    mandy_pos: Vec3,
    player_in_veh: bool,
    mandy_in_veh: bool,
    phone_open: bool,
    modal_open: bool,
    scene_active: bool,
) -> bool {
    !player_in_veh
        && !mandy_in_veh
        && !phone_open
        && !modal_open
        && !scene_active
        && at_safehouse
        && player_pos.dist(mandy_pos) <= CRIB_PROMPT_DIST_M
}

/// Pure helper deciding whether native bottom-right crib interaction prompts should be visible.
#[cfg(test)]
pub fn should_show_crib_prompts(
    player_pos: Vec3,
    mandy_pos: Vec3,
    player_in_veh: bool,
    mandy_in_veh: bool,
    phone_open: bool,
    modal_open: bool,
    scene_active: bool,
) -> bool {
    should_show_crib_prompts_at(
        is_in_any_safehouse(player_pos),
        player_pos,
        mandy_pos,
        player_in_veh,
        mandy_in_veh,
        phone_open,
        modal_open,
        scene_active,
    )
}

// ============================================================================
// Runtime State Machine (Synchronized Between Frame Tick & Script Thread)
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Idle,
    /// Mode A when Jason is > 120 m from Mandy's house: native blip + GPS route are active immediately,
    /// while `cs_mandy` streaming/spawning waits until Jason drives within `PICKUP_SPAWN_RADIUS_M`.
    ApproachingPickup {
        blip_id: i32,
        started_ms: u64,
    },
    StreamingModel {
        mode: SpawnMode,
        spawn_pos: Vec3,
        /// Existing pickup blip carried over from `ApproachingPickup`, or `0` to create on spawn.
        blip_id: i32,
        started_ms: u64,
        /// Resolved 12-byte Pipework look descriptor (`0x181B_1544`) once `cs_mandy` model_idx is ready.
        look_checked: bool,
        pipework_look: Option<[u8; 12]>,
        look_wait_start_ms: u64,
    },
    PickupWait {
        mandy: usize,
        mandy_handle: u32,
        blip_id: i32,
        started_ms: u64,
        last_blip_ms: u64,
    },
    Following {
        mandy: usize,
        mandy_handle: u32,
        blip_id: i32,
        crib_blip_id: i32,
        group: Option<GroupId16>,
        last_blip_ms: u64,
        last_log_ms: u64,
    },
    InScene {
        mandy: usize,
        mandy_handle: u32,
        blip_id: i32,
        crib_blip_id: i32,
        group: Option<GroupId16>,
    },
    Dismissing {
        mandy: usize,
        mandy_handle: u32,
        started_ms: u64,
        /// Optional navmesh waypoint (e.g. driveway road or apartment doorway) during walk-out.
        nav_target: Option<Vec3>,
        /// When true (multi-floor/interior apartment dismissal), cleanly despawn upon reaching `nav_target`
        /// instead of switching to `TASK_WANDER_STANDARD` inside the apartment.
        despawn_at_target: bool,
        wandering: bool,
        last_task_ms: u64,
    },
}

impl Phase {
    fn tracked_mandy(&self) -> Option<(usize, u32)> {
        match *self {
            Phase::PickupWait { mandy, mandy_handle, .. }
            | Phase::Following { mandy, mandy_handle, .. }
            | Phase::InScene { mandy, mandy_handle, .. }
            | Phase::Dismissing { mandy, mandy_handle, .. } => Some((mandy, mandy_handle)),
            Phase::Idle | Phase::ApproachingPickup { .. } | Phase::StreamingModel { .. } => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct PendingCashVerify {
    companion_name: &'static str,
    deducted_usd: i64,
    op_id: u32,
    before: crate::rva::LiveCashSnapshot,
    verify_at_ms: u64,
}

#[derive(Clone, Copy, Debug)]
struct PendingClientCredit {
    amount_usd: u32,
    toast_title: &'static str,
    client_name: &'static str,
    is_tip: bool,
    /// Fork: who earned it.
    who: Option<crate::cash::Who>,
}

#[derive(Clone, Copy, Debug)]
struct PendingClientCashVerify {
    client_name: &'static str,
    added_usd: u32,
    op_id: u32,
    before: crate::rva::LiveCashSnapshot,
    verify_at_ms: u64,
}

struct BootycallState {
    phase: Phase,
    owner_protagonist: ActiveProtagonist,
    active_spec: CompanionSpec,
    pending_spec: Option<CompanionSpec>,
    pending_start: bool,
    pending_adopt: Option<(usize, &'static str, bool)>,
    adopted_world_ped: bool,
    /// Fork: a woman met on the street, moved with direct tasks instead of the player group.
    street: Option<crate::street_follow::Follow>,
    pending_dismiss: bool,
    pending_abort: bool,
    /// Fork: the mod or its phone is off, and what was going on has been cleaned up already.
    cleaned_off: bool,
    pending_enter_scene: bool,
    pending_exit_scene: bool,
    paid: bool,
    /// Paying incall client payout guards (base rate paid once; optional $250 VIP upsell paid once).
    client_paid_base: bool,
    client_paid_upsell: bool,
    /// Set when an apartment lap dance upgrades directly into a VISF VIP Happy Ending so the
    /// scene completion credits `rate_usd + 250` (if base unpaid) or `+250` (if base already paid).
    client_upsell_scene_pending: bool,
    /// Queued real Green Wallet credits (`CInventory::AddItemAutoResolve`) from paying incall clients.
    pending_client_credits: Vec<PendingClientCredit>,
    pending_client_cash_verify: Option<PendingClientCashVerify>,
    /// Saved Couch/Chair furniture target while the native 3-choice Incall Couch modal is open.
    pending_incall_couch_target: Option<crate::furniture::FurnitureTarget>,
    /// Queued script-thread CPedGroup rejoin after an apartment pole show or couch lap dance finishes.
    pending_rejoin_after_apt_activity: bool,
    /// Fork: two, as both may be paid at once. With one companion only the first is used.
    pending_cash_verify: [Option<PendingCashVerify>; 2],
    model_req: Option<Box<PinnedPedModelReq>>,
    /// Cached entrance doorway coordinate when the companion entered an interior apartment/suite,
    /// used for clean doorway walk-out on `"Send Home"`.
    apt_exit_door: Option<Vec3>,
    /// Tracks interior Mode B spawn `(spawn_pos, spawned_ms)` so if a companion gets pinned behind a
    /// locked door or furniture for >= 4.5s without moving, we auto-rescue them to an open same-room spot.
    interior_spawn_guard: Option<(Vec3, u64)>,
    /// Timestamp (ms) when a following companion first became stranded on another floor/outside
    /// while the player is inside a multi-floor safehouse interior (`0` = not mismatched).
    floor_mismatch_since_ms: u64,
    /// Periodic on-foot position snapshot used to detect and cancel stray panic/flee AI
    /// (`CTaskSmartFlee`) if a companion starts bolting away from the player (even if chased).
    flee_sample_ms: u64,
    flee_sample_ppos: Vec3,
    flee_sample_mpos: Vec3,
    flee_sample_dist: f32,
    last_flee_recover_ms: u64,
    /// Original `CRelationshipGroup` hash of each recruited companion `(ped, handle, orig_rel_hash)`
    /// so dismissal and "Dismiss All Followers" cleanly restore ambient relationship & flags.
    recruited_history: Vec<(usize, u32, u32)>,
    /// Fork: takes part in the scene that is going on (`on_scene_started_with`). Only read with `wide`.
    participa: bool,
    /// What the prompts need to know about someone who is with the player. Only with `wide`, for one round of the pump.
    around: Option<Around>,
    /// The second companion. The fields above that `per_person!` lists are those of the first.
    second: Option<Box<Companion>>,
    /// Who was asked to come and has no place yet. Nothing puts anybody here for now: B2 does.
    inbox: Vec<Invite>,
    /// `two_way` when this round of the pump began.
    wide: bool,
    /// Prompts have to go, and are not gone yet. Only with `wide`.
    hide_owed: bool,
}

/// Someone who said yes, by phone or in the street.
#[derive(Clone, Copy, Debug)]
enum Invite {
    Phone(CompanionSpec),
    Met { ped: usize, name: &'static str, is_club: bool },
}

/// The fields of `BootycallState` that belong to one person, with what they are when there is nobody.
macro_rules! per_person {
    ($($field:ident: $what:ty = $none:expr,)*) => {
        /// The second companion: the same fields as the first, who keeps hers in `BootycallState`.
        struct Companion {
            $($field: $what,)*
        }
        impl Companion {
            #[cfg_attr(not(test), allow(dead_code))] // B2 is what makes a second one.
            const fn new() -> Self {
                Self { $($field: $none,)* }
            }
        }
        impl BootycallState {
            /// The two change places.
            fn swap(&mut self) {
                if let Some(other) = self.second.as_deref_mut() {
                    $(std::mem::swap(&mut self.$field, &mut other.$field);)*
                }
            }
        }
    };
}
per_person! {
    phase: Phase = Phase::Idle,
    active_spec: CompanionSpec = CompanionSpec::mandy(),
    pending_spec: Option<CompanionSpec> = None,
    pending_start: bool = false,
    pending_adopt: Option<(usize, &'static str, bool)> = None,
    adopted_world_ped: bool = false,
    street: Option<crate::street_follow::Follow> = None,
    pending_dismiss: bool = false,
    pending_enter_scene: bool = false,
    pending_exit_scene: bool = false,
    paid: bool = false,
    client_paid_base: bool = false,
    client_paid_upsell: bool = false,
    client_upsell_scene_pending: bool = false,
    pending_rejoin_after_apt_activity: bool = false,
    model_req: Option<Box<PinnedPedModelReq>> = None,
    apt_exit_door: Option<Vec3> = None,
    interior_spawn_guard: Option<(Vec3, u64)> = None,
    floor_mismatch_since_ms: u64 = 0,
    flee_sample_ms: u64 = 0,
    flee_sample_ppos: Vec3 = Vec3::ZERO,
    flee_sample_mpos: Vec3 = Vec3::ZERO,
    flee_sample_dist: f32 = 0.0,
    last_flee_recover_ms: u64 = 0,
    participa: bool = false,
    around: Option<Around> = None,
}

impl BootycallState {
    const fn new() -> Self {
        Self {
            phase: Phase::Idle,
            owner_protagonist: ActiveProtagonist::Jason,
            active_spec: CompanionSpec::mandy(),
            pending_spec: None,
            pending_start: false,
            pending_adopt: None,
            adopted_world_ped: false,
            street: None,
            pending_dismiss: false,
            pending_abort: false,
            cleaned_off: false,
            pending_enter_scene: false,
            pending_exit_scene: false,
            paid: false,
            client_paid_base: false,
            client_paid_upsell: false,
            client_upsell_scene_pending: false,
            pending_client_credits: Vec::new(),
            pending_client_cash_verify: None,
            pending_incall_couch_target: None,
            pending_rejoin_after_apt_activity: false,
            pending_cash_verify: [None, None],
            model_req: None,
            apt_exit_door: None,
            interior_spawn_guard: None,
            floor_mismatch_since_ms: 0,
            flee_sample_ms: 0,
            flee_sample_ppos: Vec3::ZERO,
            flee_sample_mpos: Vec3::ZERO,
            flee_sample_dist: 0.0,
            last_flee_recover_ms: 0,
            recruited_history: Vec::new(),
            participa: false,
            around: None,
            second: None,
            inbox: Vec::new(),
            wide: false,
            hide_owed: false,
        }
    }

    fn is_wide(&self) -> bool {
        crate::ENABLE_TRIO.load(Ordering::Relaxed) || self.second.is_some()
    }

    /// Does `f` for each of the two, the first one first. Inside it, whoever it is about is in the fields of the state.
    fn each(&mut self, mut f: impl FnMut(&mut Self)) {
        f(self);
        if self.second.is_some() {
            self.swap();
            f(self);
            self.swap();
        }
    }

    /// The same, only for the one `is` says, if any. With both, for the first one.
    fn with_one<R>(&mut self, is: impl Fn(&Phase, &CompanionSpec) -> bool, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        if is(&self.phase, &self.active_spec) {
            return Some(f(self));
        }
        if !self.second.as_ref().is_some_and(|c| is(&c.phase, &c.active_spec)) {
            return None;
        }
        self.swap();
        let r = f(self);
        self.swap();
        Some(r)
    }

    fn with_ped<R>(&mut self, ped: usize, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        self.with_one(|phase, _| ped != 0 && phase.tracked_mandy().is_some_and(|(p, _)| p == ped), f)
    }

    /// For the one who pays Lucia. The first one counts even when he is gone, as ever.
    fn with_client<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        if self.active_spec.is_paying_client {
            return Some(f(self));
        }
        self.with_one(|phase, spec| spec.is_paying_client && !matches!(phase, Phase::Idle), f)
    }

    /// Nobody here, and nobody about to be.
    fn is_free(&self) -> bool {
        matches!(self.phase, Phase::Idle) && !self.pending_start && self.pending_spec.is_none() && self.pending_adopt.is_none()
    }

    /// This person was asked something that the pump does at once.
    fn has_orders(&self) -> bool {
        self.pending_start
            || self.pending_adopt.is_some()
            || self.pending_dismiss
            || self.pending_enter_scene
            || self.pending_exit_scene
            || self.pending_rejoin_after_apt_activity
    }

    /// Takes the invitations of both and the ones without a place. Those met in the street, who are waiting for an
    /// answer, are given back: `turned_away` is for them, once per person.
    fn take_invited(&mut self) -> (bool, Vec<usize>) {
        let (mut any, mut met) = (!self.inbox.is_empty(), Vec::new());
        self.each(|st| {
            st.pending_spec = None;
            any |= std::mem::take(&mut st.pending_start);
            met.extend(st.pending_adopt.take().map(|m| m.0));
        });
        for one in std::mem::take(&mut self.inbox) {
            match one {
                Invite::Phone(spec) => tracing::info!("intimacy/bootycall: '{}' was asked to come and does not", spec.display_name),
                Invite::Met { ped, name, is_club } => {
                    tracing::info!("intimacy/bootycall: '{name}' (is_club={is_club}) said yes and does not come");
                    met.push(ped);
                }
            }
        }
        (any, met)
    }
}

/// Someone who said yes in the street does not come along: she is told, and is no longer protected from the game.
fn turned_away(ped: usize) {
    crate::undress::unprotect_companion(ped);
    crate::flirt::announce_yes(false);
}

/// Where someone who is with the player is, and what else decides the prompts about her.
#[derive(Clone, Copy)]
struct Around {
    ppos: Vec3,
    mpos: Vec3,
    dist: f32,
    at_safehouse: bool,
    jason_veh: Option<usize>,
    mandy_veh: Option<usize>,
    phone_open: bool,
    modal_open: bool,
    scene_active: bool,
    apt_pole_or_lap_prompts: bool,
}

// ============================================================================
// Fork: two companions
// ============================================================================
//
// `wide` is "the option for three is on, or there is a second one". Without it everything goes on as with one, and the
// second is looked after until she is gone also when the option is switched off meanwhile.

/// There is a second companion. For whoever may not ask for `STATE`, which many callers have already.
static HAS_SECOND: AtomicBool = AtomicBool::new(false);
/// Both companions as the last round of the pump left them. It is taken only to copy it: nothing is called with it held.
static PUBLISHED: Mutex<[Option<Member<'static>>; 2]> = Mutex::new([None, None]);

pub(crate) fn two_way() -> bool {
    crate::ENABLE_TRIO.load(Ordering::Relaxed) || HAS_SECOND.load(Ordering::Acquire)
}

/// F0-e (H1): with `wide`, whom the bottom-right prompts name now: the nearest one who is with the player, as
/// `prompts_locked` chose her. Her key acts on her and on nobody else. 0 when they name nobody of ours.
static PROMPT_PED: AtomicUsize = AtomicUsize::new(0);
static PROMPT_HANDLE: AtomicU32 = AtomicU32::new(0);

fn set_prompt_person(who: Option<(usize, u32)>) {
    let (ped, handle) = who.unwrap_or((0, 0));
    PROMPT_HANDLE.store(handle, Ordering::Release);
    PROMPT_PED.store(ped, Ordering::Release);
}

/// The companion the prompts name, if they name one and she is still the same person and one of ours.
fn prompt_person() -> Option<usize> {
    let ped = PROMPT_PED.load(Ordering::Acquire);
    let handle = PROMPT_HANDLE.load(Ordering::Acquire);
    (ped != 0 && entity_handle(ped) == Some(handle) && is_companion(ped)).then_some(ped)
}

/// F0-e: who the prompts and their keys are about. With one companion and the option off, as ever: the companion,
/// or else the other protagonist nearby. With `wide`, the one the prompts name.
fn prompt_partner_ped() -> Option<usize> {
    if two_way() {
        if let Some(ped) = prompt_person() {
            return Some(ped);
        }
    }
    active_scene_partner_ped()
}

/// F0-e (H1): for the custom "Send Home" key with two: the nearest of ours who follows the player or waits for him,
/// as the key did with one (`Following` or `PickupWait`).
fn nearest_to_send_home() -> Option<usize> {
    let from = local_player_ped().and_then(entity_world_pos)?;
    companions()
        .into_iter()
        .flatten()
        .filter(|m| matches!(m.stage, Stage::With | Stage::PickupWait))
        .filter_map(|m| m.id)
        .filter_map(|id| entity_world_pos(id.ped).map(|at| (id.ped, from.dist(at))))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(ped, _)| ped)
}

/// F0-e (H7): who Quick Start is with. With one companion and the option off, as ever. With two, the nearest of ours
/// who is with the player (the same one the prompts name), so that the key never goes to the farther one.
pub fn quick_start_partner_ped(from: Vec3) -> Option<usize> {
    if !two_way() {
        return active_scene_partner_ped();
    }
    let nearest = companions()
        .into_iter()
        .flatten()
        .filter_map(|m| here(&m))
        .filter_map(|id| entity_world_pos(id.ped).map(|at| (id.ped, from.dist(at))))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(ped, _)| ped);
    nearest.or_else(active_scene_partner_ped)
}

/// F0-e: `ped` is one of the two of a scene for three now. Always false with the option off.
pub fn in_trio_group(ped: usize) -> bool {
    matches!(try_trio_group(), Some(Some(g)) if g.two.iter().any(|id| id.ped == ped))
}

/// F0-e (H5): `ped` is a companion of ours who is with the player. With one and the option off, exactly as ever
/// (`active_companion_ped`); with two, either of them.
pub fn is_companion_with_him(ped: usize) -> bool {
    if two_way() { is_companion(ped) } else { active_companion_ped() == Some(ped) }
}

/// F0-e (H4): who is in `veh` with the player to be offered the seats. With one and the option off, exactly as ever.
/// With two, whichever of ours is in that car (the first one first), or else the other protagonist.
pub fn in_car_with_him(veh: usize) -> Option<usize> {
    let in_it = |p: &usize| !is_ped_dead_or_dying(*p) && ped_current_vehicle(*p) == Some(veh);
    if !two_way() {
        return active_scene_partner_ped().filter(in_it);
    }
    companions()
        .into_iter()
        .flatten()
        .filter(|m| m.stage == Stage::With)
        .filter_map(|m| m.id.map(|id| id.ped))
        .find(in_it)
        .or_else(|| live_partner_protag_ped().filter(in_it))
}

fn published() -> [Option<Member<'static>>; 2] {
    *PUBLISHED.lock().unwrap_or_else(|e| e.into_inner())
}

fn stage_of(phase: &Phase) -> Stage {
    match phase {
        Phase::Idle => Stage::Idle,
        Phase::ApproachingPickup { .. } | Phase::StreamingModel { .. } => Stage::Coming,
        Phase::PickupWait { .. } => Stage::PickupWait,
        Phase::Following { .. } => Stage::With,
        Phase::InScene { .. } => Stage::InScene,
        Phase::Dismissing { .. } => Stage::Dismissing,
    }
}

fn kind_of(spec: &CompanionSpec) -> Kind {
    if spec.is_mandy_bootycall {
        Kind::Mandy
    } else if spec.is_paying_client {
        Kind::Client
    } else if crate::phone::story_males().iter().any(|m| m.model_key == spec.model_key) {
        Kind::Story
    } else {
        Kind::Companion
    }
}

fn member_of(phase: &Phase, spec: &CompanionSpec) -> Option<Member<'static>> {
    let stage = stage_of(phase);
    (stage != Stage::Idle).then(|| Member {
        kind: kind_of(spec),
        sex: if spec.is_male() { ActorRole::Male } else { ActorRole::Female },
        stage,
        name: spec.display_name,
        model: spec.model_key,
        id: phase.tracked_mandy().map(|(ped, handle)| PedId { ped, handle }),
    })
}

/// The ped of someone who came and is not going home: who `active_companion_ped` is about.
fn here(m: &Member) -> Option<PedId> {
    m.id.filter(|_| matches!(m.stage, Stage::PickupWait | Stage::With | Stage::InScene))
}

/// Every exit of the pump that had the state, whatever it did. With one companion and the option off nobody reads it, but
/// it has to be right when the option is switched on.
fn publish(st: &BootycallState) {
    let both = [member_of(&st.phase, &st.active_spec), st.second.as_ref().and_then(|c| member_of(&c.phase, &c.active_spec))];
    *PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()) = both;
    HAS_SECOND.store(st.second.is_some(), Ordering::Release);
    if st.wide {
        // For when the option is off again. Without `wide` they are written where they always were.
        let front = both[0].as_ref().and_then(here);
        if let Some(m) = both[0] {
            ACTIVE_MODEL_KEY.store(m.model, Ordering::Release);
        }
        ACTIVE_PAYING_CLIENT.store(front.is_some() && st.active_spec.is_paying_client, Ordering::Release);
        ACTIVE_MANDY_HANDLE.store(front.map_or(0, |id| id.handle), Ordering::Release);
        ACTIVE_MANDY_PED.store(front.map_or(0, |id| id.ped), Ordering::Release);
    }
}

fn still_there(m: &Member) -> bool {
    m.id.is_none_or(|id| is_tracked_companion(id.ped, id.handle, m.model))
}

/// Whoever VISF has with the player, on the way or going home; the one who is nearest to being with him first. Someone
/// whose ped is gone is not given. It says nothing about being alive or the age check: that is for who asks.
#[cfg_attr(not(test), allow(dead_code))] // B3, O1 and L2 are what ask.
pub fn companions() -> [Option<Member<'static>>; 2] {
    published().map(|m| m.filter(still_there))
}

/// `ped` is one of the two, and is not going home.
pub fn is_companion(ped: usize) -> bool {
    ped != 0 && published().iter().flatten().any(|m| here(m).is_some_and(|id| id.ped == ped) && still_there(m))
}

/// Group membership and identity are sampled together on the script thread.
#[derive(Default)]
struct Joined {
    watch: crate::roles::PartnerWatch,
    player: usize,
    sampled: u64,
    partner: Option<crate::adult::Person>,
    /// The other protagonist, when the last look said that they are not in the player's group.
    outside: Option<crate::adult::Person>,
}

static JOINED: Mutex<Joined> = Mutex::new(Joined {
    watch: crate::roles::PartnerWatch::new(),
    player: 0,
    sampled: 0,
    partner: None,
    outside: None,
});

pub fn following_partner() -> Option<crate::adult::Person> {
    try_following_partner().flatten()
}

fn try_following_partner() -> Option<Option<crate::adult::Person>> {
    if !crate::ENABLE_TRIO.load(Ordering::Acquire) || !crate::roles::no_mission(crate::rva::mission_flag()) {
        return Some(None);
    }
    let player = local_player_ped()?;
    let person = {
        let state = JOINED.try_lock().ok()?;
        if player != state.player || crate::now_ms().saturating_sub(state.sampled) > crate::roles::PARTNER_UNREAD_MS {
            return Some(None);
        }
        state.partner
    };
    let Some(person) = person else { return Some(None) };
    let Some(ped) = person.still("joined partner") else { return Some(None) };
    if is_ped_dead_or_dying(ped) || !((is_jason_ped(player) && is_lucia_ped(ped)) || (is_lucia_ped(player) && is_jason_ped(ped))) {
        return Some(None);
    }
    Some((entity_world_pos(player)?.dist(entity_world_pos(ped)?) < crate::roles::PARTNER_MAX_DIST_M).then_some(person))
}

/// Fork: `ped` is the other protagonist, beside the player with somebody of ours there, and the two of them with the player
/// are no group of three: out of the player's group, or with two others already with the player, or with nobody there yet.
/// Only for the rows on focus, and always for two: it takes up no place and never counts for a group of three. `None` when
/// it cannot be told now.
fn try_beside_him(ped: usize) -> Option<bool> {
    if protagonist(ped).is_none()
        || !partner_prompts_enabled()
        || is_on_mission()
        || !crate::roles::no_mission(crate::rva::mission_flag())
        || active_companion_ped().is_none()
        || crate::escort::is_active_dance_or_solicit_fast()
        || crate::escort::has_script_work()
    {
        return Some(false);
    }
    let player = local_player_ped()?;
    let members = *PUBLISHED.try_lock().ok()?;
    // With exactly one there the group of the player decides: in it, they are three as ever.
    if crate::ENABLE_TRIO.load(Ordering::Acquire) && members.iter().flatten().filter(|m| m.stage == Stage::With).count() == 1 {
        let state = JOINED.try_lock().ok()?;
        let fresh = player == state.player && crate::now_ms().saturating_sub(state.sampled) <= crate::roles::PARTNER_UNREAD_MS;
        if !fresh || !state.outside.is_some_and(|p| p.ped == ped && entity_handle(ped) == Some(p.handle)) {
            return Some(false);
        }
    }
    // With the option off nobody looks at the group, and there are only scenes for two.
    if !((is_jason_ped(player) && is_lucia_ped(ped)) || (is_lucia_ped(player) && is_jason_ped(ped)))
        || is_ped_dead_or_dying(ped)
        || !crate::adult::ok(ped, "partner beside")
    {
        return Some(false);
    }
    // Not with a client who pays, and not somebody who is, or was asked to be, a companion.
    let model = ped_model_key64(ped)?;
    if members.iter().flatten().any(|m| m.kind == Kind::Client || m.model == model || m.id.is_some_and(|id| id.ped == ped)) {
        return Some(false);
    }
    // As in the search for the other protagonist when nobody is with the player.
    let (from, at) = (entity_world_pos(player)?, entity_world_pos(ped)?);
    Some(ped_current_vehicle(player).is_none()
        && ped_current_vehicle(ped).is_none()
        && from.dist(at) <= LIVE_PARTNER_PROMPT_DIST_M
        && (from.z - at.z).abs() <= crate::roles::TRIO_SAME_FLOOR_DZ_M)
}

/// Fork: `nearby_partner_name` for the rows on focus: also for two with somebody of ours there.
pub fn try_focus_partner_name(ped: usize) -> Option<Option<&'static str>> {
    if let Some(name) = nearby_partner_name(ped) {
        return Some(Some(name));
    }
    let beside = try_beside_him(ped)?;
    Some(protagonist(ped).filter(|_| beside).map(|p| p.0))
}

/// Fork: an answer about `ped` can still be used: free for anybody but the other protagonist with somebody of ours there.
pub(crate) fn partner_still_there(ped: usize) -> bool {
    protagonist(ped).is_none()
        || active_companion_ped().is_none()
        || published().iter().flatten().any(|m| m.id.is_some_and(|id| id.ped == ped))
        || try_focus_partner_name(ped).flatten().is_some()
}

/// Safe from inside the companion pump as well as from the focus callback. A busy
/// snapshot is NOT a two-person offer: wait until the entire group can be read.
pub(crate) fn try_trio_group() -> Option<Option<crate::roles::TrioGroup>> {
    if !crate::ENABLE_TRIO.load(Ordering::Acquire) { return Some(None); }
    let members = *PUBLISHED.try_lock().ok()?;
    let mut party = Vec::with_capacity(2);
    for m in members.into_iter().flatten().filter(|m| m.stage == Stage::With) {
        let id = m.id?;
        if !still_there(&m) || is_ped_dead_or_dying(id.ped) || !crate::adult::ok(id.ped, "trio group") {
            return None;
        }
        party.push(m);
    }
    if party.len() == 1 && let Some(p) = try_following_partner()? {
        let (name, _, male) = protagonist(p.ped)?;
        party.push(Member {
            name, kind: Kind::Partner, stage: Stage::With, model: ped_model_key64(p.ped)?,
            sex: if male { ActorRole::Male } else { ActorRole::Female },
            id: Some(PedId { ped: p.ped, handle: p.handle }),
        });
    }
    if party.len() != 2 { return Some(None); }
    let player = match active_protagonist()? {
        ActiveProtagonist::Jason => ActorRole::Male,
        ActiveProtagonist::Lucia => ActorRole::Female,
    };
    let rules = crate::roles::TrioRules { enabled: true, player, packs: crate::try_trio_packs()? };
    Some(crate::roles::trio_group(rules, &party))
}

/// Check the identity, distance and floor of both people afresh before opening
/// their question and again when starting. Never substitute a passer-by.
///
/// One of the two has to be beside the player (`TRIO_START_DIST_M`); the other one may be up to `TRIO_GATHER_DIST_M`
/// away, on foot and on the same floor: the scene puts her in her place when it starts. Both are the same people as
/// in the group (ped and handle), alive and adults, or nothing is offered and nothing starts.
pub(crate) fn trio_for(chosen: usize) -> Result<Option<crate::adult::Person>, &'static str> {
    const CHANGED: &str = "Check your companions and try again.";
    const FAR: &str = "Bring both of them closer.";
    let Some(group) = try_trio_group().ok_or(CHANGED)? else { return Ok(None) };
    // Fork: beside two companions who are a group already: only the two of them, never four.
    if !group.two.iter().any(|id| id.ped == chosen) && try_beside_him(chosen).ok_or(CHANGED)? {
        return Ok(None);
    }
    let player = local_player_ped().ok_or(CHANGED)?;
    if ped_current_vehicle(player).is_some() { return Err(FAR); }
    let from = entity_world_pos(player).ok_or(FAR)?;
    let other = group.other_than(PedId { ped: chosen, handle: entity_handle(chosen).ok_or(CHANGED)? }).ok_or(CHANGED)?;
    let mut result = None;
    let mut reach = [None; 2];
    for (slot, id) in group.two.into_iter().enumerate() {
        let person = crate::adult::pin(id.ped, "trio start").ok_or(CHANGED)?;
        if person.handle != id.handle || id.ped == player || is_ped_dead_or_dying(id.ped) { return Err(CHANGED); }
        let at = entity_world_pos(id.ped).ok_or(FAR)?;
        reach[slot] = Some(crate::roles::Reach {
            on_foot: ped_current_vehicle(id.ped).is_none(), dist_m: from.dist(at), dz_m: from.z - at.z,
        });
        if id == other { result = Some(person); }
    }
    let [Some(a), Some(b)] = reach else { return Err(CHANGED) };
    if !crate::roles::trio_reach_ok(a, b) { return Err(FAR); }
    result.map(Some).ok_or(CHANGED)
}

/// `trio_for`, with the one chosen pinned as well: both people the question for three will be about.
pub(crate) fn trio_pair_for(
    chosen: usize,
) -> Result<Option<(crate::adult::Person, crate::adult::Person)>, &'static str> {
    let Some(other) = trio_for(chosen)? else { return Ok(None) };
    let person = crate::adult::pin(chosen, "trio start").ok_or("Check your companions and try again.")?;
    Ok(Some((person, other)))
}

/// The game may not take `ped` away, whoever else is protected. `false`: two others are already.
#[cfg_attr(not(test), allow(dead_code))] // F1 is what calls it.
pub fn protect_person(ped: usize) -> bool {
    protect_as(two_way(), ped)
}

/// The game may take `ped` away again, and nobody else.
#[cfg_attr(not(test), allow(dead_code))] // F1 is what calls it.
pub fn unprotect_person(ped: usize) {
    unprotect_as(two_way(), ped);
}

fn protect_as(wide: bool, ped: usize) -> bool {
    if wide {
        return crate::undress::protect_companion(ped);
    }
    crate::undress::set_protected_companion_ped(ped);
    true
}

fn unprotect_as(wide: bool, ped: usize) {
    if wide {
        crate::undress::unprotect_companion(ped);
    } else {
        crate::undress::set_protected_companion_ped(0);
    }
}

/// Detects whether a companion ped is actively fleeing away from the player over a sample window,
/// even when the player chases after them. Returns `(fleeing, radial_away_m)`.
fn is_companion_fleeing_away(
    prev_ppos: Vec3,
    prev_mpos: Vec3,
    ppos: Vec3,
    mpos: Vec3,
    at_safehouse: bool,
) -> (bool, f32) {
    let dist = ppos.dist(mpos);
    let m_delta = mpos.sub(prev_mpos);
    let m_moved = m_delta.len_sq().sqrt();
    if m_moved < 1.5 {
        return (false, 0.0);
    }
    let sep = prev_mpos.sub(prev_ppos);
    let sep_len = sep.len_sq().sqrt();
    // If they started almost on top of the player, measure radial departure from `prev_ppos`.
    let away_comp = if sep_len >= 0.5 {
        (m_delta.x * sep.x + m_delta.y * sep.y + m_delta.z * sep.z) / sep_len
    } else {
        mpos.dist(prev_ppos) - sep_len
    };
    let fleeing = if at_safehouse {
        dist > 4.5 && away_comp >= 2.2
    } else {
        dist > 12.0 && away_comp >= 5.0
    };
    (fleeing, away_comp)
}

static STATE: Mutex<BootycallState> = Mutex::new(BootycallState::new());
static HAS_SCRIPT_WORK: AtomicBool = AtomicBool::new(false);
static SAFEHOUSE_INTERACTIONS: AtomicBool = AtomicBool::new(true);
static PARTNER_PROMPTS: AtomicBool = AtomicBool::new(true);
static CRIB_PROMPTS_VISIBLE: AtomicBool = AtomicBool::new(false);
static DISMISS_PROMPT_VISIBLE: AtomicBool = AtomicBool::new(false);
static FURNITURE_PROMPT_VISIBLE: AtomicBool = AtomicBool::new(false);
static ACTIVE_MANDY_PED: AtomicUsize = AtomicUsize::new(0);
static ACTIVE_MANDY_HANDLE: AtomicU32 = AtomicU32::new(0);
static ACTIVE_MODEL_KEY: AtomicU64 = AtomicU64::new(MANDY_MODEL_KEY);
static ACTIVE_PAYING_CLIENT: AtomicBool = AtomicBool::new(false);
static IN_BOOTYCALL_SCENE: AtomicBool = AtomicBool::new(false);
static DISMISS_ALL_PENDING: AtomicBool = AtomicBool::new(false);
#[cfg(test)]
static SIM_CLEANUPS: AtomicUsize = AtomicUsize::new(0);
static LAST_PUMP_MS: AtomicU64 = AtomicU64::new(0);
/// Direct in-person live partner protagonist (`Lucia` when playing Jason, `Jason` when playing Lucia)
/// detected nearby in free-roam (`Phase::Idle`) so Jason & Lucia can initiate sex directly without a phone call.
static LIVE_PARTNER_PED: AtomicUsize = AtomicUsize::new(0);
static LIVE_PARTNER_IS_MALE: AtomicBool = AtomicBool::new(false);
static LAST_PARTNER_SCAN_MS: AtomicU64 = AtomicU64::new(0);
const LIVE_PARTNER_PROMPT_DIST_M: f32 = 5.0;
/// Last valid player `CPedGroup` handle resolved via `GET_PED_GROUP_INDEX` this session.
/// After a dismissed companion empties the group, the native can start returning an all-zero
/// handle even though the permanent `PLAYER_GROUP` itself stays valid, so reuse the cached handle.
static CACHED_PLAYER_GROUP_LO: AtomicU64 = AtomicU64::new(0);
static CACHED_PLAYER_GROUP_HI: AtomicU64 = AtomicU64::new(0);

/// Verifies that `ped` is STILL the exact companion instance we spawned (same generation-stamped
/// entity handle `[ped + 0x9C]`, same `mm64` model key, live in `CPedPool`, NEVER `s_LocalPlayerPed`).
#[inline]
fn is_tracked_companion(ped: usize, handle: u32, model_key: u64) -> bool {
    if ped == 0 || handle == 0 || local_player_ped() == Some(ped) {
        return false;
    }
    is_ped_live(ped) && entity_handle(ped) == Some(handle) && is_ped_model(ped, model_key)
}

pub fn partner_prompts_enabled() -> bool {
    PARTNER_PROMPTS.load(Ordering::Acquire)
}

pub fn set_partner_prompts_enabled(on: bool) {
    if PARTNER_PROMPTS.swap(on, Ordering::AcqRel) != on {
        // Clearing native UI belongs on the script thread. Keep partner discovery
        // available to explicit manual actions, even while prompts are hidden.
        HAS_SCRIPT_WORK.store(true, Ordering::Release);
        tracing::info!("intimacy: Jason & Lucia prompts -> {on}");
    }
}

// None denotes the nearby protagonist in free roam. A WhatUp invitation can
// also have either protagonist as its target. All other dates keep their UI.
fn allow_partner_actions(on: bool, invited: Option<u64>) -> bool {
    on || invited.is_some_and(|key| !matches!(key, JASON_MODEL_KEY | LUCIA_MODEL_KEY))
}

fn current_actions_allowed() -> bool {
    let invited = (ACTIVE_MANDY_PED.load(Ordering::Acquire) != 0)
        .then(|| ACTIVE_MODEL_KEY.load(Ordering::Acquire));
    allow_partner_actions(partner_prompts_enabled(), invited)
}

fn clear_partner_visibility() -> bool {
    // Every swap must run, even if the first slot was visible.
    let standing = CRIB_PROMPTS_VISIBLE.swap(false, Ordering::AcqRel);
    let dismiss = DISMISS_PROMPT_VISIBLE.swap(false, Ordering::AcqRel);
    let context = FURNITURE_PROMPT_VISIBLE.swap(false, Ordering::AcqRel);
    standing || dismiss || context
}

#[inline]
pub fn safehouse_interactions_enabled() -> bool {
    SAFEHOUSE_INTERACTIONS.load(Ordering::Relaxed)
}

/// Enables or disables contextual furniture prompts inside apartments & safehouses (bed, couch,
/// chair, table, counter, and indoor wall). When turned off, wakes the script thread so any active
/// furniture prompt immediately reverts to `Spend Time` / native bed & couch prompts without
/// affecting `Spend Time`, `Send Home`, outdoor/car prompts, or F7/F8.
pub fn set_safehouse_interactions_enabled(on: bool) {
    let prev = SAFEHOUSE_INTERACTIONS.swap(on, Ordering::Relaxed);
    if prev != on {
        if !on {
            crate::furniture::clear_pending_scene();
            crate::furniture::clear_active_target();
        }
        HAS_SCRIPT_WORK.store(true, Ordering::Release);
        tracing::info!("intimacy/bootycall: apartment/safehouse furniture prompts -> {on}");
    }
}

/// Pure gating helper: returns `true` when contextual apartment/safehouse furniture & indoor wall
/// prompts (`Bed`, `Couch`, `Chair`, `Table`, `Counter`, safehouse `Wall`) are allowed.
#[inline]
pub(crate) fn should_allow_safehouse_furniture(at_safehouse: bool, setting_enabled: bool) -> bool {
    !at_safehouse || setting_enabled
}

#[inline]
pub fn has_script_work() -> bool {
    HAS_SCRIPT_WORK.load(Ordering::Acquire) || DISMISS_ALL_PENDING.load(Ordering::Acquire) || group_log::is_due()
}

#[inline]
pub fn is_dismiss_all_pending() -> bool {
    DISMISS_ALL_PENDING.load(Ordering::Acquire)
}

/// Queues a full script-thread sweep that dismisses the active companion AND removes every
/// non-story NPC follower from the player's `CPedGroup` (exposed in Mod Settings -> Intimacy).
pub fn request_dismiss_all_followers() {
    crate::flirt::request_abort("dismiss all followers");
    // Fork: whoever has said yes and is not on the way yet does not come either. Nothing is paid for that.
    let invited = crate::phone::take_companion_invite_accepted().is_some();
    let (queued, met) = STATE.lock().map_or((false, false), |mut st| {
        if st.is_wide() || !st.inbox.is_empty() {
            let (queued, met) = st.take_invited();
            met.iter().for_each(|&ped| turned_away(ped));
            return (queued, !met.is_empty());
        }
        st.pending_spec = None;
        (std::mem::take(&mut st.pending_start), st.pending_adopt.take().is_some())
    });
    if met {
        crate::flirt::announce_yes(false);
    }
    if invited || queued || met {
        tracing::info!("intimacy/bootycall: 'Dismiss All Followers': who was about to come does not");
    }
    DISMISS_ALL_PENDING.store(true, Ordering::Release);
    HAS_SCRIPT_WORK.store(true, Ordering::Release);
    tracing::info!("intimacy/bootycall: queued 'Dismiss All Followers' sweep");
}

/// Returns `true` iff `(ped, handle)` is currently walking off in `Phase::Dismissing`.
pub fn is_dismissing_ped(ped: usize, handle: u32) -> bool {
    if ped == 0 || handle == 0 {
        return false;
    }
    STATE
        .try_lock()
        .ok()
        .is_some_and(|st| {
            [Some(&st.phase), st.second.as_ref().map(|c| &c.phase)].into_iter().flatten().any(
                |p| matches!(*p, Phase::Dismissing { mandy, mandy_handle, .. } if mandy == ped && mandy_handle == handle),
            )
        })
}

#[inline]
pub fn crib_prompts_visible() -> bool {
    (current_actions_allowed() && CRIB_PROMPTS_VISIBLE.load(Ordering::Acquire))
        || DISMISS_PROMPT_VISIBLE.load(Ordering::Acquire)
}

#[inline]
pub fn furniture_prompt_visible() -> bool {
    current_actions_allowed()
        && FURNITURE_PROMPT_VISIBLE.load(Ordering::Acquire)
        && !crate::focus::replaces_place_prompts()
}

/// Lock-free check for whether the currently active companion is a paying Lucia incall client.
#[inline]
pub fn is_paying_client_active_fast() -> bool {
    if two_way() {
        return published().iter().flatten().any(|m| m.kind == Kind::Client && here(m).is_some());
    }
    ACTIVE_PAYING_CLIENT.load(Ordering::Acquire) && ACTIVE_MANDY_PED.load(Ordering::Acquire) != 0
}

/// Returns `(client_ped, display_name, rate_usd, request_kind, paid_base)` when a live paying
/// incall client is currently active with Lucia.
pub fn active_paying_client() -> Option<(usize, &'static str, u32, crate::fappages::ClientRequestKind, bool)> {
    if two_way() {
        let him = published().into_iter().flatten().find(|m| m.kind == Kind::Client && here(m).is_some() && still_there(m))?;
        let ped = him.id?.ped;
        let mut st = STATE.lock().ok()?;
        return st
            .with_ped(ped, |st| {
                let spec = st.active_spec;
                let req = spec.client_request_kind.unwrap_or(crate::fappages::ClientRequestKind::FullVip);
                spec.is_paying_client.then_some((ped, spec.display_name, spec.rate_usd, req, st.client_paid_base))
            })
            .flatten();
    }
    let ped = active_companion_ped()?;
    if !ACTIVE_PAYING_CLIENT.load(Ordering::Acquire) {
        return None;
    }
    let st = STATE.lock().ok()?;
    if !st.active_spec.is_paying_client {
        return None;
    }
    let req = st
        .active_spec
        .client_request_kind
        .unwrap_or(crate::fappages::ClientRequestKind::FullVip);
    Some((ped, st.active_spec.display_name, st.active_spec.rate_usd, req, st.client_paid_base))
}

/// Pure helper computing how much a paying incall client owes on completion of a VISF scene:
/// - `upsell_from_lap == true` & `!paid_base`: base `rate_usd + 250` (marks both base & upsell paid)
/// - `upsell_from_lap == true` & `paid_base && !paid_upsell`: `250` (marks upsell paid)
/// - `upsell_from_lap == false` & `!paid_base`: base `rate_usd` (marks base paid)
/// - `upsell_from_lap == false` & `paid_base && !paid_upsell`: `250` (marks upsell paid)
/// - Already paid both -> `(0, false, false)` (zero double-payouts).
pub(crate) fn compute_paying_client_visf_payout(
    rate_usd: u32,
    paid_base: bool,
    paid_upsell: bool,
    upsell_from_lap: bool,
) -> (u32, bool, bool) {
    const UPSELL_USD: u32 = 250;
    if !paid_base {
        if upsell_from_lap {
            (rate_usd.saturating_add(UPSELL_USD), true, true)
        } else {
            (rate_usd, true, false)
        }
    } else if !paid_upsell {
        (UPSELL_USD, false, true)
    } else {
        (0, false, false)
    }
}

/// Queues a real persisted Green Wallet cash credit from the active paying incall client.
/// Guards `mark_base_paid` and `mark_upsell_paid` inside `STATE` so double-payouts cannot occur.
pub fn credit_paying_client_cash(
    amount_usd: u32,
    toast_title: &'static str,
    is_tip: bool,
    mark_base_paid: bool,
    mark_upsell_paid: bool,
) -> bool {
    if amount_usd == 0 {
        return false;
    }
    let Ok(mut st) = STATE.lock() else {
        return false;
    };
    st.with_client(|st| credit_locked(st, amount_usd, toast_title, is_tip, mark_base_paid, mark_upsell_paid)).unwrap_or(false)
}

/// The same, from the client who is `ped`. `false`, and nobody pays, when that is not a client who is here.
/// With one companion and the option off it does not matter who `ped` is, as ever.
#[cfg_attr(not(test), allow(dead_code))] // Z1a is what calls it.
pub fn credit_paying_client_cash_from(
    ped: usize,
    amount_usd: u32,
    toast_title: &'static str,
    is_tip: bool,
    mark_base_paid: bool,
    mark_upsell_paid: bool,
) -> bool {
    if !two_way() {
        return credit_paying_client_cash(amount_usd, toast_title, is_tip, mark_base_paid, mark_upsell_paid);
    }
    if amount_usd == 0 {
        return false;
    }
    let Ok(mut st) = STATE.lock() else {
        return false;
    };
    st.with_ped(ped, |st| {
        let key = st.active_spec.model_key;
        st.active_spec.is_paying_client
            && st.phase.tracked_mandy().is_some_and(|(p, h)| is_tracked_companion(p, h, key))
            && credit_locked(st, amount_usd, toast_title, is_tip, mark_base_paid, mark_upsell_paid)
    })
    .unwrap_or(false)
}

fn credit_locked(
    st: &mut BootycallState,
    amount_usd: u32,
    toast_title: &'static str,
    is_tip: bool,
    mark_base_paid: bool,
    mark_upsell_paid: bool,
) -> bool {
    if mark_base_paid {
        if st.client_paid_base {
            return false;
        }
        st.client_paid_base = true;
    }
    if mark_upsell_paid {
        if st.client_paid_upsell {
            return false;
        }
        st.client_paid_upsell = true;
    }
    let client_name = st.active_spec.display_name;
    st.pending_client_credits.push(PendingClientCredit {
        amount_usd,
        toast_title,
        client_name,
        is_tip,
        who: crate::cash::Who::now(),
    });
    HAS_SCRIPT_WORK.store(true, Ordering::Release);
    true
}

/// Marks the upcoming VISF scene as a VIP Happy Ending upsell directly from an apartment lap dance.
pub fn mark_apt_lap_upsell_scene_pending() {
    if let Ok(mut st) = STATE.lock() {
        st.with_client(|st| st.client_upsell_scene_pending = true);
    }
}

/// Requests that the active paying client rejoin Lucia's `CPedGroup` cleanly after an apartment
/// pole show or couch lap dance finishes.
pub fn request_rejoin_paying_client_group() {
    if let Ok(mut st) = STATE.lock() {
        st.with_client(|st| {
            if matches!(st.phase, Phase::Following { .. }) {
                st.pending_rejoin_after_apt_activity = true;
                HAS_SCRIPT_WORK.store(true, Ordering::Release);
            }
        });
    }
}

#[inline]
pub fn active_companion_ped() -> Option<usize> {
    if two_way() {
        // Fork: the ped, its handle and its model of the same person, also while the two change places.
        let front = published()[0].filter(still_there)?;
        return here(&front).map(|id| id.ped);
    }
    let p = ACTIVE_MANDY_PED.load(Ordering::Acquire);
    let h = ACTIVE_MANDY_HANDLE.load(Ordering::Acquire);
    let key = ACTIVE_MODEL_KEY.load(Ordering::Acquire);
    is_tracked_companion(p, h, key).then_some(p)
}

#[allow(dead_code)]
#[inline]
pub fn active_mandy_ped() -> Option<usize> {
    active_companion_ped()
}

/// Returns the currently live world partner protagonist ped (`Lucia` when playing Jason,
/// `Jason` when playing Lucia) if standing nearby or sharing a vehicle in free-roam (`Phase::Idle`).
pub fn live_partner_protag_ped() -> Option<usize> {
    let ped = LIVE_PARTNER_PED.load(Ordering::Acquire);
    (ped != 0 && is_ped_live(ped) && !is_ped_dead_or_dying(ped)).then_some(ped)
}

/// Returns the active VISF scene partner ped — prioritizing any active WhatUp!/Pester/Fappages/Flirt
/// companion first, then any nearby live partner protagonist (`Lucia` / `Jason`).
pub fn active_scene_partner_ped() -> Option<usize> {
    active_companion_ped().or_else(live_partner_protag_ped)
}

/// Returns the display name of the currently active companion or nearby partner protagonist (or `"Partner"`).
pub fn active_companion_name() -> &'static str {
    if active_companion_ped().is_some() {
        if let Ok(st) = STATE.lock() {
            return st.active_spec.display_name;
        }
    }
    if LIVE_PARTNER_PED.load(Ordering::Acquire) != 0 {
        return if LIVE_PARTNER_IS_MALE.load(Ordering::Acquire) { "Jason" } else { "Lucia" };
    }
    "Partner"
}

fn invited(invite: Invite) -> Option<Member<'static>> {
    match invite {
        Invite::Phone(spec) => Some(Member {
            kind: kind_of(&spec),
            sex: if spec.is_male() { ActorRole::Male } else { ActorRole::Female },
            stage: Stage::Coming, name: spec.display_name, model: spec.model_key, id: None,
        }),
        Invite::Met { ped, name, .. } => Some(Member {
            kind: Kind::Companion, sex: ActorRole::Female, stage: Stage::Coming, name,
            model: ped_model_key64(ped)?, id: Some(PedId { ped, handle: entity_handle(ped)? }),
        }),
    }
}

/// Check the exact same slots at send time and acceptance. A pending invite
/// already owns its slot, even before the next script tick creates a ped.
fn invitation(invite: Invite, when: crate::roles::JoinWhen) -> Result<(), String> {
    use crate::roles::{JoinWhen, TrioRules, may_join, place_for_new};
    let enabled = crate::ENABLE_TRIO.load(Ordering::Acquire);
    let busy = || "Cannot invite anyone right now.".to_string();
    if !enabled && when == JoinWhen::Sending {
        // H8: the option was switched off with two here. The answer would be "no" anyway (below): say it before
        // the message goes, and not after a yes. With one, or nobody, as ever.
        return if HAS_SECOND.load(Ordering::Acquire) { Err(busy()) } else { Ok(()) };
    }
    let packs = enabled.then(crate::trio_packs).unwrap_or_default();
    // Review F0-e point 4: whether the other protagonist follows him has to be known for sure. If it cannot be read
    // right now (its lock is busy), nobody is invited: it could make three people behind him.
    let partner = if enabled && when == JoinWhen::Sending { try_following_partner().ok_or_else(busy)? } else { None };
    let mut st = match when {
        JoinWhen::Sending => STATE.try_lock().map_err(|_| busy())?,
        JoinWhen::Accepted => STATE.lock().map_err(|_| busy())?,
    };
    let mut slot = 0;
    if enabled {
        let player = match active_protagonist().ok_or_else(busy)? {
            ActiveProtagonist::Jason => ActorRole::Male,
            ActiveProtagonist::Lucia => ActorRole::Female,
        };
        let candidate = invited(invite).ok_or_else(busy)?;
        let mut party = Vec::with_capacity(3);
        let mut stages = [Stage::Idle; 2];
        // H3: the place of someone who is going home and is this very person (Lucia or Jason asked again, the same
        // ped): she takes up that place again, and not the free one as well.
        let mut leaving_same = None;
        let mut index = 0;
        st.each(|s| {
            let pending = s.pending_spec.map(Invite::Phone).or_else(|| {
                s.pending_adopt.map(|(ped, name, is_club)| Invite::Met { ped, name, is_club })
            });
            stages[index] = if pending.is_some() { Stage::Coming } else { stage_of(&s.phase) };
            let member = pending.and_then(invited).or_else(|| member_of(&s.phase, &s.active_spec));
            if stages[index] == Stage::Dismissing && member.is_some_and(|m| crate::roles::same_person(&m, &candidate)) {
                leaving_same = Some(index);
            }
            party.extend(member);
            index += 1;
        });
        if let Some(person) = partner {
            if !party.iter().any(|m| m.id.is_some_and(|id| id.ped == person.ped)) {
                party.push(Member {
                    kind: Kind::Partner, sex: if is_jason_ped(person.ped) { ActorRole::Male } else { ActorRole::Female },
                    name: protagonist(person.ped).ok_or_else(busy)?.0, model: ped_model_key64(person.ped).ok_or_else(busy)?,
                    id: Some(PedId { ped: person.ped, handle: person.handle }), stage: Stage::With,
                });
            }
        }
        for m in party.iter().chain([&candidate]).filter(|m| m.stage.takes_place()) {
            if let Some(id) = m.id {
                if !still_there(m) || is_ped_dead_or_dying(id.ped) || !crate::adult::ok(id.ped, "invitation") {
                    return Err(busy());
                }
            } else if !crate::adult::model_key_ok(m.model, "invitation") {
                return Err(busy());
            }
        }
        may_join(TrioRules { enabled, player, packs }, when, &party, &candidate)
            .map_err(|why| why.notice(candidate.name))?;
        slot = leaving_same.or_else(|| place_for_new(stages[0], stages[1])).ok_or_else(busy)?;
        if when == JoinWhen::Sending { return Ok(()); }
    } else if st.second.is_some() {
        return Err(busy());
    }
    if slot == 1 {
        st.second.get_or_insert_with(|| Box::new(Companion::new()));
        st.swap();
    }
    st.pending_spec = match invite { Invite::Phone(spec) => Some(spec), _ => None };
    st.pending_start = st.pending_spec.is_some();
    st.pending_adopt = match invite { Invite::Met { ped, name, is_club } => Some((ped, name, is_club)), _ => None };
    st.pending_abort = false;
    st.pending_dismiss = false;
    if slot == 1 { st.swap(); }
    HAS_SCRIPT_WORK.store(true, Ordering::Release);
    Ok(())
}

pub(crate) fn may_invite(spec: &CompanionSpec) -> Result<(), String> {
    invitation(Invite::Phone(*spec), crate::roles::JoinWhen::Sending)
}

pub(crate) fn may_adopt(ped: usize, name: &'static str) -> Result<(), String> {
    invitation(Invite::Met { ped, name, is_club: false }, crate::roles::JoinWhen::Sending)
}

/// Queues summoning any companion (`CompanionSpec::mandy()` or a Fappages stripper).
pub fn request_start_companion(spec: CompanionSpec) {
    if !crate::adult::model_key_ok(spec.model_key, "phone date") {
        return;
    }
    if let Err(why) = invitation(Invite::Phone(spec), crate::roles::JoinWhen::Accepted) {
        crate::notices::status(why);
    } else {
        tracing::info!(
            "intimacy/bootycall: queued companion '{}' (model={:#018x}, pickup={})",
            spec.display_name,
            spec.model_key,
            spec.pickup_area_name
        );
    }
}

/// Adopts an ALREADY-LIVE world female ped (e.g. a woman Jason successfully flirted with inside a
/// Vice City club or on the street) straight into VISF's native companion follow / car-ride /
/// 15-safehouse / intimacy pipeline without respawning her.
pub fn request_adopt_live_companion(ped: usize, display_name: &'static str, is_club: bool) {
    if ped == 0 || !crate::adult::ok(ped, "companion") {
        return;
    }
    let invite = Invite::Met { ped, name: display_name, is_club };
    if let Err(why) = invitation(invite, crate::roles::JoinWhen::Accepted) {
        crate::notices::status(why);
        // A duplicate request must not release the current or pending companion.
        let kept = STATE.lock().map_or(true, |mut st| {
            let mut found = false;
            st.each(|s| {
                found |= s.phase.tracked_mandy().is_some_and(|(p, _)| p == ped)
                    || s.pending_adopt.is_some_and(|(p, _, _)| p == ped);
            });
            found
        });
        if kept {
            crate::flirt::announce_yes(false);
        } else {
            turned_away(ped);
        }
    } else {
        tracing::info!(
            "intimacy/bootycall: queued live world companion adoption '{display_name}' (ped={ped:#x}, is_club={is_club})"
        );
    }
}

/// Called from `lib.rs::start_scene` when launching a crib hangout scene with the active companion.
pub fn on_scene_started() {
    IN_BOOTYCALL_SCENE.store(true, Ordering::Release);
    CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
    DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
    FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
    crate::furniture::clear_active_target();
    if let Ok(mut st) = STATE.lock() {
        let wide = st.is_wide();
        takes_part(&mut st, wide);
    }
    HAS_SCRIPT_WORK.store(true, Ordering::Release);
}

/// Fork: the same for everybody in `peds` who is a companion, whichever of the two. Nothing if none is.
/// It goes before `SCENE_ACTIVE = true`, or the pump would see a scene in which nobody takes part.
#[cfg_attr(not(test), allow(dead_code))] // L2 is what calls it.
pub fn on_scene_started_with(peds: &[usize]) {
    let Ok(mut st) = STATE.lock() else { return };
    let (wide, mut any) = (st.is_wide(), false);
    st.each(|st| {
        if member_of(&st.phase, &st.active_spec).as_ref().and_then(here).is_some_and(|id| peds.contains(&id.ped)) {
            takes_part(st, wide);
            any = true;
        }
    });
    if any {
        // With the state held: the pump sees all of it or nothing.
        IN_BOOTYCALL_SCENE.store(true, Ordering::Release);
        CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
        DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
        FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
        crate::furniture::clear_active_target();
        HAS_SCRIPT_WORK.store(true, Ordering::Release);
    }
}

fn takes_part(st: &mut BootycallState, wide: bool) {
    st.participa = true;
    st.pending_enter_scene = true;
    if wide {
        // The scene before this one ended and the pump has not seen it: she would be sent to follow in the middle of this.
        st.pending_exit_scene = false;
    }
}

/// Called from `lib.rs::stop_scene` when a bootycall / Fappages crib scene finishes.
pub fn on_scene_stopped(completed_normally: bool) {
    if !IN_BOOTYCALL_SCENE.swap(false, Ordering::AcqRel) {
        return;
    }
    let is_mandy = if let Ok(mut st) = STATE.lock() {
        if st.is_wide() {
            // Fork: each of those who took part, and nobody else.
            let (mut any, mut mandy) = (false, false);
            st.each(|st| {
                if std::mem::take(&mut st.participa) {
                    (any, mandy) = (true, mandy | left_scene_locked(st, completed_normally));
                }
            });
            if !any {
                return;
            }
            mandy
        } else {
            st.participa = false;
            left_scene_locked(&mut st, completed_normally)
        }
    } else {
        true
    };
    HAS_SCRIPT_WORK.store(true, Ordering::Release);
    if completed_normally {
        if is_mandy {
            crate::phone::on_hangout_completed();
        } else {
            crate::phone::on_escort_hangout_completed();
        }
    }
}

/// Fork: the scene is over for this person. A client pays for it if it ended as it should. Whether it is Mandy.
fn left_scene_locked(st: &mut BootycallState, completed_normally: bool) -> bool {
    st.pending_exit_scene = true;
    let upsell_pending = st.client_upsell_scene_pending;
    st.client_upsell_scene_pending = false;
    if completed_normally && st.active_spec.is_paying_client {
        let (amt, mark_base, mark_upsell) = compute_paying_client_visf_payout(
            st.active_spec.rate_usd,
            st.client_paid_base,
            st.client_paid_upsell,
            upsell_pending,
        );
        if amt > 0 {
            if mark_base {
                st.client_paid_base = true;
            }
            if mark_upsell {
                st.client_paid_upsell = true;
            }
            let title = if upsell_pending || (!mark_base && mark_upsell) {
                "VIP UPSELL PAYOUT"
            } else {
                "CLIENT PAYOUT"
            };
            let client_name = st.active_spec.display_name;
            st.pending_client_credits.push(PendingClientCredit {
                amount_usd: amt,
                toast_title: title,
                client_name,
                is_tip: false,
                who: crate::cash::Who::now(),
            });
            tracing::info!(
                "intimacy/bootycall: paying client '{}' completed VISF scene -> crediting +${amt} (title='{title}', paid_base={}, paid_upsell={})",
                st.active_spec.display_name,
                st.client_paid_base,
                st.client_paid_upsell
            );
        }
    }
    st.active_spec.is_mandy_bootycall
}

/// Called when the user disables the Intimacy mod.
pub fn request_abort() {
    CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
    DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
    FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
    crate::furniture::clear_active_target();
    crate::furniture::clear_pending_scene();
    IN_BOOTYCALL_SCENE.store(false, Ordering::Release);
    if let Ok(mut st) = STATE.lock() {
        // Fork: with two, nobody who said yes stays in the queue, and the pump cleans up both.
        if st.second.is_some() || !st.inbox.is_empty() {
            let (_, met) = st.take_invited();
            met.iter().for_each(|&ped| turned_away(ped));
            st.pending_abort = true;
            HAS_SCRIPT_WORK.store(true, Ordering::Release);
        }
        if !matches!(st.phase, Phase::Idle) || st.pending_start {
            st.pending_start = false;
            st.pending_spec = None;
            st.pending_abort = true;
            HAS_SCRIPT_WORK.store(true, Ordering::Release);
        }
    }
}

/// Fork: the "Spend Time" path, from its own prompt or from the options on focus.
pub fn spend_time_with(ped: usize) {
    crate::furniture::clear_pending_scene();
    // One companion and the option off: exactly as before (the client's box comes first).
    if !two_way() && ACTIVE_PAYING_CLIENT.load(Ordering::Acquire) && active_companion_ped() == Some(ped) {
        if let Ok(st) = STATE.lock() {
            if st.active_spec.is_paying_client {
                let name = st.active_spec.display_name;
                let rate = st.active_spec.rate_usd;
                let paid_base = st.client_paid_base;
                drop(st);
                crate::native_ui::open_incall_standing_modal(ped, name, rate, paid_base, 250);
                tracing::info!(
                    "intimacy/bootycall: player selected 'Spend Time With {name}' (paying client) -> opening Incall Standing Show modal"
                );
                return;
            }
        }
    }
    let Some(person) = crate::adult::pin(ped, "companion dialog") else {
        return;
    };
    match trio_for(ped) {
        Err(why) => return crate::notices::status(why),
        Ok(Some(other)) => {
            open_trio_question(person, other);
            return;
        }
        Ok(None) => {}
    }
    // With two (or the option on), the client's box is only for a client who is alone with Lucia (design 3.13).
    if two_way() && is_paying_client_active_fast() && is_companion(ped) {
        let client = STATE.lock().ok().and_then(|mut st| {
            st.with_ped(ped, |s| s.active_spec.is_paying_client.then_some((
                s.active_spec.display_name, s.active_spec.rate_usd, s.client_paid_base,
            ))).flatten()
        });
        if let Some((name, rate, paid_base)) = client {
            crate::native_ui::open_incall_standing_modal(ped, name, rate, paid_base, 250);
            return;
        }
    }
    let (name, is_mandy, is_male) = resolve_prompt_partner(person.ped);
    if crate::native_ui::modal_names() && !is_mandy {
        crate::native_ui::open_partner_modal(person, Some(name), is_male);
    } else {
        crate::native_ui::open_companion_crib_choice_modal(person, name, is_mandy, is_male);
    }
    tracing::info!("intimacy/bootycall: player selected 'Spend Time With {name}' -> asking");
}

fn open_trio_question(person: crate::adult::Person, other: crate::adult::Person) -> bool {
    let names = crate::native_ui::modal_names();
    crate::native_ui::open_threesome_modal(
        person, names.then(|| resolve_prompt_partner(person.ped).0),
        other, names.then(|| resolve_prompt_partner(other.ped).0),
    )
}

/// Fork: `spend_time_with`, but at `site`, which the player has just been told.
pub fn spend_time_at(ped: usize, site: Option<crate::furniture::FurnitureTarget>) {
    spend_time_with(ped);
    if let Some(site) = site.filter(|_| crate::native_ui::is_modal_open()) {
        crate::furniture::arm_pending_scene(site);
    }
}

/// Fork: what the partner box calls "keep the outfit" for whoever is with him. `Some(None)` for a paying client, who
/// has other options. `None` when the state is in use.
pub fn try_outfit_row() -> Option<Option<&'static str>> {
    let st = STATE.try_lock().ok()?;
    let companion = ACTIVE_MANDY_PED.load(Ordering::Acquire) != 0;
    if companion && st.active_spec.is_paying_client {
        return Some(None);
    }
    let male = if companion { st.active_spec.is_male() } else { LIVE_PARTNER_IS_MALE.load(Ordering::Acquire) };
    Some(Some(outfit_row(male, companion && st.active_spec.is_mandy_bootycall)))
}

fn outfit_row(male: bool, mandy: bool) -> &'static str {
    if male {
        "Have Sex (Keep Outfits)"
    } else if mandy {
        "Have Sex (Her Bikini)"
    } else {
        "Have Sex (Her Outfit)"
    }
}

/// The same about `ped`, who may be either companion or the other protagonist. With one companion and the option off,
/// `try_outfit_row`.
pub fn try_outfit_row_of(ped: usize) -> Option<Option<&'static str>> {
    if !two_way() {
        if let Some((_, _, male)) = protagonist_beside_active(ped) {
            return Some(Some(outfit_row(male, false)));
        }
        return try_outfit_row();
    }
    if try_trio_group()?.is_some_and(|group| group.two.iter().any(|id| id.ped == ped)) {
        return Some(Some("Have Sex (Keep Outfits)"));
    }
    if is_companion(ped) {
        let st = STATE.try_lock().ok()?;
        if let Some(spec) = spec_of(&st, ped) {
            return Some((!spec.is_paying_client).then(|| outfit_row(spec.is_male(), spec.is_mandy_bootycall)));
        }
    } else if let Some((_, _, male)) = protagonist(ped) {
        return Some(Some(outfit_row(male, false)));
    }
    try_outfit_row()
}

/// Who `ped` is, if one of the two companions.
fn spec_of(st: &BootycallState, ped: usize) -> Option<CompanionSpec> {
    phase_and_spec(st, ped).map(|p| p.1)
}

fn phase_and_spec(st: &BootycallState, ped: usize) -> Option<(Phase, CompanionSpec)> {
    let second = st.second.as_ref().map(|c| (c.phase, c.active_spec));
    [Some((st.phase, st.active_spec)), second].into_iter().flatten().find(|(p, _)| p.tracked_mandy().is_some_and(|(m, _)| m == ped))
}

/// `(name, is Mandy, is male)` of `ped` if it is Jason or Lucia.
fn protagonist(ped: usize) -> Option<(&'static str, bool, bool)> {
    if is_jason_ped(ped) {
        Some(("Jason", false, true))
    } else {
        is_lucia_ped(ped).then_some(("Lucia", false, false))
    }
}

/// Fork: `protagonist`, when `ped` is not the companion there is with the player.
pub(crate) fn protagonist_beside_active(ped: usize) -> Option<(&'static str, bool, bool)> {
    let active = ACTIVE_MANDY_PED.load(Ordering::Acquire);
    if active == 0 || active == ped { None } else { protagonist(ped) }
}

/// Everybody who follows is with Lucia, and a man, or with Jason, and a woman.
#[cfg(test)]
pub fn sim_with(lucia: bool) {
    let mut st = STATE.lock().unwrap();
    st.each(|st| {
        st.owner_protagonist = if lucia { ActiveProtagonist::Lucia } else { ActiveProtagonist::Jason };
        st.active_spec.male_nude_profile = lucia.then(crate::undress::MaleNudeProfile::caucasian);
    });
    publish(&st);
}

/// The first companion waits at her pick-up, or is on the way and has no ped yet.
#[cfg(test)]
pub fn sim_not_here_yet(t: u64, ped: Option<usize>) {
    let mut st = STATE.lock().unwrap();
    st.active_spec.pickup_pos = Vec3::new(3_000.0, 0.0, 5.0);
    st.phase = match ped {
        Some(mandy) => Phase::PickupWait { mandy, mandy_handle: entity_handle(mandy).unwrap(), blip_id: 0, started_ms: t, last_blip_ms: t },
        None => Phase::ApproachingPickup { blip_id: 0, started_ms: t },
    };
    publish(&st);
}

#[cfg(test)]
pub fn sim_safehouse() -> Vec3 {
    let c = PLAYER_SAFEHOUSE_ZONES[0].1;
    Vec3::new(c[0], c[1], c[2])
}

#[cfg(test)]
pub fn sim_paying() {
    let mut st = STATE.lock().unwrap();
    st.active_spec.is_paying_client = true;
    ACTIVE_PAYING_CLIENT.store(true, Ordering::Release);
    publish(&st);
}

/// Fork: the place beside him that has a prompt of its own, the first one if there are two. The same scan, with the
/// same switches.
pub fn place_beside_him() -> Option<crate::furniture::FurnitureTarget> {
    places_beside_him().map(|t| t.0)
}

pub(crate) fn trio_bed() -> Option<crate::furniture::FurnitureTarget> {
    if !current_actions_allowed() { return None; }
    let (a, b) = crate::furniture::active_targets()?;
    [Some(a), b].into_iter().flatten().find(|t| crate::furniture::fits_three(t.kind))
}

/// Both of them.
pub fn places_beside_him() -> Option<(crate::furniture::FurnitureTarget, Option<crate::furniture::FurnitureTarget>)> {
    if !current_actions_allowed() {
        return None;
    }
    crate::furniture::active_targets()
}

/// Fork: the partner box's answer without the box. It goes the same way, so `person` is asked about again there.
pub fn spend_time_as(person: crate::adult::Person, nude: bool, site: Option<crate::furniture::FurnitureTarget>) {
    crate::furniture::clear_pending_scene();
    let other = match trio_for(person.ped) {
        Err(why) => return crate::notices::status(why),
        Ok(other) => other,
    };
    if let Some(site) = site {
        if other.is_some() && !crate::furniture::fits_three(site.kind) {
            return crate::notices::status("No room for three here. Try a bed or open floor.");
        }
        crate::furniture::arm_pending_scene(site);
    }
    if let Some(other) = other {
        if !crate::native_ui::answer_threesome(person, other, nude) {
            crate::furniture::clear_pending_scene();
        }
        return;
    }
    crate::native_ui::answer_partner(person, nude, false);
}

/// Fork: the "Send Home" path, from its own prompt or from the options on focus.
pub fn send_companion_home() {
    if let Some(ped) = active_companion_ped() {
        send_home_of(ped);
    }
}

pub fn send_home_of(ped: usize) {
    let Ok(mut st) = STATE.lock() else { return };
    let Some(name) = st.with_ped(ped, |st| {
        st.pending_dismiss = true;
        st.active_spec.display_name
    }) else { return };
    drop(st);
    CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
    DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
    FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
    crate::furniture::clear_pending_scene();
    HAS_SCRIPT_WORK.store(true, Ordering::Release);
    tracing::info!("intimacy/bootycall: player selected 'Send {name} Home'");
}

/// Fork: who a prompt or a dialog is about: `(name, is Mandy, is male)`. With two companions, or when there may be, it is
/// about `ped`; otherwise there is only one it can be.
fn resolve_prompt_partner(ped: usize) -> (&'static str, bool, bool) {
    if two_way() {
        let spec = STATE.lock().ok().and_then(|st| spec_of(&st, ped));
        if let Some(who) = spec.map(|s| (s.display_name, s.is_mandy_bootycall, s.is_male())).or_else(|| protagonist(ped)) {
            return who;
        }
    }
    if let Some(who) = protagonist_beside_active(ped) {
        return who;
    }
    if ACTIVE_MANDY_PED.load(Ordering::Acquire) != 0 {
        STATE
            .lock()
            .map(|s| (s.active_spec.display_name, s.active_spec.is_mandy_bootycall, s.active_spec.is_male()))
            .unwrap_or(("Mandy", true, false))
    } else if LIVE_PARTNER_PED.load(Ordering::Acquire) != 0 {
        if LIVE_PARTNER_IS_MALE.load(Ordering::Acquire) {
            ("Jason", false, true)
        } else {
            ("Lucia", false, false)
        }
    } else {
        ("Mandy", true, false)
    }
}

/// Fork: the name of `ped` if she is the companion walking with the player.
pub fn following_companion_name(ped: usize) -> Option<&'static str> {
    if two_way() {
        return is_companion(ped).then(|| STATE.lock().ok().and_then(|st| name_with_him(&st, ped))).flatten();
    }
    if active_companion_ped() != Some(ped) {
        return None;
    }
    let st = STATE.lock().ok()?;
    matches!(st.phase, Phase::Following { .. }).then_some(st.active_spec.display_name)
}

fn name_with_him(st: &BootycallState, ped: usize) -> Option<&'static str> {
    phase_and_spec(st, ped).filter(|(p, _)| matches!(p, Phase::Following { .. })).map(|(_, s)| s.display_name)
}

/// The same, for the script thread, which must not wait: `None` when the state is in use.
pub fn try_following_companion_name(ped: usize) -> Option<Option<&'static str>> {
    if two_way() {
        if !is_companion(ped) {
            return Some(None);
        }
        return STATE.try_lock().ok().map(|st| name_with_him(&st, ped));
    }
    if active_companion_ped() != Some(ped) {
        return Some(None);
    }
    let st = STATE.try_lock().ok()?;
    Some(matches!(st.phase, Phase::Following { .. }).then_some(st.active_spec.display_name))
}

/// Fork: the name of `ped` if it is the other protagonist, close by in free roam.
pub fn nearby_partner_name(ped: usize) -> Option<&'static str> {
    if !partner_prompts_enabled() {
        return None;
    }
    if active_companion_ped().is_none() {
        return (live_partner_protag_ped() == Some(ped))
            .then(|| if LIVE_PARTNER_IS_MALE.load(Ordering::Acquire) { "Jason" } else { "Lucia" });
    }
    if following_partner()?.ped != ped || !companions().iter().flatten().any(|m| m.stage == Stage::With) {
        return None;
    }
    protagonist(ped).map(|p| p.0)
}

/// Fork: nobody is with the player, on the way or going home. `None` when the state is in use.
pub fn try_idle() -> Option<bool> {
    let st = STATE.try_lock().ok()?;
    let second = st.second.as_ref().is_none_or(|c| matches!(c.phase, Phase::Idle) && !c.pending_start && c.pending_adopt.is_none());
    Some(st.is_free() && second && st.inbox.is_empty())
}

/// Fork: whether there is room for a scene with the game's own Mandy at her house, or why not. One person with the player or
/// on the way is no obstacle, two are; whoever is going home takes up no place. Never while the Mandy who came by the phone
/// is anywhere, also on her way home: she is the same person. `None` when the state is in use.
pub fn try_room_at_mandys() -> Option<Result<(), &'static str>> {
    let partner = try_following_partner()?;
    let mut st = STATE.try_lock().ok()?;
    let (mut people, mut herself, mut partner_in) = (0, false, false);
    st.each(|st| {
        let asked = st.pending_start || st.pending_adopt.is_some();
        // Without a spec it is Mandy who starts, as in `one_locked`.
        herself |= st.pending_start && st.pending_spec.is_none_or(|s| s.is_mandy_bootycall);
        herself |= !matches!(st.phase, Phase::Idle) && st.active_spec.is_mandy_bootycall;
        people += u32::from(asked || stage_of(&st.phase).takes_place());
        partner_in |= partner.is_some_and(|p| st.phase.tracked_mandy().is_some_and(|(ped, _)| ped == p.ped));
    });
    people += st.inbox.len() as u32 + u32::from(partner.is_some() && !partner_in);
    herself |= st.inbox.iter().any(|one| matches!(one, Invite::Phone(spec) if spec.is_mandy_bootycall));
    Some(if herself {
        Err("Mandy: she is with him already, on the way or going home")
    } else if people > 1 {
        Err("Mandy: two people are with him or on the way")
    } else {
        Ok(())
    })
}

/// Fork: who is with the player, on the way or going home, for the log. `None` when the state is in use.
pub fn try_company() -> Option<&'static str> {
    let st = STATE.try_lock().ok()?;
    if !matches!(st.phase, Phase::Idle) {
        return Some(st.active_spec.display_name);
    }
    if let Some(c) = st.second.as_ref().filter(|c| !matches!(c.phase, Phase::Idle)) {
        return Some(c.active_spec.display_name);
    }
    Some(st.inbox.first().map_or("nobody", |one| match one {
        Invite::Phone(spec) => spec.display_name,
        Invite::Met { name, .. } => name,
    }))
}

/// Fork: has the prompts decided again after a switch changed.
pub fn refresh_prompts() {
    HAS_SCRIPT_WORK.store(true, Ordering::Release);
}

/// Frame-tick entry (called from `lib.rs::tick_frame`).
/// Consumes `phone::take_companion_invite_accepted()` and handles keyboard/controller activation of
/// the native bottom-right crib `CUiPrompt`s (`primary` = Spend Time, `secondary` = Send Home,
/// `furn_primary` / `furn_secondary` = context-specific Furniture / Public Wall / Car Sex prompts)
/// plus optional anytime `dismiss_hotkey` (for both Mandy and booked Fappages escorts).
pub fn tick_frame(
    primary_pressed: bool,
    secondary_pressed: bool,
    furn_primary: bool,
    furn_secondary: bool,
    dismiss_hotkey: bool,
) {
    if !crate::is_enabled() || !crate::phone::is_bootycall_enabled() {
        if HAS_SCRIPT_WORK.load(Ordering::Acquire) {
            request_abort();
        }
        return;
    }

    // 1. Consume completed WhatUp! bootycall invite from `phone.rs` (Mandy, Lucia, Story Males, Fappages, Pester)
    if let Some(spec) = crate::phone::take_companion_invite_accepted() {
        request_start_companion(spec);
    }

    // 1a. Consume native 3-choice Apartment Couch/Chair modal for Lucia's paying incall clients!
    if let Some(choice) = crate::native_ui::take_incall_couch_choice() {
        let target_and_client = STATE.lock().ok().and_then(|mut st| {
            let target = st.pending_incall_couch_target.take()?;
            if !st.active_spec.is_paying_client {
                return None;
            }
            Some((
                target,
                st.active_spec.display_name,
                st.active_spec.rate_usd,
                st.client_paid_base,
            ))
        });
        if let Some((target, name, rate_usd, paid_base)) = target_and_client {
            if let Some(cped) = active_companion_ped() {
                match choice {
                    crate::native_ui::KitchenChoice::Bikini => {
                        tracing::info!(
                            "intimacy/bootycall: Lucia chose Private Lap Dance for paying client '{name}' on {:?} (rate=${rate_usd}, paid_base={paid_base})",
                            target.kind
                        );
                        let _ = crate::strip_club::start_apartment_lap_dance(
                            cped,
                            name,
                            rate_usd,
                            paid_base,
                            target,
                        );
                    }
                    crate::native_ui::KitchenChoice::Nude => {
                        tracing::info!(
                            "intimacy/bootycall: Lucia chose Full VIP Session for paying client '{name}' on {:?} (rate=${rate_usd}, paid_base={paid_base})",
                            target.kind
                        );
                        let _ = crate::start_escort_scene(cped, 0, true, Some(target));
                    }
                    crate::native_ui::KitchenChoice::Decline => {
                        tracing::info!("intimacy/bootycall: Lucia declined incall couch modal for '{name}'");
                    }
                }
            }
        }
    }

    // 1b-incall. Consume native 3-choice Apartment Standing modal for Lucia's paying incall clients
    // (Private Twerk & Strip Show vs Full VIP VISF Session — works in ANY apartment/house with or without a pole!).
    if let Some(choice) = crate::native_ui::take_incall_standing_choice() {
        let client_info = STATE.lock().ok().and_then(|st| {
            if !st.active_spec.is_paying_client {
                return None;
            }
            Some((st.active_spec.display_name, st.active_spec.rate_usd, st.client_paid_base))
        });
        if let Some((name, rate_usd, paid_base)) = client_info {
            if let Some(cped) = active_companion_ped() {
                match choice {
                    crate::native_ui::KitchenChoice::Bikini => {
                        tracing::info!(
                            "intimacy/bootycall: Lucia chose Private Twerk & Strip Show for paying client '{name}' (rate=${rate_usd}, paid_base={paid_base})"
                        );
                        let _ = crate::escort::request_start_client_floor_dance();
                    }
                    crate::native_ui::KitchenChoice::Nude => {
                        tracing::info!(
                            "intimacy/bootycall: Lucia chose Standing Full VIP Session for paying client '{name}' (rate=${rate_usd}, paid_base={paid_base})"
                        );
                        let _ = crate::start_escort_scene(cped, 0, true, None);
                    }
                    crate::native_ui::KitchenChoice::Decline => {
                        tracing::info!("intimacy/bootycall: Lucia declined incall standing modal for '{name}'");
                    }
                }
            }
        }
    }

    // 1b. Direct in-person Jason <-> Lucia proximity scan while no WhatUp!/Pester/Flirt companion is active.
    // With trios enabled the group monitor also needs the other protagonist while a guest is present.
    let now_ms = crate::now_ms();
    let logging = group_log::scan_due(now_ms);
    let alone = ACTIVE_MANDY_PED.load(Ordering::Acquire) == 0;
    if alone || logging {
        let scan = alone && now_ms.saturating_sub(LAST_PARTNER_SCAN_MS.load(Ordering::Relaxed)) >= 200;
        if scan || logging {
            if scan {
                LAST_PARTNER_SCAN_MS.store(now_ms, Ordering::Relaxed);
            }
            let mut found_ped = 0usize;
            let mut found_is_male = false;
            let mut noted = (0usize, f32::MAX);
            let eligible = scan
                && !crate::is_scene_active()
                && !is_on_mission()
                && !crate::escort::is_active_dance_or_solicit_fast()
                && !crate::escort::has_script_work();
            if eligible || logging {
                if let Some(player) = local_player_ped().filter(|&p| is_ped_live(p) && !is_ped_dead_or_dying(p)) {
                    let player_is_jason = is_jason_ped(player);
                    let player_is_lucia = !player_is_jason && is_lucia_ped(player);
                    if player_is_jason || player_is_lucia {
                        if let Some(ppos) = entity_world_pos(player) {
                            let pveh = ped_current_vehicle(player);
                            let mut best_d = f32::MAX;
                            for_each_live_ped(player, |ped, tpos, _| {
                                if is_ped_dead_or_dying(ped) {
                                    return;
                                }
                                let is_partner = if player_is_jason {
                                    is_lucia_ped(ped)
                                } else {
                                    is_jason_ped(ped)
                                };
                                if !is_partner {
                                    return;
                                }
                                let d = ppos.dist(tpos);
                                if d < noted.1 {
                                    noted = (ped, d);
                                }
                                if !eligible {
                                    return;
                                }
                                let tveh = ped_current_vehicle(ped);
                                let same_car = pveh.is_some() && pveh == tveh;
                                let dz = (ppos.z - tpos.z).abs();
                                if (same_car
                                    || (pveh.is_none()
                                        && tveh.is_none()
                                        && d <= LIVE_PARTNER_PROMPT_DIST_M
                                        && dz <= 2.2))
                                    && d < best_d
                                    && crate::adult::ok(ped, "partner nearby")
                                {
                                    best_d = d;
                                    found_ped = ped;
                                    found_is_male = player_is_lucia;
                                }
                            });
                            if logging {
                                group_log::scanned(noted.0);
                            }
                        }
                    }
                }
            }
            if scan {
                let prev = LIVE_PARTNER_PED.swap(found_ped, Ordering::AcqRel);
                LIVE_PARTNER_IS_MALE.store(found_is_male, Ordering::Release);
                if found_ped != 0 || prev != 0 {
                    HAS_SCRIPT_WORK.store(true, Ordering::Release);
                }
                if found_ped != prev && found_ped != 0 {
                    tracing::info!(
                        "intimacy/bootycall: detected live partner protagonist '{}' nearby (ped={found_ped:#x})",
                        if found_is_male { "Jason" } else { "Lucia" }
                    );
                }
            }
        }
    }
    if !alone && LIVE_PARTNER_PED.swap(0, Ordering::AcqRel) != 0 {
        HAS_SCRIPT_WORK.store(true, Ordering::Release);
    }

    let ui_free = !crate::is_scene_active()
        && !crate::native_ui::is_modal_open()
        && !crate::rva::is_cellphone_active();

    // 2a. Handle context-specific native furniture / public wall / car sex prompts
    if ui_free && furniture_prompt_visible() && (furn_primary || furn_secondary) {
        if let Some((prim, sec)) = crate::furniture::active_targets() {
            let chosen = if furn_primary { Some(prim) } else { sec };
            if let Some(target) = chosen {
                FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
                CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
                DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
                // With two who are with the player, the place is for the three of them (both are checked in
                // `trio_pair_for`). With one, or with the option off, everything below is as it always was.
                if two_way() {
                    match prompt_partner_ped().map(trio_pair_for) {
                        Some(Err(why)) => return crate::notices::status(why),
                        Some(Ok(Some((person, other)))) => {
                            crate::furniture::clear_pending_scene();
                            if !crate::furniture::fits_three(target.kind) {
                                return crate::notices::status(crate::NO_ROOM_FOR_THREE);
                            }
                            if open_trio_question(person, other) {
                                crate::furniture::arm_pending_scene(target);
                            }
                            return;
                        }
                        Some(Ok(None)) | None => {}
                    }
                }
                // Paying incall client + Apartment Couch/Chair -> open native 3-choice Incall Couch modal
                // (Private Lap Dance vs Full VIP Session vs Not Now)!
                let incall_couch = matches!(
                    target.kind,
                    crate::furniture_catalog::FurnitureKind::Couch
                        | crate::furniture_catalog::FurnitureKind::Chair
                ) && ACTIVE_PAYING_CLIENT.load(Ordering::Acquire)
                    && ACTIVE_MANDY_PED.load(Ordering::Acquire) != 0;
                if incall_couch {
                    if let Ok(mut st) = STATE.lock() {
                        if st.active_spec.is_paying_client {
                            let name = st.active_spec.display_name;
                            let rate = st.active_spec.rate_usd;
                            let paid_base = st.client_paid_base;
                            st.pending_incall_couch_target = Some(target);
                            drop(st);
                            crate::furniture::clear_pending_scene();
                            crate::native_ui::open_incall_couch_modal(ACTIVE_MANDY_PED.load(Ordering::Acquire), name, rate, paid_base, 250);
                            tracing::info!(
                                "intimacy/bootycall: player selected '{:?}' with paying client '{name}' -> opening Incall Couch modal (rate=${rate}, paid_base={paid_base})",
                                target.kind
                            );
                            return;
                        }
                    }
                }
                let Some(person) = prompt_partner_ped().and_then(|p| crate::adult::pin(p, "furniture dialog")) else {
                    return;
                };
                crate::furniture::arm_pending_scene(target);
                let (name, is_mandy, is_male) = resolve_prompt_partner(person.ped);
                crate::native_ui::open_companion_crib_choice_modal(person, name, is_mandy, is_male);
                tracing::info!(
                    "intimacy/bootycall: player selected 'Use {} with {name}' (anchor_type='{}', key={:#018x}, anchor=({:.2},{:.2},{:.2}), yaw={:.2}) -> asking",
                    target.kind.prompt_noun(),
                    target.kind.anchor_type(),
                    target.key64,
                    target.anchor_pos.x,
                    target.anchor_pos.y,
                    target.anchor_pos.z,
                    target.anchor_yaw,
                );
                return;
            }
        }
    }

    // 2b. Handle base native bottom-right crib prompts + outdoor/on-foot "Send Home" dismiss prompt
    if ui_free && (CRIB_PROMPTS_VISIBLE.load(Ordering::Acquire) || DISMISS_PROMPT_VISIBLE.load(Ordering::Acquire)) {
        if primary_pressed && current_actions_allowed() && CRIB_PROMPTS_VISIBLE.load(Ordering::Acquire) {
            CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
            DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
            if let Some(ped) = prompt_partner_ped() {
                spend_time_with(ped);
            }
        } else if secondary_pressed && DISMISS_PROMPT_VISIBLE.load(Ordering::Acquire) {
            // H1: "Send <Name> Home" sends home the one it names. Nobody else, even if she is not the first.
            match two_way().then(prompt_person) {
                Some(Some(ped)) => send_home_of(ped),
                Some(None) => tracing::info!("intimacy/bootycall: 'Send Home' pressed, but who it named is gone: nothing done"),
                None => send_companion_home(),
            }
        }
    } else if ui_free && dismiss_hotkey && two_way() {
        // H1: the custom key, with two, is about the nearest one of ours who is with the player or waiting for him.
        if let Some(ped) = nearest_to_send_home() {
            send_home_of(ped);
            tracing::info!("intimacy/bootycall: player pressed custom dismiss hotkey (ped={ped:#x})");
        }
    } else if ui_free && dismiss_hotkey && ACTIVE_MANDY_PED.load(Ordering::Acquire) != 0 {
        if let Ok(mut st) = STATE.lock() {
            if matches!(st.phase, Phase::Following { .. } | Phase::PickupWait { .. }) {
                CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
                DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
                FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
                st.pending_dismiss = true;
                HAS_SCRIPT_WORK.store(true, Ordering::Release);
                tracing::info!(
                    "intimacy/bootycall: player pressed custom dismiss hotkey -> 'Send {} Home'",
                    st.active_spec.display_name
                );
            }
        }
    }
}

// ============================================================================
// Script-Thread Pump (Runs Exclusively Inside `undress::hook_unlock` Under `RVA_NATIVES_LOCK`)
// ============================================================================

unsafe fn create_companion_pickup_blip_locked(pos: Vec3, display_name: &str) -> i32 {
    let blip_id = unsafe {
        create_native_blip_at_coords_locked(pos, BLIP_STYLE_OBJECTIVE, BLIP_SPRITE_PARTNER, display_name)
    };
    if blip_id != 0 {
        unsafe {
            add_native_blip_modifier_locked(blip_id, BLIP_MODIFIER_GPS_WAYPOINT);
            set_native_gps_blip_locked(blip_id);
            let _ = set_native_blip_route_locked(blip_id);
        }
    }
    blip_id
}

fn record_recruited_ped(history: &mut Vec<(usize, u32, u32)>, ped: usize, rel_before: u32) {
    let Some(handle) = entity_handle(ped) else { return };
    if history.iter().any(|&(p, h, _)| p == ped && h == handle) {
        return;
    }
    if history.len() >= 16 {
        history.remove(0);
    }
    history.push((ped, handle, rel_before));
}

fn lookup_recruited_orig_rel(history: &[(usize, u32, u32)], ped: usize, handle: u32) -> Option<u32> {
    history
        .iter()
        .rev()
        .find(|&&(p, h, _)| p == ped && (handle == 0 || h == handle))
        .map(|&(_, _, rel)| rel)
}

/// Configures `mandy` as a genuine the Xbox title player ally (`REL_PLAYER_ALLY` + companion config flag +
/// persistent `BlockNonTemporaryEvents`) and adds them to `player`'s native `PLAYER_GROUP`
/// (`CPedGroup` + `CPedGroupIntelligence` + `CTaskFollowLeaderInFormation`) so the Xbox title natively drives
/// on-foot navmesh following and vehicle boarding without ambient flee/panic/911-phone reactions.
/// Returns `(group, rel_before)`.
fn cached_player_group() -> Option<GroupId16> {
    let gid = GroupId16([
        CACHED_PLAYER_GROUP_LO.load(Ordering::Acquire),
        CACHED_PLAYER_GROUP_HI.load(Ordering::Acquire),
    ]);
    gid.is_valid().then_some(gid)
}

fn remember_player_group(gid: GroupId16) {
    if gid.is_valid() {
        CACHED_PLAYER_GROUP_LO.store(gid.0[0], Ordering::Release);
        CACHED_PLAYER_GROUP_HI.store(gid.0[1], Ordering::Release);
    }
}

/// Resolves the player's `CPedGroup` handle via `GET_PED_GROUP_INDEX`, falling back to the last
/// valid handle seen this session when the native returns null after a companion dismissal.
/// Returns `(group, used_cache)`.
pub(crate) unsafe fn resolve_player_group_locked(player: usize) -> (Option<GroupId16>, bool) {
    if let Some(gid) = unsafe { get_ped_group_index_locked(player) } {
        remember_player_group(gid);
        return (Some(gid), false);
    }
    (cached_player_group(), true)
}

/// Fork: puts the companion back to following after something moved or stopped her. A street companion
/// with direct tasks stays out of the player group and gets a fresh order on the next pump.
unsafe fn regroup_locked(
    st: &mut BootycallState,
    player: usize,
    ped: usize,
    context: &str,
) -> (Option<GroupId16>, u32) {
    let Some(street) = st.street.as_mut() else {
        return unsafe { join_player_group_locked(player, ped, context) };
    };
    *street = crate::street_follow::Follow::new();
    let (rel_before, rel_after, block_ok) = unsafe { configure_companion_ped_locked(ped, true) };
    tracing::info!(
        "intimacy/bootycall: {context}: direct follow for ped={ped:#x} rel=0x{rel_before:08X}->0x{rel_after:08X} block_ev={block_ok}"
    );
    (None, rel_before)
}

unsafe fn join_player_group_locked(player: usize, mandy: usize, context: &str) -> (Option<GroupId16>, u32) {
    let (rel_before, rel_after, block_ok) = unsafe { configure_companion_ped_locked(mandy, true) };
    let (group_opt, used_cache) = unsafe { resolve_player_group_locked(player) };
    let Some(group) = group_opt else {
        tracing::warn!(
            "intimacy/bootycall: {context}: GET_PED_GROUP_INDEX(player={player:#x}) returned null and no cached player group is available (rel=0x{rel_before:08X}->0x{rel_after:08X} block_ev={block_ok})"
        );
        return (None, rel_before);
    };
    if used_cache {
        tracing::info!(
            "intimacy/bootycall: {context}: GET_PED_GROUP_INDEX(player={player:#x}) returned null -> using cached player group gid=({:#018x},{:#018x})",
            group.0[0],
            group.0[1],
        );
    }
    unsafe {
        let _ = set_group_separation_range_locked(&group, PLAYER_GROUP_SEPARATION_M);
        let _ = set_group_formation_locked(&group, 0);
        let _ = set_ped_as_group_member_locked(mandy, &group);
        let _ = set_ped_never_leaves_group_locked(mandy, &group, true);
    }
    let in_group = unsafe { is_ped_in_group_of_locked(mandy, &group, false) };
    if in_group {
        tracing::info!(
            "intimacy/bootycall: {context}: companion joined native CPedGroup gid=({:#018x},{:#018x}) in_group=true rel=0x{rel_before:08X}->0x{rel_after:08X} block_ev={block_ok}",
            group.0[0],
            group.0[1],
        );
    } else {
        tracing::warn!(
            "intimacy/bootycall: {context}: SET_PED_AS_GROUP_MEMBER called on gid=({:#018x},{:#018x}) but IS_PED_IN_GROUP_OF returned false! (rel=0x{rel_before:08X}->0x{rel_after:08X} block_ev={block_ok})",
            group.0[0],
            group.0[1],
        );
    }
    (Some(group), rel_before)
}

/// Removes `ped` from `player`'s native `CPedGroup`, clears `NeverLeavesGroup`, optionally
/// reverses companion flags/relationship/event-blocking, and flushes stale follow tasks via the
/// real `TASK::CLEAR_PED_TASKS_IMMEDIATELY` (`0x01C9_7670`) + `TASK::CLEAR_PED_TASKS` (`0x044F_75D0`).
unsafe fn release_ped_from_player_group_locked(
    ped: usize,
    group: Option<GroupId16>,
    unconfigure_orig_rel: Option<Option<u32>>,
    clear_tasks: bool,
    context: &str,
) -> bool {
    if !is_ped_live(ped) || local_player_ped() == Some(ped) {
        return false;
    }
    let eff_group = group.or_else(|| local_player_ped().and_then(|p| unsafe { resolve_player_group_locked(p).0 }));
    unsafe {
        if let Some(g) = eff_group {
            let _ = set_ped_never_leaves_group_locked(ped, &g, false);
        }
        let _ = remove_ped_from_group_locked(ped);
        if let Some(orig_rel) = unconfigure_orig_rel {
            unconfigure_companion_ped_locked(ped, orig_rel);
        }
        if clear_tasks {
            let _ = clear_ped_tasks_primary_locked(ped, true, true, true, true);
        }
    }
    let still_in = eff_group.is_some_and(|g| unsafe { is_ped_in_group_of_locked(ped, &g, false) });
    tracing::info!(
        "intimacy/bootycall: {context}: released ped={ped:#x} from CPedGroup (still_in={still_in}, unconfig={}, clear_tasks={clear_tasks})",
        unconfigure_orig_rel.is_some(),
    );
    !still_in
}

/// Removes `mandy` cleanly from `player`'s native `CPedGroup` so she stops following before scenes,
/// dismissal, or cleanup.
unsafe fn leave_player_group_locked(
    ped: usize,
    handle: u32,
    model_key: u64,
    group: Option<GroupId16>,
    unconfigure_orig_rel: Option<Option<u32>>,
    clear_tasks: bool,
    context: &str,
) {
    if !is_tracked_companion(ped, handle, model_key) {
        return;
    }
    unsafe {
        let _ = release_ped_from_player_group_locked(ped, group, unconfigure_orig_rel, clear_tasks, context);
    }
}

/// Fork: this person is no longer protected, nor has a profile of ours if she was still with the player.
fn let_go_of(st: &BootycallState) {
    if let Some((ped, _)) = st.phase.tracked_mandy() {
        crate::undress::unprotect_companion(ped);
        if !matches!(st.phase, Phase::Dismissing { .. }) {
            crate::undress::clear_ped_nude_profile(ped);
        }
    }
}

/// Fork: only the person in the fields of the state is over. The scene, the queue and the other one go on, and the prompts
/// and the route too if there is another. Without `wide` there is nobody else: `cleanup_all_locked`.
unsafe fn cleanup_one_locked(st: &mut BootycallState, destroy_ped: bool, reason: &str) {
    if !st.wide {
        unsafe { cleanup_all_locked(st, destroy_ped, reason) };
        return;
    }
    #[cfg(test)]
    SIM_CLEANUPS.fetch_add(1, Ordering::Relaxed);
    let_go_of(st);
    let alone = st.second.as_ref().is_none_or(|c| matches!(c.phase, Phase::Idle));
    if alone {
        crate::furniture::clear_pending_scene();
        st.pending_incall_couch_target = None;
        unsafe {
            clear_route_locked();
            set_native_gps_blip_locked(0);
        }
    }
    st.hide_owed = true;
    let name = st.active_spec.display_name;
    unsafe { clear_person_locked(st, destroy_ped) };
    if alone && st.inbox.is_empty() {
        // Nobody else: the line is the one of always.
        tracing::info!("intimacy/bootycall: cleaned up and returned to Idle ({reason})");
    } else {
        tracing::info!("intimacy/bootycall: '{name}' is no longer with the player ({reason})");
    }
}

/// Everybody, and all that goes with it.
unsafe fn cleanup_all_locked(st: &mut BootycallState, destroy_ped: bool, reason: &str) {
    #[cfg(test)]
    SIM_CLEANUPS.fetch_add(1, Ordering::Relaxed);
    if st.wide {
        st.each(|st| let_go_of(st));
        let (_, met) = st.take_invited();
        met.iter().for_each(|&ped| turned_away(ped));
    } else {
        crate::undress::set_protected_companion_ped(0);
    }
    let prev_ped = ACTIVE_MANDY_PED.swap(0, Ordering::AcqRel);
    if prev_ped != 0 && !st.wide {
        crate::undress::clear_ped_nude_profile(prev_ped);
    }
    crate::prompt::hide_all();
    CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
    DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
    FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
    crate::furniture::clear_active_target();
    crate::furniture::clear_pending_scene();
    IN_BOOTYCALL_SCENE.store(false, Ordering::Release);
    ACTIVE_MANDY_HANDLE.store(0, Ordering::Release);
    ACTIVE_PAYING_CLIENT.store(false, Ordering::Release);

    unsafe {
        clear_route_locked();
        set_native_gps_blip_locked(0);
    }
    st.each(|st| unsafe { clear_person_locked(st, destroy_ped) });
    st.pending_abort = false;
    st.pending_incall_couch_target = None;
    st.hide_owed = st.wide;
    HAS_SCRIPT_WORK.store(
        st.pending_cash_verify.iter().any(|v| v.is_some())
            || !st.pending_client_credits.is_empty()
            || st.pending_client_cash_verify.is_some(),
        Ordering::Release,
    );
    tracing::info!("intimacy/bootycall: cleaned up and returned to Idle ({reason})");
}

/// Fork: what was in `cleanup_all_locked` about the person: her icons, the group, her tasks, and her fields.
unsafe fn clear_person_locked(st: &mut BootycallState, destroy_ped: bool) {
    let model_key = st.active_spec.model_key;
    let effective_destroy = destroy_ped && !st.adopted_world_ped;
    match st.phase {
        Phase::PickupWait { mandy, mandy_handle, blip_id, .. } => {
            if blip_id != 0 {
                unsafe { remove_native_blip_locked(blip_id) };
            }
            if is_tracked_companion(mandy, mandy_handle, model_key) {
                let orig_rel = lookup_recruited_orig_rel(&st.recruited_history, mandy, mandy_handle);
                unsafe {
                    unconfigure_companion_ped_locked(mandy, orig_rel);
                    if effective_destroy {
                        let _ = clear_ped_tasks_primary_locked(mandy, true, true, true, true);
                        queue_destroy_entity_locked(mandy);
                    }
                }
            }
        }
        Phase::Following { mandy, mandy_handle, blip_id, crib_blip_id, group, .. }
        | Phase::InScene { mandy, mandy_handle, blip_id, crib_blip_id, group } => {
            if blip_id != 0 {
                unsafe { remove_native_blip_locked(blip_id) };
            }
            if crib_blip_id != 0 {
                unsafe { remove_native_blip_locked(crib_blip_id) };
            }
            let orig_rel = lookup_recruited_orig_rel(&st.recruited_history, mandy, mandy_handle);
            unsafe {
                leave_player_group_locked(
                    mandy,
                    mandy_handle,
                    model_key,
                    group,
                    Some(orig_rel),
                    true,
                    "cleanup",
                )
            };
            if is_tracked_companion(mandy, mandy_handle, model_key) {
                unsafe {
                    if effective_destroy {
                        queue_destroy_entity_locked(mandy);
                    } else if st.adopted_world_ped {
                        if let Some(veh) = ped_current_vehicle(mandy) {
                            let _ = task_leave_vehicle_locked(mandy, veh, 0);
                        } else {
                            let _ = task_wander_standard_locked(mandy, DEFAULT_NAVMESH_FINAL_HEADING, 0);
                        }
                    }
                }
            }
        }
        Phase::Dismissing { mandy, mandy_handle, wandering, .. } => {
            if is_tracked_companion(mandy, mandy_handle, model_key) {
                // Fork: already on her way, she keeps the walk she has.
                let walks_on = st.street.is_some() && wandering;
                let orig_rel = lookup_recruited_orig_rel(&st.recruited_history, mandy, mandy_handle);
                unsafe {
                    leave_player_group_locked(
                        mandy,
                        mandy_handle,
                        model_key,
                        None,
                        Some(orig_rel),
                        !walks_on,
                        "cleanup_dismissing",
                    );
                    if effective_destroy {
                        queue_destroy_entity_locked(mandy);
                    } else if st.adopted_world_ped {
                        if let Some(veh) = ped_current_vehicle(mandy) {
                            let _ = task_leave_vehicle_locked(mandy, veh, 0);
                        } else if !walks_on {
                            let _ = task_wander_standard_locked(mandy, DEFAULT_NAVMESH_FINAL_HEADING, 0);
                        }
                    }
                }
            }
        }
        Phase::ApproachingPickup { blip_id, .. } | Phase::StreamingModel { blip_id, .. } => {
            if blip_id != 0 {
                unsafe { remove_native_blip_locked(blip_id) };
            }
        }
        Phase::Idle => {}
    }
    unsafe { forget_person_locked(st) };
}

/// Fork: her fields as when there is nobody. Nothing is done to her or to her icons.
unsafe fn forget_person_locked(st: &mut BootycallState) {
    if let Some(ref mut req) = st.model_req {
        unsafe { req.release_locked() };
    }
    st.model_req = None;
    st.apt_exit_door = None;
    st.interior_spawn_guard = None;
    st.floor_mismatch_since_ms = 0;
    st.flee_sample_ms = 0;
    st.flee_sample_dist = 0.0;
    st.last_flee_recover_ms = 0;
    st.phase = Phase::Idle;
    st.pending_start = false;
    st.pending_spec = None;
    st.pending_adopt = None;
    st.adopted_world_ped = false;
    st.street = None;
    st.pending_dismiss = false;
    st.pending_enter_scene = false;
    st.pending_exit_scene = false;
    st.paid = false;
    st.client_paid_base = false;
    st.client_paid_upsell = false;
    st.client_upsell_scene_pending = false;
    st.pending_rejoin_after_apt_activity = false;
    st.participa = false;
    st.around = None;
}

/// Resets mod-side companion state cleanly during save-load / world teardown without invoking
/// native blip, task, or ped-destroy calls on a half-torn-down world (while still unlinking any
/// active `CModelRequest` from `CStreaming` before dropping the pinned `Box`).
unsafe fn reset_state_for_world_teardown_locked(st: &mut BootycallState, reason: &str) {
    if st.wide {
        st.each(|st| let_go_of(st));
        let (_, met) = st.take_invited();
        met.iter().for_each(|&ped| turned_away(ped));
    }
    crate::undress::set_protected_companion_ped(0);
    let prev_ped = ACTIVE_MANDY_PED.swap(0, Ordering::AcqRel);
    if prev_ped != 0 && !st.wide {
        crate::undress::clear_ped_nude_profile(prev_ped);
    }
    crate::prompt::hide_all();
    CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
    DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
    FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
    crate::furniture::clear_active_target();
    crate::furniture::clear_pending_scene();
    IN_BOOTYCALL_SCENE.store(false, Ordering::Release);
    ACTIVE_MANDY_HANDLE.store(0, Ordering::Release);
    ACTIVE_PAYING_CLIENT.store(false, Ordering::Release);
    st.each(|st| unsafe { forget_person_locked(st) });
    st.pending_abort = false;
    st.hide_owed = false;
    st.pending_client_credits.clear();
    st.pending_client_cash_verify = None;
    st.pending_incall_couch_target = None;
    st.pending_cash_verify = [None, None];
    st.recruited_history.clear();
    DISMISS_ALL_PENDING.store(false, Ordering::Release);
    HAS_SCRIPT_WORK.store(false, Ordering::Release);
    tracing::info!("intimacy/bootycall: world teardown reset -> Idle ({reason})");
}

/// Fork: with `intimacy.enable_trio` on, a line in the log each time something changes about whether the other
/// protagonist, and whoever VISF has following, is with the player: group, relationship, tasks. It only reads.
/// The one from VISF is there to compare with: she is in the player's group unless she walks by direct tasks.
mod group_log {
    use super::*;
    use std::sync::MutexGuard;

    const EVERY_MS: u64 = 500;
    /// How far away the person is, in steps: each one gives a line. Going back out of a step takes `EDGE_M` more.
    const STEPS_M: [f32; 3] = [LIVE_PARTNER_PROMPT_DIST_M, 15.0, 30.0];
    const STEPS: [&str; 4] = ["0-5m", "5-15m", "15-30m", "over_30m"];
    const EDGE_M: f32 = 2.0;
    /// The tasks are looked at up to this distance and this often. Only the two numbers the mod already asks the game's
    /// function for (driving somewhere and walking): what it does with any other one is not known.
    const TASKS_M: f32 = 30.0;
    const TASK_IDS: [u32; 2] = [crate::rva::TASK_ID_VEHICLE_DRIVE_TO_COORD, TASK_ID_CONTROL_MOVEMENT];
    const TASKS_EVERY_MS: u64 = 5_000;

    const SLOTS: [&str; 2] = ["partner", "visf"];
    pub(super) static WAS_ON: AtomicBool = AtomicBool::new(false);
    pub(super) static NEXT_MS: AtomicU64 = AtomicU64::new(0);
    /// A scan was made and the script thread has not looked yet.
    static DUE: AtomicBool = AtomicBool::new(false);
    static OTHER: AtomicUsize = AtomicUsize::new(0);
    static OTHER_HANDLE: AtomicU32 = AtomicU32::new(0);
    static SAID: Mutex<[Option<Seen>; 2]> = Mutex::new([None, None]);
    pub(super) static TASKS: Mutex<[Option<Tasks>; 2]> = Mutex::new([None, None]);

    pub(super) struct Tasks {
        ped: usize,
        at: u64,
        ids: Vec<u32>,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Member {
        Yes,
        No,
        /// The game gives no group for the player, so nobody can be in it. It says nothing about following.
        NoPlayerGroup,
    }
    /// How VISF makes the person follow, if it does.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Visf {
        No,
        Group,
        Tasks,
    }
    /// What gives a new line when it changes.
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Facts {
        who: &'static str,
        playing: &'static str,
        ped: usize,
        member: Member,
        /// The same group for both, whoever leads it.
        shared: bool,
        /// What the game gives as the group of the player and of the person.
        groups: [Option<GroupId16>; 2],
        step: usize,
        same_car: bool,
        rel: Option<u32>,
        safehouse: bool,
        mission: Option<bool>,
        visf: Visf,
    }
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Seen {
        Away(&'static str),
        Here(Facts),
    }

    fn on() -> bool {
        crate::ENABLE_TRIO.load(Ordering::Relaxed)
    }

    /// Whether this frame has to look for the other protagonist.
    pub fn scan_due(now: u64) -> bool {
        if !on() {
            if WAS_ON.load(Ordering::Relaxed) {
                WAS_ON.store(false, Ordering::Relaxed);
                DUE.store(false, Ordering::Release);
                if let Ok(mut state) = JOINED.lock() { *state = Joined::default(); }
            }
            return false;
        }
        if !WAS_ON.swap(true, Ordering::Relaxed) {
            // Switched on: everything is told from the beginning.
            *said() = [None, None];
            *TASKS.lock().unwrap_or_else(|e| e.into_inner()) = [None, None];
        } else if now < NEXT_MS.load(Ordering::Relaxed) {
            return false;
        }
        NEXT_MS.store(now + EVERY_MS, Ordering::Relaxed);
        true
    }
    /// The nearest one that is the other protagonist and alive, or 0. The rest is asked in the script thread.
    pub fn scanned(ped: usize) {
        OTHER.store(ped, Ordering::Relaxed);
        OTHER_HANDLE.store(if ped == 0 { 0 } else { entity_handle(ped).unwrap_or(0) }, Ordering::Relaxed);
        DUE.store(true, Ordering::Release);
    }
    #[inline]
    pub fn is_due() -> bool {
        on() && DUE.load(Ordering::Acquire)
    }

    /// Script thread, under `RVA_NATIVES_LOCK`. Whether it looked.
    pub unsafe fn look_locked(now: u64) -> bool {
        if !is_due() || !DUE.swap(false, Ordering::AcqRel) {
            return false;
        }
        let (Some(player), Some(playing)) = (local_player_ped().filter(|&p| is_ped_live(p)), active_protagonist()) else {
            return true;
        };
        let Some(ppos) = entity_world_pos(player) else { return true };
        let (playing, other) = match playing {
            ActiveProtagonist::Jason => ("Jason", "Lucia"),
            ActiveProtagonist::Lucia => ("Lucia", "Jason"),
        };
        // Who VISF has following. The state is given back before anything else is asked.
        let ours = {
            let Ok(st) = STATE.try_lock() else { return true };
            let by = if st.street.is_some() { Visf::Tasks } else { Visf::Group };
            matches!(st.phase, Phase::Following { .. }).then_some((st.active_spec.display_name, by))
        };
        let ours = ours.and_then(|(name, by)| active_companion_ped().map(|p| (p, name, by)));
        // Not `resolve_player_group_locked`: that keeps the group, and may give the one of the other character.
        let group = unsafe { get_ped_group_index_locked(player) };
        let (safehouse, mission) = (is_in_any_safehouse_live(ppos), crate::rva::mission_flag());
        let pveh = ped_current_vehicle(player);

        let look = |slot: usize, ped: usize, who: &'static str, visf: Visf| {
            let Some(pos) = entity_world_pos(ped) else { return };
            let same_car = pveh.is_some() && pveh == ped_current_vehicle(ped);
            let dist = ppos.dist(pos);
            let was = match said()[slot] {
                Some(Seen::Here(f)) if f.ped == ped => Some(f.step),
                _ => None,
            };
            let own = unsafe { get_ped_group_index_locked(ped) };
            let facts = Facts {
                who,
                playing,
                ped,
                member: match group {
                    None => Member::NoPlayerGroup,
                    Some(g) if unsafe { is_ped_in_group_of_locked(ped, &g, false) } => Member::Yes,
                    Some(_) => Member::No,
                },
                shared: (own.is_some() && own == group)
                    || group.is_some_and(|g| unsafe { is_ped_in_group_of_locked(ped, &g, true) })
                    || own.is_some_and(|g| unsafe { is_ped_in_group_of_locked(player, &g, true) }),
                groups: [group, own],
                step: if same_car { 0 } else { step(dist, was) },
                same_car,
                rel: crate::rva::ped_relationship_group_hash(ped),
                safehouse,
                mission,
                visf,
            };
            if slot == 0 {
                // Only the game's membership signal counts. Shared group IDs or
                // proximity alone do not establish that the other protagonist joined.
                let person = crate::adult::pin(ped, "joined protagonist");
                let reading = crate::roles::PartnerReading {
                    id: PedId { ped, handle: OTHER_HANDLE.load(Ordering::Relaxed) },
                    together: group.map(|_| facts.member == Member::Yes),
                    mission,
                    alive: !is_ped_dead_or_dying(ped),
                    adult_ok: person.is_some(),
                    dist_m: dist,
                    in_scene: crate::is_scene_active(),
                };
                if let Ok(mut state) = JOINED.lock() {
                    if state.player != player || now.saturating_sub(state.sampled) > crate::roles::PARTNER_UNREAD_MS {
                        state.watch.forget();
                    }
                    state.player = player;
                    state.sampled = now;
                    state.partner = state.watch.look(now, reading)
                        .and_then(|id| person.filter(|p| p.handle == id.handle));
                    // In the group and not counting yet is neither of the two.
                    state.outside = person.filter(|_| state.partner.is_none() && facts.member != Member::Yes);
                }
            }
            say(slot, Seen::Here(facts), || line(slot, &facts, dist));
            if dist <= TASKS_M {
                look_at_tasks(slot, ped, who, now);
            }
        };

        let ped = OTHER.load(Ordering::Relaxed);
        if ped != 0 && is_ped_live(ped) && entity_handle(ped) == Some(OTHER_HANDLE.load(Ordering::Relaxed)) {
            look(0, ped, other, ours.filter(|o| o.0 == ped).map_or(Visf::No, |o| o.2));
        } else {
            if let Ok(mut state) = JOINED.lock() { *state = Joined::default(); }
            say(0, Seen::Away(other), || {
                format!("intimacy/group-log: [partner] {other} is not here or is dead (playing {playing}), mission={}", tri(mission))
            });
        }
        match ours {
            Some((ped, name, by)) => look(1, ped, name, by),
            None => say(1, Seen::Away(""), || "intimacy/group-log: [visf] nobody from VISF is following".to_owned()),
        }
        true
    }

    fn said() -> MutexGuard<'static, [Option<Seen>; 2]> {
        SAID.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn say(slot: usize, seen: Seen, text: impl FnOnce() -> String) {
        if said()[slot].replace(seen) == Some(seen) {
            return;
        }
        write(text());
    }
    #[cfg(test)]
    pub static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());
    fn write(text: String) {
        tracing::info!("{text}");
        #[cfg(test)]
        LINES.lock().unwrap().push(text);
    }
    /// Which of `TASK_IDS` are active on `ped`: a line when they are others than the last time.
    fn look_at_tasks(slot: usize, ped: usize, who: &str, now: u64) {
        let mut all = TASKS.lock().unwrap_or_else(|e| e.into_inner());
        let was = all[slot].take_if(|t| t.ped != ped || now.saturating_sub(t.at) >= TASKS_EVERY_MS);
        if all[slot].is_some() {
            return;
        }
        let was = was.filter(|t| t.ped == ped).map(|t| t.ids);
        let began = std::time::Instant::now();
        let ids: Vec<u32> = TASK_IDS.into_iter().filter(|&id| is_ped_task_active(ped, id)).collect();
        let took = began.elapsed().as_secs_f32() * 1_000.0;
        if was.as_ref() != Some(&ids) {
            let was = was.unwrap_or_default();
            let but = |a: &[u32], b: &[u32]| -> Vec<u32> { a.iter().filter(|id| !b.contains(id)).copied().collect() };
            write(format!(
                "intimacy/group-log: [{}] {who} tasks={ids:x?} new={:x?} gone={:x?} took={took:.2}ms",
                SLOTS[slot],
                but(&ids, &was),
                but(&was, &ids)
            ));
        }
        all[slot] = Some(Tasks { ped, at: now, ids });
    }
    fn step(dist: f32, was: Option<usize>) -> usize {
        let now = STEPS_M.iter().filter(|&&m| dist > m).count();
        was.filter(|&w| w < now && dist <= STEPS_M[w] + EDGE_M).unwrap_or(now)
    }
    fn yes(b: bool) -> &'static str {
        if b { "yes" } else { "no" }
    }
    fn tri(b: Option<bool>) -> &'static str {
        b.map_or("unreadable", yes)
    }
    fn line(slot: usize, f: &Facts, dist: f32) -> String {
        let id = |g: Option<GroupId16>| g.map_or("none".to_owned(), |g| format!("{:x}:{:x}", g.0[0], g.0[1]));
        format!(
            "intimacy/group-log: [{}] {} in_group={} shared_group={} rel={} dist={dist:.1}m zone={} mission={} | same_car={} safehouse={} by_visf={} playing={} player_group={} own_group={}",
            SLOTS[slot],
            f.who,
            match f.member {
                Member::Yes => "yes",
                Member::No => "no",
                Member::NoPlayerGroup => "PLAYER_HAS_NO_GROUP",
            },
            yes(f.shared),
            match f.rel {
                Some(crate::rva::REL_PLAYER_ALLY_HASH) => "player_ally".to_owned(),
                Some(h) => format!("{h:#010x}"),
                None => "unreadable".to_owned(),
            },
            STEPS[f.step],
            tri(f.mission),
            yes(f.same_car),
            yes(f.safehouse),
            match f.visf {
                Visf::No => "no",
                Visf::Group => "group",
                Visf::Tasks => "tasks",
            },
            f.playing,
            id(f.groups[0]),
            id(f.groups[1]),
        )
    }
}

#[cfg(test)]
pub(crate) fn simulate_partner_scan(now: u64) {
    group_log::NEXT_MS.store(0, Ordering::Relaxed);
    tick_frame(false, false, false, false, false);
    unsafe { pump_script_thread_locked(now) };
}

/// F0-e (H9): the GPS route was cleared in this round (for one person). Only read with `wide`.
static ROUTE_CLEARED: AtomicBool = AtomicBool::new(false);

/// Every place of the pump that clears the route goes through here: the same two calls to the game as ever.
unsafe fn clear_route_locked() {
    ROUTE_CLEARED.store(true, Ordering::Release);
    unsafe { clear_native_blip_route_locked() };
}

/// F0-e (H9, design 3.7): with `wide`, after a round in which the route of one of them was cleared, the route goes
/// to what is still pending for anybody: first a pick-up, else the safehouse of whoever follows. Nothing pending:
/// it stays cleared. With one companion and the option off this never runs.
unsafe fn restore_route_locked(st: &mut BootycallState) {
    if !ROUTE_CLEARED.swap(false, Ordering::AcqRel) {
        return;
    }
    let (mut pickup, mut home) = (0, 0);
    st.each(|s| match s.phase {
        Phase::ApproachingPickup { blip_id, .. } | Phase::StreamingModel { blip_id, .. } | Phase::PickupWait { blip_id, .. }
            if pickup == 0 =>
        {
            pickup = blip_id
        }
        Phase::Following { crib_blip_id, .. } if home == 0 => home = crib_blip_id,
        _ => {}
    });
    let to = if pickup != 0 { pickup } else { home };
    if to != 0 {
        unsafe {
            set_native_gps_blip_locked(to);
            let _ = set_native_blip_route_locked(to);
        }
    }
}

/// Runs safely on the game's script thread right before `RVA_NATIVES_LOCK` is released.
/// Throttled to ~10 Hz (100 ms) unless an immediate command (`pending_*`) is queued.
pub unsafe fn pump_script_thread_locked(now_ms: u64) {
    // Fork: if it was only called for the log, the rest is left as when it is not called.
    if unsafe { group_log::look_locked(now_ms) } && !HAS_SCRIPT_WORK.load(Ordering::Acquire) && !DISMISS_ALL_PENDING.load(Ordering::Acquire) {
        return;
    }
    let Ok(mut st) = STATE.try_lock() else { return };
    unsafe { round_locked(&mut st, now_ms) };
    publish(&st);
    return;

    /// Fork: one round for everybody. However it ends, what is with the player is published after it.
    unsafe fn round_locked(st: &mut BootycallState, now_ms: u64) {
        st.wide = st.is_wide();
        if !st.wide {
            ROUTE_CLEARED.store(false, Ordering::Release);
        }
        let Some(prompts) = (unsafe { common_locked(st, now_ms) }) else { return };
        if prompts {
            // Without `wide` this is all there is, prompts included.
            unsafe { one_locked(st, now_ms) };
            if !st.wide {
                return;
            }
            // Whoever is second goes through the same, in the fields of the first.
            if st.second.as_ref().is_some_and(|c| !matches!(c.phase, Phase::Idle) || c.pending_start || c.pending_adopt.is_some()) {
                st.swap();
                unsafe { one_locked(st, now_ms) };
                st.swap();
            }
        } else if !st.wide {
            return;
        }
        sort_places(st);
        unsafe { restore_route_locked(st) };
        publish(st);
        let partner = prompts && unsafe { prompts_locked(st, now_ms) };
        let work = partner
            || !st.is_free()
            || st.second.is_some()
            || !st.inbox.is_empty()
            || st.pending_cash_verify.iter().any(|v| v.is_some())
            || !st.pending_client_credits.is_empty()
            || st.pending_client_cash_verify.is_some();
        HAS_SCRIPT_WORK.store(work, Ordering::Release);
    }

    /// What is not about one of the two. `None`: it is not time yet. `Some(false)`: nobody is to be looked after now.
    unsafe fn common_locked(st: &mut BootycallState, now_ms: u64) -> Option<bool> {
    let immediate = st.has_orders()
        || st.pending_abort
        || !st.inbox.is_empty()
        || st.second.as_ref().is_some_and(|c| {
            c.pending_start || c.pending_adopt.is_some() || c.pending_dismiss || c.pending_enter_scene || c.pending_exit_scene || c.pending_rejoin_after_apt_activity
        })
        || !st.pending_client_credits.is_empty()
        || DISMISS_ALL_PENDING.load(Ordering::Acquire);
    if !immediate {
        let last = LAST_PUMP_MS.load(Ordering::Relaxed);
        if now_ms.saturating_sub(last) < 100 {
            return None;
        }
    }
    LAST_PUMP_MS.store(now_ms, Ordering::Relaxed);

    // 0. Handle explicit abort or mod-disabled shutdown first.
    if st.pending_abort || !crate::is_enabled() || !crate::phone::is_bootycall_enabled() {
        st.pending_cash_verify = [None, None];
        // Fork: or it would come again and again, and be done when the mod is on again.
        let asked = DISMISS_ALL_PENDING.swap(false, Ordering::AcqRel);
        let off = !crate::is_enabled() || !crate::phone::is_bootycall_enabled();
        let going_on = asked
            || !matches!(st.phase, Phase::Idle)
            || st.pending_abort
            || st.has_orders()
            || st.second.is_some()
            || !st.inbox.is_empty();
        if off && st.cleaned_off && !going_on {
            // Fork: only money of Lucia's is left, which waits until the mod is on again. It is not cleaned up in every frame.
            HAS_SCRIPT_WORK.store(!st.pending_client_credits.is_empty() || st.pending_client_cash_verify.is_some(), Ordering::Release);
            return Some(false);
        }
        unsafe { cleanup_all_locked(st, true, "mod disabled or aborted") };
        st.cleaned_off = off;
        return Some(false);
    }
    st.cleaned_off = false;

    // 0b. Complete any pending post-dismissal cash verification & HUD refresh (~400 ms after CInventory op).
    for slot in 0..st.pending_cash_verify.len() {
        let Some(pv) = st.pending_cash_verify[slot] else { continue };
        if now_ms >= pv.verify_at_ms {
            st.pending_cash_verify[slot] = None;
            if local_player_ped().is_some_and(is_ped_live) {
                unsafe { crate::rva::refresh_native_hud_cash_locked() };
                if let Some(after) = unsafe { crate::rva::snapshot_player_cash_locked() } {
                    let d_wallet = after.sp_96f2 - pv.before.sp_96f2;
                    let d_total = after.total - pv.before.total;
                    tracing::info!(
                        "intimacy[cash]: verified post-dismissal payment for '{}' (deduct=${}, op_id=0x{:08X}): Wallet {} -> {} (delta={:+}), total {} -> {} (delta={:+})",
                        pv.companion_name,
                        pv.deducted_usd,
                        pv.op_id,
                        pv.before.sp_96f2,
                        after.sp_96f2,
                        d_wallet,
                        pv.before.total,
                        after.total,
                        d_total,
                    );
                }
            }
        }
    }

    // 0b2. Drain queued real persisted Green Wallet credits from Lucia's paying incall clients.
    if let Some(credit) = st.pending_client_credits.pop() {
        // Fork: with the tone and the notice; asked for again if the game could not be asked.
        let line = Box::new(move |cash| credit_line(&credit, cash));
        let earned = crate::cash::Earned { usd: credit.amount_usd, who: credit.who, from: credit.client_name, tip: credit.is_tip, line };
        if let Some(r) = crate::cash::earn(earned, now_ms) {
            st.pending_client_cash_verify = Some(PendingClientCashVerify {
                client_name: credit.client_name,
                added_usd: credit.amount_usd,
                op_id: r.op_id,
                before: r.before,
                verify_at_ms: now_ms.saturating_add(450),
            });
            tracing::info!(
                "intimacy[incall-cash]: credited +${} from '{}' (title='{}', is_tip={}, op_id=0x{:08X})",
                credit.amount_usd,
                credit.client_name,
                credit.toast_title,
                credit.is_tip,
                r.op_id
            );
        }
    }

    if let Some(pv) = st.pending_client_cash_verify {
        if now_ms >= pv.verify_at_ms {
            st.pending_client_cash_verify = None;
            if local_player_ped().is_some_and(is_ped_live) {
                unsafe { crate::rva::refresh_native_hud_cash_locked() };
                if let Some(after) = unsafe { crate::rva::snapshot_player_cash_locked() } {
                    let d_wallet = after.sp_96f2 - pv.before.sp_96f2;
                    tracing::info!(
                        "intimacy[incall-cash]: verified +${} from '{}' (op_id=0x{:08X}): Wallet {} -> {} (delta={:+})",
                        pv.added_usd,
                        pv.client_name,
                        pv.op_id,
                        pv.before.sp_96f2,
                        after.sp_96f2,
                        d_wallet
                    );
                }
            }
        }
    }

    // 0c. Handle "Dismiss All Followers" from Pause Menu -> Mod Settings -> Intimacy.
    // Works even from `Phase::Idle` and sweeps EVERY non-story follower in the player's `CPedGroup`
    // plus any previously recruited companion ped still alive in `CPedPool`.
    if DISMISS_ALL_PENDING.swap(false, Ordering::AcqRel) {
        st.each(|st| charge_before_dismiss_all_locked(st, now_ms));
        let mut dismissed_peds: Vec<usize> = Vec::new();
        for phase in [Some(st.phase), st.second.as_ref().map(|c| c.phase)].into_iter().flatten() {
            if let Some((tracked_ped, tracked_h)) = phase.tracked_mandy() {
                if tracked_ped != 0 && is_ped_live(tracked_ped) && entity_handle(tracked_ped) == Some(tracked_h) {
                    dismissed_peds.push(tracked_ped);
                }
            }
        }
        if !matches!(st.phase, Phase::Idle) || st.second.is_some() || !st.inbox.is_empty() {
            unsafe { cleanup_all_locked(st, true, "dismiss all followers") };
        }
        if let Some(player) = local_player_ped().filter(|&p| is_ped_live(p)) {
            let player_group = unsafe { resolve_player_group_locked(player).0 };
            let mut extra: Vec<(usize, Option<u32>)> = Vec::new();
            for_each_live_ped(player, |ped, _, _| {
                if is_ped_dead_or_dying(ped) || dismissed_peds.contains(&ped) {
                    return;
                }
                let h = entity_handle(ped).unwrap_or(0);
                let hist_rel = lookup_recruited_orig_rel(&st.recruited_history, ped, h);
                let in_group = player_group.is_some_and(|g| unsafe { is_ped_in_group_of_locked(ped, &g, false) });
                if !in_group && hist_rel.is_none() {
                    return;
                }
                // Never kick story protagonists (Jason/Lucia) out of story mission groups unless
                // VISF explicitly recruited them.
                if hist_rel.is_none() && (is_jason_ped(ped) || is_lucia_ped(ped)) {
                    return;
                }
                extra.push((ped, hist_rel));
            });
            for (ped, orig_rel) in extra {
                unsafe {
                    let _ = release_ped_from_player_group_locked(
                        ped,
                        player_group,
                        Some(orig_rel),
                        true,
                        "dismiss_all",
                    );
                    if let Some(veh) = ped_current_vehicle(ped) {
                        let _ = task_leave_vehicle_locked(ped, veh, 0);
                    } else {
                        let _ = task_wander_standard_locked(ped, DEFAULT_NAVMESH_FINAL_HEADING, 0);
                    }
                }
                dismissed_peds.push(ped);
            }
        }
        st.recruited_history.clear();
        let count = dismissed_peds.len();
        crate::notices::status(dismissed(count));
        tracing::info!("intimacy/bootycall: 'Dismiss All Followers' complete (dismissed={count})");
        HAS_SCRIPT_WORK.store(
            st.pending_cash_verify.iter().any(|v| v.is_some()) || !st.pending_client_credits.is_empty() || st.pending_client_cash_verify.is_some(),
            Ordering::Release,
        );
        return Some(false);
    }

    Some(true)
    }

    /// One of the two, whoever is in the fields of the state now. With `wide` it leaves the prompts, `ACTIVE_*` and
    /// `HAS_SCRIPT_WORK` alone: they are for after both.
    // It is inside of the pump, and not indented, for the text and the checks counted in it to stay as they were.
    #[rustfmt::skip]
    unsafe fn one_locked(mut st: &mut BootycallState, now_ms: u64) {
    // 1b. Handle adopting a live world female ped recruited via native Club / Street Flirting!
    if let Some((ped, display_name, is_club)) = st.pending_adopt.take() {
        if !matches!(st.phase, Phase::Idle) {
            unsafe { cleanup_one_locked(&mut st, true, "restarting for live flirt adoption") };
            HAS_SCRIPT_WORK.store(true, Ordering::Release);
        }
        let Some(player) = local_player_ped().filter(|&p| is_ped_live(p)) else {
            unsafe { reset_state_for_world_teardown_locked(&mut st, "no player on adopt") };
            crate::flirt::announce_yes(false);
            return;
        };
        let Some(protag) = active_protagonist() else {
            unsafe { reset_state_for_world_teardown_locked(&mut st, "unknown protagonist on adopt") };
            crate::flirt::announce_yes(false);
            return;
        };
        if is_on_mission() || is_ped_dead_or_dying(player) || !is_ped_live(ped)
            || is_ped_dead_or_dying(ped) || !crate::adult::ok(ped, "companion")
        {
            unsafe { cleanup_one_locked(&mut st, false, "ineligible state on adopt") };
            if st.wide {
                crate::undress::unprotect_companion(ped);
            }
            crate::flirt::announce_yes(false);
            return;
        }
        let (Some(mandy_handle), Some(model_key), Some(mpos), Some(ppos)) = (
            entity_handle(ped),
            ped_model_key64(ped),
            entity_world_pos(ped),
            entity_world_pos(player),
        ) else {
            unsafe { cleanup_one_locked(&mut st, false, "missing handle/model/pos on adopt") };
            if st.wide {
                crate::undress::unprotect_companion(ped);
            }
            crate::flirt::announce_yes(false);
            return;
        };

        let profile = crate::undress::detect_female_profile_for_ped(ped);
        crate::undress::register_ped_nude_profile(ped, profile);
        protect_as(st.wide, ped);
        let (display_name, portrait_tex_id) = crate::strangers::remember(ped, model_key, mpos, is_club).unwrap_or((display_name, 0));

        let spec = CompanionSpec {
            display_name,
            model_key,
            outfit_id: None,
            prompt_name_hash: 0,
            pickup_pos: mpos,
            pickup_area_name: if is_club { "the club" } else { "Vice City" },
            portrait_tex_id,
            requires_pipework: false,
            is_mandy_bootycall: false,
            rate_usd: 0,
            is_paying_client: false,
            client_request_kind: None,
            nude_profile: profile,
            male_nude_profile: None,
        };
        st.owner_protagonist = protag;
        st.active_spec = spec;
        st.adopted_world_ped = true;
        st.street = crate::street_follow::enabled().then(crate::street_follow::Follow::new);
        st.paid = true;
        st.apt_exit_door = None;
        st.floor_mismatch_since_ms = 0;
        st.flee_sample_ms = 0;
        st.flee_sample_dist = 0.0;
        st.last_flee_recover_ms = 0;
        if !st.wide {
            ACTIVE_MODEL_KEY.store(model_key, Ordering::Release);
            ACTIVE_MANDY_PED.store(ped, Ordering::Release);
            ACTIVE_MANDY_HANDLE.store(mandy_handle, Ordering::Release);
        }

        unsafe {
            crate::rva::clear_ped_tasks_real_locked(ped);
        }
        let (group, rel_before) = unsafe { regroup_locked(&mut st, player, ped, "flirt_adopt") };
        record_recruited_ped(&mut st.recruited_history, ped, rel_before);
        let blip_id = unsafe { create_native_blip_at_coords_locked(mpos, BLIP_STYLE_OBJECTIVE, BLIP_SPRITE_PARTNER, display_name) };
        let at_safe = is_in_any_safehouse_live(ppos);
        let crib_blip_id = if !at_safe {
            let (home_lbl, home_pos) = nearest_safehouse_for_gps(ppos, protag);
            let cid = unsafe { create_native_blip_at_coords_locked(home_pos, BLIP_STYLE_OBJECTIVE, 0, home_lbl) };
            if cid != 0 {
                unsafe {
                    add_native_blip_modifier_locked(cid, BLIP_MODIFIER_GPS_WAYPOINT);
                    set_native_gps_blip_locked(cid);
                    let _ = set_native_blip_route_locked(cid);
                }
            }
            cid
        } else {
            0
        };
        st.phase = Phase::Following {
            mandy: ped,
            mandy_handle,
            blip_id,
            crib_blip_id,
            group,
            last_blip_ms: now_ms,
            last_log_ms: now_ms,
        };
        tracing::info!(
            "intimacy/bootycall: ADOPTED live world woman '{display_name}' (ped={ped:#x}, handle={mandy_handle:#x}, model={model_key:#018x}, is_club={is_club}, genitals={:#x}, blip={blip_id}, crib_blip={crib_blip_id})",
            profile.genitals
        );
        crate::flirt::announce_yes(true);
    }

    // Fork: a mission began after the answer was sent. Whoever is with the player already stays.
    if st.pending_start && crate::mission::refuses(st.pending_spec.map_or("Mandy", |s| s.display_name)) {
        st.pending_start = false;
        st.pending_spec = None;
    }

    // 1. Handle a new bootycall / Fappages companion invite starting!
    if st.pending_start {
        st.pending_start = false;
        if !st.wide {
            st.adopted_world_ped = false;
            st.street = None;
        }
        let next_spec = st.pending_spec.take().unwrap_or_else(CompanionSpec::mandy);
        // Clean up any previous companion session first so we never leak blips or duplicate peds.
        if !matches!(st.phase, Phase::Idle) {
            unsafe { cleanup_one_locked(&mut st, true, "restarting for new invite") };
            HAS_SCRIPT_WORK.store(true, Ordering::Release);
        }
        // Fork: with `wide` only now, so that somebody from the street goes on with her life instead of being taken away.
        st.adopted_world_ped = false;
        st.street = None;
        st.active_spec = next_spec;
        st.paid = false;
        st.client_paid_base = false;
        st.client_paid_upsell = false;
        st.client_upsell_scene_pending = false;
        st.pending_incall_couch_target = None;
        st.pending_rejoin_after_apt_activity = false;
        if !st.wide {
            ACTIVE_MODEL_KEY.store(next_spec.model_key, Ordering::Release);
            ACTIVE_PAYING_CLIENT.store(next_spec.is_paying_client, Ordering::Release);
        }

        let Some(player) = local_player_ped() else {
            if st.wide {
                unsafe { reset_state_for_world_teardown_locked(&mut st, "no player ped on invite") };
            } else {
                unsafe { cleanup_all_locked(&mut st, false, "no player ped on invite") };
            }
            return;
        };
        let Some(protag) = active_protagonist() else {
            unsafe { reset_state_for_world_teardown_locked(&mut st, "unknown protagonist on invite") };
            return;
        };
        st.owner_protagonist = protag;
        if !is_ped_live(player)
            || (next_spec.requires_pipework && !is_pipework_completed())
            || is_on_mission()
            || is_ped_dead_or_dying(player)
        {
            if st.wide {
                unsafe { cleanup_one_locked(&mut st, false, "ineligible state on invite") };
            } else {
                unsafe { reset_state_for_world_teardown_locked(&mut st, "ineligible state on invite") };
            }
            return;
        }
        let Some(ppos) = entity_world_pos(player) else {
            unsafe { cleanup_one_locked(&mut st, false, "no player pos on invite") };
            return;
        };
        // Anti-clone adoption for protagonist partners (Lucia / Jason): if the real world protagonist
        // is already loaded in `CPedPool`, adopt them directly into `PLAYER_GROUP` instead of spawning a clone!
        let mut adopted_protag = false;
        if next_spec.model_key == LUCIA_MODEL_KEY || next_spec.model_key == JASON_MODEL_KEY {
            let mut existing_live: Option<(usize, u32, Vec3)> = None;
            let mut best_d = f32::MAX;
            for_each_live_ped(player, |ped, pos, _| {
                if !is_ped_dead_or_dying(ped)
                    && is_ped_model(ped, next_spec.model_key)
                    && crate::adult::ok(ped, "companion")
                {
                    if let Some(h) = entity_handle(ped) {
                        let d = ppos.dist(pos);
                        if d < best_d {
                            best_d = d;
                            existing_live = Some((ped, h, pos));
                        }
                    }
                }
            });
            if let Some((ped, mandy_handle, mpos)) = existing_live {
                adopted_protag = true;
                st.adopted_world_ped = true;
                st.paid = true;
                st.apt_exit_door = None;
                st.floor_mismatch_since_ms = 0;
                st.flee_sample_ms = 0;
                st.flee_sample_dist = 0.0;
                st.last_flee_recover_ms = 0;
                if let Some(mp) = next_spec.male_nude_profile {
                    crate::undress::register_ped_male_nude_profile(ped, mp);
                } else {
                    crate::undress::register_ped_nude_profile(ped, next_spec.nude_profile);
                }
                protect_as(st.wide, ped);
                if !st.wide {
                    ACTIVE_MANDY_PED.store(ped, Ordering::Release);
                    ACTIVE_MANDY_HANDLE.store(mandy_handle, Ordering::Release);
                }
                unsafe { crate::rva::clear_ped_tasks_real_locked(ped) };
                st.street = None;
                let (group, rel_before) = unsafe { join_player_group_locked(player, ped, "protag_whatup_adopt") };
                record_recruited_ped(&mut st.recruited_history, ped, rel_before);
                let blip_id = unsafe {
                    create_native_blip_at_coords_locked(
                        mpos,
                        BLIP_STYLE_OBJECTIVE,
                        BLIP_SPRITE_PARTNER,
                        next_spec.display_name,
                    )
                };
                let at_safe = is_in_any_safehouse_live(ppos);
                let crib_blip_id = if !at_safe {
                    let (home_lbl, home_pos) = nearest_safehouse_for_gps(ppos, protag);
                    let cid = unsafe { create_native_blip_at_coords_locked(home_pos, BLIP_STYLE_OBJECTIVE, 0, home_lbl) };
                    if cid != 0 {
                        unsafe {
                            add_native_blip_modifier_locked(cid, BLIP_MODIFIER_GPS_WAYPOINT);
                            set_native_gps_blip_locked(cid);
                            let _ = set_native_blip_route_locked(cid);
                        }
                    }
                    cid
                } else {
                    0
                };
                st.phase = Phase::Following {
                    mandy: ped,
                    mandy_handle,
                    blip_id,
                    crib_blip_id,
                    group,
                    last_blip_ms: now_ms,
                    last_log_ms: now_ms,
                };
                tracing::info!(
                    "intimacy/bootycall: anti-clone adopted live world protagonist '{}' (ped={ped:#x}, handle={mandy_handle:#x}, dist={best_d:.1}m)",
                    next_spec.display_name
                );
            }
        }
        if !adopted_protag {
            let mode = select_spawn_mode_live(ppos);
            st.apt_exit_door = None;
            st.floor_mismatch_since_ms = 0;
            st.flee_sample_ms = 0;
            st.flee_sample_dist = 0.0;
            st.last_flee_recover_ms = 0;
            if should_defer_pickup_spawn_for(mode, ppos, next_spec.pickup_pos)
                || (next_spec.is_paying_client && mode == SpawnMode::PickupAtMandyHouse)
            {
                let blip_id = unsafe {
                    create_companion_pickup_blip_locked(next_spec.pickup_pos, next_spec.display_name)
                };
                tell(&next_spec, Says::Agreed);
                st.phase = Phase::ApproachingPickup {
                    blip_id,
                    started_ms: now_ms,
                };
                tracing::info!(
                    "intimacy/bootycall: starting {mode:?} for '{}' — player is {:.1}m away (> {:.0}m), placing pickup blip_id={blip_id} and deferring spawn until nearby",
                    next_spec.display_name,
                    ppos.dist_2d(next_spec.pickup_pos),
                    PICKUP_SPAWN_RADIUS_M
                );
            } else {
                let spawn_pos = match mode {
                    SpawnMode::PickupAtMandyHouse => next_spec.pickup_pos,
                    SpawnMode::WalkUpAtJasonsCrib => {
                        let (pos, exit_door) = resolve_mode_b_spawn_live(ppos);
                        st.apt_exit_door = exit_door;
                        pos
                    }
                };
                st.model_req = Some(PinnedPedModelReq::new_boxed());
                st.phase = Phase::StreamingModel {
                    mode,
                    spawn_pos,
                    blip_id: 0,
                    started_ms: now_ms,
                    look_checked: false,
                    pipework_look: None,
                    look_wait_start_ms: 0,
                };
                tracing::info!(
                    "intimacy/bootycall: starting {mode:?} for '{}' — streaming model {:#018x} for spawn ({:.2}, {:.2}, {:.2})",
                    next_spec.display_name,
                    next_spec.model_key,
                    spawn_pos.x,
                    spawn_pos.y,
                    spawn_pos.z
                );
            }
        }
    }

    // 2. Global runtime abort guards while active (except Idle).
    if matches!(st.phase, Phase::Idle) {
        if st.wide {
            return;
        }
        let keep_work = unsafe { offer_partner_locked(now_ms) }
            || st.pending_cash_verify.iter().any(|v| v.is_some())
            || !st.pending_client_credits.is_empty()
            || st.pending_client_cash_verify.is_some();
        if !keep_work {
            HAS_SCRIPT_WORK.store(false, Ordering::Release);
        }
        return;
    }

    let spec = st.active_spec;

    let Some(player) = local_player_ped() else {
        unsafe { reset_state_for_world_teardown_locked(&mut st, "player ped gone (save load / world teardown)") };
        return;
    };
    if !is_ped_live(player) {
        unsafe { reset_state_for_world_teardown_locked(&mut st, "player ped not live (save load / world teardown)") };
        return;
    }
    if spec.requires_pipework && !is_pipework_completed() {
        unsafe { reset_state_for_world_teardown_locked(&mut st, "Pipework not completed (pre-Pipework save loaded)") };
        return;
    }
    if crate::mission::due(now_ms) && leave_for_mission_locked(&mut st) {
        return;
    }
    if active_protagonist() != Some(st.owner_protagonist) {
        if st.wide {
            unsafe { switched_protagonist_locked(&mut st) };
            return;
        }
        if let Some((m, h)) = st.phase.tracked_mandy() {
            if !is_tracked_companion(m, h, spec.model_key) {
                unsafe {
                    reset_state_for_world_teardown_locked(
                        &mut st,
                        "save load wiped/reused companion slot on protagonist switch",
                    )
                };
                return;
            }
        }
        unsafe { cleanup_all_locked(&mut st, true, "switched protagonist") };
        return;
    }
    if is_ped_dead_or_dying(player) {
        unsafe { cleanup_all_locked(&mut st, true, "Jason dead or dying") };
        return;
    }
    let Some(ppos) = entity_world_pos(player) else {
        return;
    };

    // 3. Process scene transitions requested from `lib.rs`.
    if st.pending_enter_scene {
        st.pending_enter_scene = false;
        if st.wide {
            st.hide_owed = true;
        } else {
            crate::prompt::hide_all();
            CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
        }
        if let Phase::Following { mandy, mandy_handle, blip_id, crib_blip_id, group, .. } = st.phase {
            if crib_blip_id != 0 {
                unsafe {
                    clear_route_locked();
                    set_native_gps_blip_locked(0);
                    remove_native_blip_locked(crib_blip_id);
                }
            }
            unsafe {
                leave_player_group_locked(
                    mandy,
                    mandy_handle,
                    spec.model_key,
                    group,
                    None,
                    false,
                    "enter_scene",
                )
            };
            st.phase = Phase::InScene { mandy, mandy_handle, blip_id, crib_blip_id: 0, group };
        }
    }
    if st.pending_exit_scene && st.wide && st.participa {
        // Fork: in a scene again already. It is over when that one ends.
        st.pending_exit_scene = false;
    }
    if st.pending_exit_scene {
        // Wait until `EntityCmd::Unlock` (which clears tasks, moves both peds to safe separated
        // ground spots, unfreezes, and re-enables collision at `tid == 0`) has drained BEFORE
        // re-joining `CPedGroup` so the follow AI never starts walking while locked/overlapping.
        if !crate::undress::has_pending_entity_cmds() {
            st.pending_exit_scene = false;
            if let Phase::InScene { mandy, mandy_handle, blip_id, crib_blip_id, .. } = st.phase {
                if !is_tracked_companion(mandy, mandy_handle, spec.model_key) {
                    if st.wide {
                        unsafe { cleanup_one_locked(&mut st, false, "companion gone on scene exit") };
                    } else {
                        unsafe { reset_state_for_world_teardown_locked(&mut st, "companion gone on scene exit") };
                    }
                    return;
                }
                let (group, rel_before) = unsafe { regroup_locked(&mut st, player, mandy, "exit_scene") };
                record_recruited_ped(&mut st.recruited_history, mandy, rel_before);
                st.flee_sample_ms = 0;
                st.phase = Phase::Following {
                    mandy,
                    mandy_handle,
                    blip_id,
                    crib_blip_id,
                    group,
                    last_blip_ms: now_ms,
                    last_log_ms: now_ms,
                };
            }
        }
    }

    // 4. Process user's "Send Mandy Home" dismissal request.
    if st.pending_dismiss {
        st.pending_dismiss = false;
        if st.wide {
            st.hide_owed = true;
        } else {
            crate::prompt::hide_all();
            CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
        }
        match st.phase {
            Phase::PickupWait { mandy, mandy_handle, blip_id, .. } => {
                if blip_id != 0 {
                    unsafe {
                        clear_route_locked();
                        set_native_gps_blip_locked(0);
                        remove_native_blip_locked(blip_id);
                    }
                }
                start_dismissal_locked(&mut st, mandy, mandy_handle, None, ppos, now_ms);
            }
            Phase::Following { mandy, mandy_handle, blip_id, crib_blip_id, group, .. } => {
                unsafe {
                    clear_route_locked();
                    set_native_gps_blip_locked(0);
                    if blip_id != 0 {
                        remove_native_blip_locked(blip_id);
                    }
                    if crib_blip_id != 0 {
                        remove_native_blip_locked(crib_blip_id);
                    }
                }
                start_dismissal_locked(&mut st, mandy, mandy_handle, group, ppos, now_ms);
            }
            _ => {
                unsafe { cleanup_one_locked(&mut st, true, "dismissed before spawn") };
            }
        }
        return;
    }

    // 5. Advance current state machine phase.
    match st.phase {
        Phase::Idle => {
            if !st.wide
                && st.pending_cash_verify.iter().all(|v| v.is_none())
                && st.pending_client_credits.is_empty()
                && st.pending_client_cash_verify.is_none()
            {
                HAS_SCRIPT_WORK.store(false, Ordering::Release);
            }
        }

        Phase::ApproachingPickup { blip_id, started_ms } => {
            if now_ms.saturating_sub(started_ms) > PICKUP_TIMEOUT_MS {
                unsafe { cleanup_one_locked(&mut st, false, "pickup approach expired") };
                return;
            }
            if spec.is_paying_client {
                // Paying incall client waits until Lucia steps inside her apartment (or any safehouse)
                // so MLO interior collision is 100% loaded, then walks in through the doorway/foyer!
                if is_in_any_safehouse_live(ppos) && ped_current_vehicle(player).is_none() {
                    if blip_id != 0 {
                        unsafe {
                            clear_route_locked();
                            set_native_gps_blip_locked(0);
                            remove_native_blip_locked(blip_id);
                        }
                    }
                    let (spawn_pos, exit_door) = resolve_mode_b_spawn_live(ppos);
                    st.apt_exit_door = exit_door;
                    st.model_req = Some(PinnedPedModelReq::new_boxed());
                    st.phase = Phase::StreamingModel {
                        mode: SpawnMode::WalkUpAtJasonsCrib,
                        spawn_pos,
                        blip_id: 0,
                        started_ms: now_ms,
                        look_checked: false,
                        pipework_look: None,
                        look_wait_start_ms: 0,
                    };
                    tracing::info!(
                        "intimacy/bootycall: Lucia arrived inside safehouse -> streaming paying incall client '{}' at foyer ({:.2},{:.2},{:.2})",
                        spec.display_name,
                        spawn_pos.x,
                        spawn_pos.y,
                        spawn_pos.z
                    );
                }
                return;
            }
            let dist_2d = ppos.dist_2d(spec.pickup_pos);
            if dist_2d <= PICKUP_SPAWN_RADIUS_M {
                st.model_req = Some(PinnedPedModelReq::new_boxed());
                st.phase = Phase::StreamingModel {
                    mode: SpawnMode::PickupAtMandyHouse,
                    spawn_pos: spec.pickup_pos,
                    blip_id,
                    started_ms: now_ms,
                    look_checked: false,
                    pipework_look: None,
                    look_wait_start_ms: 0,
                };
                tracing::info!(
                    "intimacy/bootycall: Jason approached {} (dist_2d={dist_2d:.1}m <= {:.0}m) -> streaming '{}' (reusing blip_id={blip_id})",
                    spec.pickup_area_name,
                    PICKUP_SPAWN_RADIUS_M,
                    spec.display_name
                );
            }
        }

        Phase::StreamingModel {
            mode,
            spawn_pos,
            blip_id: existing_blip_id,
            started_ms,
            mut look_checked,
            mut pipework_look,
            mut look_wait_start_ms,
        } => {
            if now_ms.saturating_sub(started_ms) > MODEL_STREAM_TIMEOUT_MS {
                tracing::warn!("intimacy/bootycall: '{}' streaming timed out after 15s", spec.display_name);
                tell(&spec, Says::NotNow);
                unsafe { cleanup_one_locked(&mut st, false, "model stream timeout") };
                return;
            }
            let Some(ref mut req) = st.model_req else {
                unsafe { cleanup_one_locked(&mut st, false, "missing model_req") };
                return;
            };
            let Some(model_idx) = (unsafe { req.poll_ready_locked(spec.model_key) }) else {
                return;
            };

            // Resolve & pre-stream the companion's exact 12-byte look descriptor on the streaming-safe
            // main-thread window (`hook_every_frame_stream` calls `RVA_LOAD_LOOK(..., 0x22)` synchronously
            // on the main thread and returns the mutated/resolved 12-byte descriptor!).
            // Wait until the main-thread `RVA_LOAD_LOOK` completes (and up to 1.5s after if `has_look_loaded`
            // is still transitioning) so `CreatePedDirect` NEVER hits an unloaded look on the script thread
            // and NEVER times out waiting on a stale un-mutated look descriptor!
            if !look_checked {
                look_checked = true;
                pipework_look = spec
                    .outfit_id
                    .and_then(|oid| find_model_look_by_outfit(model_idx, oid))
                    .or_else(|| default_model_look(model_idx, 0));
                if let Some(l) = pipework_look {
                    if !has_look_loaded(model_idx, &l) {
                        crate::undress::request_preload_look(model_idx, l);
                        // `look_wait_start_ms == 0` means still waiting for main-thread `RVA_LOAD_LOOK` to run.
                        look_wait_start_ms = 0;
                        st.phase = Phase::StreamingModel {
                            mode,
                            spawn_pos,
                            blip_id: existing_blip_id,
                            started_ms,
                            look_checked,
                            pipework_look,
                            look_wait_start_ms,
                        };
                        return;
                    }
                } else {
                    tracing::warn!(
                        "intimacy/bootycall: '{}' (model_idx={model_idx}) returned no valid look descriptor — aborting safely",
                        spec.display_name
                    );
                    tell(&spec, Says::NotAtAll);
                    unsafe { cleanup_one_locked(&mut st, false, "no valid look descriptor") };
                    return;
                }
            } else if let Some(l) = pipework_look {
                if look_wait_start_ms == 0 {
                    // Waiting for `hook_every_frame_stream` to finish `RVA_LOAD_LOOK(..., 0x22)` on main thread.
                    if let Some((resolved, loaded_now)) = crate::undress::take_preloaded_look(model_idx) {
                        pipework_look = Some(resolved);
                        if !loaded_now {
                            look_wait_start_ms = now_ms.max(1);
                            st.phase = Phase::StreamingModel {
                                mode,
                                spawn_pos,
                                blip_id: existing_blip_id,
                                started_ms,
                                look_checked,
                                pipework_look,
                                look_wait_start_ms,
                            };
                            return;
                        }
                    } else {
                        return;
                    }
                } else if !has_look_loaded(model_idx, &l) && now_ms.saturating_sub(look_wait_start_ms) < 1500 {
                    return;
                }
            } else {
                unsafe { cleanup_one_locked(&mut st, false, "missing look descriptor") };
                return;
            }

            let final_spawn_pos = if mode == SpawnMode::PickupAtMandyHouse {
                probe_floor_stand_pos(spawn_pos.x, spawn_pos.y, spawn_pos.z).unwrap_or(spawn_pos)
            } else {
                spawn_pos
            };
            let yaw = (-(ppos.x - final_spawn_pos.x)).atan2(ppos.y - final_spawn_pos.y);
            let Some(mandy) = (unsafe { spawn_world_ped_stock_locked(model_idx, final_spawn_pos, yaw, pipework_look) }) else {
                tracing::warn!("intimacy/bootycall: spawn_world_ped_stock_locked failed (model_idx={model_idx})");
                unsafe { cleanup_one_locked(&mut st, false, "ped spawn failed") };
                return;
            };
            let Some(mandy_handle) = entity_handle(mandy) else {
                tracing::warn!("intimacy/bootycall: spawned '{}' @ {mandy:#x} missing entity handle", spec.display_name);
                unsafe { cleanup_one_locked(&mut st, false, "spawned ped missing handle") };
                return;
            };

            let named_ok = if spec.prompt_name_hash != 0 {
                unsafe { set_ped_prompt_name_hash_locked(mandy, spec.prompt_name_hash) }
            } else {
                false
            };
            if let Some(male_prof) = spec.male_nude_profile {
                crate::undress::register_ped_male_nude_profile(mandy, male_prof);
                crate::undress::request_preload_male_files(mandy);
            } else {
                crate::undress::register_ped_nude_profile(mandy, spec.nude_profile);
                crate::undress::request_preload_mandy_files(mandy);
            }
            crate::undress::log_worn_summary("companion spawn", mandy);
            crate::strangers::on_companion_spawned(mandy, &spec);
            let (rel_before, rel_after, block_ok) = unsafe { configure_companion_ped_locked(mandy, true) };

            if !st.wide {
                ACTIVE_MANDY_PED.store(mandy, Ordering::Release);
                ACTIVE_MANDY_HANDLE.store(mandy_handle, Ordering::Release);
                ACTIVE_PAYING_CLIENT.store(spec.is_paying_client, Ordering::Release);
            }
            let blip_id = match mode {
                SpawnMode::PickupAtMandyHouse if existing_blip_id != 0 => existing_blip_id,
                SpawnMode::PickupAtMandyHouse => unsafe {
                    create_companion_pickup_blip_locked(spawn_pos, spec.display_name)
                },
                SpawnMode::WalkUpAtJasonsCrib => unsafe {
                    create_native_blip_at_coords_locked(
                        spawn_pos,
                        BLIP_STYLE_OBJECTIVE,
                        BLIP_SPRITE_PARTNER,
                        spec.display_name,
                    )
                },
            };
            tracing::info!(
                "intimacy/bootycall: spawned '{}' @ {mandy:#x} (handle={mandy_handle:#x}, model={:#018x}) pos=({:.2},{:.2},{:.2}) mode={mode:?} blip_id={blip_id} look={} named={named_ok} rel=0x{rel_before:08X}->0x{rel_after:08X} block_ev={block_ok}",
                spec.display_name,
                spec.model_key,
                spawn_pos.x,
                spawn_pos.y,
                spawn_pos.z,
                pipework_look.is_some(),
            );

            match mode {
                SpawnMode::PickupAtMandyHouse => {
                    if existing_blip_id == 0 {
                        tell(&spec, Says::Agreed);
                    }
                    st.phase = Phase::PickupWait {
                        mandy,
                        mandy_handle,
                        blip_id,
                        started_ms: now_ms,
                        last_blip_ms: now_ms,
                    };
                }
                SpawnMode::WalkUpAtJasonsCrib => {
                    let (group, rel_before) = unsafe { join_player_group_locked(player, mandy, "WalkUpAtJasonsCrib") };
                    record_recruited_ped(&mut st.recruited_history, mandy, rel_before);
                    st.interior_spawn_guard = if st.apt_exit_door.is_some() {
                        Some((final_spawn_pos, now_ms))
                    } else {
                        None
                    };
                    tracing::info!(
                        "intimacy/bootycall: WalkUpAtJasonsCrib ready for '{}' (player=({:.1},{:.1},{:.1}), dist={:.1}m)",
                        spec.display_name,
                        ppos.x,
                        ppos.y,
                        ppos.z,
                        ppos.dist(spawn_pos),
                    );
                    tell(&spec, Says::Arrived { inside: st.apt_exit_door.is_some() });
                    st.phase = Phase::Following {
                        mandy,
                        mandy_handle,
                        blip_id,
                        crib_blip_id: 0,
                        group,
                        last_blip_ms: now_ms,
                        last_log_ms: now_ms,
                    };
                }
            }
        }

        Phase::PickupWait { mandy, mandy_handle, blip_id, started_ms, mut last_blip_ms } => {
            if !is_tracked_companion(mandy, mandy_handle, spec.model_key) || is_ped_dead_or_dying(mandy) {
                unsafe { cleanup_one_locked(&mut st, false, "companion dead or despawned during pickup") };
                return;
            }
            if crate::adult::says_no(mandy, "companion") {
                unsafe { cleanup_one_locked(&mut st, true, "adults only") };
                return;
            }
            let Some(mpos) = entity_world_pos(mandy) else { return };
            let dist = ppos.dist(mpos);
            if dist > 5000.0 || now_ms.saturating_sub(started_ms) > PICKUP_TIMEOUT_MS {
                unsafe { cleanup_one_locked(&mut st, true, "pickup abandoned or expired") };
                return;
            }
            if blip_id != 0 && now_ms.saturating_sub(last_blip_ms) >= 500 {
                unsafe { set_native_blip_coords_locked(blip_id, mpos) };
                last_blip_ms = now_ms;
            }
            if dist <= PICKUP_ENGAGE_DIST_M {
                unsafe {
                    clear_route_locked();
                    set_native_gps_blip_locked(0);
                }
                let at_safe_now = is_in_any_safehouse_live(ppos);
                let crib_blip_id = if spec.is_paying_client && at_safe_now {
                    0
                } else {
                    let (gps_label, gps_pos) = nearest_safehouse_for_gps(ppos, st.owner_protagonist);
                    unsafe {
                        let id = create_native_blip_at_coords_locked(
                            gps_pos,
                            BLIP_STYLE_OBJECTIVE,
                            0,
                            gps_label,
                        );
                        if id != 0 {
                            add_native_blip_modifier_locked(id, BLIP_MODIFIER_GPS_WAYPOINT);
                            set_native_gps_blip_locked(id);
                            let _ = set_native_blip_route_locked(id);
                        }
                        id
                    }
                };
                let (group, rel_before) = unsafe { join_player_group_locked(player, mandy, "PickupEngage") };
                record_recruited_ped(&mut st.recruited_history, mandy, rel_before);
                tell(&spec, Says::Joined { home: at_safe_now });
                tracing::info!("intimacy/bootycall: Jason arrived for '{}' pickup (dist={dist:.1}m) -> Following", spec.display_name);
                st.phase = Phase::Following {
                    mandy,
                    mandy_handle,
                    blip_id,
                    crib_blip_id,
                    group,
                    last_blip_ms: now_ms,
                    last_log_ms: now_ms,
                };
            } else {
                st.phase = Phase::PickupWait { mandy, mandy_handle, blip_id, started_ms, last_blip_ms };
            }
        }

        Phase::Following {
            mandy,
            mandy_handle,
            blip_id,
            mut crib_blip_id,
            mut group,
            mut last_blip_ms,
            mut last_log_ms,
        } => {
            if !is_tracked_companion(mandy, mandy_handle, spec.model_key) {
                unsafe { cleanup_one_locked(&mut st, false, "companion despawned while following") };
                return;
            }
            if is_ped_dead_or_dying(mandy) {
                unsafe { cleanup_one_locked(&mut st, false, "companion died while following") };
                return;
            }
            if crate::adult::says_no(mandy, "companion") {
                unsafe { cleanup_one_locked(&mut st, true, "adults only") };
                return;
            }
            let Some(mut mpos) = entity_world_pos(mandy) else { return };
            let mut dist = ppos.dist(mpos);
            if dist > ABANDON_FOLLOW_DIST_M {
                tell(&spec, Says::LeftBehind);
                unsafe { cleanup_one_locked(&mut st, true, "left companion > 450m behind") };
                return;
            }

            let jason_veh = ped_current_vehicle(player);
            let mandy_veh = ped_current_vehicle(mandy);
            let phone_open = crate::rva::is_cellphone_active();
            let modal_open = crate::native_ui::is_modal_open();
            let scene_active = crate::is_scene_active() || (st.wide && st.participa);
            let at_safehouse = is_in_any_safehouse_live(ppos);
            let apt_activity_busy = spec.is_paying_client
                && (crate::escort::is_active_dance_or_solicit_fast()
                    || crate::strip_club::is_lap_dancing_fast());
            let apt_pole_or_lap_prompts = spec.is_paying_client
                && (crate::escort::is_near_pole_fast() || apt_activity_busy);

            // Rejoin paying client into Lucia's native `CPedGroup` cleanly after an apartment
            // pole show or couch lap dance finishes and position unlocks have drained.
            if st.pending_rejoin_after_apt_activity
                && !apt_activity_busy
                && !crate::undress::has_pending_entity_cmds()
            {
                st.pending_rejoin_after_apt_activity = false;
                let (new_group, rel_before) =
                    unsafe { join_player_group_locked(player, mandy, "rejoin_after_apt_activity") };
                group = new_group;
                record_recruited_ped(&mut st.recruited_history, mandy, rel_before);
                st.flee_sample_ms = 0;
            }

            // Interior stuck-spawn auto-rescue: if a companion spawned inside an apartment/hotel
            // foyer and hasn't moved > 0.75m after 4.5s while still > 4.5m from the player (pinned
            // behind a locked door or doorframe), relocate them cleanly to an unobstructed same-room spot.
            if let Some((sp_pos, sp_ms)) = st.interior_spawn_guard {
                if mpos.dist_2d(sp_pos) > 1.2 || dist <= 4.5 {
                    st.interior_spawn_guard = None;
                } else if !scene_active
                    && !apt_activity_busy
                    && jason_veh.is_none()
                    && mandy_veh.is_none()
                    && now_ms.saturating_sub(sp_ms) >= 4_500
                {
                    st.interior_spawn_guard = None;
                    let player_int = get_interior_at_coords(ppos);
                    if let Some(open_pos) = resolve_open_same_room_spot(ppos, player_int) {
                        let yaw = (-(ppos.x - open_pos.x)).atan2(ppos.y - open_pos.y);
                        unsafe {
                            let _ = clear_ped_tasks_primary_locked(mandy, true, true, true, true);
                            set_entity_coords_locked(mandy, open_pos, yaw);
                        }
                        let (new_group, rel_before) =
                            unsafe { regroup_locked(&mut st, player, mandy, "interior_stuck_rescue") };
                        group = new_group;
                        record_recruited_ped(&mut st.recruited_history, mandy, rel_before);
                        mpos = open_pos;
                        dist = ppos.dist(mpos);
                        st.flee_sample_ms = now_ms;
                        st.flee_sample_ppos = ppos;
                        st.flee_sample_mpos = open_pos;
                        st.flee_sample_dist = dist;
                        tracing::info!(
                            "intimacy/bootycall: rescued stuck interior companion '{}' from ({:.2},{:.2},{:.2}) -> open same-room spot ({:.2},{:.2},{:.2}) (dist={:.1}m)",
                            spec.display_name,
                            sp_pos.x,
                            sp_pos.y,
                            sp_pos.z,
                            open_pos.x,
                            open_pos.y,
                            open_pos.z,
                            dist
                        );
                    }
                }
            }

            // Multi-floor & high-rise elevator catch-up: when the player enters a multi-floor
            // apartment/hotel/penthouse interior on foot and the companion is stranded downstairs
            // or outside for >= 4s, bring them cleanly to the floor's verified entrance doorway/foyer.
            if jason_veh.is_none() && !scene_active && !apt_activity_busy && at_safehouse && !is_near_key_lento_crib(ppos) {
                let player_int = get_interior_at_coords(ppos);
                if player_int > 0 {
                    let mandy_int = get_interior_at_coords(mpos);
                    let dz = (ppos.z - mpos.z).abs();
                    let stranded = (mandy_veh.is_some() && dz > 6.0)
                        || (mandy_veh.is_none() && (dz > 3.5 || (mandy_int != player_int && dist > 14.0)));
                    if stranded {
                        if st.floor_mismatch_since_ms == 0 {
                            st.floor_mismatch_since_ms = now_ms.max(1);
                        } else if now_ms.saturating_sub(st.floor_mismatch_since_ms) >= ELEVATOR_CATCHUP_DELAY_MS {
                            if let Some((entry_pos, exit_door)) = resolve_interior_entry_point(ppos, player_int) {
                                let yaw = (-(ppos.x - entry_pos.x)).atan2(ppos.y - entry_pos.y);
                                unsafe {
                                    let _ = clear_ped_tasks_primary_locked(mandy, true, true, true, true);
                                    set_entity_coords_locked(mandy, entry_pos, yaw);
                                }
                                // Let native `CPedGroup` formation AI walk them smoothly to the player
                                // (combining `task_follow_nav_mesh_to_coord` + `join_player_group` stalled movement).
                                let (new_group, rel_before) =
                                    unsafe { regroup_locked(&mut st, player, mandy, "elevator_catchup") };
                                group = new_group;
                                record_recruited_ped(&mut st.recruited_history, mandy, rel_before);
                                st.apt_exit_door = exit_door;
                                st.floor_mismatch_since_ms = 0;
                                st.flee_sample_ms = now_ms;
                                st.flee_sample_ppos = ppos;
                                st.flee_sample_mpos = entry_pos;
                                mpos = entry_pos;
                                dist = ppos.dist(mpos);
                                st.flee_sample_dist = dist;
                                tracing::info!(
                                    "intimacy/bootycall: multi-floor catch-up brought '{}' to floor doorway/foyer ({:.2},{:.2},{:.2}) in interior={player_int}",
                                    spec.display_name,
                                    entry_pos.x,
                                    entry_pos.y,
                                    entry_pos.z
                                );
                            } else {
                                // Retry after another full window if interior geometry is still streaming.
                                st.floor_mismatch_since_ms = now_ms.max(1);
                            }
                        }
                    } else {
                        st.floor_mismatch_since_ms = 0;
                    }
                } else {
                    st.floor_mismatch_since_ms = 0;
                }
            } else {
                st.floor_mismatch_since_ms = 0;
            }

            // Anti-flee recovery guard (defense-in-depth behind `REL_PLAYER_ALLY` + `BlockNonTemporaryEvents`):
            // if anything ever causes a companion to bolt away from the player (even if the player chases
            // them), cancel stray tasks and re-apply native companion setup + `CPedGroup`.
            if jason_veh.is_none() && mandy_veh.is_none() && !scene_active && !apt_activity_busy {
                if st.flee_sample_ms == 0 {
                    st.flee_sample_ms = now_ms.max(1);
                    st.flee_sample_ppos = ppos;
                    st.flee_sample_mpos = mpos;
                    st.flee_sample_dist = dist;
                } else if now_ms.saturating_sub(st.flee_sample_ms) >= 1_500 {
                    let (is_fleeing, away_m) = is_companion_fleeing_away(
                        st.flee_sample_ppos,
                        st.flee_sample_mpos,
                        ppos,
                        mpos,
                        at_safehouse,
                    );
                    let cooldown_ms = if at_safehouse { 2_500 } else { 3_500 };
                    if is_fleeing && now_ms.saturating_sub(st.last_flee_recover_ms) >= cooldown_ms {
                        unsafe {
                            let _ = clear_ped_tasks_primary_locked(mandy, true, true, true, true);
                        }
                        let (new_group, rel_before) =
                            unsafe { regroup_locked(&mut st, player, mandy, "anti_flee_recover") };
                        group = new_group;
                        record_recruited_ped(&mut st.recruited_history, mandy, rel_before);
                        st.last_flee_recover_ms = now_ms;
                        tracing::info!(
                            "intimacy/bootycall: cancelled stray flee/drift on '{}' (dist {:.1}m -> {:.1}m, away={:.1}m, at_safehouse={at_safehouse}) -> rejoined CPedGroup",
                            spec.display_name,
                            st.flee_sample_dist,
                            dist,
                            away_m,
                        );
                    }
                    st.flee_sample_ms = now_ms.max(1);
                    st.flee_sample_ppos = ppos;
                    st.flee_sample_mpos = mpos;
                    st.flee_sample_dist = dist;
                }
            } else {
                st.flee_sample_ms = 0;
            }

            let free_to_move =
                !scene_active && !st.pending_enter_scene && !crate::undress::has_pending_entity_cmds();
            if let Some(street) = st.street.as_mut().filter(|_| free_to_move) {
                unsafe {
                    crate::street_follow::pump_locked(
                        street, now_ms, player, mandy, ppos, dist, jason_veh, mandy_veh,
                    )
                };
            }

            if now_ms.saturating_sub(last_log_ms) >= 5000 {
                last_log_ms = now_ms;
                let mut in_group = group.is_some_and(|g| unsafe { is_ped_in_group_of_locked(mandy, &g, false) });
                // Self-heal if the Xbox title ever dropped group membership after a vehicle/physics event.
                if !in_group && !scene_active && !apt_activity_busy && st.street.is_none() {
                    let (new_group, rel_before) =
                        unsafe { join_player_group_locked(player, mandy, "rejoin_follow") };
                    group = new_group;
                    record_recruited_ped(&mut st.recruited_history, mandy, rel_before);
                    in_group = group.is_some_and(|g| unsafe { is_ped_in_group_of_locked(mandy, &g, false) });
                }
                tracing::info!(
                    "intimacy/bootycall: Following '{}' pos=({:.1},{:.1},{:.1}) player=({:.1},{:.1},{:.1}) dist={:.1}m in_safe={at_safehouse} in_group={in_group} jveh={} mveh={} phone_open={phone_open} modal_open={modal_open}",
                    spec.display_name,
                    mpos.x,
                    mpos.y,
                    mpos.z,
                    ppos.x,
                    ppos.y,
                    ppos.z,
                    dist,
                    jason_veh.is_some(),
                    mandy_veh.is_some(),
                );
            }

            if blip_id != 0 && now_ms.saturating_sub(last_blip_ms) >= 250 {
                unsafe { set_native_blip_coords_locked(blip_id, mpos) };
                last_blip_ms = now_ms;
            }

            if at_safehouse && crib_blip_id != 0 {
                unsafe {
                    clear_route_locked();
                    set_native_gps_blip_locked(0);
                    remove_native_blip_locked(crib_blip_id);
                }
                crib_blip_id = 0;
            }

            let around = Around {
                ppos,
                mpos,
                dist,
                at_safehouse,
                jason_veh,
                mandy_veh,
                phone_open,
                modal_open,
                scene_active,
                apt_pole_or_lap_prompts,
            };
            if st.wide {
                st.around = Some(around);
            } else {
                unsafe { offer_companion_locked(&spec, player, mandy, around, now_ms) };
            }

            st.phase = Phase::Following {
                mandy,
                mandy_handle,
                blip_id,
                crib_blip_id,
                group,
                last_blip_ms,
                last_log_ms,
            };
        }

        Phase::InScene { mandy, mandy_handle, .. } => {
            if !st.wide {
                crate::prompt::hide_all();
                CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
                FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
                crate::furniture::clear_active_target();
            }
            if !is_tracked_companion(mandy, mandy_handle, spec.model_key) {
                unsafe { cleanup_one_locked(&mut st, false, "companion despawned during scene") };
            }
        }

        Phase::Dismissing {
            mandy,
            mandy_handle,
            started_ms,
            nav_target,
            despawn_at_target,
            mut wandering,
            mut last_task_ms,
        } => {
            if !is_tracked_companion(mandy, mandy_handle, spec.model_key) {
                unsafe { cleanup_one_locked(&mut st, false, "companion already despawned during dismissal") };
                return;
            }
            let Some(mpos) = entity_world_pos(mandy) else { return };
            let dist = ppos.dist(mpos);
            let max_ms = if despawn_at_target { INTERIOR_DISMISS_MAX_MS } else { DISMISS_MAX_MS };
            let elapsed = now_ms.saturating_sub(started_ms);
            let mut on_her_way = true;
            // Fork: somebody from the street goes on with her own life, on foot. She once sat down in the car
            // Jason had parked, and as she was seated at the end, nothing was left for her to do after it.
            if st.street.is_some() && !despawn_at_target {
                if let Some(veh) = ped_current_vehicle(mandy) {
                    if now_ms.saturating_sub(last_task_ms) >= 1_500 {
                        let _ = unsafe { task_leave_vehicle_locked(mandy, veh, 0) };
                        last_task_ms = now_ms;
                        tracing::info!("intimacy/bootycall: '{}' got into a vehicle on her way home: out again", spec.display_name);
                    }
                    wandering = false;
                } else if wandering
                    && !is_ped_task_active(mandy, TASK_ID_CONTROL_MOVEMENT)
                    && now_ms.saturating_sub(last_task_ms) >= 5_000
                {
                    let _ = unsafe { task_wander_standard_locked(mandy, DEFAULT_NAVMESH_FINAL_HEADING, 0) };
                    last_task_ms = now_ms;
                }
                on_her_way = wandering || elapsed >= 2 * max_ms;
            }
            if on_her_way && (dist >= DISMISS_DESPAWN_DIST_M || elapsed >= max_ms) {
                unsafe { cleanup_one_locked(&mut st, true, "dismissal walk complete") };
                return;
            }
            if despawn_at_target {
                let elapsed = now_ms.saturating_sub(started_ms);
                let reached_door = nav_target.map_or(true, |t| mpos.dist_2d(t) <= 1.8);
                let move_active = is_ped_task_active(mandy, TASK_ID_CONTROL_MOVEMENT);
                if (reached_door && elapsed >= 1_500) || (!move_active && now_ms.saturating_sub(last_task_ms) >= 3_500) {
                    tracing::info!(
                        "intimacy/bootycall: '{}' reached apartment exit door (dist={dist:.1}m) -> clean despawn",
                        spec.display_name
                    );
                    unsafe { cleanup_one_locked(&mut st, true, "companion exited apartment door") };
                    return;
                }
                st.phase = Phase::Dismissing {
                    mandy,
                    mandy_handle,
                    started_ms,
                    nav_target,
                    despawn_at_target,
                    wandering,
                    last_task_ms,
                };
                return;
            }
            // Verify the ped is truly out of `player`'s `CPedGroup` on every dismissal tick
            // (even when `wandering == true`), retrying if an earlier removal was ignored while
            // seated or transitioning.
            if ped_current_vehicle(mandy).is_none() {
                if let Some(pg) = unsafe { resolve_player_group_locked(player).0 } {
                    if unsafe { is_ped_in_group_of_locked(mandy, &pg, false) } {
                        let orig_rel = lookup_recruited_orig_rel(&st.recruited_history, mandy, mandy_handle);
                        unsafe {
                            let _ = release_ped_from_player_group_locked(
                                mandy,
                                Some(pg),
                                Some(orig_rel),
                                true,
                                "dismiss_retry",
                            );
                            if wandering {
                                let _ = task_wander_standard_locked(mandy, DEFAULT_NAVMESH_FINAL_HEADING, 0);
                            }
                        }
                    }
                }
            }
            if !wandering {
                if ped_current_vehicle(mandy).is_some() {
                    st.phase = Phase::Dismissing {
                        mandy,
                        mandy_handle,
                        started_ms,
                        nav_target,
                        despawn_at_target,
                        wandering,
                        last_task_ms,
                    };
                    return;
                }
                let reached_road = nav_target.map_or(true, |t| mpos.dist_2d(t) <= 4.5);
                let move_active = is_ped_task_active(mandy, TASK_ID_CONTROL_MOVEMENT);
                if reached_road || (!move_active && now_ms.saturating_sub(last_task_ms) >= 1500) {
                    unsafe {
                        let _ = clear_ped_tasks_real_locked(mandy);
                        let _ = task_wander_standard_locked(mandy, DEFAULT_NAVMESH_FINAL_HEADING, 0);
                    }
                    wandering = true;
                    last_task_ms = now_ms;
                    tracing::info!(
                        "intimacy/bootycall: '{}' reached street / finished nav exit (dist={dist:.1}m) -> TASK_WANDER_STANDARD",
                        spec.display_name
                    );
                }
            }
            st.phase = Phase::Dismissing {
                mandy,
                mandy_handle,
                started_ms,
                nav_target,
                despawn_at_target,
                wandering,
                last_task_ms,
            };
        }
    }
    }
}

/// Fork: the prompts about someone who is with the player. It was in the pump, and is the same.
unsafe fn offer_companion_locked(spec: &CompanionSpec, player: usize, mandy: usize, around: Around, now_ms: u64) -> bool {
    let Around { ppos, mpos, dist, at_safehouse, jason_veh, mandy_veh, phone_open, modal_open, scene_active, apt_pole_or_lap_prompts } = around;
    let actions_allowed = allow_partner_actions(partner_prompts_enabled(), Some(spec.model_key));
    let show_base_crib_prompts = actions_allowed && should_show_crib_prompts_at(
        at_safehouse,
        ppos,
        mpos,
        jason_veh.is_some(),
        mandy_veh.is_some(),
        phone_open,
        modal_open,
        scene_active,
    );
    let can_scan_context = !phone_open
        && !modal_open
        && !scene_active
        && !apt_pole_or_lap_prompts
        && ((jason_veh.is_some() && jason_veh == mandy_veh)
            || (jason_veh.is_none() && mandy_veh.is_none() && dist <= CRIB_PROMPT_DIST_M));

    if can_scan_context {
        let kb = crate::keybinds::current();
        let (primary_bind, secondary_bind) = if crate::is_kbm_input_active() {
            (
                crate::keybinds::crib_kb_to_icon_pad(kb.get(crate::keybinds::Action::SpendTime))
                    .unwrap_or(crate::keybinds::PadBind::NONE),
                crate::keybinds::crib_kb_to_icon_pad(kb.get(crate::keybinds::Action::SendHome))
                    .unwrap_or(crate::keybinds::PadBind::NONE),
            )
        } else {
            (
                kb.get_pad(crate::keybinds::PadAction::SpendTime),
                kb.get_pad(crate::keybinds::PadAction::SendHome),
            )
        };
        // Fork: offered on whoever the player focuses, and so not here.
        let on_focus = crate::focus::active();
        let s_dismiss_lbl = format!("Send {} Home", spec.display_name);
        let on_foot_near = jason_veh.is_none() && mandy_veh.is_none() && dist <= CRIB_PROMPT_DIST_M;
        let player_yaw = crate::rva::entity_yaw(player);
        // H1: nothing is painted in this round: what is on screen, and who its keys act on, stay as in the round before.
        let Some(group) = try_trio_group() else { return false };
        // STATE is already held here. Get both names from a short-lived copy
        // of the published group, never by entering the companion state again.
        let names = group.map(|g| {
            let members = published();
            let [a, b] = g.two.map(|who| {
                members.iter().flatten().find(|m| m.id == Some(who)).map(|m| m.name)
                    .or_else(|| protagonist(who.ped).map(|p| p.0)).unwrap_or("Partner")
            });
            format!("{a} & {b}")
        });
        let label = names.as_deref().unwrap_or(spec.display_name);
        let target = if let Some(g) = group.filter(|_| actions_allowed) {
            let on_foot = jason_veh.is_none() && g.two.iter().all(|who| ped_current_vehicle(who.ped).is_none());
            crate::furniture::scan_context_targets_for_three(ppos, at_safehouse, on_foot, now_ms)
        } else if actions_allowed {
            crate::furniture::scan_context_targets(
                player,
                mandy,
                ppos,
                player_yaw,
                mpos,
                at_safehouse,
                jason_veh,
                mandy_veh,
                now_ms,
            )
        } else {
            if FURNITURE_PROMPT_VISIBLE.load(Ordering::Acquire) || crate::furniture::has_active_target() {
                crate::furniture::clear_active_target();
            }
            None
        };
        crate::car_hide::note_offer(now_ms, target.map(|t| t.0));
        // Fork: on the focus rows meanwhile.
        if let Some((prim, sec)) = target.filter(|_| !crate::focus::replaces_place_prompts()) {
            let show_dismiss = on_foot_near && !prim.kind.is_car() && !on_focus;
            CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
            DISMISS_PROMPT_VISIBLE.store(show_dismiss, Ordering::Release);
            FURNITURE_PROMPT_VISIBLE.store(true, Ordering::Release);
            let p_lbl = format!("Use {} with {label}", prim.kind.prompt_noun());
            let s_lbl = sec.map(|t| format!("Use {} with {label}", t.kind.prompt_noun()));
            let dismiss_arg = show_dismiss.then_some((s_dismiss_lbl.as_str(), secondary_bind));
            crate::prompt::set_furniture_prompts(Some(&p_lbl), s_lbl.as_deref(), prim.kind.is_car(), dismiss_arg);
        } else if show_base_crib_prompts && !on_focus {
            FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
            CRIB_PROMPTS_VISIBLE.store(true, Ordering::Release);
            DISMISS_PROMPT_VISIBLE.store(true, Ordering::Release);
            let p_lbl = if spec.is_paying_client && group.is_none() {
                format!("Entertain {} (Dance / VIP)", spec.display_name)
            } else {
                format!("Spend Time With {label}")
            };
            crate::prompt::set_prompts_with_binds(
                Some(&p_lbl),
                primary_bind,
                Some(&s_dismiss_lbl),
                secondary_bind,
            );
        } else if on_foot_near && !on_focus {
            // Outdoors (or after finishing a truck-bed / car / wall scene) — always keep
            // native "Send <Name> Home" available so the player can dismiss their date anywhere!
            FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
            CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
            DISMISS_PROMPT_VISIBLE.store(true, Ordering::Release);
            crate::prompt::set_prompts_with_binds(
                None,
                primary_bind,
                Some(&s_dismiss_lbl),
                secondary_bind,
            );
        } else {
            CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
            DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
            FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
            if !crate::fappages::wants_book_prompt() {
                crate::prompt::hide_all();
            }
        }
    } else {
        CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
        DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
        FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
        crate::furniture::clear_active_target();
        if !crate::fappages::wants_book_prompt() {
            crate::prompt::hide_all();
        }
    }
    true
}

/// Fork: the prompts about the other protagonist, when nobody of ours is with the player. It was in the pump, and is the
/// same. Whether the pump has to go on because of it.
unsafe fn offer_partner_locked(now_ms: u64) -> bool {
    let live_partner = LIVE_PARTNER_PED.load(Ordering::Acquire);
    let partner_is_male = LIVE_PARTNER_IS_MALE.load(Ordering::Acquire);
    let mut keep_work = false;
    if partner_prompts_enabled() && live_partner != 0 && is_ped_live(live_partner) && !is_ped_dead_or_dying(live_partner) {
        if let (Some(player), Some(mpos)) = (
            local_player_ped().filter(|&p| is_ped_live(p) && !is_ped_dead_or_dying(p)),
            entity_world_pos(live_partner),
        ) {
            if let Some(ppos) = entity_world_pos(player) {
                let pveh = ped_current_vehicle(player);
                let mveh = ped_current_vehicle(live_partner);
                let phone_open = crate::rva::is_cellphone_active();
                let modal_open = crate::native_ui::is_modal_open();
                let scene_active = crate::is_scene_active();
                let escort_busy = crate::escort::is_active_dance_or_solicit_fast()
                    || crate::escort::has_script_work();
                let at_safehouse = is_in_any_safehouse_live(ppos);
                let dist = ppos.dist(mpos);
                let partner_name = if partner_is_male { "Jason" } else { "Lucia" };
                let can_interact = !phone_open
                    && !modal_open
                    && !scene_active
                    && !escort_busy
                    && !is_on_mission()
                    && ((pveh.is_some() && pveh == mveh)
                        || (pveh.is_none() && mveh.is_none() && dist <= LIVE_PARTNER_PROMPT_DIST_M));
                if can_interact {
                    keep_work = true;
                    let player_yaw = crate::rva::entity_yaw(player);
                    let target = crate::furniture::scan_context_targets(
                        player,
                        live_partner,
                        ppos,
                        player_yaw,
                        mpos,
                        at_safehouse,
                        pveh,
                        mveh,
                        now_ms,
                    );
                    crate::car_hide::note_offer(now_ms, target.map(|t| t.0));
                    // Fork: on the focus rows meanwhile.
                    if let Some((prim, sec)) = target.filter(|_| !crate::focus::replaces_place_prompts()) {
                        CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
                        DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
                        FURNITURE_PROMPT_VISIBLE.store(true, Ordering::Release);
                        let p_lbl = format!("Use {} with {partner_name}", prim.kind.prompt_noun());
                        let s_lbl = sec.map(|t| format!("Use {} with {partner_name}", t.kind.prompt_noun()));
                        crate::prompt::set_furniture_prompts(
                            Some(&p_lbl),
                            s_lbl.as_deref(),
                            prim.kind.is_car(),
                            None,
                        );
                    } else if pveh.is_none() && mveh.is_none() && !crate::focus::active() {
                        FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
                        CRIB_PROMPTS_VISIBLE.store(true, Ordering::Release);
                        DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
                        let kb = crate::keybinds::current();
                        let primary_bind = if crate::is_kbm_input_active() {
                            crate::keybinds::crib_kb_to_icon_pad(kb.get(crate::keybinds::Action::SpendTime))
                                .unwrap_or(crate::keybinds::PadBind::NONE)
                        } else {
                            kb.get_pad(crate::keybinds::PadAction::SpendTime)
                        };
                        let p_lbl = format!("Spend Time With {partner_name}");
                        crate::prompt::set_prompts_with_binds(
                            Some(&p_lbl),
                            primary_bind,
                            None,
                            crate::keybinds::PadBind::NONE,
                        );
                    } else {
                        CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
                        DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
                        FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
                        if !crate::fappages::wants_book_prompt() {
                            crate::prompt::hide_all();
                        }
                    }
                } else if clear_partner_visibility() {
                    crate::furniture::clear_active_target();
                    if !crate::fappages::wants_book_prompt() {
                        crate::prompt::hide_all();
                    }
                }
            }
        }
    } else if clear_partner_visibility() {
        crate::furniture::clear_active_target();
        if !crate::fappages::wants_book_prompt() {
            crate::prompt::hide_all();
        }
    }
    keep_work
}

/// Fork: with two companions, once per round: whoever is with the player and nearest is who the prompts are about. With
/// one, the same as ever. Whether the pump has to go on because of the other protagonist.
unsafe fn prompts_locked(st: &mut BootycallState, now_ms: u64) -> bool {
    let (mut scene, mut near) = (false, None::<(usize, CompanionSpec, Around)>);
    st.each(|st| {
        scene |= st.participa || matches!(st.phase, Phase::InScene { .. });
        let around = st.around.take();
        if let (Phase::Following { mandy, .. }, Some(a)) = (st.phase, around)
            && near.as_ref().is_none_or(|n| a.dist < n.2.dist)
        {
            near = Some((mandy, st.active_spec, a));
        }
    });
    let owed = std::mem::take(&mut st.hide_owed);
    // H1: who the prompts are about is who their keys act on, and it is written only in a round that paints them.
    let named = near.as_ref().filter(|_| !scene).and_then(|n| entity_handle(n.0).map(|h| (n.0, h)));
    if scene {
        set_prompt_person(None);
        crate::prompt::hide_all();
        CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
        FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
        crate::furniture::clear_active_target();
    } else if let (Some((ped, spec, around)), Some(player)) = (near, local_player_ped()) {
        if unsafe { offer_companion_locked(&spec, player, ped, around, now_ms) } {
            set_prompt_person(named);
        }
    } else if owed {
        set_prompt_person(None);
        crate::prompt::hide_all();
        clear_partner_visibility();
        crate::furniture::clear_active_target();
    } else {
        set_prompt_person(None);
        if matches!(st.phase, Phase::Idle) && st.second.is_none() {
            return unsafe { offer_partner_locked(now_ms) };
        }
    }
    false
}

/// Fork: who is with the player goes first, and a second place with nobody in it is given up.
fn sort_places(st: &mut BootycallState) {
    let Some(second) = st.second.as_ref().map(|c| stage_of(&c.phase)) else { return };
    if crate::roles::second_goes_first(stage_of(&st.phase), second) {
        st.swap();
    }
    if st.second.as_ref().is_some_and(|c| matches!(c.phase, Phase::Idle) && !c.pending_start && c.pending_adopt.is_none()) {
        st.second = None;
    }
}

/// Fork: the player is somebody else now. Whoever is still the same person is cleaned up; the peds of the others belong to
/// a world that is gone and are not touched. If that goes for everybody, it was a save.
unsafe fn switched_protagonist_locked(st: &mut BootycallState) {
    let gone = |st: &BootycallState| {
        st.phase.tracked_mandy().is_some_and(|(p, h)| !is_tracked_companion(p, h, st.active_spec.model_key))
    };
    let (mut lost, mut left) = (false, false);
    st.each(|st| {
        lost |= gone(st);
        left |= !gone(st) && !matches!(st.phase, Phase::Idle);
    });
    if lost && !left {
        unsafe {
            reset_state_for_world_teardown_locked(st, "save load wiped/reused companion slot on protagonist switch")
        };
        return;
    }
    st.each(|st| {
        if gone(st) {
            let_go_of(st);
            unsafe { forget_person_locked(st) };
        }
    });
    unsafe { cleanup_all_locked(st, true, "switched protagonist") };
}

/// Fork: the player pays whoever was hired, once. Returns what was paid now. It stays unpaid while the game could not
/// even be asked: `cash.rs` asks again, and calls `settled`.
fn charge_hired_locked(st: &mut BootycallState, handle: u32, now_ms: u64) -> i64 {
    let spec = st.active_spec;
    if spec.is_paying_client || spec.rate_usd == 0 || st.paid {
        return 0;
    }
    let line = Box::new(move |usd| paid_line(&spec, usd));
    match crate::cash::charge(crate::cash::Due { usd: spec.rate_usd, name: spec.display_name, handle, line }, now_ms) {
        crate::cash::Charge::Paid(r) => {
            st.paid = true;
            let slot = usize::from(st.wide && st.pending_cash_verify[0].is_some());
            st.pending_cash_verify[slot] = Some(PendingCashVerify {
                companion_name: spec.display_name,
                deducted_usd: r.deducted_usd,
                op_id: r.op_id,
                before: r.before,
                verify_at_ms: now_ms.saturating_add(400),
            });
            HAS_SCRIPT_WORK.store(true, Ordering::Release);
            r.deducted_usd
        }
        crate::cash::Charge::Broke | crate::cash::Charge::Doubtful => {
            st.paid = true;
            0
        }
        crate::cash::Charge::Later => 0,
    }
}

/// A late payment is over.
pub fn settled(handle: u32) {
    if let Ok(mut st) = STATE.try_lock() {
        st.with_one(|phase, _| phase.tracked_mandy().is_some_and(|(_, h)| h == handle), |st| st.paid = true);
    }
}

/// Fork: a mission began (`mission.rs`). Whether whoever is with the player is gone now, with nothing paid. Somebody sent
/// home before that and not paid yet is still owed (`cash.rs`).
fn leave_for_mission_locked(st: &mut BootycallState) -> bool {
    // Two who are held in place or undressed are let go first.
    if crate::is_scene_active()
        || crate::undress::has_pending_entity_cmds()
        || crate::escort::is_active_dance_or_solicit_fast()
        || crate::strip_club::is_on_shift()
    {
        return false;
    }
    crate::mission::done();
    if st.wide {
        return unsafe { both_leave_for_mission_locked(st) };
    }
    let spec = st.active_spec;
    // The game's own Lucia or Jason, not one of ours: the mission may need them, so nothing is done to them.
    if st.adopted_world_ped && (spec.model_key == LUCIA_MODEL_KEY || spec.model_key == JASON_MODEL_KEY) {
        tracing::info!("intimacy/mission: {} is the game's own and is left as is", spec.display_name);
        return false;
    }
    leaves_unpaid(st);
    unsafe { cleanup_all_locked(st, true, "story mission started") };
    true
}

fn leaves_unpaid(st: &BootycallState) {
    let name = st.active_spec.display_name;
    if matches!(st.phase, Phase::Dismissing { .. }) {
        tracing::info!("intimacy/mission: {name} was going home already and is gone now");
    } else {
        if let Some((_, handle)) = st.phase.tracked_mandy() {
            crate::cash::forget_charge(handle);
        }
        tracing::info!("intimacy/mission: {name} leaves, unpaid");
    }
}

/// Fork: the same with two, in one go. Whether the one in the fields of the state is gone. If one of them is the game's own
/// Lucia or Jason, only the other leaves.
unsafe fn both_leave_for_mission_locked(st: &mut BootycallState) -> bool {
    const WHY: &str = "story mission started";
    let mut stays = false;
    st.each(|st| {
        let own = st.adopted_world_ped && matches!(st.active_spec.model_key, LUCIA_MODEL_KEY | JASON_MODEL_KEY);
        if own {
            tracing::info!("intimacy/mission: {} is the game's own and is left as is", st.active_spec.display_name);
            stays = true;
        } else if !matches!(st.phase, Phase::Idle) {
            leaves_unpaid(st);
        }
    });
    if !stays {
        unsafe { cleanup_all_locked(st, true, WHY) };
        return true;
    }
    let (_, met) = st.take_invited();
    met.iter().for_each(|&ped| turned_away(ped));
    st.each(|st| {
        let own = st.adopted_world_ped && matches!(st.active_spec.model_key, LUCIA_MODEL_KEY | JASON_MODEL_KEY);
        if !own && !matches!(st.phase, Phase::Idle) {
            unsafe { cleanup_one_locked(st, true, WHY) };
        }
    });
    matches!(st.phase, Phase::Idle)
}

/// "Dismiss All Followers" costs what "Send Home" does: only with whoever was hired and is with the player already, and
/// not during a mission that sends everybody away (`mission.rs`), nor when a change of character or a death would have
/// ended the date in this same moment. What "Send Home" could not take yet is still owed.
fn charge_before_dismiss_all_locked(st: &mut BootycallState, now_ms: u64) {
    let (Phase::Following { mandy, mandy_handle, .. } | Phase::InScene { mandy, mandy_handle, .. }) = st.phase else { return };
    if is_tracked_companion(mandy, mandy_handle, st.active_spec.model_key)
        && active_protagonist() == Some(st.owner_protagonist)
        && local_player_ped().is_some_and(|p| is_ped_live(p) && !is_ped_dead_or_dying(p))
    {
        if crate::mission::dismiss_all_is_free() {
            tracing::info!("intimacy/mission: 'Dismiss All Followers' during a mission: {} leaves, unpaid", st.active_spec.display_name);
            return;
        }
        charge_hired_locked(st, mandy_handle, now_ms);
    }
}

fn start_dismissal_locked(
    st: &mut BootycallState,
    mandy: usize,
    mandy_handle: u32,
    group: Option<GroupId16>,
    ppos: Vec3,
    now_ms: u64,
) {
    let spec = st.active_spec;
    if !is_tracked_companion(mandy, mandy_handle, spec.model_key) {
        unsafe { cleanup_one_locked(st, false, "dismissed dead/missing companion") };
        return;
    }
    if !st.wide {
        ACTIVE_MANDY_PED.store(0, Ordering::Release);
        ACTIVE_MANDY_HANDLE.store(0, Ordering::Release);
        ACTIVE_PAYING_CLIENT.store(false, Ordering::Release);
    }
    unprotect_as(st.wide, mandy);
    let orig_rel = lookup_recruited_orig_rel(&st.recruited_history, mandy, mandy_handle);
    unsafe {
        leave_player_group_locked(
            mandy,
            mandy_handle,
            spec.model_key,
            group,
            Some(orig_rel),
            false,
            "dismiss",
        );
    }

    let at_key_lento_crib = ppos.dist_2d(JASON_CRIB_CENTER) <= 45.0;
    let at_safehouse_interior = !at_key_lento_crib && is_in_any_safehouse_live(ppos);
    let player_int = if at_safehouse_interior { get_interior_at_coords(ppos) } else { 0 };
    let (nav_target, despawn_at_target, wandering) = unsafe {
        if let Some(mveh) = ped_current_vehicle(mandy) {
            let _ = task_leave_vehicle_locked(mandy, mveh, 0);
            (None, false, false)
        } else if at_key_lento_crib {
            let _ = clear_ped_tasks_primary_locked(mandy, true, true, true, true);
            let _ = task_follow_nav_mesh_to_coord_locked(
                mandy,
                JASON_CRIB_DISMISS_STREET,
                1.15,
                -1,
                1.5,
                DEFAULT_NAVMESH_FINAL_HEADING,
            );
            (Some(JASON_CRIB_DISMISS_STREET), false, false)
        } else if player_int > 0 {
            let exit_door = st
                .apt_exit_door
                .or_else(|| resolve_interior_entry_point(ppos, player_int).map(|(entry, door)| door.unwrap_or(entry)));
            let _ = clear_ped_tasks_primary_locked(mandy, true, true, true, true);
            if let Some(door) = exit_door {
                let _ = task_follow_nav_mesh_to_coord_locked(
                    mandy,
                    door,
                    1.15,
                    -1,
                    1.2,
                    DEFAULT_NAVMESH_FINAL_HEADING,
                );
            }
            (exit_door, true, false)
        } else {
            let _ = clear_ped_tasks_primary_locked(mandy, true, true, true, true);
            let _ = task_wander_standard_locked(mandy, DEFAULT_NAVMESH_FINAL_HEADING, 0);
            (None, false, true)
        }
    };
    let paid_usd = charge_hired_locked(st, mandy_handle, now_ms);
    tell(&spec, Says::GoesHome { happy: st.client_paid_base, paid: paid_usd > 0 });
    st.phase = Phase::Dismissing {
        mandy,
        mandy_handle,
        started_ms: now_ms,
        nav_target,
        despawn_at_target,
        wandering,
        last_task_ms: now_ms,
    };
    tracing::info!(
        "intimacy/bootycall: dismissing '{}' @ {mandy:#x} (nav_target={nav_target:?}, despawn_at_target={despawn_at_target}, wandering={wandering})",
        spec.display_name
    );
}

#[cfg(test)]
mod line_tests {
    use super::*;

    #[test]
    fn who_comes_says_it_without_a_price() {
        for spec in sim_specs() {
            for says in SAYS {
                let (phone, small) = words(&spec, says);
                assert!(!phone.is_empty() && !phone.contains('$') && !phone.contains(" her ") && !phone.contains(" his "), "{phone}");
                assert!(small.is_empty() == matches!(says, Says::GoesHome { paid: true, .. }) && !small.contains("  ") || spec.is_paying_client, "{small}");
                let priced = spec.is_paying_client && matches!(says, Says::Agreed | Says::Arrived { .. } | Says::Joined { .. });
                assert_eq!(small.contains(&format!("(+${})", spec.rate_usd)), priced, "{small}");
            }
        }
        let m = CompanionSpec::mandy();
        assert_eq!(words(&m, Says::Agreed), ("I'm at my place in Key Lento. Come pick me up.".into(), "Pick up Mandy at her place".into()));
        let met = CompanionSpec { pickup_area_name: "the spot where you met", ..m };
        assert_eq!(words(&met, Says::Agreed), ("I'm outside the spot where we met. Come pick me up.".into(), "Pick up Mandy at the spot where you met".into()));
    }

    #[test]
    fn money_is_exact() {
        assert_eq!(paid_line(&CompanionSpec::mandy(), 1_337), "You paid Mandy $1337. She's heading home");
        let c = |is_tip| PendingClientCredit { amount_usd: 53, toast_title: "", client_name: "Devon", is_tip, who: None };
        assert_eq!(credit_line(&c(true), 1_241), "Devon tipped $53 (cash $1241)");
        assert_eq!(credit_line(&c(false), -5), "Devon paid you $53 (cash $-5)");
    }
}

/// What is told after "Dismiss All Followers".
fn dismissed(count: usize) -> String {
    match count {
        0 => "No followers to dismiss".to_owned(),
        1 => "1 follower dismissed".to_owned(),
        n => format!("{n} followers dismissed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dismissed_says_how_many() {
        assert_eq!([0, 1, 2].map(dismissed), ["No followers to dismiss", "1 follower dismissed", "2 followers dismissed"]);
    }

    #[test]
    fn recruited_history_tracks_orig_rel_and_dedups_with_cap() {
        let mut h: Vec<(usize, u32, u32)> = Vec::new();
        h.push((0x1000, 10, 0x1111_2222));
        h.push((0x2000, 20, 0x3333_4444));
        assert_eq!(lookup_recruited_orig_rel(&h, 0x1000, 10), Some(0x1111_2222));
        assert_eq!(lookup_recruited_orig_rel(&h, 0x2000, 20), Some(0x3333_4444));
        assert_eq!(lookup_recruited_orig_rel(&h, 0x1000, 99), None);
        assert_eq!(lookup_recruited_orig_rel(&h, 0x1000, 0), Some(0x1111_2222));
    }

    #[test]
    fn safehouse_detection_covers_jasons_key_lento_crib_and_excludes_mandy_house() {
        assert!(is_in_jasons_key_lento_safehouse(JASON_CRIB_CENTER));
        assert!(is_in_any_safehouse(JASON_CRIB_CENTER));
        assert!(is_in_any_safehouse(JASON_CRIB_EAST_DRIVEWAY));
        assert!(!is_in_any_safehouse(MANDY_HOUSE_PICKUP_POS));
        assert!(!is_in_jasons_key_lento_safehouse(MANDY_HOUSE_PICKUP_POS));
    }

    #[test]
    fn mode_selection_switches_cleanly_at_80m() {
        assert_eq!(select_spawn_mode(JASON_CRIB_CENTER), SpawnMode::WalkUpAtJasonsCrib);
        assert_eq!(select_spawn_mode(JASON_CRIB_EAST_DRIVEWAY), SpawnMode::WalkUpAtJasonsCrib);
        assert_eq!(select_spawn_mode(MANDY_HOUSE_PICKUP_POS), SpawnMode::PickupAtMandyHouse);
        assert_eq!(select_spawn_mode(Vec3::new(0.0, 0.0, 5.0)), SpawnMode::PickupAtMandyHouse);
        // Mode B walk-up works across all 16 verified Leonida safehouse zones.
        assert_eq!(PLAYER_SAFEHOUSE_ZONES.len(), 16);
        for &(name, c, _) in PLAYER_SAFEHOUSE_ZONES {
            let pos = Vec3::new(c[0], c[1], c[2]);
            assert!(
                is_in_any_safehouse(pos),
                "safehouse '{name}' center should satisfy is_in_any_safehouse"
            );
            assert_eq!(
                select_spawn_mode(pos),
                SpawnMode::WalkUpAtJasonsCrib,
                "safehouse '{name}' should trigger Mode B walk-up"
            );
            let spawn = choose_mode_b_spawn(pos);
            assert!(
                spawn.dist_2d(pos) >= 3.0,
                "Mode B spawn at safehouse '{name}' should not pop directly on player"
            );
        }
        // Story cribs explicitly verified: Crosstown nm16, Y Hotel Lobby & 2F Suite, Starlet Motel, Billionaire Penthouse.
        let crosstown = Vec3::new(-475.00, 1232.06, 11.10);
        assert!(is_in_any_safehouse(crosstown));
        assert_eq!(select_spawn_mode(crosstown), SpawnMode::WalkUpAtJasonsCrib);
        let y_hotel_2f = Vec3::new(1942.59, 1584.75, 72.03);
        assert!(is_in_any_safehouse(y_hotel_2f));
        assert_eq!(select_spawn_mode(y_hotel_2f), SpawnMode::WalkUpAtJasonsCrib);
        assert!(
            (choose_mode_b_spawn(y_hotel_2f).z - 72.03).abs() < 1.0,
            "Y Hotel 2F Suite fallback spawn must stay on the 2F Suite vertical band, not Lobby"
        );
        let penthouse = Vec3::new(0.47, -943.63, 183.33);
        assert!(is_in_any_safehouse(penthouse));
        assert_eq!(select_spawn_mode(penthouse), SpawnMode::WalkUpAtJasonsCrib);
        // Street level directly below the 183 m Billionaire Penthouse must NOT falsely match the penthouse.
        let street_below_penthouse = Vec3::new(0.47, -943.63, 3.0);
        assert!(!is_in_any_safehouse(street_below_penthouse));
        assert_eq!(select_spawn_mode(street_below_penthouse), SpawnMode::PickupAtMandyHouse);
    }

    #[test]
    fn nearest_safehouse_gps_and_arch_keys_cover_all_cribs() {
        let (lbl_j, pos_j) = nearest_safehouse_for_gps(MANDY_HOUSE_PICKUP_POS, ActiveProtagonist::Jason);
        assert_eq!(lbl_j, "Jason's Place");
        assert_eq!(pos_j, JASON_CRIB_DISMISS_STREET);

        let (lbl_l, pos_l) = nearest_safehouse_for_gps(MANDY_HOUSE_PICKUP_POS, ActiveProtagonist::Lucia);
        assert_eq!(lbl_l, "Your Place");
        assert_eq!(pos_l, JASON_CRIB_DISMISS_STREET);

        // Near Jack of Hearts -> routes to Crosstown Story Apartment (nm16) ~201 m away.
        let (lbl_nm16, pos_nm16) =
            nearest_safehouse_for_gps(Vec3::new(-676.60, 1231.90, 2.80), ActiveProtagonist::Lucia);
        assert_eq!(lbl_nm16, "Your Place");
        assert!(pos_nm16.dist_2d(Vec3::new(-475.00, 1232.06, 11.10)) < 1.0);

        // Near Y Hotel -> routes to street-level Lobby (Z=3.60), never the 2F Suite (Z=72.03).
        let (_, pos_y) = nearest_safehouse_for_gps(Vec3::new(1930.0, 1585.0, 4.0), ActiveProtagonist::Lucia);
        assert!((pos_y.z - 3.60).abs() < 0.5);

        assert_eq!(KNOWN_SAFEHOUSE_ARCH_KEYS.len(), 7);
        assert!(is_known_safehouse_arch_key(0xAE53_9E55_AEBE_E456)); // Crosstown nm16
        assert!(is_known_safehouse_arch_key(0x11FF_7832_FCA6_0BC2)); // Billionaire Penthouse
        assert!(!is_known_safehouse_arch_key(0));
        assert!(!is_known_safehouse_arch_key(0xDEAD_BEEF));
    }

    #[test]
    fn mode_b_spawn_avoids_popping_directly_on_player() {
        // Upstairs inside house or on the raised deck directly above the stairs -> ground-level stairs foot (~5s walk up)
        assert_eq!(choose_mode_b_spawn(JASON_CRIB_CENTER), JASON_CRIB_STAIRS_FOOT);
        assert_eq!(
            choose_mode_b_spawn(Vec3::new(-2355.00, -5521.70, 7.00)),
            JASON_CRIB_STAIRS_FOOT
        );
        // Downstairs right by the foot of the stairs -> fallback to ground-level south yard so she never pops in on screen
        assert_eq!(choose_mode_b_spawn(JASON_CRIB_STAIRS_FOOT), JASON_CRIB_SOUTH_YARD);
        assert_eq!(
            choose_mode_b_spawn(Vec3::new(-2353.00, -5526.00, 3.10)),
            JASON_CRIB_SOUTH_YARD
        );
        // Downstairs further away in the yard -> stairs foot is well clear
        assert_eq!(choose_mode_b_spawn(JASON_CRIB_SOUTH_YARD), JASON_CRIB_STAIRS_FOOT);
    }

    #[test]
    fn crib_prompts_require_safehouse_foot_proximity_and_idle_ui() {
        let near = Vec3::new(JASON_CRIB_CENTER.x + 1.5, JASON_CRIB_CENTER.y, JASON_CRIB_CENTER.z);
        assert!(should_show_crib_prompts(JASON_CRIB_CENTER, near, false, false, false, false, false));
        // Inside vehicle -> hidden
        assert!(!should_show_crib_prompts(JASON_CRIB_CENTER, near, true, false, false, false, false));
        assert!(!should_show_crib_prompts(JASON_CRIB_CENTER, near, false, true, false, false, false));
        // Phone / modal / scene active -> hidden
        assert!(!should_show_crib_prompts(JASON_CRIB_CENTER, near, false, false, true, false, false));
        assert!(!should_show_crib_prompts(JASON_CRIB_CENTER, near, false, false, false, true, false));
        assert!(!should_show_crib_prompts(JASON_CRIB_CENTER, near, false, false, false, false, true));
        // Outside safehouse -> hidden
        assert!(!should_show_crib_prompts(
            MANDY_HOUSE_PICKUP_POS,
            Vec3::new(MANDY_HOUSE_PICKUP_POS.x + 1.0, MANDY_HOUSE_PICKUP_POS.y, MANDY_HOUSE_PICKUP_POS.z),
            false,
            false,
            false,
            false,
            false
        ));
        // Too far (> 4.2m) -> hidden
        let far = Vec3::new(JASON_CRIB_CENTER.x + 6.0, JASON_CRIB_CENTER.y, JASON_CRIB_CENTER.z);
        assert!(!should_show_crib_prompts(JASON_CRIB_CENTER, far, false, false, false, false, false));
    }

    #[test]
    fn mode_a_defers_spawn_when_far_from_mandys_house() {
        // Right outside Mandy's house or within 120m -> spawn immediately
        assert!(!should_defer_pickup_spawn(SpawnMode::PickupAtMandyHouse, MANDY_HOUSE_PICKUP_POS));
        let nearby = Vec3::new(MANDY_HOUSE_PICKUP_POS.x + 100.0, MANDY_HOUSE_PICKUP_POS.y, MANDY_HOUSE_PICKUP_POS.z);
        assert!(!should_defer_pickup_spawn(SpawnMode::PickupAtMandyHouse, nearby));
        // Far across Leonida (> 120m) -> defer spawn until Jason approaches
        let far = Vec3::new(MANDY_HOUSE_PICKUP_POS.x + 250.0, MANDY_HOUSE_PICKUP_POS.y, MANDY_HOUSE_PICKUP_POS.z);
        assert!(should_defer_pickup_spawn(SpawnMode::PickupAtMandyHouse, far));
        assert!(should_defer_pickup_spawn(SpawnMode::PickupAtMandyHouse, Vec3::new(0.0, 0.0, 5.0)));
        // Mode B never defers
        assert!(!should_defer_pickup_spawn(SpawnMode::WalkUpAtJasonsCrib, JASON_CRIB_CENTER));
    }

    #[test]
    fn blip_hashes_match_expected_joaat() {
        assert_eq!(BLIP_STYLE_OBJECTIVE, 0x1857_A152);
        assert_ne!(BLIP_SPRITE_PARTNER, 0);
    }

    #[test]
    fn cash_deduction_clamps_to_wallet_and_mandy_is_free() {
        assert_eq!(CompanionSpec::mandy().rate_usd, 0);
        assert_eq!(crate::rva::compute_cash_deduction(0, 5000), 0);
        assert_eq!(crate::rva::compute_cash_deduction(300, 5000), 300);
        assert_eq!(crate::rva::compute_cash_deduction(300, 125), 125);
        assert_eq!(crate::rva::compute_cash_deduction(300, 0), 0);
        assert_eq!(crate::rva::compute_cash_deduction(300, -50), 0);
        for (idx, ad) in crate::fappages::FAPPAGES_ADS.iter().enumerate() {
            let spec = ad.to_companion_spec(idx);
            assert_eq!(spec.rate_usd, ad.rate_usd);
            assert!(spec.rate_usd >= 150, "ad {} missing rate_usd", ad.display_name);
        }
    }

    #[test]
    fn anti_flee_detects_companion_bolting_even_when_chased() {
        let p0 = Vec3::new(0.0, 0.0, 8.0);
        let m0 = Vec3::new(3.0, 0.0, 8.0);
        // Companion bolts away (+6m) while player chases (+4m) -> MUST still trigger indoors!
        let p1_chase = Vec3::new(4.0, 0.0, 8.0);
        let m1_flee = Vec3::new(9.0, 0.0, 8.0);
        let (fleeing, away) = is_companion_fleeing_away(p0, m0, p1_chase, m1_flee, true);
        assert!(fleeing, "expected fleeing when companion bolts while chased (away={away:.2})");
        assert!((away - 6.0).abs() < 0.01);

        // Companion walks TOWARD player -> never triggers
        let m1_toward = Vec3::new(1.0, 0.0, 8.0);
        assert!(!is_companion_fleeing_away(p0, m0, p0, m1_toward, true).0);

        // Normal following behind moving player (companion moves in player's direction, closing gap)
        let p1_walk = Vec3::new(-4.0, 0.0, 8.0);
        let m1_follow = Vec3::new(-1.0, 0.0, 8.0);
        assert!(!is_companion_fleeing_away(p0, m0, p1_walk, m1_follow, true).0);

        // Outdoors threshold requires > 12m distance and >= 5m radial departure
        let m0_out = Vec3::new(8.0, 0.0, 3.0);
        let m1_out_flee = Vec3::new(14.5, 0.0, 3.0);
        assert!(is_companion_fleeing_away(Vec3::new(0.0, 0.0, 3.0), m0_out, Vec3::new(1.0, 0.0, 3.0), m1_out_flee, false).0);
    }

    #[test]
    fn partner_switch_covers_proximity_and_invitations_only_for_the_two_leads() {
        for key in [None, Some(JASON_MODEL_KEY), Some(LUCIA_MODEL_KEY)] {
            assert!(allow_partner_actions(true, key));
            assert!(!allow_partner_actions(false, key));
        }
        for key in [MANDY_MODEL_KEY, 0x1234] {
            assert!(allow_partner_actions(false, Some(key)));
            assert!(allow_partner_actions(true, Some(key)));
        }
    }

    #[test]
    fn y_hotel_room_counts_as_home_but_gps_stays_in_the_lobby() {
        for room in [Vec3::new(2001.7, 1598.4, 25.8), Vec3::new(1994.3, 1583.8, 25.7)] {
            assert!(is_in_any_safehouse(room));
            assert_eq!(select_spawn_mode(room), SpawnMode::WalkUpAtJasonsCrib);
            let (_, gps) = nearest_safehouse_for_gps(room, ActiveProtagonist::Jason);
            assert_eq!(gps.z, 3.60);
        }
        assert!(!is_in_any_safehouse(Vec3::new(2001.7, 1598.4, 120.0)));
    }

    #[test]
    fn safehouse_interaction_toggle_suppresses_only_apartment_furniture_prompts() {
        // Enabled: furniture allowed indoors and outdoors
        assert!(should_allow_safehouse_furniture(true, true));
        assert!(should_allow_safehouse_furniture(false, true));

        // Disabled: suppressed ONLY inside apartment/safehouse; outdoors/cars still allowed
        assert!(!should_allow_safehouse_furniture(true, false));
        assert!(should_allow_safehouse_furniture(false, false));
    }

    #[test]
    fn paying_client_visf_payout_and_upsell_never_double_pay() {
        // Locked door side check rejects the Crosstown Apartment exterior/alcove trap (-480.80, 1222.97)
        // and accepts the open inside foyer (-479.40, 1227.70) when Lucia is inside (-471, 1240).
        let lucia = Vec3::new(-471.0, 1240.3, 8.0);
        assert!(
            !is_on_player_side_of_door(CROSSTOWN_APT_FRONT_DOOR, Vec3::new(-480.80, 1222.97, 8.04), lucia),
            "closed vestibule behind front door must be rejected"
        );
        assert!(
            is_on_player_side_of_door(CROSSTOWN_APT_FRONT_DOOR, CROSSTOWN_APT_FOYER_INSIDE, lucia),
            "open apartment foyer must be accepted"
        );
        // Direct VISF session (base unpaid) -> pays base rate once
        assert_eq!(compute_paying_client_visf_payout(400, false, false, false), (400, true, false));
        // Second VISF session after base already paid (e.g., after Pole Show or Lap Dance) -> pays $250 upsell once
        assert_eq!(compute_paying_client_visf_payout(400, true, false, false), (250, false, true));
        // Mid-lap-dance upsell before base paid -> pays base + $250 and marks both paid
        assert_eq!(compute_paying_client_visf_payout(350, false, false, true), (600, true, true));
        // Mid-lap-dance upsell after base already paid -> pays $250 upsell only
        assert_eq!(compute_paying_client_visf_payout(350, true, false, true), (250, false, true));
        // Already paid both base and upsell -> zero double-payout
        assert_eq!(compute_paying_client_visf_payout(400, true, true, false), (0, false, false));
        assert_eq!(compute_paying_client_visf_payout(400, true, true, true), (0, false, false));

        // All Lucia incall client ads (Rows 1..9) produce `is_paying_client = true` specs with VIP scaling,
        // while Row 0 (Lucia's own listing hero card) is NOT a paying client.
        for (idx, ad) in crate::fappages::FAPPAGES_LUCIA_CLIENT_ADS.iter().enumerate() {
            let std_spec = crate::fappages::lucia_client_ad_to_companion_spec(idx, false);
            let vip_spec = crate::fappages::lucia_client_ad_to_companion_spec(idx, true);
            if idx == 0 {
                assert!(!std_spec.is_paying_client, "Row 0 is Lucia's own listing card, not a client");
                assert!(!vip_spec.is_paying_client);
            } else {
                assert!(std_spec.is_paying_client, "client '{}' must be marked is_paying_client", ad.display_name);
                assert!(std_spec.is_male(), "client '{}' must have male_nude_profile", ad.display_name);
                assert!(std_spec.client_request_kind.is_some());
                assert!(std_spec.rate_usd >= 250);
                assert!(vip_spec.rate_usd > std_spec.rate_usd, "VIP tier must pay more than Standard for '{}'", ad.display_name);
            }
        }
    }

    #[test]
    fn player_group_cache_returns_last_valid_handle() {
        let gid = GroupId16([0, 0x0005_0000_0000_0000]);
        remember_player_group(gid);
        assert_eq!(cached_player_group(), Some(gid));
        remember_player_group(GroupId16::default());
        assert_eq!(cached_player_group(), Some(gid));
    }
}

#[cfg(test)]
mod street_tests {
    use super::*;
    use crate::sim::{self, Call};

    fn adopt(on: bool) {
        crate::street_follow::set_enabled(on);
        request_adopt_live_companion(sim::ped(1), "Vice City Date", false);
        pump(1_000);
        assert!(matches!(STATE.lock().unwrap().phase, Phase::Following { .. }));
        assert_eq!(STATE.lock().unwrap().street.is_some(), on);
    }

    fn pump(ms: u64) {
        unsafe { pump_script_thread_locked(ms) };
    }

    fn orders() -> Vec<Call> {
        sim::take_calls().into_iter().filter(|c| !matches!(c, Call::Block(..) | Call::Clear(_) | Call::Stop(_))).collect()
    }

    #[test]
    fn street_date_walks_gets_in_and_gets_out() {
        sim::isolated("bootycall::street_tests::street_date_walks_gets_in_and_gets_out", || {
            sim::set_pos(1, 7.0);
            adopt(true);
            assert!(sim::blocked(1));
            pump(1_100);
            assert_eq!(orders(), [Call::Nav(1)]);
            sim::set_in_car(0, true);
            pump(1_200);
            assert_eq!(orders(), [Call::Enter(1, 0)]);
            pump(6_000);
            assert!(orders().is_empty(), "already getting in");
            sim::set_in_car(1, true);
            pump(7_000);
            assert!(orders().is_empty());
            sim::set_in_car(0, false);
            pump(8_000);
            assert_eq!(orders(), [Call::Leave(1)]);
            sim::set_in_car(1, false);
            pump(9_000);
            assert_eq!(orders(), [Call::Nav(1)]);
        });
    }

    /// Jason stands still for a minute with her beside him. Her own street walk is played by the test:
    /// with no task on her she goes away, as in the game's log.
    fn minute_beside_him(idle_loaded: bool) -> Vec<Call> {
        sim::set_idle_loaded(idle_loaded);
        sim::set_pos(1, 7.0);
        adopt(true);
        sim::take_calls();
        let (mut x, mut turning_since, mut out) = (7.0f32, 0u64, Vec::new());
        for t in (1_100..=61_100).step_by(100) {
            pump(t);
            let new = orders();
            if new.contains(&Call::Face(1)) {
                turning_since = t;
            }
            out.extend(new);
            match sim::task(1) {
                0x41 => {
                    x = (x - 0.15).max(1.5);
                    if x == 1.5 { sim::end_task(1) }
                }
                crate::rva::TASK_ID_TURN_TO_FACE_ENTITY if t - turning_since >= 500 => sim::end_task(1),
                0 => x += 0.14,
                _ => {}
            }
            assert!(t < 6_000 || x < 3.2, "she left him at t={t}: {x}");
            sim::set_pos(1, x);
        }
        out
    }

    #[test]
    fn street_date_stays_beside_him_for_a_minute() {
        sim::isolated("bootycall::street_tests::street_date_stays_beside_him_for_a_minute", || {
            let mut calls = minute_beside_him(true);
            calls.dedup();
            assert_eq!(calls, [Call::Nav(1), Call::Face(1), Call::Anim(1)], "one walk, one turn, one idle");
            // He moves off: the idle is taken off her and she walks again.
            sim::set_pos(1, 6.0);
            sim::take_calls();
            pump(61_300);
            let c = sim::take_calls();
            assert!(c.iter().position(|c| *c == Call::Clear(1)) < c.iter().position(|c| *c == Call::Nav(1)), "{c:?}");
            // Back beside him, then he gets in the car.
            sim::end_task(1);
            sim::set_pos(1, 2.0);
            pump(62_500);
            sim::end_task(1);
            pump(62_700);
            assert_eq!(sim::task(1), crate::rva::TASK_ID_SCRIPTED_ANIM);
            sim::set_in_car(0, true);
            sim::take_calls();
            pump(62_900);
            assert_eq!(orders(), [Call::Enter(1, 0)]);
            sim::set_in_car(0, false);
            sim::end_task(1);
            pump(63_100);
            sim::end_task(1);
            pump(63_300);
            // Sent home from the idle: cleared, unblocked and on her way.
            STATE.lock().unwrap().pending_dismiss = true;
            sim::take_calls();
            pump(63_500);
            assert_eq!(orders(), [Call::Wander(1)]);
            assert!(!sim::blocked(1) && sim::task(1) == 0xFFFF);
        });
    }

    #[test]
    fn the_row_says_what_the_box_would() {
        sim::isolated("bootycall::street_tests::the_row_says_what_the_box_would", || {
            LIVE_PARTNER_IS_MALE.store(true, Ordering::Release);
            assert_eq!(try_outfit_row(), Some(Some("Have Sex (Keep Outfits)")));
            LIVE_PARTNER_IS_MALE.store(false, Ordering::Release);
            assert_eq!(try_outfit_row(), Some(Some("Have Sex (Her Outfit)")));
            sim::set_pos(1, 1.5);
            adopt(true);
            assert_eq!(try_outfit_row(), Some(Some("Have Sex (Her Outfit)")));
            STATE.lock().unwrap().active_spec.is_mandy_bootycall = true;
            assert_eq!(try_outfit_row(), Some(Some("Have Sex (Her Bikini)")));
            let mut st = STATE.lock().unwrap();
            assert_eq!(try_outfit_row(), None, "in use");
            st.active_spec.is_paying_client = true;
            drop(st);
            assert_eq!(try_outfit_row(), Some(None), "his own box");
        });
    }

    /// With the game's `TASK_STAND_STILL`: one gesture now and then, and never away from him.
    #[test]
    fn street_date_stands_with_the_games_posture() {
        sim::isolated("bootycall::street_tests::street_date_stands_with_the_games_posture", || {
            sim::plant_stand_still();
            assert!(crate::rva::stand_still_ok());
            let calls = minute_beside_him(true);
            let stood = calls.iter().position(|c| *c == Call::Still(1)).unwrap();
            assert!(calls[..stood].iter().all(|c| matches!(c, Call::Nav(1) | Call::Face(1))), "{calls:?}");
            let after: Vec<_> = calls[stood..].iter().filter(|c| **c != Call::Face(1)).cloned().collect();
            let anims = after.iter().filter(|c| **c == Call::Anim(1)).count();
            assert!((1..=2).contains(&anims), "{calls:?}");
            // He moves off and she comes along; sent home from there she is free.
            sim::end_task(1);
            sim::set_pos(1, 2.0);
            for t in (62_000..66_000).step_by(100) {
                pump(t);
                // Turns and gestures come to their end.
                if sim::task(1) != crate::rva::TASK_ID_STAND_STILL && t % 500 == 0 {
                    sim::end_task(1);
                }
            }
            assert_eq!(sim::task(1), crate::rva::TASK_ID_STAND_STILL);
            sim::set_pos(1, 6.0);
            sim::take_calls();
            pump(66_300);
            assert_eq!(orders(), [Call::Nav(1)]);
            STATE.lock().unwrap().pending_dismiss = true;
            pump(66_500);
            assert!(!sim::blocked(1) && sim::task(1) == 0xFFFF);
        });
    }

    #[test]
    fn street_date_stays_even_without_the_idle() {
        sim::isolated("bootycall::street_tests::street_date_stays_even_without_the_idle", || {
            let calls = minute_beside_him(false);
            let last_nav = calls.iter().rposition(|c| *c == Call::Nav(1)).unwrap();
            assert!(calls[last_nav + 1..].iter().all(|c| *c == Call::Face(1)));
            assert!(calls[last_nav + 1..].len() > 50);
        });
    }

    #[test]
    fn a_date_whose_data_says_no_is_let_go() {
        sim::isolated("bootycall::street_tests::a_date_whose_data_says_no_is_let_go", || {
            sim::set_pos(1, 7.0);
            adopt(true);
            // Data missing for a moment: no orders, but she is not sent off.
            sim::set_data(1, sim::Data::NoPerson);
            sim::take_calls();
            pump(1_100);
            assert!(orders().is_empty() && active_companion_ped().is_some());
            sim::set_data(1, sim::Data::Adult);
            sim::set_model(sim::Data::ChildFlag);
            pump(1_300);
            assert!(orders().iter().all(|c| *c == Call::Wander(1)));
            assert!(active_companion_ped().is_none() && !sim::blocked(1));
            // Turned away between the yes and the pick-up.
            sim::set_model(sim::Data::Adult);
            request_adopt_live_companion(sim::ped(1), "x", false);
            sim::set_data(1, sim::Data::ChildClass);
            pump(1_500);
            assert!(active_companion_ped().is_none());
        });
    }

    #[test]
    fn street_date_is_left_alone_in_a_scene_and_follows_after_it() {
        sim::isolated("bootycall::street_tests::street_date_is_left_alone_in_a_scene_and_follows_after_it", || {
            sim::set_pos(1, 7.0);
            adopt(true);
            on_scene_started();
            sim::take_calls();
            pump(1_100);
            assert!(matches!(STATE.lock().unwrap().phase, Phase::InScene { .. }));
            pump(5_000);
            assert!(orders().is_empty());
            on_scene_stopped(true);
            pump(6_000);
            pump(6_100);
            assert_eq!(orders(), [Call::Nav(1)]);
        });
    }

    #[test]
    fn sending_her_home_ends_the_orders() {
        sim::isolated("bootycall::street_tests::sending_her_home_ends_the_orders", || {
            sim::set_pos(1, 7.0);
            adopt(true);
            STATE.lock().unwrap().pending_dismiss = true;
            sim::take_calls();
            pump(1_100);
            assert_eq!(orders(), [Call::Wander(1)]);
            assert!(!sim::blocked(1));
            unsafe { cleanup_all_locked(&mut STATE.lock().unwrap(), false, "test") };
            assert!(STATE.lock().unwrap().street.is_none());
        });
    }

    /// Sent home, she sits down in the parked car. She is told to get out, walks, and is left walking.
    #[test]
    fn sent_home_she_ends_up_walking_and_free() {
        sim::isolated("bootycall::street_tests::sent_home_she_ends_up_walking_and_free", || {
            for sits in [None, Some(5_000), Some(24_000)] {
                sim::set_pos(1, 7.0);
                adopt(true);
                STATE.lock().unwrap().pending_dismiss = true;
                sim::take_calls();
                let mut all = vec![];
                for t in (1_100..45_000).step_by(100) {
                    if sits == Some(t - 100) {
                        sim::set_in_car(1, true);
                        sim::end_task(1);
                    }
                    if sits.is_some_and(|s| t == s + 2_100) {
                        assert_eq!(sim::task(1), 0x35, "told to get out");
                        sim::set_in_car(1, false);
                        sim::end_task(1);
                    }
                    pump(t);
                    all.extend(sim::take_calls());
                }
                assert!(matches!(STATE.lock().unwrap().phase, Phase::Idle), "{sits:?}");
                assert!(!sim::blocked(1) && sim::task(1) == 0xFFFF, "{sits:?}: {all:?}");
                // Nothing takes the walk away after it is given.
                let last = all.iter().rposition(|c| *c == Call::Wander(1)).unwrap();
                assert!(!all[last..].iter().any(|c| matches!(c, Call::Stop(1) | Call::Clear(1))), "{all:?}");
                assert_eq!(all.contains(&Call::Leave(1)), sits.is_some());
            }
        });
    }

    #[test]
    fn switched_off_she_joins_the_group_as_before() {
        sim::isolated("bootycall::street_tests::switched_off_she_joins_the_group_as_before", || {
            sim::set_pos(1, 7.0);
            adopt(false);
            sim::set_in_car(0, true);
            pump(1_100);
            assert_eq!(orders(), [Call::Join(1)]);
            pump(7_000);
            assert!(orders().iter().all(|c| *c == Call::Join(1)));
        });
    }

    // What a hired one costs.

    /// Somebody hired for 300 is with the player.
    fn hired(cash: i64) {
        sim::wallet::plant(cash);
        sim::set_dead(0, false);
        sim::set_pos(1, 7.0);
        adopt(false);
        let mut st = STATE.lock().unwrap();
        st.paid = false;
        st.active_spec.rate_usd = 300;
        drop(st);
        crate::notices::sim_take();
    }
    fn paid_lines() -> usize {
        crate::notices::sim_take().iter().filter(|t| t.starts_with("You paid Vice City Date $")).count()
    }
    fn send_home() {
        STATE.lock().unwrap().pending_dismiss = true;
    }

    #[test]
    fn dismiss_all_costs_what_send_home_does_and_once() {
        sim::isolated("bootycall::street_tests::dismiss_all_costs_what_send_home_does_and_once", || {
            use sim::wallet::{asked, cash};
            for way in 0..5 {
                hired(1_000);
                match way {
                    // Send Home, as ever.
                    0 => send_home(),
                    1 => request_dismiss_all_followers(),
                    // Asked for twice, or after Send Home.
                    2 => {
                        request_dismiss_all_followers();
                        request_dismiss_all_followers();
                    }
                    3 => {
                        send_home();
                        pump(1_100);
                        assert_eq!(cash(), 700);
                        request_dismiss_all_followers();
                    }
                    // In the middle of a scene.
                    _ => {
                        on_scene_started();
                        pump(1_100);
                        assert!(matches!(STATE.lock().unwrap().phase, Phase::InScene { .. }));
                        request_dismiss_all_followers();
                    }
                }
                (1_200..60_000).step_by(200).for_each(pump);
                request_dismiss_all_followers();
                (60_000..62_000).step_by(200).for_each(pump);
                assert_eq!((cash(), asked(), paid_lines()), (700, 1, 1), "{way}");
                assert!(matches!(STATE.lock().unwrap().phase, Phase::Idle), "{way}");
            }
            // Less than it costs, and nothing at all: as ever.
            for (has, left) in [(125, 0), (0, 0)] {
                hired(has);
                request_dismiss_all_followers();
                pump(1_100);
                assert_eq!((cash(), paid_lines(), crate::cash::owed()), (left, usize::from(has > 0), 0));
            }
        });
    }

    #[test]
    fn dismiss_all_is_free_for_everybody_else_and_every_other_end_too() {
        sim::isolated("bootycall::street_tests::dismiss_all_is_free_for_everybody_else_and_every_other_end_too", || {
            for case in 0..9 {
                hired(1_000);
                let mut st = STATE.lock().unwrap();
                match case {
                    // Met on the street, a client of Lucia's, and one who costs nothing.
                    0 => st.paid = true,
                    1 => st.active_spec.is_paying_client = true,
                    2 => st.active_spec.rate_usd = 0,
                    // Not with the player yet.
                    3 => st.phase = Phase::PickupWait { mandy: sim::ped(1), mandy_handle: entity_handle(sim::ped(1)).unwrap(), blip_id: 0, started_ms: 1_000, last_blip_ms: 1_000 },
                    4 => st.phase = Phase::ApproachingPickup { blip_id: 0, started_ms: 1_000 },
                    _ => {}
                }
                drop(st);
                match case {
                    0..=4 => request_dismiss_all_followers(),
                    // Another character, death, the mod off, and one who is dead or gone.
                    5 => {
                        sim::play_as(LUCIA_MODEL_KEY);
                        request_dismiss_all_followers();
                    }
                    6 => {
                        sim::set_dead(0, true);
                        request_dismiss_all_followers();
                    }
                    7 => {
                        crate::ENABLED.store(false, Ordering::Release);
                        request_dismiss_all_followers();
                    }
                    _ => {
                        sim::reuse_slot(1);
                        request_dismiss_all_followers();
                    }
                }
                (1_100..5_000).step_by(100).for_each(pump);
                assert!(!is_dismiss_all_pending(), "{case}");
                assert_eq!((sim::wallet::cash(), sim::wallet::asked(), crate::cash::owed()), (1_000, 0, 0), "{case}");
                sim::play_as(JASON_MODEL_KEY);
                sim::set_dead(0, false);
                crate::ENABLED.store(true, Ordering::Release);
            }
        });
    }

    /// It was kept, asked for again in every frame, and done as soon as the mod was on again.
    #[test]
    fn dismiss_all_with_the_mod_off_is_forgotten() {
        sim::isolated("bootycall::street_tests::dismiss_all_with_the_mod_off_is_forgotten", || {
            crate::ENABLED.store(false, Ordering::Release);
            request_dismiss_all_followers();
            pump(1_000);
            assert!(!is_dismiss_all_pending() && !has_script_work());
            crate::ENABLED.store(true, Ordering::Release);
            hired(1_000);
            (1_100..2_000).step_by(100).for_each(pump);
            assert!(matches!(STATE.lock().unwrap().phase, Phase::Following { .. }));
            assert_eq!(sim::wallet::asked(), 0);
        });
    }

    #[test]
    fn a_charge_the_game_could_not_be_asked_for_comes_later() {
        sim::isolated("bootycall::street_tests::a_charge_the_game_could_not_be_asked_for_comes_later", || {
            use sim::wallet::{self, asked, cash};
            for all in [false, true] {
                hired(1_000);
                wallet::set(wallet::NO_ITEMS);
                if all { request_dismiss_all_followers() } else { send_home() }
                pump(1_100);
                assert_eq!((asked(), crate::cash::owed(), paid_lines()), (0, 1, 0));
                assert!(!STATE.lock().unwrap().paid, "not paid yet");
                // Send Home, and then this one: it is still one charge.
                request_dismiss_all_followers();
                pump(1_200);
                assert_eq!(crate::cash::owed(), 1);
                wallet::set(wallet::FINE);
                (1_200..40_000).step_by(200).for_each(|t| {
                    crate::cash::pump_locked(t);
                    pump(t);
                });
                assert_eq!((cash(), asked(), paid_lines(), crate::cash::owed()), (700, 1, 1, 0), "{all}");
            }
            // She is still walking off when it is done.
            hired(1_000);
            wallet::set(wallet::NO_INVENTORY);
            send_home();
            pump(1_100);
            assert!(!STATE.lock().unwrap().paid);
            wallet::set(wallet::FINE);
            crate::cash::pump_locked(2_200);
            assert!(STATE.lock().unwrap().paid && asked() == 1);
            // It is not known what the game did: never again, and no line.
            hired(1_000);
            wallet::set(wallet::SAYS_NOTHING);
            send_home();
            pump(3_000);
            assert!(STATE.lock().unwrap().paid);
            request_dismiss_all_followers();
            (3_000..40_000).step_by(200).for_each(|t| {
                crate::cash::pump_locked(t);
                pump(t);
            });
            assert_eq!((asked(), paid_lines(), crate::cash::owed()), (1, 0, 0));
        });
    }

    /// The frames from `from` to `to`, with the mission mark.
    fn mission(mark: Option<bool>, from: u64, to: u64) {
        sim::set_mission(mark);
        (from..to).step_by(100).for_each(|t| {
            crate::mission::tick(t);
            crate::cash::pump_locked(t);
            pump(t);
        });
    }
    fn follows() -> bool {
        matches!(STATE.lock().unwrap().phase, Phase::Following { .. })
    }

    #[test]
    fn who_is_with_the_player_leaves_when_a_mission_begins() {
        sim::isolated("bootycall::street_tests::who_is_with_the_player_leaves_when_a_mission_begins", || {
            // On as it comes. Switched off, it goes on as ever.
            assert!(crate::mission::sim_dismiss(false));
            hired(1_000);
            mission(Some(false), 1_100, 2_000);
            mission(Some(true), 2_000, 12_000);
            assert!(follows());
            // Not known, and one that comes and goes.
            assert!(!crate::mission::sim_dismiss(true));
            mission(None, 12_000, 22_000);
            for t in 0..10 {
                mission(Some(true), 22_000 + t * 2_500, 23_900 + t * 2_500);
                mission(if t % 2 == 0 { Some(false) } else { None }, 23_900 + t * 2_500, 24_500 + t * 2_500);
            }
            assert!(follows());
            mission(Some(true), 50_000, 52_000);
            assert!(follows(), "not yet");
            crate::notices::sim_take();
            mission(Some(true), 52_000, 60_000);
            assert!(try_idle() == Some(true) && !has_script_work());
            assert_eq!((sim::wallet::cash(), sim::wallet::asked(), crate::cash::owed(), paid_lines()), (1_000, 0, 0, 0));
            // Who comes during the mission stays, until the next one.
            hired(1_000);
            mission(Some(true), 60_000, 70_000);
            assert!(follows());
            mission(Some(false), 70_000, 71_000);
            assert!(follows());
            mission(Some(true), 71_000, 74_000);
            assert_eq!(try_idle(), Some(true));
        });
    }

    /// Free only when the game says that a mission is on and `intimacy.mission_dismiss` is on.
    #[test]
    fn dismiss_all_is_free_during_a_mission() {
        sim::isolated("bootycall::street_tests::dismiss_all_is_free_during_a_mission", || {
            use sim::wallet::{asked, cash};
            for on in [true, false] {
                crate::mission::sim_dismiss(on);
                for mark in [Some(true), Some(false), None] {
                    for scene in [false, true] {
                        let free = on && mark == Some(true);
                        hired(1_000);
                        sim::set_mission(mark);
                        if scene {
                            on_scene_started();
                            pump(1_100);
                            assert!(matches!(STATE.lock().unwrap().phase, Phase::InScene { .. }));
                        }
                        // Twice at once, and again later.
                        request_dismiss_all_followers();
                        request_dismiss_all_followers();
                        pump(1_200);
                        assert_eq!(try_idle(), Some(true));
                        request_dismiss_all_followers();
                        mission(mark, 1_300, 40_000);
                        let is = (cash(), asked(), paid_lines(), crate::cash::owed());
                        assert_eq!(is, if free { (1_000, 0, 0, 0) } else { (700, 1, 1, 0) }, "{on} {mark:?} {scene}");
                        // The mission is over: nothing is asked for afterwards.
                        mission(Some(false), 40_000, 42_000);
                        assert_eq!(cash(), is.0);
                    }
                }
                // Send Home costs the same as ever.
                hired(1_000);
                sim::set_mission(Some(true));
                send_home();
                pump(1_100);
                assert_eq!((cash(), asked()), (700, 1), "{on}");
            }
        });
    }

    #[test]
    fn a_mission_waits_for_a_scene_and_leaves_the_games_own_lucia() {
        sim::isolated("bootycall::street_tests::a_mission_waits_for_a_scene_and_leaves_the_games_own_lucia", || {
            crate::mission::sim_dismiss(true);
            hired(1_000);
            crate::SCENE_ACTIVE.store(true, Ordering::Release);
            mission(Some(true), 1_100, 6_000);
            assert_ne!(try_idle(), Some(true), "in a scene");
            crate::SCENE_ACTIVE.store(false, Ordering::Release);
            mission(Some(true), 6_000, 6_500);
            assert_eq!(try_idle(), Some(true));

            hired(1_000);
            let mut st = STATE.lock().unwrap();
            st.active_spec.model_key = LUCIA_MODEL_KEY;
            sim::take_calls();
            for (adopted, leaves) in [(true, false), (false, true)] {
                st.adopted_world_ped = adopted;
                assert_eq!(leave_for_mission_locked(&mut st), leaves);
                assert_eq!(matches!(st.phase, Phase::Idle), leaves);
                assert!(leaves || sim::take_calls().is_empty(), "nothing is done to her");
            }
        });
    }

    #[test]
    fn a_mission_takes_no_money_and_keeps_what_lucia_earned() {
        sim::isolated("bootycall::street_tests::a_mission_takes_no_money_and_keeps_what_lucia_earned", || {
            use sim::wallet::{self, asked, cash};
            crate::mission::sim_dismiss(true);
            // With him when it begins.
            hired(1_000);
            wallet::set(wallet::NO_ITEMS);
            mission(Some(true), 1_100, 5_000);
            assert_eq!((asked(), crate::cash::owed(), try_idle()), (0, 0, Some(true)));
            wallet::set(wallet::FINE);
            mission(Some(true), 5_000, 40_000);
            assert_eq!((cash(), asked()), (1_000, 0));
            // What a client owes Lucia comes all the same.
            mission(Some(false), 40_000, 41_000);
            sim::play_as(LUCIA_MODEL_KEY);
            hired(1_000);
            STATE.lock().unwrap().active_spec.is_paying_client = true;
            wallet::set(wallet::NO_ITEMS);
            assert!(credit_paying_client_cash(300, "CLIENT PAYOUT", false, true, false));
            mission(Some(true), 41_000, 45_000);
            assert_eq!((try_idle(), crate::cash::owed()), (Some(true), 1));
            wallet::set(wallet::FINE);
            mission(Some(true), 45_000, 80_000);
            assert_eq!((cash(), asked(), crate::cash::owed()), (1_300, 1, 0));
        });
    }

    /// Sent home and not paid yet when the mission begins: it is charged later, once, by the rules of `cash.rs`.
    #[test]
    fn sent_home_before_a_mission_is_still_paid_and_once() {
        sim::isolated("bootycall::street_tests::sent_home_before_a_mission_is_still_paid_and_once", || {
            use sim::wallet::{self, asked, cash};
            crate::mission::sim_dismiss(true);
            // During the mission, after it, too late, another character, another save, and "Dismiss All" as well.
            for case in 0..6 {
                mission(Some(false), 0, 200);
                hired(1_000);
                wallet::set(wallet::NO_ITEMS);
                send_home();
                mission(Some(true), 1_100, 5_000);
                assert_eq!((asked(), crate::cash::owed(), try_idle(), paid_lines()), (0, 1, Some(true), 0), "{case}");
                match case {
                    1 => mission(Some(false), 5_000, 6_000),
                    2 => mission(Some(true), 5_000, 32_000),
                    3 => sim::play_as(LUCIA_MODEL_KEY),
                    4 => sim::reuse_slot(0),
                    5 => request_dismiss_all_followers(),
                    _ => {}
                }
                wallet::set(wallet::FINE);
                let t = if case == 2 { 32_000 } else { 6_000 };
                mission(Some(case != 1), t, t + 2_000);
                mission(Some(false), t + 2_000, 80_000);
                let paid = if (2..5).contains(&case) { (1_000, 0, 0, 0) } else { (700, 1, 1, 0) };
                assert_eq!((cash(), asked(), paid_lines(), crate::cash::owed()), paid, "{case}");
                sim::play_as(JASON_MODEL_KEY);
            }
        });
    }

    /// The mission began between the answer and this.
    #[test]
    fn an_invitation_that_meets_a_mission_is_dropped() {
        sim::isolated("bootycall::street_tests::an_invitation_that_meets_a_mission_is_dropped", || {
            let invited = || {
                let mut st = STATE.lock().unwrap();
                st.pending_spec = Some(CompanionSpec { display_name: "Somebody", requires_pipework: false, ..CompanionSpec::mandy() });
                st.pending_start = true;
            };
            hired(1_000);
            sim::set_mission(Some(true));
            invited();
            pump(1_100);
            assert!(follows() && !STATE.lock().unwrap().pending_start);
            assert_eq!(STATE.lock().unwrap().active_spec.display_name, "Vice City Date", "who was there stays");
            assert_eq!(crate::notices::sim_take(), [crate::mission::REFUSED]);
            // Nor afterwards.
            sim::set_mission(Some(false));
            (1_200..5_000).step_by(100).for_each(pump);
            assert_eq!(STATE.lock().unwrap().active_spec.display_name, "Vice City Date");
            assert_eq!(sim::wallet::asked(), 0);
            for mark in [Some(false), None] {
                hired(1_000);
                sim::set_mission(mark);
                invited();
                pump(6_000);
                assert_eq!(STATE.lock().unwrap().active_spec.display_name, "Somebody", "{mark:?}");
                assert!(!crate::notices::sim_take().iter().any(|t| t == crate::mission::REFUSED));
            }
        });
    }

    fn queue_invite() {
        let mut st = STATE.lock().unwrap();
        st.pending_spec = Some(CompanionSpec { display_name: "Somebody", requires_pipework: false, ..CompanionSpec::mandy() });
        st.pending_start = true;
        HAS_SCRIPT_WORK.store(true, Ordering::Release);
    }

    /// Nobody is left behind as company by an invitation that was dropped, and one that is accepted is not dropped.
    #[test]
    fn an_invitation_dropped_leaves_nobody_behind() {
        sim::isolated("bootycall::street_tests::an_invitation_dropped_leaves_nobody_behind", || {
            sim::set_pos(1, 7.0);
            for way in 0..5 {
                queue_invite();
                assert_eq!(try_idle(), Some(false));
                match way {
                    0 => request_abort(),
                    1 => crate::ENABLED.store(false, Ordering::Release),
                    2 => crate::phone::set_enabled(false),
                    3 => unsafe { cleanup_all_locked(&mut STATE.lock().unwrap(), true, "test") },
                    _ => unsafe { reset_state_for_world_teardown_locked(&mut STATE.lock().unwrap(), "test") },
                }
                if way == 1 {
                    pump(1_000);
                }
                let st = STATE.lock().unwrap();
                assert!(st.pending_spec.is_none() && !st.pending_start, "{way}");
                drop(st);
                assert_eq!(try_idle(), Some(true), "{way}");
                crate::ENABLED.store(true, Ordering::Release);
                crate::phone::set_enabled(true);
                (1_100..3_000).step_by(100).for_each(pump);
                assert_eq!(try_idle(), Some(true), "{way}: nobody comes later");
            }
            // With somebody there, the cleaning for the new one does not lose the new one.
            hired(1_000);
            queue_invite();
            pump(4_000);
            assert_eq!(STATE.lock().unwrap().active_spec.display_name, "Somebody");
            assert_eq!(try_idle(), Some(false));
        });
    }

    #[test]
    fn dismiss_all_cancels_who_was_about_to_come() {
        sim::isolated("bootycall::street_tests::dismiss_all_cancels_who_was_about_to_come", || {
            for with in [false, true] {
                sim::wallet::plant(1_000);
                if with {
                    hired(1_000);
                    STATE.lock().unwrap().paid = true;
                }
                queue_invite();
                request_dismiss_all_followers();
                assert!(STATE.lock().unwrap().pending_spec.is_none());
                (1_100..5_000).step_by(100).for_each(pump);
                assert_eq!((try_idle(), sim::wallet::cash(), sim::wallet::asked()), (Some(true), 1_000, 0), "{with}");
            }
            // Met on the street: the same.
            sim::set_pos(1, 7.0);
            STATE.lock().unwrap().pending_adopt = Some((sim::ped(1), "x", false));
            request_dismiss_all_followers();
            (6_000..8_000).step_by(100).for_each(pump);
            assert_eq!(try_idle(), Some(true));
            // One invited after it comes.
            queue_invite();
            pump(9_000);
            assert_eq!(try_idle(), Some(false));
        });
    }

    /// Off with money of Lucia's waiting: cleaned up once, and the money comes when it is on again.
    #[test]
    fn switched_off_it_is_cleaned_up_once_and_her_money_waits() {
        sim::isolated("bootycall::street_tests::switched_off_it_is_cleaned_up_once_and_her_money_waits", || {
            use sim::wallet::{asked, cash};
            let switch = |phone: bool, on: bool| if phone { crate::phone::set_enabled(on) } else { crate::ENABLED.store(on, Ordering::Release) };
            sim::play_as(LUCIA_MODEL_KEY);
            for phone in [false, true] {
                for verifying in [false, true] {
                    hired(1_000);
                    STATE.lock().unwrap().active_spec.is_paying_client = true;
                    assert!(credit_paying_client_cash(300, "CLIENT PAYOUT", false, true, false));
                    if verifying {
                        pump(1_100);
                        assert!(STATE.lock().unwrap().pending_client_cash_verify.is_some());
                    }
                    let had = (cash(), asked());
                    let n = SIM_CLEANUPS.load(Ordering::Relaxed);
                    switch(phone, false);
                    for t in (1_200..20_000).step_by(100) {
                        // As every frame does it.
                        request_abort();
                        pump(t);
                    }
                    assert_eq!(SIM_CLEANUPS.load(Ordering::Relaxed) - n, 1, "{phone} {verifying}");
                    assert_eq!((cash(), asked()), had);
                    let st = STATE.lock().unwrap();
                    assert_eq!((st.pending_client_credits.len(), st.pending_client_cash_verify.is_some()), (usize::from(!verifying), verifying));
                    drop(st);
                    assert!(has_script_work());
                    // "Dismiss All" while it is off is still dropped.
                    request_dismiss_all_followers();
                    pump(20_000);
                    assert!(!is_dismiss_all_pending());
                    switch(phone, true);
                    (20_100..25_000).step_by(100).for_each(pump);
                    assert_eq!((cash(), asked()), (1_300, 1), "{phone} {verifying}");
                    assert!(!has_script_work());
                    // Off again: cleaned up again if there is something.
                    hired(1_300);
                    let n = SIM_CLEANUPS.load(Ordering::Relaxed);
                    switch(phone, false);
                    pump(26_000);
                    assert_eq!((SIM_CLEANUPS.load(Ordering::Relaxed) - n, try_idle()), (1, Some(true)));
                    switch(phone, true);
                }
            }
        });
    }

    #[test]
    fn a_client_of_lucias_pays_later_and_only_her() {
        sim::isolated("bootycall::street_tests::a_client_of_lucias_pays_later_and_only_her", || {
            use sim::wallet::{self, asked, cash};
            for switched in [false, true] {
                sim::play_as(LUCIA_MODEL_KEY);
                hired(1_000);
                STATE.lock().unwrap().active_spec.is_paying_client = true;
                wallet::set(wallet::NO_ITEMS);
                assert!(credit_paying_client_cash(300, "CLIENT PAYOUT", false, true, false));
                assert!(!credit_paying_client_cash(300, "CLIENT PAYOUT", false, true, false), "once");
                pump(1_100);
                assert_eq!((asked(), crate::cash::owed()), (0, 1));
                wallet::set(wallet::FINE);
                if switched {
                    sim::play_as(JASON_MODEL_KEY);
                }
                (1_200..40_000).step_by(200).for_each(|t| {
                    crate::cash::pump_locked(t);
                    pump(t);
                });
                assert_eq!((cash(), asked(), crate::cash::owed()), if switched { (1_000, 0, 0) } else { (1_300, 1, 0) });
            }
            // And one that was not even tried before the change.
            sim::play_as(LUCIA_MODEL_KEY);
            hired(1_000);
            STATE.lock().unwrap().active_spec.is_paying_client = true;
            assert!(credit_paying_client_cash(300, "CLIENT PAYOUT", false, true, false));
            sim::play_as(JASON_MODEL_KEY);
            (1_100..5_000).step_by(200).for_each(pump);
            assert_eq!((cash(), asked(), crate::cash::owed()), (1_000, 0, 0));
        });
    }
}

#[cfg(test)]
mod group_log_tests {
    use super::group_log::*;
    use super::*;
    use crate::sim;

    /// The lines since the last time, without those about tasks.
    fn lines() -> Vec<String> {
        std::mem::take(&mut *LINES.lock().unwrap()).into_iter().filter(|l| !l.contains(" tasks=")).collect()
    }
    fn switch(on: bool) {
        crate::ENABLE_TRIO.store(on, Ordering::Relaxed);
    }
    /// One frame and, if the mod asks for it, the script thread after it.
    fn frame(pump: u64) {
        NEXT_MS.store(0, Ordering::Relaxed);
        LAST_PARTNER_SCAN_MS.store(0, Ordering::Relaxed);
        tick_frame(false, false, false, false, false);
        if has_script_work() {
            unsafe { pump_script_thread_locked(pump) };
        }
    }
    /// Lucia is ped 2, far enough for no prompt. The scan of every 200 ms needs the clock to be past that.
    fn lucia() {
        crate::now_ms();
        std::thread::sleep(std::time::Duration::from_millis(250));
        sim::as_model(2, LUCIA_MODEL_KEY);
        sim::set_present(1, false);
        sim::set_present(2, true);
        sim::set_pos(2, 20.0);
        sim::set_mission(Some(false));
    }
    fn only(what: &str) -> String {
        let l = lines();
        assert_eq!(l.len(), 1, "{l:#?}");
        assert!(l[0].contains(what), "{what}: {}", l[0]);
        l[0].clone()
    }

    #[test]
    fn a_line_only_when_something_changes() {
        sim::isolated("bootycall::group_log_tests::a_line_only_when_something_changes", || {
            lucia();
            switch(true);
            frame(1_000);
            assert_eq!(lines(), [
                "intimacy/group-log: [partner] Lucia in_group=no shared_group=no rel=unreadable dist=20.0m zone=15-30m mission=no | same_car=no safehouse=no by_visf=no playing=Jason player_group=0:50001 own_group=none",
                "intimacy/group-log: [visf] nobody from VISF is following",
            ]);
            // Walking about is no change, and neither is the edge of being near.
            for i in 0..30 {
                sim::set_pos(2, 17.0 + (i % 14) as f32);
                frame(2_000 + i * 200);
            }
            assert!(lines().is_empty());
            sim::set_pos(2, 4.0);
            frame(10_000);
            only("dist=4.0m zone=0-5m");
            for i in 0..30 {
                sim::set_pos(2, if i % 2 == 0 { 4.8 } else { 5.4 });
                frame(11_000 + i * 200);
            }
            assert!(lines().is_empty());
            // In the group, out of it, and the player without one: three answers.
            sim::set_in_group(2, true);
            frame(20_000);
            only("in_group=yes shared_group=yes");
            frame(20_200);
            assert!(lines().is_empty());
            sim::set_player_group(false);
            frame(21_000);
            only("in_group=PLAYER_HAS_NO_GROUP");
            sim::set_player_group(true);
            sim::set_in_group(2, false);
            frame(22_000);
            only("in_group=no shared_group=no");
            // The player is in a group that she leads.
            sim::set_leads(2, true);
            frame(22_200);
            only("in_group=no shared_group=yes");
            sim::set_leads(2, false);
            frame(22_400);
            only("in_group=no shared_group=no");
            sim::plant_rel_groups();
            sim::set_rel_group(2, 0x1234);
            frame(22_600);
            only("rel=0x00001234");
            sim::set_rel_group(2, crate::rva::REL_PLAYER_ALLY_HASH);
            frame(22_800);
            only("rel=player_ally");
            // The mission mark has three too.
            sim::set_mission(Some(true));
            frame(23_000);
            only("mission=yes");
            sim::set_mission(None);
            frame(24_000);
            only("mission=unreadable");
            sim::set_mission(Some(false));
            frame(25_000);
            only("mission=no");
            sim::set_in_car(0, true);
            sim::set_in_car(2, true);
            frame(26_000);
            only("same_car=yes");
            sim::set_in_car(0, false);
            sim::set_in_car(2, false);
            frame(27_000);
            only("same_car=no");
            // Dead, and nothing more after that.
            sim::set_dead(2, true);
            frame(28_000);
            only("[partner] Lucia is not here or is dead (playing Jason)");
            frame(29_000);
            assert!(lines().is_empty());
        });
    }

    /// Alone with her, she goes away: the script thread is asked for only by the log beyond 5 m, and goes on being asked.
    #[test]
    fn it_goes_on_when_she_walks_away() {
        sim::isolated("bootycall::group_log_tests::it_goes_on_when_she_walks_away", || {
            lucia();
            switch(true);
            sim::set_in_group(2, true);
            let mut zones = Vec::new();
            for m in 1..40u64 {
                sim::set_pos(2, m as f32);
                if m == 26 {
                    sim::set_in_group(2, false);
                }
                let reads = sim::group_reads();
                frame(1_000 + m * 500);
                assert!(sim::group_reads() > reads, "not looked at {m} m");
                if m > 6 {
                    assert!(!HAS_SCRIPT_WORK.load(Ordering::Relaxed), "the rest of the pump has nothing to do at {m} m");
                }
                zones.extend(lines().iter().filter(|l| l.contains("[partner]")).map(|l| {
                    let of = |k: &str| l.split_once(k).unwrap().1.split_once(' ').unwrap().0.to_owned();
                    format!("{} {}", of(" zone="), of(" in_group="))
                }));
            }
            assert_eq!(zones, ["0-5m yes", "5-15m yes", "15-30m yes", "15-30m no", "over_30m no"]);
            // Off in the middle of it: nothing is left waiting, and on again it is told from the beginning.
            switch(false);
            let reads = sim::group_reads();
            assert!(!is_due() && !has_script_work());
            (0..5).for_each(|i| frame(30_000 + i * 500));
            assert!(lines().is_empty() && sim::group_reads() == reads);
            switch(true);
            frame(40_000);
            assert_eq!(lines().len(), 2);
        });
    }

    #[test]
    fn tasks_are_written_when_they_change_and_not_often() {
        sim::isolated("bootycall::group_log_tests::tasks_are_written_when_they_change_and_not_often", || {
            let tasks = || -> Vec<String> {
                std::mem::take(&mut *LINES.lock().unwrap()).into_iter().filter_map(|l| Some(l.split_once(" tasks=")?.1.split_once(" took=")?.0.to_owned())).collect()
            };
            lucia();
            sim::plant_tasks();
            sim::set_tasks(2, &[0xCD]);
            switch(true);
            frame(10_000);
            assert_eq!(tasks(), ["[cd] new=[cd] gone=[]"]);
            // The task alone gives a line, but not before its time.
            sim::set_tasks(2, &[0x108]);
            (1..25).for_each(|i| frame(10_000 + i * 200));
            assert!(tasks().is_empty());
            frame(15_000);
            assert_eq!(tasks(), ["[108] new=[108] gone=[cd]"]);
            (1..100).for_each(|i| frame(15_000 + i * 200));
            assert!(tasks().is_empty());
            sim::set_pos(2, 40.0);
            sim::set_tasks(2, &[]);
            frame(40_000);
            assert!(tasks().is_empty(), "too far");
            sim::set_pos(2, 10.0);
            frame(46_000);
            assert_eq!(tasks(), ["[] new=[] gone=[108]"]);
        });
    }

    /// The game's function for tasks is only known to take the two numbers that the mod used before.
    #[test]
    fn no_other_task_number_is_asked_for() {
        sim::isolated("bootycall::group_log_tests::no_other_task_number_is_asked_for", || {
            lucia();
            sim::plant_tasks();
            sim::set_present(1, true);
            sim::set_pos(1, 3.0);
            request_adopt_live_companion(sim::ped(1), "Vice City Date", false);
            unsafe { pump_script_thread_locked(1_000) };
            // Others are active too, and are neither asked for nor written.
            for i in [1, 2] {
                sim::set_tasks(i, &[0x5, 0xCD, 0x108, 0x7FF]);
            }
            sim::tasks_asked();
            lines();
            switch(true);
            for i in 0..60 {
                // Only the look of the log, without the rest of the pump, which asks for its own.
                NEXT_MS.store(0, Ordering::Relaxed);
                tick_frame(false, false, false, false, false);
                assert!(unsafe { look_locked(10_000 + i * 500) });
            }
            let mut asked = sim::tasks_asked();
            asked.sort_unstable();
            asked.dedup();
            assert_eq!(asked, [(1, 0xCD), (1, 0x108), (2, 0xCD), (2, 0x108)]);
            let said = LINES.lock().unwrap().iter().filter(|l| l.contains(" tasks=[cd, 108] ")).count();
            assert_eq!(said, 2, "one for each person");
        });
    }

    #[test]
    fn whoever_is_hired_is_there_to_compare() {
        sim::isolated("bootycall::group_log_tests::whoever_is_hired_is_there_to_compare", || {
            for tasks in [false, true] {
                lucia();
                sim::set_present(1, true);
                sim::set_pos(1, 3.0);
                switch(false);
                tick_frame(false, false, false, false, false);
                crate::street_follow::set_enabled(tasks);
                request_adopt_live_companion(sim::ped(1), "Vice City Date", false);
                unsafe { pump_script_thread_locked(1_000) };
                assert!(active_companion_ped().is_some());
                sim::set_in_group(1, !tasks);
                switch(true);
                frame(2_000);
                let l = lines();
                assert_eq!(l.len(), 2, "{l:#?}");
                assert!(l[0].contains("[partner] Lucia in_group=no") && l[0].contains("by_visf=no"), "{l:#?}");
                let (member, by) = if tasks { ("no", "tasks") } else { ("yes", "group") };
                assert!(l[1].contains(&format!("[visf] Vice City Date in_group={member} ")), "{l:#?}");
                assert!(l[1].contains(&format!("by_visf={by} ")), "{l:#?}");
                // The scan for the prompts stays off while somebody is with the player.
                sim::set_pos(2, 1.0);
                frame(3_000);
                assert_eq!(LIVE_PARTNER_PED.load(Ordering::Relaxed), 0);
                only("[partner] Lucia in_group=no shared_group=no rel=unreadable dist=1.0m zone=0-5m");
                request_abort();
                unsafe { pump_script_thread_locked(4_000) };
                sim::set_dead(1, false);
            }
        });
    }

    #[test]
    fn switched_off_nothing_is_asked_or_written() {
        sim::isolated("bootycall::group_log_tests::switched_off_nothing_is_asked_or_written", || {
            lucia();
            assert!(!crate::ENABLE_TRIO.load(Ordering::Relaxed), "off from the factory");
            for i in 0..20 {
                sim::set_in_group(2, i % 2 == 0);
                sim::set_pos(2, if i % 3 == 0 { 2.0 } else { 20.0 });
                frame(1_000 + i * 200);
                assert!(!is_due());
            }
            assert!(lines().is_empty());
            assert_eq!(sim::group_reads(), 0);
            assert!(TASKS.lock().unwrap()[0].is_none());
        });
    }

    /// The same frames with the log off and on: the game is told the same, everyone's memory stays, and so does
    /// what the mod keeps.
    #[test]
    fn it_changes_nothing() {
        sim::isolated("bootycall::group_log_tests::it_changes_nothing", || {
            lucia();
            sim::plant_tasks();
            sim::plant_rel_groups();
            sim::set_tasks(2, &[0x108]);
            let kept = || {
                let st = STATE.lock().unwrap();
                (
                    format!("{:?}", st.phase.tracked_mandy()),
                    (st.pending_start, st.pending_dismiss, st.pending_abort, st.recruited_history.len()),
                    cached_player_group(),
                    [LIVE_PARTNER_PED.load(Ordering::Relaxed), ACTIVE_MANDY_PED.load(Ordering::Relaxed)],
                    [&HAS_SCRIPT_WORK, &CRIB_PROMPTS_VISIBLE, &DISMISS_PROMPT_VISIBLE, &LIVE_PARTNER_IS_MALE].map(|b| b.load(Ordering::Relaxed)),
                    LAST_PUMP_MS.load(Ordering::Relaxed),
                )
            };
            let run = |on: bool| {
                switch(on);
                HAS_SCRIPT_WORK.store(false, Ordering::Relaxed);
                LAST_PUMP_MS.store(0, Ordering::Relaxed);
                sim::take_calls();
                let mut all = Vec::new();
                for i in 0..40u64 {
                    sim::set_in_group(2, i % 4 < 2);
                    sim::set_player_group(i % 7 != 0);
                    // Far, then beside him, then far again.
                    sim::set_pos(2, if (10..20).contains(&i) { 3.0 } else { 20.0 });
                    let before = sim::people();
                    frame(1_000 + i * 200);
                    assert!(sim::people() == before, "somebody's memory was written");
                    all.push((sim::take_calls(), kept()));
                }
                all
            };
            let off = run(false);
            assert_eq!(sim::group_reads(), 0);
            let on = run(true);
            assert!(sim::group_reads() > 0 && lines().len() > 5);
            assert!(off.iter().any(|f| f.1.3[0] != 0) && off.iter().any(|f| f.1.3[0] == 0));
            assert_eq!(off, on);
        });
    }
}

/// Two companions. Nothing in the mod makes the second one yet, so the tests put her there.
#[cfg(test)]
mod two_tests {
    use super::*;
    use crate::prompt::sim_prompts;
    use crate::rva::ENT_HANDLE_OFF;
    use crate::sim::{self, Call};
    use std::sync::Arc;

    // The map icons and the route, which `sim` does not have.
    static ICONS: Mutex<Vec<String>> = Mutex::new(Vec::new());
    static NEXT_ICON: AtomicU32 = AtomicU32::new(0);
    static SPACE: AtomicUsize = AtomicUsize::new(0);
    fn note(t: String) {
        ICONS.lock().unwrap().push(t);
    }
    fn icons() -> Vec<String> {
        std::mem::take(&mut *ICONS.lock().unwrap())
    }
    extern "win64" fn manager() -> usize {
        SPACE.load(Ordering::Relaxed)
    }
    extern "win64" fn alloc(_n: usize) -> usize {
        sim::mem(0x200)
    }
    extern "win64" fn icon(_m: usize, _style: u32, _h: *mut usize) -> usize {
        let id = NEXT_ICON.fetch_add(1, Ordering::Relaxed) + 1;
        note(format!("+{id}"));
        let p = sim::mem(0x200);
        unsafe { sim::put(p + 0x140, id as i32) };
        p
    }
    extern "win64" fn no_icon(_m: usize, id: i32, _: u8) {
        note(format!("-{id}"));
    }
    extern "win64" fn no_route(_m: usize, _: i32) {
        note("no route".into());
    }
    extern "win64" fn yes() -> u8 {
        1
    }
    extern "win64" fn look(out: *mut u8, _m: u32, _i: u32) {
        unsafe { (out as *mut u32).write_unaligned(7) };
    }
    fn plant(name: &str, f: usize) {
        sim::plant(rva_of(name), f);
    }
    fn rva_of(name: &str) -> usize {
        let line = include_str!("rva.rs").lines().find(|l| l.contains(&format!("const {name}: usize"))).unwrap_or_else(|| panic!("{name}"));
        usize::from_str_radix(&line.split("0x").nth(1).unwrap().split(';').next().unwrap().replace('_', ""), 16).unwrap()
    }

    fn option(on: bool) {
        crate::ENABLE_TRIO.store(on, Ordering::Relaxed);
    }
    fn pump(ms: u64) {
        unsafe { pump_script_thread_locked(ms) };
    }
    fn setup() {
        crate::now_ms();
        SPACE.store(sim::mem(0x1000), Ordering::Relaxed);
        for (name, f) in [
            ("RVA_BLIP_GET_MGR", manager as *const () as usize),
            ("RVA_GAME_ALLOC", alloc as *const () as usize),
            ("RVA_BLIP_CREATE", icon as *const () as usize),
            ("RVA_BLIP_DESTROY", no_icon as *const () as usize),
            ("RVA_GPS_CLEAR_ROUTE", no_route as *const () as usize),
        ] {
            plant(name, f);
        }
        for p in ["RVA_GPS_MGR_PTR", "RVA_GPS_ROUTE_MGR_PTR"] {
            unsafe { sim::put(crate::BASE.load(Ordering::Relaxed) + rva_of(p), SPACE.load(Ordering::Relaxed)) };
        }
        sim_prompts::install();
        crate::keybinds::sim_vodka_icons();
        sim::set_mission(Some(false));
        crate::street_follow::set_enabled(true);
        sim::wallet::plant(1_000);
        option(true);
    }

    /// Asks the same of the game as the game would: is `i` protected from being taken away?
    fn protected(i: usize) -> bool {
        let refused = || crate::undress::despawn_block_counts().2;
        let before = refused();
        crate::undress::hook_destroy_ped(sim::ped(i), 0);
        refused() > before
    }
    fn profile(i: usize) -> bool {
        crate::undress::queued_for(sim::ped(i)).2
    }

    /// `name`, ped `i`, met in the street, goes into the first place or the second one, as B2 will do it.
    fn meet(second: bool, i: usize, name: &'static str) {
        let mut st = STATE.lock().unwrap();
        if second {
            let mut c = Box::new(Companion::new());
            c.pending_adopt = Some((sim::ped(i), name, false));
            st.second = Some(c);
        } else {
            st.pending_adopt = Some((sim::ped(i), name, false));
        }
        HAS_SCRIPT_WORK.store(true, Ordering::Release);
    }
    fn fresh(t: u64) {
        for i in 0..4 {
            sim::set_dead(i, false);
            sim::set_in_car(i, false);
            if i > 0 {
                sim::set_data(i, sim::Data::Adult);
            }
        }
        sim::play_as(JASON_MODEL_KEY);
        sim::set_mission(Some(false));
        crate::mission::tick(t);
        crate::ENABLED.store(true, Ordering::Release);
        crate::SCENE_ACTIVE.store(false, Ordering::Release);
        sim::set_present(0, true);
        sim::set_present(1, true);
        sim::set_present(2, true);
        sim::set_present(3, false);
        sim::set_pos(1, 2.0);
        sim::set_pos(2, 5.0);
        option(true);
        request_dismiss_all_followers();
        pump(t);
        *STATE.lock().unwrap() = BootycallState::new();
        crate::undress::set_protected_companion_ped(0);
        IN_BOOTYCALL_SCENE.store(false, Ordering::Release);
        (0..4).for_each(|i| crate::undress::clear_ped_nude_profile(sim::ped(i)));
        crate::notices::sim_take();
        sim::take_calls();
        icons();
    }
    /// Ana is ped 1 at 2 m and first, Bea ped 2 at 5 m and second.
    fn two(t: u64) {
        fresh(t);
        meet(false, 1, "Ana");
        pump(t + 100);
        meet(true, 2, "Bea");
        pump(t + 200);
        assert_eq!(names(), [Some(("Ana", Stage::With)), Some(("Bea", Stage::With))]);
        assert!([1, 2].iter().all(|&i| protected(i) && profile(i)));
        sim::take_calls();
        icons();
    }
    fn names() -> [Option<(&'static str, Stage)>; 2] {
        companions().map(|m| m.map(|m| (m.name, m.stage)))
    }
    fn with<R>(name: &str, f: impl FnOnce(&mut BootycallState) -> R) -> R {
        let mut st = STATE.lock().unwrap();
        st.with_one(|_, s| s.display_name == name, f).unwrap()
    }
    fn stage(name: &str) -> Stage {
        with(name, |st| stage_of(&st.phase))
    }
    fn her_icons(name: &str) -> Vec<String> {
        with(name, |st| match st.phase {
            Phase::Following { blip_id, crib_blip_id, .. } | Phase::InScene { blip_id, crib_blip_id, .. } => vec![format!("-{blip_id}"), format!("-{crib_blip_id}")],
            _ => vec![],
        })
    }

    struct Lines(Arc<Mutex<Vec<String>>>);
    impl tracing::Subscriber for Lines {
        fn enabled(&self, m: &tracing::Metadata<'_>) -> bool {
            *m.level() <= tracing::Level::INFO
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, e: &tracing::Event<'_>) {
            struct Text(String);
            impl tracing::field::Visit for Text {
                fn record_debug(&mut self, _: &tracing::field::Field, v: &dyn std::fmt::Debug) {
                    self.0 += &format!("{v:?}");
                }
            }
            let mut text = Text(String::new());
            e.record(&mut text);
            self.0.lock().unwrap().push(text.0);
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }
    fn logged(f: impl FnOnce()) -> Vec<String> {
        let all = Arc::new(Mutex::new(Vec::new()));
        tracing::subscriber::with_default(Lines(all.clone()), f);
        let l = all.lock().unwrap().clone();
        l
    }

    /// One date from beginning to end: what is asked of the game, the icons, the prompts, the money and what is said.
    fn date(t0: u64) -> Vec<String> {
        let mut out = Vec::new();
        let first_icon = NEXT_ICON.load(Ordering::Relaxed);
        let mut t = t0;
        let mut go = |what: &str, n: usize| {
            for i in 0..n {
                t += 100;
                crate::mission::tick(t);
                crate::cash::pump_locked(t);
                let mut log = logged(|| pump(t));
                // The ones with no address and no number of an icon.
                log.retain(|l| l.contains("Idle (") || l.contains("no longer") || l.contains("deducted") || l.contains("mission"));
                let icons: Vec<String> = icons()
                    .into_iter()
                    .map(|c| c.trim_start_matches(['+', '-']).parse::<u32>().map_or(c.clone(), |id| format!("{}{}", &c[..1], id - first_icon)))
                    .collect();
                out.push(format!(
                    "{what} {i}: {:?} {icons:?} {:?} {}{}{} {:?} {:?} ${} {:?} {} {} {} {log:?}",
                    sim::take_calls(),
                    sim_prompts::others(),
                    u8::from(CRIB_PROMPTS_VISIBLE.load(Ordering::Relaxed)),
                    u8::from(DISMISS_PROMPT_VISIBLE.load(Ordering::Relaxed)),
                    u8::from(FURNITURE_PROMPT_VISIBLE.load(Ordering::Relaxed)),
                    try_company(),
                    active_companion_ped().map(|p| p - sim::ped(0)),
                    sim::wallet::cash(),
                    crate::notices::sim_take(),
                    protected(1),
                    HAS_SCRIPT_WORK.load(Ordering::Relaxed),
                    IN_BOOTYCALL_SCENE.load(Ordering::Relaxed),
                ));
            }
        };
        for street in [true, false] {
            crate::street_follow::set_enabled(street);
            for end in 0..5 {
                sim::set_pos(1, 9.0);
                request_adopt_live_companion(sim::ped(1), "Ana", false);
                go("met", 3);
                {
                    let mut st = STATE.lock().unwrap();
                    st.paid = false;
                    st.active_spec.rate_usd = 100;
                }
                sim::set_in_car(0, true);
                go("he drives", 3);
                sim::set_in_car(1, true);
                go("she too", 3);
                sim::set_in_car(0, false);
                go("he is out", 3);
                sim::set_in_car(1, false);
                sim::set_pos(1, 1.0);
                go("out", 60);
                on_scene_started();
                go("scene", 3);
                on_scene_stopped(true);
                go("over", 5);
                match end {
                    0 => send_companion_home(),
                    1 => request_dismiss_all_followers(),
                    2 => sim::set_mission(Some(true)),
                    3 => sim::play_as(LUCIA_MODEL_KEY),
                    _ => sim::set_dead(1, true),
                }
                go("end", 40);
                sim::set_pos(1, 60.0);
                go("away", 260);
                sim::set_mission(Some(false));
                sim::set_dead(1, false);
                sim::play_as(JASON_MODEL_KEY);
                go("after", 3);
                assert_eq!(try_idle(), Some(true));
            }
        }
        out
    }

    #[test]
    fn trio_rechecks_the_asked_people_and_their_reach() {
        sim::isolated("bootycall::two_tests::trio_rechecks_the_asked_people_and_their_reach", || {
            setup();
            two(1_000_000);
            let (a, b) = (sim::ped(1), sim::ped(2));
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../release/intimacy/packs");
            let pack = crate::pack::load_pack_dir(&root.join("threesome_mff")).unwrap();
            {
                let mut packs = crate::packs().lock().unwrap();
                packs.push(pack);
                assert!(try_trio_group().is_none(), "no pair fallback when the pack list is busy");
            }
            {
                let _guard = STATE.lock().unwrap();
                assert_eq!(try_trio_group().flatten().unwrap().filter, "trio_mff");
            }
            assert_eq!(trio_for(a).unwrap().unwrap().ped, b);
            assert_eq!(trio_for(b).unwrap().unwrap().ped, a);
            assert!(trio_for(sim::ped(3)).is_err());
            assert_eq!(try_outfit_row_of(b), Some(Some("Have Sex (Keep Outfits)")));
            // The other one some steps away: the scene for three is offered, and starts with her (she is put in her place).
            for d in [6.1, 12.0, 15.0] {
                sim::set_pos(2, d);
                assert_eq!(trio_for(a).unwrap().unwrap().ped, b, "{d} m");
                assert_eq!(trio_for(b).unwrap().unwrap().ped, a, "{d} m, chosen from afar: Ana is beside him");
            }
            // Farther than 15 m: as before.
            for d in [15.5, 20.0] {
                sim::set_pos(2, d);
                assert_eq!(trio_for(a), Err("Bring both of them closer."), "{d} m");
                assert_eq!(trio_for(b), Err("Bring both of them closer."), "{d} m");
            }
            // Nobody beside him: both a few steps away.
            sim::set_pos(1, 8.0);
            sim::set_pos(2, 12.0);
            assert!(trio_for(a).is_err());
            sim::set_pos(1, 2.0);
            // Another floor.
            sim::set_at(2, Vec3::new(1.0, 0.0, 9.0));
            assert!(trio_for(a).is_err());
            // At 12 m in a car, or dead: never brought.
            sim::set_pos(2, 12.0);
            sim::set_in_car(2, true);
            assert!(trio_for(a).is_err() && trio_for(b).is_err());
            sim::set_in_car(2, false);
            sim::set_dead(2, true);
            assert!(trio_for(a).is_err() && trio_for(b).is_err());
            sim::set_dead(2, false);
            sim::set_pos(2, 3.0);
            sim::set_in_car(2, true);
            assert!(trio_for(b).is_err());
            sim::set_in_car(2, false);
            let person = crate::adult::pin(b, "test").unwrap();
            spend_time_as(person, true, None);
            assert!(crate::native_ui::expects_other());
            assert_eq!(crate::native_ui::take_partner(), Some(b));
            assert_eq!(crate::native_ui::take_other().unwrap().ped, a);
            option(false);
            assert!(trio_for(a).unwrap().is_none());
            option(true);
            sim::reuse_slot(2);
            assert!(trio_for(a).is_err(), "never bring an uninvited replacement");
        });
    }

    #[test]
    fn two_phone_acceptances_reserve_separate_places_before_the_pump() {
        sim::isolated("bootycall::two_tests::two_phone_acceptances_reserve_separate_places_before_the_pump", || {
            setup();
            fresh(1_000);
            crate::packs().lock().unwrap().push(crate::pack::AnimPack {
                id: "threesome_mff".into(), name: "Trio".into(), anchor_type: "trio_mff".into(),
                first_person_pack: false, stages: vec![],
            });
            let spec = |display_name| CompanionSpec {
                display_name,
                model_key: ped_model_key64(sim::ped(1)).unwrap(),
                requires_pipework: false, is_mandy_bootycall: false,
                ..CompanionSpec::mandy()
            };
            for name in ["Ana", "Bea"] {
                assert_eq!(may_invite(&spec(name)), Ok(()));
                request_start_companion(spec(name));
            }
            assert!(may_invite(&spec("Cora")).is_err());
            request_start_companion(spec("Cora"));
            let st = STATE.lock().unwrap();
            assert_eq!(st.pending_spec.unwrap().display_name, "Ana");
            assert_eq!(st.second.as_ref().unwrap().pending_spec.unwrap().display_name, "Bea");
        });
    }

    #[test]
    fn with_one_person_the_option_changes_nothing() {
        sim::isolated("bootycall::two_tests::with_one_person_the_option_changes_nothing", || {
            setup();
            sim::wallet::plant(100_000);
            fresh(1_000);
            option(false);
            sim::wallet::plant(100_000);
            let off = date(10_000);
            option(true);
            sim::wallet::plant(100_000);
            let on = date(1_000_000);
            assert_eq!(off.len(), on.len());
            for (a, b) in off.iter().zip(&on) {
                assert_eq!(a, b);
            }
            let all = off.join("\n");
            for what in ["Join(1)", "Nav(1)", "Enter(1", "Leave(1)", "Wander(1)", "Send Ana Home", "You paid Ana $100", "returned to Idle (dismissal walk complete)", "returned to Idle (companion died while following)", "+1", "-1"] {
                assert!(all.contains(what), "{what} never happened");
            }
        });
    }

    #[test]
    fn each_has_her_own_fields() {
        let mut st = BootycallState::new();
        st.active_spec.display_name = "Ana";
        st.participa = true;
        st.paid = true;
        st.last_flee_recover_ms = 7;
        let mut c = Box::new(Companion::new());
        c.active_spec.display_name = "Bea";
        c.pending_dismiss = true;
        c.phase = Phase::ApproachingPickup { blip_id: 5, started_ms: 1 };
        st.second = Some(c);
        let mut seen = Vec::new();
        st.each(|st| seen.push((st.active_spec.display_name, st.participa, st.paid, st.last_flee_recover_ms, st.pending_dismiss, stage_of(&st.phase))));
        assert_eq!(seen, [("Ana", true, true, 7, false, Stage::Idle), ("Bea", false, false, 0, true, Stage::Coming)]);
        assert_eq!((st.active_spec.display_name, st.second.as_ref().unwrap().active_spec.display_name), ("Ana", "Bea"));
        assert_eq!(st.with_one(|_, s| s.display_name == "Bea", |st| st.pending_dismiss), Some(true));
        assert_eq!(st.with_one(|_, s| s.display_name == "Eva", |_| ()), None);
        // Every field of the state is either of one person, and so in the list, or one of these.
        let src = include_str!("bootycall.rs");
        let part = |from: &str, to: &str| {
            let at = src.find(from).unwrap() + from.len();
            &src[at..at + src[at..].find(to).unwrap()]
        };
        let field = |l: &str| l.trim().split_once(':').filter(|f| !f.0.starts_with('/')).map(|f| f.0.to_owned());
        let all: Vec<String> = part("\nstruct BootycallState {\n", "\n}\n").lines().filter_map(field).collect();
        let hers: Vec<String> = part("\nper_person! {\n", "\n}\n").lines().filter_map(field).collect();
        let common: Vec<_> = all.iter().filter(|f| !hers.contains(f)).map(|f| f.as_str()).collect();
        assert_eq!(
            common,
            [
                "owner_protagonist", "pending_abort", "cleaned_off", "pending_client_credits", "pending_client_cash_verify",
                "pending_incall_couch_target", "pending_cash_verify", "recruited_history", "second", "inbox", "wide", "hide_owed"
            ]
        );
    }

    /// What ends one of them, in the first place and in the second: the other one goes on as if nothing had happened.
    #[test]
    fn who_is_lost_takes_nobody_along() {
        sim::isolated("bootycall::two_tests::who_is_lost_takes_nobody_along", || {
            setup();
            plant("RVA_MODEL_HAS_LOADED", yes as *const () as usize);
            type Set = fn(&mut BootycallState, u64);
            fn waits(st: &mut BootycallState, t: u64) {
                let Some((mandy, mandy_handle)) = st.phase.tracked_mandy() else { panic!() };
                st.phase = Phase::PickupWait { mandy, mandy_handle, blip_id: 0, started_ms: t, last_blip_ms: t };
            }
            fn comes(st: &mut BootycallState, t: u64, req: bool) {
                let_go_of(st); // There is no ped yet.
                st.model_req = req.then(PinnedPedModelReq::new_boxed);
                st.phase = Phase::StreamingModel {
                    mode: SpawnMode::PickupAtMandyHouse, spawn_pos: Vec3::new(50.0, 0.0, 5.0), blip_id: 0, started_ms: t,
                    look_checked: false, pipework_look: None, look_wait_start_ms: 0,
                };
            }
            fn goes(st: &mut BootycallState, t: u64, door: bool) {
                let Some((mandy, mandy_handle)) = st.phase.tracked_mandy() else { panic!() };
                st.phase = Phase::Dismissing { mandy, mandy_handle, started_ms: t, nav_target: None, despawn_at_target: door, wandering: true, last_task_ms: t };
            }
            fn asked(st: &mut BootycallState, pipework: bool) {
                st.pending_start = true;
                st.pending_spec = Some(CompanionSpec { display_name: "Eva", requires_pipework: pipework, is_mandy_bootycall: false, ..CompanionSpec::mandy() });
            }
            // What is said in the log, and how to get there; the ped of whoever ends is given to the second one.
            let rows: [(&str, Set, fn(usize)); 26] = [
                ("restarting for live flirt adoption", |st, t| { goes(st, t, false); st.pending_adopt = Some((sim::ped(3), "Eva", false)) }, |_| sim::set_present(3, true)),
                ("restarting for new invite", |st, t| { goes(st, t, false); asked(st, false) }, |_| ()),
                ("ineligible state on adopt", |st, t| { goes(st, t, false); st.pending_adopt = Some((sim::ped(3), "Eva", false)) }, |_| ()),
                ("ineligible state on invite", |st, t| { goes(st, t, false); asked(st, true) }, |_| ()),
                ("dismissed before spawn", |st, t| { comes(st, t, true); st.pending_dismiss = true }, |_| ()),
                ("pickup approach expired", |st, _| { let_go_of(st); st.phase = Phase::ApproachingPickup { blip_id: 0, started_ms: 0 } }, |_| ()),
                ("model stream timeout", |st, t| comes(st, t - 16_000, true), |_| ()),
                ("missing model_req", |st, t| comes(st, t, false), |_| ()),
                ("no valid look descriptor", |st, t| comes(st, t, true), |_| plant("RVA_DEFAULT_LOOK", manager as *const () as usize)),
                ("ped spawn failed", |st, t| comes(st, t, true), |_| {
                    plant("RVA_DEFAULT_LOOK", look as *const () as usize);
                    plant("RVA_HAS_LOOK_LOADED", yes as *const () as usize);
                }),
                ("companion dead or despawned during pickup", waits, |i| sim::set_dead(i, true)),
                ("companion dead or despawned during pickup", waits, |i| sim::set_present(i, false)),
                ("pickup abandoned or expired", waits, |i| sim::set_pos(i, 6_000.0)),
                ("adults only", waits, |i| sim::set_data(i, sim::Data::ChildClass)),
                ("adults only", |_, _| (), |i| sim::set_data(i, sim::Data::ChildClass)),
                ("companion despawned while following", |_, _| (), |i| sim::set_present(i, false)),
                ("companion despawned while following", |_, _| (), sim::reuse_slot),
                ("companion died while following", |_, _| (), |i| sim::set_dead(i, true)),
                ("left companion > 450m behind", |_, _| (), |i| sim::set_pos(i, 500.0)),
                ("companion already despawned during dismissal", |st, t| goes(st, t, false), |i| sim::set_present(i, false)),
                ("dismissal walk complete", |st, t| goes(st, t, false), |i| sim::set_pos(i, 100.0)),
                ("companion exited apartment door", |st, t| goes(st, t - 2_000, true), |_| ()),
                ("companion despawned during scene", |st, _| st.pending_enter_scene = true, |i| sim::set_present(i, false)),
                ("companion gone on scene exit", |st, _| { st.pending_enter_scene = true; st.pending_exit_scene = true }, |i| sim::set_present(i, false)),
                ("dismissed dead/missing companion", |st, _| st.pending_dismiss = true, |i| sim::set_present(i, false)),
                ("missing handle/model/pos on adopt", |st, t| { goes(st, t, false); st.pending_adopt = Some((sim::ped(3), "Eva", false)) }, |_| {
                    sim::set_present(3, true);
                    unsafe { sim::put(sim::ped(3) + ENT_HANDLE_OFF, 0u32) };
                }),
            ];
            let mut t = 2_000_000;
            for (why, set, then) in rows {
                for (her, i, other, o) in [("Ana", 1, "Bea", 2), ("Bea", 2, "Ana", 1)] {
                    if why.starts_with("restarting") && her == "Ana" {
                        continue; // Who is leaving is never first with somebody else there.
                    }
                    t += 100_000;
                    two(t);
                    // Somebody else is in the queue, and it is not touched.
                    let eva = CompanionSpec { display_name: "Queued", ..CompanionSpec::mandy() };
                    STATE.lock().unwrap().inbox.push(Invite::Phone(eva));
                    IN_BOOTYCALL_SCENE.store(true, Ordering::Release);
                    let others = her_icons(other);
                    with(her, |st| set(st, t + 300));
                    then(i);
                    let had = profile(o);
                    let said = logged(|| pump(t + 300));
                    let what = format!("{why}, {her}: {said:#?}");
                    assert!(said.iter().any(|l| l.contains(&format!("({why})"))), "{what}");
                    // Her.
                    assert!(!protected(i), "{what}");
                    assert_eq!(following_companion_name(sim::ped(i)), None, "{what}");
                    // The other one.
                    assert!(protected(o) && had && profile(o), "{what}");
                    assert_eq!(following_companion_name(sim::ped(o)), Some(other), "{what}");
                    assert_eq!(active_companion_ped(), Some(sim::ped(o)), "{what}");
                    assert_eq!(stage(other), Stage::With);
                    let gone = icons();
                    assert!(!gone.iter().any(|g| others.contains(g)), "{what} {gone:?}");
                    // Send Home and going into a scene take the route away, as with one: that is for B2.
                    assert!(!gone.contains(&"no route".to_owned()) || why.contains("dismissed") || why.contains("scene"), "{what} {gone:?}");
                    assert!(IN_BOOTYCALL_SCENE.load(Ordering::Acquire), "{what}");
                    assert_eq!(STATE.lock().unwrap().inbox.len(), 1, "{what}");
                    assert!(HAS_SCRIPT_WORK.load(Ordering::Acquire), "{what}");
                    assert!(!sim::take_calls().iter().any(|c| matches!(c, Call::Clear(x) | Call::Stop(x) | Call::Wander(x) | Call::Leave(x) if *x == o)), "{what}");
                    // Nothing of hers is left, except what she was replaced by.
                    let st = STATE.lock().unwrap();
                    if !why.starts_with("restarting") {
                        assert!(st.second.is_none(), "{what}");
                    }
                }
            }
        });
    }

    #[test]
    fn everything_ends_for_both() {
        sim::isolated("bootycall::two_tests::everything_ends_for_both", || {
            setup();
            let rows: [(&str, fn()); 12] = [
                ("mod disabled or aborted", || crate::ENABLED.store(false, Ordering::Release)),
                ("mod disabled or aborted", request_abort),
                ("dismiss all followers", request_dismiss_all_followers),
                ("player ped not live (save load / world teardown)", || sim::set_present(0, false)),
                ("Pipework not completed (pre-Pipework save loaded)", || with("Bea", |st| st.active_spec.requires_pipework = true)),
                ("save load wiped/reused companion slot on protagonist switch", || {
                    sim::play_as(LUCIA_MODEL_KEY);
                    sim::reuse_slot(1);
                    sim::reuse_slot(2);
                }),
                ("switched protagonist", || sim::play_as(LUCIA_MODEL_KEY)),
                ("switched protagonist", || {
                    sim::play_as(LUCIA_MODEL_KEY);
                    sim::reuse_slot(1);
                }),
                ("Jason dead or dying", || sim::set_dead(0, true)),
                ("story mission started", || {
                    sim::set_mission(Some(true));
                    crate::mission::tick(0);
                    crate::mission::tick(3_000);
                }),
                ("no player on adopt", || {
                    sim::set_present(0, false);
                    with("Ana", |st| st.pending_adopt = Some((sim::ped(3), "Eva", false)));
                }),
                ("dismiss all followers", || {
                    on_scene_started_with(&[sim::ped(1), sim::ped(2)]);
                    pump(u64::MAX / 2);
                    LAST_PUMP_MS.store(0, Ordering::Relaxed);
                    request_dismiss_all_followers();
                }),
            ];
            let mut t = 2_000_000;
            for (n, (why, how)) in rows.into_iter().enumerate() {
                t += 100_000;
                two(t);
                STATE.lock().unwrap().inbox.extend([Invite::Met { ped: sim::ped(3), name: "Eva", is_club: false }, Invite::Phone(CompanionSpec::mandy())]);
                sim::set_present(3, true);
                assert!(crate::undress::protect_companion(sim::ped(1)), "both are protected already");
                IN_BOOTYCALL_SCENE.store(true, Ordering::Release);
                let said = logged(|| {
                    how();
                    pump(t + 300);
                });
                let what = format!("{n} {why}: {said:#?}");
                assert!(said.iter().any(|l| l.contains(&format!("({why})")) || l.ends_with(&format!("({why})"))), "{what}");
                let st = STATE.lock().unwrap();
                assert!(st.is_free() && st.second.is_none() && st.inbox.is_empty() && !st.participa, "{what}");
                drop(st);
                sim::set_present(0, true);
                assert!((1..4).all(|i| !protected(i)), "{what}");
                assert!(!profile(1) && !profile(2), "{what}");
                assert!(!IN_BOOTYCALL_SCENE.load(Ordering::Acquire), "{what}");
                assert_eq!((names(), active_companion_ped(), try_idle(), try_company()), ([None, None], None, Some(true), Some("nobody")), "{what}");
                assert_eq!(published(), [None, None]);
                assert_eq!(ACTIVE_MANDY_PED.load(Ordering::Acquire), 0);
                assert!(!HAS_SCRIPT_WORK.load(Ordering::Acquire), "{what}");
                assert!(sim_prompts::others().is_empty(), "{what}");
                // The one whose place in the pool has somebody else is not touched.
                if n == 7 {
                    let c = sim::take_calls();
                    assert!(!c.iter().any(|c| matches!(c, Call::Wander(1) | Call::Stop(1))) && c.contains(&Call::Wander(2)), "{c:?}");
                }
            }
        });
    }

    #[test]
    fn a_mission_takes_both_unpaid_and_leaves_the_games_own_lucia() {
        sim::isolated("bootycall::two_tests::a_mission_takes_both_unpaid_and_leaves_the_games_own_lucia", || {
            setup();
            let mut t = 1_000_000;
            for own in [None, Some("Ana"), Some("Bea")] {
                t += 100_000;
                two(t);
                for name in ["Ana", "Bea"] {
                    with(name, |st| (st.paid, st.active_spec.rate_usd) = (false, 300));
                }
                if let Some(name) = own {
                    let i = if name == "Ana" { 1 } else { 2 };
                    sim::as_model(i, LUCIA_MODEL_KEY);
                    with(name, |st| st.active_spec.model_key = LUCIA_MODEL_KEY);
                }
                sim::set_mission(Some(true));
                for i in 0..40 {
                    crate::mission::tick(t + 300 + i * 100);
                    crate::cash::pump_locked(t + 300 + i * 100);
                    pump(t + 300 + i * 100);
                }
                assert_eq!(names(), [own.map(|n| (n, Stage::With)), None], "{own:?}");
                assert_eq!((sim::wallet::cash(), sim::wallet::asked(), crate::cash::owed()), (1_000, 0, 0));
            }
        });
    }

    fn trio_pack() {
        crate::packs().lock().unwrap().push(crate::pack::AnimPack {
            id: "threesome_mff".into(), name: "Trio".into(), anchor_type: "trio_mff".into(),
            first_person_pack: false, stages: vec![],
        });
    }
    fn hired_spec(display_name: &'static str) -> CompanionSpec {
        CompanionSpec {
            display_name, model_key: sim::HER_KEY, outfit_id: None, requires_pipework: false, is_mandy_bootycall: false, rate_usd: 120,
            ..CompanionSpec::mandy()
        }
    }
    /// `two`, but one of them is the Mandy of the phone and the other one is hired. `(Mandy's ped, the other one's name, ped)`.
    fn two_with_mandy(t: u64, first: bool) -> (usize, &'static str, usize) {
        two(t);
        let (was, i, other, o) = if first { ("Ana", 1, "Bea", 2) } else { ("Bea", 2, "Ana", 1) };
        sim::as_model(i, MANDY_MODEL_KEY);
        with(was, |st| {
            st.active_spec = CompanionSpec { requires_pipework: false, ..CompanionSpec::mandy() };
            (st.adopted_world_ped, st.street, st.paid) = (false, None, false);
        });
        with(other, |st| (st.paid, st.active_spec.rate_usd) = (false, 120));
        sim::wallet::plant(1_000);
        pump(t + 300);
        assert_eq!((stage("Mandy"), stage(other)), (Stage::With, Stage::With));
        assert_eq!(names()[usize::from(!first)], Some(("Mandy", Stage::With)));
        (i, other, o)
    }

    /// Invited by phone: she takes a place like anybody else, first or second, and nobody is the third.
    #[test]
    fn mandy_by_phone_takes_one_of_the_two_places() {
        sim::isolated("bootycall::two_tests::mandy_by_phone_takes_one_of_the_two_places", || {
            setup();
            trio_pack();
            let (mandy, ana, cleo) = (CompanionSpec::mandy(), hired_spec("Ana"), hired_spec("Cleo"));
            const FULL: &str = "You already have two people with you.";
            for (n, (one, two, third)) in [(mandy, ana, cleo), (ana, mandy, cleo), (ana, cleo, mandy)].into_iter().enumerate() {
                fresh(1_000_000 + n as u64 * 100_000);
                for spec in [one, two] {
                    assert_eq!(may_invite(&spec), Ok(()), "{n}: {}", spec.display_name);
                    request_start_companion(spec);
                }
                let asked = || {
                    let st = STATE.lock().unwrap();
                    [st.pending_spec, st.second.as_ref().unwrap().pending_spec].map(|s| s.unwrap().display_name)
                };
                assert_eq!(asked(), [one.display_name, two.display_name]);
                assert_eq!(may_invite(&third), Err(FULL.to_owned()));
                request_start_companion(third);
                assert_eq!(asked(), [one.display_name, two.display_name], "{n}");
            }
        });
    }

    /// Her words, her bikini and nothing to pay are hers, and the other one's are the other one's, in either order.
    #[test]
    fn mandy_first_or_second_each_keeps_what_is_hers() {
        sim::isolated("bootycall::two_tests::mandy_first_or_second_each_keeps_what_is_hers", || {
            setup();
            for (n, first) in [true, false].into_iter().enumerate() {
                let (i, other, o) = two_with_mandy(1_000_000 + n as u64 * 100_000, first);
                // No animations for three: each of them alone.
                crate::packs().lock().unwrap().clear();
                assert_eq!(try_trio_group(), Some(None));
                assert_eq!(try_outfit_row_of(sim::ped(i)), Some(Some("Have Sex (Her Bikini)")));
                assert_eq!(try_outfit_row_of(sim::ped(o)), Some(Some("Have Sex (Her Outfit)")));
                assert_eq!(resolve_prompt_partner(sim::ped(i)), ("Mandy", true, false));
                assert_eq!(resolve_prompt_partner(sim::ped(o)), (other, false, false));
                // With them, the three of them, whichever is chosen.
                trio_pack();
                assert!([i, o].iter().all(|&p| in_trio_group(sim::ped(p))));
                assert_eq!(trio_for(sim::ped(i)).unwrap().unwrap().ped, sim::ped(o));
                assert_eq!(trio_for(sim::ped(o)).unwrap().unwrap().ped, sim::ped(i));
                // A third one, by phone or in the street.
                assert!(may_invite(&hired_spec("Cleo")).is_err());
                sim::set_present(3, true);
                assert!(may_adopt(sim::ped(3), "Cleo").is_err());
                sim::set_present(3, false);
                // After a scene, her message is only for one that she was in.
                for (peds, hers) in [(vec![o], false), (vec![i], true), (vec![i, o], true)] {
                    let peds: Vec<usize> = peds.into_iter().map(sim::ped).collect();
                    on_scene_started_with(&peds);
                    let said = logged(|| on_scene_stopped(true));
                    assert_eq!(said.iter().any(|l| l.contains("posted Mandy post-hangout")), hers, "first={first} {said:?}");
                }
                assert_eq!(sim::wallet::asked(), 0);
            }
        });
    }

    /// Sent home, one or both: only the one who was hired is paid, once, and whoever stays goes on.
    #[test]
    fn mandy_and_the_other_one_are_sent_home_apart() {
        sim::isolated("bootycall::two_tests::mandy_and_the_other_one_are_sent_home_apart", || {
            setup();
            trio_pack();
            let mut t = 1_000_000;
            for first in [true, false] {
                for mandy_goes in [true, false] {
                    t += 100_000;
                    let (i, other, o) = two_with_mandy(t, first);
                    let what = format!("first={first}, mandy_goes={mandy_goes}");
                    let ((goes, g), (stays, s)) = if mandy_goes { (("Mandy", i), (other, o)) } else { ((other, o), ("Mandy", i)) };
                    let paid = |goes: &str| if goes == "Mandy" { 0 } else { 120 };
                    send_home_of(sim::ped(g));
                    pump(t + 400);
                    assert_eq!((stage(goes), stage(stays)), (Stage::Dismissing, Stage::With), "{what}");
                    assert_eq!(sim::wallet::cash(), 1_000 - paid(goes), "{what}");
                    // While the Mandy of the phone is still there, the one at home has no options.
                    let hers = Some(Err("Mandy: she is with him already, on the way or going home"));
                    assert_eq!(try_room_at_mandys(), hers, "{what}");
                    sim::set_pos(g, 100.0);
                    pump(t + 600);
                    assert_eq!(names(), [Some((stays, Stage::With)), None], "{what}");
                    assert_eq!(try_room_at_mandys(), if mandy_goes { Some(Ok(())) } else { hers }, "{what}");
                    // There is room for one again.
                    assert_eq!(may_invite(&hired_spec("Cleo")), Ok(()), "{what}");
                    send_home_of(sim::ped(s));
                    pump(t + 800);
                    sim::set_pos(s, 100.0);
                    pump(t + 1_000);
                    assert_eq!((names(), try_idle()), ([None, None], Some(true)), "{what}");
                    assert_eq!(try_room_at_mandys(), Some(Ok(())), "{what}");
                    assert_eq!((sim::wallet::cash(), sim::wallet::asked()), (880, 1), "{what}: only the other one, once");
                }
                // Both at once.
                t += 100_000;
                two_with_mandy(t, first);
                request_dismiss_all_followers();
                pump(t + 400);
                assert_eq!((names(), try_room_at_mandys()), ([None, None], Some(Ok(()))));
                assert_eq!((sim::wallet::cash(), sim::wallet::asked()), (880, 1));
            }
        });
    }

    /// A mission begins: both leave, unpaid, and nobody is invited while it is on.
    #[test]
    fn a_mission_takes_mandy_and_the_other_one() {
        sim::isolated("bootycall::two_tests::a_mission_takes_mandy_and_the_other_one", || {
            setup();
            trio_pack();
            for (n, first) in [true, false].into_iter().enumerate() {
                let t = 1_000_000 + n as u64 * 100_000;
                two_with_mandy(t, first);
                sim::set_mission(Some(true));
                for i in 0..40 {
                    crate::mission::tick(t + 400 + i * 100);
                    crate::cash::pump_locked(t + 400 + i * 100);
                    pump(t + 400 + i * 100);
                }
                assert_eq!((names(), try_idle()), ([None, None], Some(true)), "first={first}");
                assert_eq!((sim::wallet::cash(), sim::wallet::asked(), crate::cash::owed()), (1_000, 0, 0));
                assert!(crate::mission::refuses("Mandy"));
            }
        });
    }

    #[test]
    fn dismiss_all_charges_each_her_own_price() {
        sim::isolated("bootycall::two_tests::dismiss_all_charges_each_her_own_price", || {
            setup();
            two(1_000_000);
            with("Ana", |st| (st.paid, st.active_spec.rate_usd) = (false, 300));
            with("Bea", |st| (st.paid, st.active_spec.rate_usd) = (false, 120));
            request_dismiss_all_followers();
            pump(1_000_300);
            assert_eq!((sim::wallet::cash(), sim::wallet::asked()), (580, 2));
            assert_eq!(STATE.lock().unwrap().pending_cash_verify.iter().flatten().map(|v| v.deducted_usd).collect::<Vec<_>>(), [300, 120]);
            assert!(has_script_work());
            let said = logged(|| pump(1_000_800));
            assert_eq!(said.iter().filter(|l| l.contains("verified post-dismissal payment")).count(), 2, "{said:#?}");
            assert!(!has_script_work());
            assert_eq!((sim::wallet::cash(), sim::wallet::asked()), (580, 2));
        });
    }

    /// Ana vanishes in the middle of a scene for three. Whichever is first, the script thread or the end of the scene, Bea
    /// follows again.
    #[test]
    fn one_vanishes_in_a_scene_and_the_other_gets_out_of_it() {
        sim::isolated("bootycall::two_tests::one_vanishes_in_a_scene_and_the_other_gets_out_of_it", || {
            setup();
            let mut t = 1_000_000;
            for (gone, stays, g, s) in [("Ana", "Bea", 1, 2), ("Bea", "Ana", 2, 1)] {
                for pump_first in [true, false] {
                    t += 100_000;
                    two(t);
                    on_scene_started_with(&[sim::ped(0), sim::ped(1), sim::ped(2)]);
                    crate::SCENE_ACTIVE.store(true, Ordering::Release);
                    pump(t + 300);
                    assert_eq!((stage(gone), stage(stays)), (Stage::InScene, Stage::InScene));
                    sim::take_calls();
                    sim::set_present(g, false);
                    if pump_first {
                        pump(t + 400);
                        assert_eq!(names(), [Some((stays, Stage::InScene)), None]);
                        assert!(IN_BOOTYCALL_SCENE.load(Ordering::Acquire));
                    }
                    crate::SCENE_ACTIVE.store(false, Ordering::Release);
                    on_scene_stopped(false);
                    pump(t + 500);
                    pump(t + 700);
                    assert_eq!(names(), [Some((stays, Stage::With)), None], "{gone} {pump_first}");
                    assert_eq!(following_companion_name(sim::ped(s)), Some(stays));
                    assert!(sim::take_calls().contains(&Call::Block(s, true)));
                    assert!(protected(s) && !protected(g));
                }
            }
        });
    }

    #[test]
    fn who_is_with_him_goes_first() {
        sim::isolated("bootycall::two_tests::who_is_with_him_goes_first", || {
            setup();
            two(1_000_000);
            // Ana is on the way only; Bea is with him.
            with("Ana", |st| st.phase = Phase::ApproachingPickup { blip_id: 0, started_ms: 1_000_000 });
            with("Ana", |st| st.active_spec.pickup_pos = Vec3::new(3_000.0, 0.0, 5.0));
            pump(1_000_300);
            assert_eq!(names(), [Some(("Bea", Stage::With)), Some(("Ana", Stage::Coming))]);
            assert_eq!(active_companion_ped(), Some(sim::ped(2)));
            assert_eq!(companions()[1].unwrap().id, None);
            // The same rank: nobody moves, however often.
            two(1_100_000);
            (1_100_300..1_103_000).step_by(100).for_each(pump);
            assert_eq!(names(), [Some(("Ana", Stage::With)), Some(("Bea", Stage::With))]);
            // Ana goes home: Bea is first in the same round.
            send_companion_home();
            pump(1_103_100);
            assert_eq!(names(), [Some(("Bea", Stage::With)), Some(("Ana", Stage::Dismissing))]);
            assert!(is_companion(sim::ped(2)) && !is_companion(sim::ped(1)));
            assert!(is_dismissing_ped(sim::ped(1), entity_handle(sim::ped(1)).unwrap()));
            assert!(!protected(1) && protected(2) && profile(2));
        });
    }

    #[test]
    fn the_prompts_are_about_the_nearest_and_do_not_change() {
        sim::isolated("bootycall::two_tests::the_prompts_are_about_the_nearest_and_do_not_change", || {
            setup();
            two(1_000_000);
            let mut t = 1_000_300;
            let mut rounds = |home: Option<&str>| {
                for _ in 0..20 {
                    t += 100;
                    pump(t);
                    assert_eq!(sim_prompts::others(), home.map(|n| format!("Send {n} Home")).into_iter().collect::<Vec<_>>());
                    assert_eq!(DISMISS_PROMPT_VISIBLE.load(Ordering::Relaxed), home.is_some());
                }
            };
            rounds(Some("Ana"));
            sim::set_pos(1, 9.0);
            sim::set_pos(2, 2.0);
            rounds(Some("Bea"));
            // Both too far.
            sim::set_pos(2, 9.0);
            rounds(None);
            sim::set_pos(1, 1.0);
            rounds(Some("Ana"));
            // Ana goes home; nothing of hers is left on screen, and then it is Bea's.
            with("Ana", |st| st.pending_dismiss = true);
            rounds(None);
            sim::set_pos(2, 2.0);
            rounds(Some("Bea"));
            // In a scene there is none.
            on_scene_started_with(&[sim::ped(2)]);
            rounds(None);
        });
    }

    /// H1: "Send Bea Home" on the prompt sends Bea home and charges her price, also when Ana is the first. The custom
    /// key, with no prompt on screen, is about the nearest one too.
    #[test]
    fn send_home_sends_home_the_one_the_prompt_names() {
        sim::isolated("bootycall::two_tests::send_home_sends_home_the_one_the_prompt_names", || {
            setup();
            for (t, key) in [(1_000_000, false), (2_000_000, true)] {
                two(t);
                with("Ana", |st| (st.paid, st.active_spec.rate_usd) = (false, 300));
                with("Bea", |st| (st.paid, st.active_spec.rate_usd) = (false, 120));
                let cash = sim::wallet::cash();
                // Bea is the nearer one; with the key, both are too far for any prompt.
                sim::set_pos(1, 9.0);
                sim::set_pos(2, if key { 6.0 } else { 2.0 });
                (1..=3).for_each(|i| pump(t + 300 + i * 100));
                assert_eq!(names()[0].unwrap().0, "Ana", "Ana is still the first");
                if key {
                    assert!(sim_prompts::others().is_empty() && !DISMISS_PROMPT_VISIBLE.load(Ordering::Relaxed));
                    tick_frame(false, false, false, false, true);
                } else {
                    assert_eq!(sim_prompts::others(), ["Send Bea Home"]);
                    tick_frame(false, true, false, false, false);
                }
                pump(t + 800);
                assert_eq!((stage("Ana"), stage("Bea")), (Stage::With, Stage::Dismissing), "key={key}");
                assert_eq!(sim::wallet::cash(), cash - 120, "only Bea's price, once (key={key})");
                pump(t + 900);
                assert_eq!(sim::wallet::cash(), cash - 120);
            }
        });
    }

    /// H1 (the rest, review F0-e point 2): a round that cannot read the group paints nothing. The prompt of the round
    /// before stays on screen, and its key still acts on who it names, even if the other one is nearer by then.
    #[test]
    fn a_round_that_paints_nothing_keeps_who_the_prompt_names() {
        sim::isolated("bootycall::two_tests::a_round_that_paints_nothing_keeps_who_the_prompt_names", || {
            setup();
            let t = 1_000_000;
            two(t);
            with("Ana", |st| (st.paid, st.active_spec.rate_usd) = (false, 300));
            with("Bea", |st| (st.paid, st.active_spec.rate_usd) = (false, 120));
            let cash = sim::wallet::cash();
            sim::set_pos(1, 9.0);
            sim::set_pos(2, 2.0);
            (1..=3).for_each(|i| pump(t + 300 + i * 100));
            assert_eq!(sim_prompts::others(), ["Send Bea Home"]);
            // Ana is the nearer one now, but in this round the packs are in use and the group cannot be read.
            sim::set_pos(1, 1.0);
            {
                let _in_use = crate::packs().lock().unwrap();
                pump(t + 800);
            }
            assert_eq!(sim_prompts::others(), ["Send Bea Home"], "still the prompt of the round before");
            tick_frame(false, true, false, false, false);
            pump(t + 900);
            assert_eq!((stage("Ana"), stage("Bea")), (Stage::With, Stage::Dismissing));
            assert_eq!(sim::wallet::cash(), cash - 120, "only Bea's price");
        });
    }

    /// H2: the one whose clothes did not come back goes home and pays, and the other one stays.
    #[test]
    fn who_cannot_be_dressed_goes_home_alone() {
        sim::isolated("bootycall::two_tests::who_cannot_be_dressed_goes_home_alone", || {
            setup();
            two(1_000_000);
            with("Ana", |st| (st.paid, st.active_spec.rate_usd) = (false, 300));
            with("Bea", |st| (st.paid, st.active_spec.rate_usd) = (false, 120));
            let cash = sim::wallet::cash();
            crate::undress::send_home_undressed(sim::ped(2));
            pump(1_000_300);
            assert_eq!((stage("Ana"), stage("Bea")), (Stage::With, Stage::Dismissing));
            assert_eq!(sim::wallet::cash(), cash - 120);
        });
    }

    /// H3: somebody asked again while she is still going home takes her own place back, not the free one as well:
    /// by phone (Lucia, the same model and name) or met again in the street (the same ped).
    #[test]
    fn asked_again_while_leaving_takes_back_her_own_place() {
        sim::isolated("bootycall::two_tests::asked_again_while_leaving_takes_back_her_own_place", || {
            setup();
            for (t, by_phone) in [(1_000_000, true), (2_000_000, false)] {
                fresh(t);
                meet(false, 1, "Ana");
                pump(t + 100);
                assert_eq!(names(), [Some(("Ana", Stage::With)), None]);
                send_home_of(sim::ped(1));
                pump(t + 200);
                assert_eq!(names(), [Some(("Ana", Stage::Dismissing)), None]);
                if by_phone {
                    with("Ana", |st| (st.active_spec.model_key, st.active_spec.display_name) = (LUCIA_MODEL_KEY, "Lucia"));
                    let lucia = CompanionSpec {
                        display_name: "Lucia",
                        model_key: LUCIA_MODEL_KEY,
                        outfit_id: None,
                        requires_pipework: false,
                        is_mandy_bootycall: false,
                        ..CompanionSpec::mandy()
                    };
                    request_start_companion(lucia);
                } else {
                    request_adopt_live_companion(sim::ped(1), "Ana", false);
                }
                let st = STATE.lock().unwrap();
                assert!(st.second.is_none(), "the same person never takes the second place as well (phone={by_phone})");
                assert!(st.pending_start || st.pending_adopt.is_some_and(|a| a.0 == sim::ped(1)), "phone={by_phone}");
            }
        });
    }

    /// H8: the option off with two here: no message is sent that would be turned down after a yes. With one, as ever.
    #[test]
    fn with_the_option_off_and_two_here_nobody_is_asked() {
        sim::isolated("bootycall::two_tests::with_the_option_off_and_two_here_nobody_is_asked", || {
            setup();
            let spec = CompanionSpec { display_name: "Cleo", requires_pipework: false, is_mandy_bootycall: false, ..CompanionSpec::mandy() };
            two(1_000_000);
            option(false);
            pump(1_000_300);
            assert!(two_way());
            assert!(may_invite(&spec).is_err());
            assert!(may_adopt(sim::ped(3), "Cleo").is_err());
            // Back to one, and the option still off: as before.
            with("Bea", |st| st.pending_dismiss = true);
            pump(1_000_400);
            sim::set_pos(2, 100.0);
            pump(1_000_600);
            pump(1_000_800);
            assert!(!two_way());
            assert!(may_invite(&spec).is_ok() && may_adopt(sim::ped(3), "Cleo").is_ok());
        });
    }

    /// Review F0-e point 4: if whether Lucia or Jason follows him cannot be read at the moment of sending, nobody is
    /// invited (it could make three behind him). Once it can be read, as ever.
    #[test]
    fn a_busy_partner_lock_invites_nobody() {
        sim::isolated("bootycall::two_tests::a_busy_partner_lock_invites_nobody", || {
            setup();
            let spec = CompanionSpec { display_name: "Cleo", requires_pipework: false, is_mandy_bootycall: false, ..CompanionSpec::mandy() };
            fresh(1_000_000);
            crate::packs().lock().unwrap().push(crate::pack::AnimPack {
                id: "threesome_mff".into(), name: "Trio".into(), anchor_type: "trio_mff".into(),
                first_person_pack: false, stages: vec![],
            });
            meet(false, 1, "Ana");
            pump(1_000_100);
            assert!(may_invite(&spec).is_ok());
            {
                let _busy = JOINED.lock().unwrap();
                assert!(may_invite(&spec).is_err());
            }
            assert!(may_invite(&spec).is_ok());
        });
    }

    /// H9: sending one home does not leave the other without her route: Bea is on the way to her pick-up.
    #[test]
    fn sending_one_home_keeps_the_route_of_the_other() {
        extern "win64" fn route(id: *const i32, _color: u32) {
            note(format!("route {}", unsafe { *id }));
        }
        sim::isolated("bootycall::two_tests::sending_one_home_keeps_the_route_of_the_other", || {
            setup();
            plant("RVA_MAP_SET_BLIP_ROUTE", route as *const () as usize);
            two(1_000_000);
            with("Bea", |st| {
                st.phase = Phase::ApproachingPickup { blip_id: 77, started_ms: 1_000_000 };
                st.active_spec.pickup_pos = Vec3::new(3_000.0, 0.0, 5.0);
            });
            pump(1_000_300);
            icons();
            send_home_of(sim::ped(1));
            pump(1_000_400);
            let seen = icons();
            let cleared = seen.iter().rposition(|s| s == "no route").expect("Ana's route is cleared");
            assert_eq!(seen[cleared + 1..].iter().filter(|s| s.starts_with("route")).collect::<Vec<_>>(), ["route 77"], "{seen:?}");
            assert_eq!(stage("Ana"), Stage::Dismissing);
        });
    }

    #[test]
    fn alone_beside_lucia_it_is_the_same_prompt() {
        sim::isolated("bootycall::two_tests::alone_beside_lucia_it_is_the_same_prompt", || {
            setup();
            std::thread::sleep(std::time::Duration::from_millis(250));
            let mut seen = Vec::new();
            for on in [false, true] {
                fresh(1_000_000);
                option(on);
                sim::set_present(1, false);
                sim::set_present(2, false);
                sim::as_model(3, LUCIA_MODEL_KEY);
                sim::set_present(3, true);
                for (i, x) in [2.0, 2.0, 2.0, 20.0, 20.0].into_iter().enumerate() {
                    sim::set_pos(3, x);
                    LAST_PARTNER_SCAN_MS.store(0, Ordering::Relaxed);
                    tick_frame(false, false, false, false, false);
                    pump(1_000_300 + i as u64 * 100);
                    seen.push((sim_prompts::others(), CRIB_PROMPTS_VISIBLE.load(Ordering::Relaxed), HAS_SCRIPT_WORK.load(Ordering::Relaxed), nearby_partner_name(sim::ped(3))));
                }
            }
            assert_eq!(seen[0].0, ["Spend Time With Lucia"]);
            assert!(seen[4].0.is_empty() && !seen[4].1);
            assert_eq!(seen[..5], seen[5..]);
            assert_eq!(resolve_prompt_partner(sim::ped(3)), ("Lucia", false, false));
        });
    }

    #[test]
    fn either_is_known_by_name() {
        sim::isolated("bootycall::two_tests::either_is_known_by_name", || {
            setup();
            two(1_000_000);
            sim::as_model(3, LUCIA_MODEL_KEY);
            sim::set_present(3, true);
            for (i, name) in [(1, "Ana"), (2, "Bea")] {
                assert_eq!(following_companion_name(sim::ped(i)), Some(name));
                assert_eq!(try_following_companion_name(sim::ped(i)), Some(Some(name)));
                assert_eq!(resolve_prompt_partner(sim::ped(i)), (name, false, false));
                assert_eq!(try_outfit_row_of(sim::ped(i)), Some(Some("Have Sex (Her Outfit)")));
            }
            assert_eq!(resolve_prompt_partner(sim::ped(3)), ("Lucia", false, false));
            assert_eq!((following_companion_name(sim::ped(3)), try_following_companion_name(sim::ped(3))), (None, Some(None)));
            with("Bea", |st| st.active_spec.male_nude_profile = Some(crate::undress::MaleNudeProfile::caucasian()));
            pump(1_000_300);
            assert_eq!(try_outfit_row_of(sim::ped(2)), Some(Some("Have Sex (Keep Outfits)")));
            assert_eq!(try_outfit_row_of(sim::ped(1)), Some(Some("Have Sex (Her Outfit)")));
            assert_eq!(companions().map(|m| m.unwrap().sex), [ActorRole::Female, ActorRole::Male]);
            // Somebody else in her place in memory is nobody.
            sim::reuse_slot(2);
            assert_eq!((following_companion_name(sim::ped(2)), companions()[1], is_companion(sim::ped(2))), (None, None, false));
            // The state is in use: no name, and no waiting.
            let st = STATE.lock().unwrap();
            assert_eq!((try_following_companion_name(sim::ped(1)), try_outfit_row_of(sim::ped(1))), (None, None));
            assert_eq!(active_companion_ped(), Some(sim::ped(1)));
            assert!(is_companion(sim::ped(1)));
            drop(st);
            // A late payment is the one of the person it is about.
            with("Bea", |st| st.paid = false);
            with("Ana", |st| st.paid = false);
            settled(with("Bea", |st| st.phase.tracked_mandy().unwrap().1));
            assert_eq!((with("Ana", |st| st.paid), with("Bea", |st| st.paid)), (false, true));
        });
    }

    #[test]
    fn every_stage_and_every_kind() {
        let at = Vec3::ZERO;
        let (mandy, mandy_handle, blip_id, crib_blip_id, group) = (1, 2, 0, 0, None);
        for (phase, stage) in [
            (Phase::Idle, Stage::Idle),
            (Phase::ApproachingPickup { blip_id, started_ms: 0 }, Stage::Coming),
            (
                Phase::StreamingModel { mode: SpawnMode::PickupAtMandyHouse, spawn_pos: at, blip_id, started_ms: 0, look_checked: false, pipework_look: None, look_wait_start_ms: 0 },
                Stage::Coming,
            ),
            (Phase::PickupWait { mandy, mandy_handle, blip_id, started_ms: 0, last_blip_ms: 0 }, Stage::PickupWait),
            (Phase::Following { mandy, mandy_handle, blip_id, crib_blip_id, group, last_blip_ms: 0, last_log_ms: 0 }, Stage::With),
            (Phase::InScene { mandy, mandy_handle, blip_id, crib_blip_id, group }, Stage::InScene),
            (
                Phase::Dismissing { mandy, mandy_handle, started_ms: 0, nav_target: None, despawn_at_target: false, wandering: false, last_task_ms: 0 },
                Stage::Dismissing,
            ),
        ] {
            assert_eq!(stage_of(&phase), stage);
            assert_eq!(member_of(&phase, &CompanionSpec::mandy()).is_none(), stage == Stage::Idle);
        }
        assert_eq!(kind_of(&CompanionSpec::mandy()), Kind::Mandy);
        for (i, m) in crate::phone::story_males().iter().enumerate() {
            assert_eq!(kind_of(&m.to_companion_spec(i)), Kind::Story);
        }
        // The first one of that list is no client.
        for i in 1..crate::fappages::FAPPAGES_LUCIA_CLIENT_ADS.len() {
            for vip in [false, true] {
                assert_eq!(kind_of(&crate::fappages::lucia_client_ad_to_companion_spec(i, vip)), Kind::Client);
            }
        }
        let pester = crate::pester::PESTER_PROFILES.iter().chain(&crate::pester::PESTER_MALE_PROFILES).enumerate().map(|(i, p)| p.to_companion_spec(i));
        let fappages = crate::fappages::FAPPAGES_ADS.iter().chain(&crate::fappages::FAPPAGES_MALE_ADS).enumerate().map(|(i, p)| p.to_companion_spec(i));
        let mut n = 0;
        for spec in pester.chain(fappages) {
            assert_eq!(kind_of(&spec), Kind::Companion, "{}", spec.display_name);
            assert_ne!(spec.model_key, JASON_MODEL_KEY, "{}", spec.display_name);
            n += 1;
        }
        assert!(n > 40);
        // The hidden second Jason of that table is nobody of the story.
        assert_eq!(kind_of(&CompanionSpec { model_key: JASON_MODEL_KEY, is_mandy_bootycall: false, ..CompanionSpec::mandy() }), Kind::Companion);
    }

    /// The option is switched while somebody is there.
    #[test]
    fn switching_the_option_loses_nobody() {
        sim::isolated("bootycall::two_tests::switching_the_option_loses_nobody", || {
            setup();
            fresh(1_000_000);
            option(false);
            request_adopt_live_companion(sim::ped(1), "Ana", false);
            pump(1_000_100);
            assert_eq!(active_companion_ped(), Some(sim::ped(1)));
            option(true);
            // Not even one round of the script thread later.
            assert_eq!((active_companion_ped(), following_companion_name(sim::ped(1))), (Some(sim::ped(1)), Some("Ana")));
            pump(1_000_300);
            option(false);
            assert_eq!((active_companion_ped(), following_companion_name(sim::ped(1))), (Some(sim::ped(1)), Some("Ana")));
            pump(1_000_500);
            assert!(!STATE.lock().unwrap().wide && protected(1));
            // Off with two: the second is looked after until she is gone, and then all is as with one.
            two(1_100_000);
            option(false);
            pump(1_100_300);
            assert_eq!(names(), [Some(("Ana", Stage::With)), Some(("Bea", Stage::With))]);
            with("Bea", |st| st.pending_dismiss = true);
            pump(1_100_400);
            assert_eq!(stage("Bea"), Stage::Dismissing);
            sim::set_pos(2, 100.0);
            pump(1_100_600);
            assert_eq!(names(), [Some(("Ana", Stage::With)), None]);
            assert!(!two_way() && protected(1) && !protected(2));
            pump(1_100_800);
            assert!(!STATE.lock().unwrap().wide);
            assert_eq!(active_companion_ped(), Some(sim::ped(1)));
        });
    }

    /// A scene that ends and another that begins, or the other way round, before the script thread has seen any of it.
    #[test]
    fn a_scene_right_after_another() {
        sim::isolated("bootycall::two_tests::a_scene_right_after_another", || {
            setup();
            let mut t = 1_000_000;
            for with_two in [false, true] {
                t += 100_000;
                if with_two {
                    two(t);
                } else {
                    fresh(t);
                    meet(false, 1, "Ana");
                    pump(t + 200);
                    crate::SCENE_ACTIVE.store(false, Ordering::Release);
                }
                let start = || if with_two { on_scene_started_with(&[sim::ped(0), sim::ped(1), sim::ped(2)]) } else { on_scene_started() };
                let all = |s: Stage| assert_eq!(names(), [Some(("Ana", s)), with_two.then_some(("Bea", s))]);
                start();
                crate::SCENE_ACTIVE.store(true, Ordering::Release);
                pump(t + 300);
                all(Stage::InScene);
                sim::take_calls();
                on_scene_stopped(false);
                start();
                STATE.lock().unwrap().each(|st| assert!(!st.pending_exit_scene && st.pending_enter_scene && st.participa));
                for i in 0..5 {
                    pump(t + 400 + i * 100);
                    all(Stage::InScene);
                }
                assert_eq!(sim::take_calls(), [], "nobody is told to follow");
                assert!(STATE.lock().unwrap().participa);
                // The end of that one counts.
                crate::SCENE_ACTIVE.store(false, Ordering::Release);
                on_scene_stopped(false);
                pump(t + 1_000);
                all(Stage::With);
                // On and off.
                start();
                on_scene_stopped(false);
                pump(t + 1_200);
                all(Stage::With);
                assert!(!STATE.lock().unwrap().participa);
            }
        });
    }

    #[test]
    fn only_who_takes_part_is_in_the_scene() {
        sim::isolated("bootycall::two_tests::only_who_takes_part_is_in_the_scene", || {
            setup();
            two(1_000_000);
            // Nobody of ours: nothing.
            on_scene_started_with(&[sim::ped(0), sim::ped(3)]);
            assert!(!IN_BOOTYCALL_SCENE.load(Ordering::Acquire));
            on_scene_started_with(&[sim::ped(0), sim::ped(2)]);
            crate::SCENE_ACTIVE.store(true, Ordering::Release);
            pump(1_000_300);
            assert_eq!((stage("Ana"), stage("Bea")), (Stage::With, Stage::InScene));
            assert_eq!((with("Ana", |st| st.participa), with("Bea", |st| st.participa)), (false, true));
            // Lost in the middle: nothing of the scene is left in the place.
            sim::set_pos(1, 500.0);
            pump(1_000_500);
            assert_eq!(names(), [Some(("Bea", Stage::InScene)), None]);
            STATE.lock().unwrap().pending_exit_scene = true;
            sim::set_present(2, false);
            pump(1_000_700);
            let st = STATE.lock().unwrap();
            assert!(!st.participa && !st.pending_enter_scene && !st.pending_exit_scene);
            drop(st);
            // It ends with nobody of ours in it.
            on_scene_stopped(true);
            assert!(!STATE.lock().unwrap().pending_exit_scene);
        });
    }

    /// Off and with one person the field is written and nothing asks for it: the end that is waiting is not taken back.
    #[test]
    fn off_the_scene_is_as_ever() {
        sim::isolated("bootycall::two_tests::off_the_scene_is_as_ever", || {
            setup();
            fresh(1_000_000);
            option(false);
            request_adopt_live_companion(sim::ped(1), "Ana", false);
            pump(1_000_100);
            on_scene_started();
            pump(1_000_200);
            assert!(STATE.lock().unwrap().participa);
            on_scene_stopped(false);
            on_scene_started();
            let st = STATE.lock().unwrap();
            assert!(st.pending_exit_scene && st.pending_enter_scene && st.participa);
            drop(st);
            pump(1_000_300);
            assert_eq!(stage("Ana"), Stage::With);
            // The option goes on before the script thread has seen it: she is in the scene.
            on_scene_stopped(false);
            pump(1_000_400);
            on_scene_started();
            pump(1_000_500);
            on_scene_stopped(false);
            on_scene_started();
            option(true);
            pump(1_000_600);
            assert_eq!(stage("Ana"), Stage::InScene);
        });
    }

    fn client(name: &str, usd: u32) {
        with(name, |st| {
            st.active_spec.is_paying_client = true;
            st.active_spec.rate_usd = usd;
        });
    }

    #[test]
    fn the_client_pays_wherever_he_is() {
        sim::isolated("bootycall::two_tests::the_client_pays_wherever_he_is", || {
            setup();
            let owed = || std::mem::take(&mut STATE.lock().unwrap().pending_client_credits).into_iter().map(|c| (c.client_name, c.amount_usd)).collect::<Vec<_>>();
            two(1_000_000);
            assert!(!is_paying_client_active_fast() && active_paying_client().is_none());
            assert!(!credit_paying_client_cash(50, "TIP", true, false, false));
            client("Bea", 400);
            pump(1_000_300);
            // With the state in use too.
            let st = STATE.lock().unwrap();
            assert!(is_paying_client_active_fast());
            drop(st);
            assert_eq!(active_paying_client().map(|c| (c.0, c.1, c.2, c.4)), Some((sim::ped(2), "Bea", 400, false)));
            assert_eq!(try_outfit_row_of(sim::ped(2)), Some(None));
            assert!(credit_paying_client_cash(50, "TIP", true, false, false));
            assert_eq!(owed(), [("Bea", 50)]);
            // By ped: nobody pays for somebody else.
            assert!(!credit_paying_client_cash_from(sim::ped(1), 60, "TIP", true, false, false));
            assert!(!credit_paying_client_cash_from(0, 60, "TIP", true, false, false));
            assert!(credit_paying_client_cash_from(sim::ped(2), 60, "TIP", true, false, false));
            assert_eq!(owed(), [("Bea", 60)]);
            // Two clients: the first one, unless it is said which.
            client("Ana", 200);
            pump(1_000_500);
            assert!(credit_paying_client_cash(70, "TIP", true, false, false));
            assert!(credit_paying_client_cash_from(sim::ped(2), 400, "PAY", false, true, false));
            assert!(!credit_paying_client_cash_from(sim::ped(2), 400, "PAY", false, true, false), "once");
            assert!(credit_paying_client_cash_from(sim::ped(1), 200, "PAY", false, true, false));
            assert_eq!(owed(), [("Ana", 70), ("Bea", 400), ("Ana", 200)]);
            mark_apt_lap_upsell_scene_pending();
            assert_eq!((with("Ana", |st| st.client_upsell_scene_pending), with("Bea", |st| st.client_upsell_scene_pending)), (true, false));
            // He left in the middle of the dance: nobody pays in his place, nor does whoever is in his place in memory.
            sim::reuse_slot(2);
            assert!(!credit_paying_client_cash_from(sim::ped(2), 60, "TIP", true, false, false));
            pump(1_000_700);
            assert!(!credit_paying_client_cash_from(sim::ped(2), 60, "TIP", true, false, false));
            assert_eq!(owed(), []);
            // Off and with one, the same as without saying who.
            option(false);
            pump(1_000_900);
            assert!(credit_paying_client_cash_from(sim::ped(2), 80, "TIP", true, false, false));
            assert_eq!(owed(), [("Ana", 80)]);
        });
    }

    #[test]
    fn who_took_part_pays() {
        sim::isolated("bootycall::two_tests::who_took_part_pays", || {
            setup();
            let mut t = 1_000_000;
            for (peds, normal, pays) in [
                (&[0, 1, 2][..], true, &[("Ana", 200), ("Bea", 400)][..]),
                (&[0, 2], true, &[("Bea", 400)]),
                (&[0, 1], true, &[("Ana", 200)]),
                (&[0, 1, 2], false, &[]),
            ] {
                t += 100_000;
                two(t);
                client("Ana", 200);
                client("Bea", 400);
                on_scene_started_with(&peds.iter().map(|&i| sim::ped(i)).collect::<Vec<_>>());
                on_scene_stopped(normal);
                let st = STATE.lock().unwrap();
                assert_eq!(st.pending_client_credits.iter().map(|c| (c.client_name, c.amount_usd)).collect::<Vec<_>>(), pays, "{peds:?} {normal}");
            }
        });
    }

    #[test]
    fn who_waits_in_the_queue_is_counted_and_cancelled() {
        sim::isolated("bootycall::two_tests::who_waits_in_the_queue_is_counted_and_cancelled", || {
            setup();
            let queue = |met: bool| {
                fresh(1_000_000);
                sim::set_present(3, true);
                let one = if met { Invite::Met { ped: sim::ped(3), name: "Eva", is_club: true } } else { Invite::Phone(CompanionSpec { display_name: "Eva", ..CompanionSpec::mandy() }) };
                crate::undress::protect_companion(sim::ped(3));
                STATE.lock().unwrap().inbox.push(one);
                assert_eq!((try_idle(), try_company()), (Some(false), Some("Eva")));
            };
            for met in [false, true] {
                for cancel in [request_dismiss_all_followers as fn(), request_abort] {
                    queue(met);
                    cancel();
                    // At once, without waiting for the script thread.
                    assert_eq!((try_idle(), try_company()), (Some(true), Some("nobody")));
                    assert_eq!(protected(3), !met, "{met}");
                }
            }
            // One who is about to come in the second place counts too.
            two(1_100_000);
            with("Bea", |st| st.phase = Phase::Idle);
            with("Bea", |st| st.pending_adopt = Some((sim::ped(3), "Eva", false)));
            request_dismiss_all_followers();
            assert!(with("Bea", |st| st.pending_adopt.is_none()));
        });
    }

    /// Without another one, and without the option, it is what it always was: only one is protected.
    #[test]
    fn protecting_someone_keeps_who_is_there() {
        sim::isolated("bootycall::two_tests::protecting_someone_keeps_who_is_there", || {
            setup();
            fresh(1_000_000);
            for (on, both) in [(false, false), (true, true)] {
                option(on);
                crate::undress::set_protected_companion_ped(0);
                protect_person(sim::ped(1));
                protect_person(sim::ped(2));
                assert_eq!((protected(1), protected(2)), (both, true));
                unprotect_person(sim::ped(2));
                assert_eq!((protected(1), protected(2)), (both, false));
            }
            // The option goes off, but the second is still there.
            two(1_100_000);
            option(false);
            unprotect_person(sim::ped(2));
            assert!(protected(1) && !protected(2));
            assert!(following_partner().is_none());
        });
    }
}

/// Test helpers for other files. Kept after the code of the game, in a test module, so that the adults-only meta-test
/// (`adult.rs`) never counts them as a way in.
#[cfg(test)]
pub(crate) mod sim_two {
    use super::*;

    /// For the tests of other files: the option on, a pack for Jason and two women, and "Ana" (ped 1, at 1.5 m) and "Bea"
    /// (ped 2, at 1.8 m) met in the street and following the player, Ana first.
    pub fn sim_two_with_him(t: u64) {
        crate::ENABLE_TRIO.store(true, Ordering::Release);
        crate::packs().lock().unwrap().push(crate::pack::AnimPack {
            id: "threesome_mff".into(), name: "Trio".into(), anchor_type: "trio_mff".into(),
            first_person_pack: false, stages: vec![],
        });
        crate::sim::set_mission(Some(false));
        crate::street_follow::set_enabled(true);
        for (i, at) in [(1, 1.5), (2, 1.8)] {
            crate::sim::set_present(i, true);
            crate::sim::set_pos(i, at);
        }
        request_adopt_live_companion(crate::sim::ped(1), "Ana", false);
        for i in 0..3 {
            unsafe { pump_script_thread_locked(t + i * 200) };
        }
        request_adopt_live_companion(crate::sim::ped(2), "Bea", false);
        for i in 3..6 {
            unsafe { pump_script_thread_locked(t + i * 200) };
        }
        // With Strangers on, the names are the ones it gives them: who is who is told by the ped.
        let who = companions().map(|m| m.map(|m| (m.id.map(|id| id.ped), m.stage)));
        let (a, b) = (crate::sim::ped(1), crate::sim::ped(2));
        assert_eq!(who, [Some((Some(a), Stage::With)), Some((Some(b), Stage::With))]);
    }
}
