//! Fork, tests only: a stand-in for the game in memory. The functions the mod calls at fixed addresses are
//! replaced by small ones that keep a simple world (peds, one car, prompts) and write down each call, so
//! the real pumps run whole. It shows what the mod asks for, not how the game answers.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};

use crate::math::{Vec3, pack_world_pos};
use crate::rva::*;

const IMAGE: usize = 0x0ADD_0000;
/// Above this the addresses in `rva.rs` are data.
const CODE_END: usize = 0x0640_0000;
const STRIDE: usize = 0x2000;
/// As many as fit before the car.
const PEDS: usize = 8;
/// Same as the private ones in `rva.rs`.
const MAP_COUNT: usize = 0x076D_5CD4;
const MAP_BUCKETS: usize = 0x076D_5CD8;
const IN_USE: usize = 0x076D_5CC0;
const RECORDS: usize = 0x076D_5C98;
const REC_STRIDE: usize = 0x076D_5CA0;
pub const HER_KEY: u64 = 0x1234_5678_9ABC;

#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    Block(usize, bool),
    Face(usize),
    Wander(usize),
    /// Told to stand where she is.
    Still(usize),
    Clear(usize),
    /// Her main task is taken away, unlike with `Clear`.
    Stop(usize),
    Nav(usize),
    Enter(usize, i32),
    Leave(usize),
    /// Told to drive around.
    Drive(usize),
    Join(usize),
    Anim(usize),
    Create(u32),
    /// Put on a seat, or somewhere else.
    Seat(usize, i32),
    Move(usize),
    /// Health set for someone, the meter of an ability slot too.
    Health(usize, i32),
    Meter(usize, i32),
}

/// What the game's data says about someone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Data {
    Adult,
    ChildClass,
    ChildFlag,
    ChildRig(u32),
    RefusedModel,
    Animal,
    NoPerson,
    NoRig,
    NoModel,
}
/// Everyone who must be turned away.
pub const REFUSED: [Data; 9] = [
    Data::ChildClass,
    Data::ChildFlag,
    Data::ChildRig(0x4B81_4698),
    Data::ChildRig(0x26C2_DCED),
    Data::RefusedModel,
    Data::Animal,
    Data::NoPerson,
    Data::NoRig,
    Data::NoModel,
];

static CALLS: Mutex<Vec<Call>> = Mutex::new(Vec::new());
static POOL: AtomicUsize = AtomicUsize::new(0);
static VEH: AtomicUsize = AtomicUsize::new(0);
static MEM: AtomicUsize = AtomicUsize::new(0);
static IDLE_LOADED: AtomicBool = AtomicBool::new(false);
const REC_H: usize = 0x1_5000;
const GENS: usize = 0x1_6000;
/// A model record and a body component for each ped.
const OWN_REC: usize = 0x2_0000;
const INFO: usize = 0x3_0000;
static BLOCKED: [AtomicBool; PEDS] = [const { AtomicBool::new(false) }; PEDS];
static DEAD: [AtomicBool; PEDS] = [const { AtomicBool::new(false) }; PEDS];
static IN_CAR: [AtomicBool; PEDS] = [const { AtomicBool::new(false) }; PEDS];
/// Who is on seat -1, 0, 1 and 2 of the car.
static SEATS: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
/// Handed out seats are taken, or the game does nothing.
static SEATING: AtomicBool = AtomicBool::new(true);
static ON_FIRE: AtomicBool = AtomicBool::new(false);
static KNOCKED_OUT: AtomicBool = AtomicBool::new(false);
static HEALTH: AtomicU32 = AtomicU32::new(40);
/// How full each meter is, in hundredths, and how many there are.
static METERS: [AtomicU32; 2] = [const { AtomicU32::new(20) }; 2];
static SLOTS_THERE: AtomicUsize = AtomicUsize::new(2);
static TASK: [AtomicU32; PEDS] = [const { AtomicU32::new(0) }; PEDS];

fn calls() -> MutexGuard<'static, Vec<Call>> {
    CALLS.lock().unwrap_or_else(|e| e.into_inner())
}
fn log(c: Call) {
    calls().push(c);
}
pub fn take_calls() -> Vec<Call> {
    std::mem::take(&mut *calls())
}
pub fn ped(i: usize) -> usize {
    POOL.load(Ordering::Relaxed) + i * STRIDE
}
fn idx(p: usize) -> usize {
    (p - POOL.load(Ordering::Relaxed)) / STRIDE
}
fn by_handle(h: u32) -> usize {
    (h & 0xFF) as usize
}
pub fn blocked(i: usize) -> bool {
    BLOCKED[i].load(Ordering::Relaxed)
}
pub fn task(i: usize) -> u32 {
    TASK[i].load(Ordering::Relaxed)
}
/// The task ran out or the game dropped it.
pub fn end_task(i: usize) {
    TASK[i].store(0, Ordering::Relaxed);
}
static WALKS: [AtomicBool; PEDS] = [const { AtomicBool::new(false) }; PEDS];
static TURN_ENDS: AtomicBool = AtomicBool::new(false);
/// She is on a walk of her own. It goes on under any order to turn or play a clip until her main task is
/// taken away, and comes back when she has nothing to do.
pub fn set_walking(i: usize) {
    WALKS[i].store(true, Ordering::Relaxed);
}
/// Whether a turn is over as soon as she faces him.
pub fn set_turn_ends(on: bool) {
    TURN_ENDS.store(on, Ordering::Relaxed);
}
pub fn x(i: usize) -> f32 {
    entity_world_pos(ped(i)).unwrap().x
}
/// Time passes for her: 1.5 m/s while she walks.
pub fn step(i: usize, ms: u64) {
    if task(i) == 0 || task(i) == 0xFFFF {
        set_walking(i);
    }
    if WALKS[i].load(Ordering::Relaxed) {
        set_pos(i, x(i) + 1.5 * ms as f32 / 1_000.0);
    }
    if task(i) == TASK_ID_TURN_TO_FACE_ENTITY && TURN_ENDS.load(Ordering::Relaxed) {
        end_task(i);
    }
}
extern "win64" fn stop(r: *const usize) {
    let i = idx(unsafe { from_ref(r) });
    TASK[i].store(0, Ordering::Relaxed);
    WALKS[i].store(false, Ordering::Relaxed);
    log(Call::Stop(i));
}
pub fn set_dead(i: usize, v: bool) {
    DEAD[i].store(v, Ordering::Relaxed);
}
pub fn set_in_car(i: usize, v: bool) {
    IN_CAR[i].store(v, Ordering::Relaxed);
}
pub fn set_pos(i: usize, x: f32) {
    unsafe { *((ped(i) + ENT_POS_OFF) as *mut [u32; 4]) = pack_world_pos(Vec3::new(x, 0.0, 5.0)) };
}
/// Anywhere in the world.
pub fn set_at(i: usize, at: Vec3) {
    unsafe { *((ped(i) + ENT_POS_OFF) as *mut [u32; 4]) = pack_world_pos(at) };
}
/// Another entity takes her place in memory.
pub fn reuse_slot(i: usize) {
    unsafe { *((ped(i) + ENT_HANDLE_OFF) as *mut u32) += 0x100 };
}

fn info_at(i: usize) -> usize {
    MEM.load(Ordering::Relaxed) + INFO + i * 0x1000
}
/// Writes `data` into a model record, starting from an adult's.
fn write_model(rec: usize, data: Data) {
    unsafe {
        put(rec + MI_KEY64_OFF, if data == Data::RefusedModel { crate::adult::REFUSED_MODELS[10] } else { HER_KEY });
        put(rec + MI_SPECIES_OFF, if data == Data::Animal { 0x1234u32 } else { PED_SPECIES_HUMAN });
        put(rec + crate::adult::MI_RIG_OFF, match data {
            Data::ChildRig(r) => r,
            Data::NoRig => 0,
            _ => 0x1111_2222u32,
        });
        put(rec + crate::adult::MI_AGE_FLAGS_OFF, if data == Data::ChildFlag { 3u8 } else { 2 });
    }
}
/// Gives ped `i` a model record of its own with `data`.
pub fn set_data(i: usize, data: Data) {
    let rec = MEM.load(Ordering::Relaxed) + OWN_REC + i * 0x1000;
    write_model(rec, data);
    unsafe {
        let shared = MEM.load(Ordering::Relaxed) + REC_H;
        put(ped(i) + ENT_MODEL_INFO_OFF, match data {
            Data::NoModel => 0,
            Data::Adult | Data::ChildClass | Data::NoPerson => shared,
            _ => rec,
        });
        put(info_at(i) + crate::adult::REQ_INFO_AGE_CLASS_OFF, if data == Data::ChildClass { 1u32 } else { 3 });
        put(info_at(i), u32::from(data != Data::NoPerson));
    }
}
/// The model everyone of her kind is made from.
pub fn set_model(data: Data) {
    write_model(MEM.load(Ordering::Relaxed) + REC_H, data);
}
pub fn set_model_key(key: u64) {
    unsafe {
        put(MEM.load(Ordering::Relaxed) + REC_H + MI_KEY64_OFF, key);
        put(MEM.load(Ordering::Relaxed) + 0x1_8000 + 8, key);
    }
}
/// The player's model: Lucia's, or Jason's as at first.
pub fn play_as(key: u64) {
    unsafe {
        let d = MEM.load(Ordering::Relaxed);
        put(d + 0x1_4000 + MI_KEY64_OFF, key);
        put(d + 0x1_8000, key);
    }
}
pub fn set_class(i: usize, class: u32) {
    unsafe { put(info_at(i) + crate::adult::REQ_INFO_AGE_CLASS_OFF, class) };
}
/// Jason looks towards her side of the line they stand on.
pub fn look_at_her() {
    unsafe {
        put(ped(0) + ENT_RIGHT_OFF + 4, -1.0f32);
        put(ped(0) + ENT_FWD_OFF + 4, 0.0f32);
    }
}
/// A man, or a woman as at first.
pub fn set_male(i: usize, on: bool) {
    unsafe { put(info_at(i) + REQ_INFO_GENDER_FLAGS_OFF, if on { 8u8 } else { 0 }) };
}
/// The car is one a client may have.
pub fn set_car_model() {
    let rec = mem(0x1000);
    unsafe {
        put(rec + MI_KEY64_OFF, 0x77u64);
        put(rec + MI_BB_MIN_OFF, [-1.0f32, -2.2, 0.0]);
        put(rec + MI_BB_MAX_OFF, [1.0f32, 2.2, 1.5]);
        put(car() + ENT_MODEL_INFO_OFF, rec);
    }
}
pub fn set_present(i: usize, on: bool) {
    unsafe { put(MEM.load(Ordering::Relaxed) + GENS + i * 4, u32::from(on)) };
}
pub fn set_idle_loaded(on: bool) {
    IDLE_LOADED.store(on, Ordering::Relaxed);
}
extern "win64" fn req_info(h: u32) -> usize {
    let at = info_at(by_handle(h));
    if unsafe { *(at as *const u32) } != 0 { at } else { 0 }
}
extern "win64" fn script_handler() -> usize {
    MEM.load(Ordering::Relaxed)
}
extern "win64" fn dict_loaded(_h: u32) -> u8 {
    IDLE_LOADED.load(Ordering::Relaxed) as u8
}
extern "win64" fn clip(_d: u32, _c: u32, _n: u32) -> usize {
    MEM.load(Ordering::Relaxed)
}
extern "win64" fn anim(r: *const usize, _p: usize) {
    let i = idx(unsafe { from_ref(r) });
    TASK[i].store(TASK_ID_SCRIPTED_ANIM, Ordering::Relaxed);
    log(Call::Anim(i));
}
extern "win64" fn params_init(p: *mut u32, number: *const u32, _m: usize) {
    unsafe { *p.add(4) = *number };
}
extern "win64" fn create(p: *const u32) -> usize {
    log(Call::Create(unsafe { *p.add(4) }));
    0
}

static FOCUS: AtomicUsize = AtomicUsize::new(usize::MAX);
static HELD: AtomicBool = AtomicBool::new(true);
static ARMED: AtomicBool = AtomicBool::new(false);
/// Who the player holds the focus on, if anybody.
pub fn set_focus(who: Option<usize>) {
    FOCUS.store(who.unwrap_or(usize::MAX), Ordering::Relaxed);
}
/// He holds the focus and there is nobody.
pub fn set_focus_on_nobody() {
    FOCUS.store(usize::MAX - 1, Ordering::Relaxed);
}
/// The game names whoever he passes as the target even when the focus is not held.
pub fn set_held(on: bool) {
    HELD.store(on, Ordering::Relaxed);
}
pub fn set_armed(on: bool) {
    ARMED.store(on, Ordering::Relaxed);
}
extern "win64" fn focus_held(_p: u8) -> u8 {
    (HELD.load(Ordering::Relaxed) && FOCUS.load(Ordering::Relaxed) != usize::MAX) as u8
}
extern "win64" fn focus_target(_p: u8, out: *mut EntityRef16, _a: u8, _b: u8) -> u8 {
    let i = FOCUS.load(Ordering::Relaxed);
    if i >= PEDS {
        return 0;
    }
    let to_ref: extern "win64" fn(usize, *mut EntityRef16, u32) = unsafe { std::mem::transmute(base() + RVA_ENTITY_TO_REF16) };
    to_ref(ped(i), out, 2);
    1
}
extern "win64" fn armed(_ped: usize, _f: u32) -> u8 {
    ARMED.load(Ordering::Relaxed) as u8
}

/// `[item, variant, _, slot]` of everything each ped wears, and what the game has loaded. A request builds the
/// ped again from the pieces that are loaded at that moment and says nothing about the rest: that is what the
/// log of 22 December shows (28 pieces, 24 after the restore).
struct Wardrobe {
    worn: [Vec<[u32; 4]>; PEDS],
    unloaded: Vec<u32>,
    /// Left out of the next request that asks for them, though loaded.
    refused: Vec<u32>,
    /// Loaded, and left out of every request.
    never: Vec<u32>,
    /// Number of the look the unloaded pieces come with.
    look_of: u32,
    req: (usize, Vec<u32>, Vec<[u32; 2]>),
    requests: usize,
    looks: usize,
}
static WARDROBE: Mutex<Wardrobe> = Mutex::new(Wardrobe {
    worn: [const { Vec::new() }; PEDS],
    unloaded: Vec::new(),
    refused: Vec::new(),
    never: Vec::new(),
    look_of: 0,
    req: (0, Vec::new(), Vec::new()),
    requests: 0,
    looks: 0,
});
static SLOTS: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());
static WORN_MEM: AtomicUsize = AtomicUsize::new(0);
const WORN_STRIDE: usize = 0x4000;
const LOOKS: u32 = 6;

fn wardrobe() -> MutexGuard<'static, Wardrobe> {
    WARDROBE.lock().unwrap_or_else(|e| e.into_inner())
}
fn write_worn(i: usize, list: &[[u32; 4]]) {
    let v = WORN_MEM.load(Ordering::Relaxed) + i * WORN_STRIDE;
    unsafe {
        put(v + 0x160, list.len() as u32);
        for (n, p) in list.iter().enumerate() {
            let page = v + 0x1000 + n / 3 * 0x80;
            put(v + 0x168 + n / 3 * 8, page);
            put(page + n % 3 * 0x28 + 8, v + 0x3000 + n * 16);
            put(v + 0x3000 + n * 16, *p);
        }
    }
}
pub fn set_worn(i: usize, list: &[[u32; 4]]) {
    SLOTS.lock().unwrap().extend(list.iter().map(|p| (p[0], p[3])));
    wardrobe().worn[i] = list.to_vec();
    write_worn(i, list);
}
pub fn worn_items(i: usize) -> Vec<u32> {
    let mut v: Vec<u32> = wardrobe().worn[i].iter().map(|p| p[0]).collect();
    v.sort_unstable();
    v
}
/// The game drops these; they come back with look number `look`, or never for `u32::MAX`.
pub fn unload(items: &[u32], look: u32) {
    let mut w = wardrobe();
    w.unloaded = items.to_vec();
    w.look_of = look;
}
pub fn refuse_once(items: &[u32]) {
    wardrobe().refused = items.to_vec();
}
pub fn never_put(items: &[u32]) {
    wardrobe().never = items.to_vec();
}
/// `(requests, looks loaded)` so far.
pub fn wardrobe_use() -> (usize, usize) {
    let w = wardrobe();
    (w.requests, w.looks)
}
extern "win64" fn item_def(_k: u8, item: u32) -> usize {
    usize::from(!wardrobe().unloaded.contains(&item))
}
extern "win64" fn default_look(out: *mut u32, _model: u32, idx: u32) {
    unsafe { out.write_unaligned(0x100 + idx % LOOKS) };
}
extern "win64" fn load_look(_out: usize, _model: u32, look: *const u32, _f: u8) {
    let mut w = wardrobe();
    w.looks += 1;
    if w.look_of != u32::MAX && unsafe { *look } == 0x100 + w.look_of {
        w.unloaded.clear();
    }
}
extern "win64" fn ped_comp(_h: u32) -> usize {
    WORN_MEM.load(Ordering::Relaxed)
}
extern "win64" fn req_alloc(id: *mut u32, _t: usize, _f: u8) {
    unsafe { *id = 1 };
}
extern "win64" fn req_attach(p: usize, _r: u32) {
    wardrobe().req = (idx(p), Vec::new(), Vec::new());
}
extern "win64" fn req_remove(item: u32, _r: u32) {
    wardrobe().req.1.push(item);
}
extern "win64" fn req_add(pair: *const [u32; 2], _r: u32, _a: u32, _b: u32) {
    wardrobe().req.2.push(unsafe { *pair });
}
extern "win64" fn req_submit(_r: u32, _m: u8, _a: usize, _b: usize) {
    let mut w = wardrobe();
    w.requests += 1;
    let (i, off, on) = std::mem::take(&mut w.req);
    let mut list = std::mem::take(&mut w.worn[i]);
    list.retain(|p| !off.contains(&p[0]) && !w.unloaded.contains(&p[0]));
    for [item, variant] in on {
        if w.unloaded.contains(&item) || w.refused.contains(&item) || w.never.contains(&item) || list.iter().any(|p| p[0] == item) {
            continue;
        }
        let slot = SLOTS.lock().unwrap().iter().find(|s| s.0 == item).map_or(0x7777, |s| s.1);
        list.push([item, variant, 0, slot]);
    }
    w.refused.clear();
    drop(w);
    if RIVALS.load(Ordering::Relaxed) {
        crate::undress::hook_req_apply(ped(i), 1, &list as *const Vec<[u32; 4]> as usize, 0);
        return;
    }
    game_dresses(ped(i), &list);
}

/// Another mod with a hook where people are dressed, there before ours.
static RIVALS: AtomicBool = AtomicBool::new(false);
/// What it puts on whoever is dressed, whatever was asked for.
static RIVAL_LOOK: Mutex<Option<Vec<[u32; 4]>>> = Mutex::new(None);

extern "win64" fn game_dresses(p: usize, look: *const Vec<[u32; 4]>) -> u8 {
    let list = unsafe { &*look }.clone();
    write_worn(idx(p), &list);
    wardrobe().worn[idx(p)] = list;
    1
}
extern "win64" fn rival_dresses(p: usize, look: *const Vec<[u32; 4]>) -> u8 {
    let own = RIVAL_LOOK.lock().unwrap().clone();
    game_dresses(p, own.as_ref().map_or(look, |l| l))
}
extern "win64" fn req_apply(p: usize, _r: u32, look: usize, _f: usize) -> u8 {
    crate::undress::hook_apply_outfit(p, look, 0, 0, 0, 0, 0, 0)
}
/// `known`: the game's function is the one of this version.
pub fn rivals(hooked: bool, known: bool) {
    let at = base() + RVA_APPLY_OUTFIT;
    let rest = at + ENTRY_APPLY_OUTFIT.len();
    unsafe {
        std::ptr::copy_nonoverlapping(ENTRY_APPLY_OUTFIT.as_ptr(), at as *mut u8, ENTRY_APPLY_OUTFIT.len());
        // Undoes what the entry did and goes on in `game_dresses`.
        put(rest, [0x48u8, 0x89, 0xCE, 0x49, 0x89, 0xD6, 0x8B, 0x0D, 0, 0, 0, 0]);
        put(rest + 12, [0x48u8, 0x89, 0xF1, 0x4C, 0x89, 0xF2, 0x48, 0x81, 0xC4, 8, 1, 0, 0]);
        put(rest + 25, [0x5Bu8, 0x5D, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F]);
        put(rest + 37, [0x48u8, 0xB8]);
        put(rest + 39, game_dresses as usize);
        put(rest + 47, [0xFFu8, 0xE0]);
        if !known {
            put(rest, 0x90u8);
        }
    }
    if hooked {
        plant(RVA_APPLY_OUTFIT, rival_dresses as usize);
    }
    crate::clothes_guard::before_hook(base());
    crate::undress::ORIG_APPLY_OUTFIT.store(if hooked { rival_dresses as usize } else { game_dresses as usize }, Ordering::Release);
    crate::undress::ORIG_REQ_APPLY.store(req_apply as usize, Ordering::Release);
    RIVALS.store(true, Ordering::Relaxed);
}
pub fn rival_look(look: Option<&[[u32; 4]]>) {
    *RIVAL_LOOK.lock().unwrap() = look.map(<[_]>::to_vec);
}
/// The game or another mod dresses ped `i`. Whether it was let through.
pub fn somebody_dresses(i: usize, look: &[[u32; 4]]) -> bool {
    SLOTS.lock().unwrap().extend(look.iter().map(|p| (p[0], p[3])));
    let look = look.to_vec();
    crate::undress::hook_apply_outfit(ped(i), &look as *const Vec<[u32; 4]> as usize, 0, 0, 0, 0, 0, 0) != 0
}

extern "win64" fn zero() -> usize {
    0
}
extern "win64" fn to_ref(p: usize, out: *mut usize, _k: u32) {
    unsafe { *out = p };
}
unsafe fn from_ref(r: *const usize) -> usize {
    unsafe { *r }
}
extern "win64" fn dead(h: u32) -> u8 {
    DEAD[by_handle(h)].load(Ordering::Relaxed) as u8
}
extern "win64" fn vehicle_of(h: u32) -> usize {
    if IN_CAR[by_handle(h)].load(Ordering::Relaxed) { VEH.load(Ordering::Relaxed) } else { 0 }
}
pub fn car() -> usize {
    VEH.load(Ordering::Relaxed)
}
/// `None`: nobody sits there.
pub fn set_seat(seat: i32, who: Option<usize>) {
    if let Some(i) = who {
        set_in_car(i, true);
    }
    SEATS[(seat + 1) as usize].store(who.map_or(0, ped), Ordering::Relaxed);
}
/// As the lock of a scene leaves them: on no seat.
pub fn off_the_seats() {
    for s in &SEATS {
        let p = s.swap(0, Ordering::Relaxed);
        if p != 0 {
            set_in_car(idx(p), false);
        }
    }
}
pub fn set_seating(on: bool) {
    SEATING.store(on, Ordering::Relaxed);
}
pub fn set_on_fire(on: bool) {
    ON_FIRE.store(on, Ordering::Relaxed);
}
pub fn set_knocked_out(on: bool) {
    KNOCKED_OUT.store(on, Ordering::Relaxed);
}
pub fn set_car_up(z: f32) {
    unsafe { put(car() + ENT_UP_OFF + 8, z) };
}
pub fn set_car_pos(x: f32) {
    unsafe { *((car() + ENT_POS_OFF) as *mut [u32; 4]) = pack_world_pos(Vec3::new(x, 0.0, 5.0)) };
}
pub fn set_car_there(on: bool) {
    unsafe { put(car() + ENT_HANDLE_OFF, if on { 0x110u32 } else { 0x999 }) };
}
/// `(health, meters)` in hundredths.
pub fn bars() -> (u32, [u32; 2]) {
    (HEALTH.load(Ordering::Relaxed), [0, 1].map(|i: usize| METERS[i].load(Ordering::Relaxed)))
}
pub fn set_bars(health: u32, meters: u32, slots: usize) {
    HEALTH.store(health, Ordering::Relaxed);
    METERS.iter().for_each(|m| m.store(meters, Ordering::Relaxed));
    SLOTS_THERE.store(slots, Ordering::Relaxed);
}
static CONTROLS: AtomicUsize = AtomicUsize::new(0);
static OFF: Mutex<Vec<u16>> = Mutex::new(Vec::new());
const ENTRY: usize = 0x160;
/// An entry made by `plant_pad_controls`, or the bare number, which is odd.
extern "win64" fn control_entry(table: usize, _slot: u8, id: u16, _flag: u8) -> usize {
    let n = unsafe { ((base() + 0x0AB7_7B90 + 0x44) as *const u32).read_unaligned() } as usize;
    (0..n)
        .map(|i| table + i * ENTRY)
        .find(|e| unsafe { ((e + 0x12C) as *const u16).read_unaligned() } == id)
        .unwrap_or(table + usize::from(id))
}
/// Controls as the game has them, each with the physical inputs that set it off.
pub fn plant_pad_controls(list: &[(u16, &[u32])]) {
    let table = CONTROLS.load(Ordering::Relaxed);
    for (i, (id, params)) in list.iter().enumerate() {
        let (e, p) = (table + i * ENTRY, mem(0x100));
        for (k, v) in params.iter().enumerate() {
            unsafe { put(p + k * 4, *v) };
        }
        unsafe {
            put(e + 0x12C, *id);
            put(e + 0x1C, params.len() as u32);
            put(e + 0x20, p);
        }
    }
    unsafe { put(base() + 0x0AB7_7B90 + 0x44, list.len() as u32) };
}
extern "win64" fn control_off(_map: usize, entry: usize, why: *const u32, related: u8) {
    assert_eq!((unsafe { *why }, related), (0x47, 0));
    let at = entry - CONTROLS.load(Ordering::Relaxed);
    let id = if at % 2 == 0 { unsafe { ((entry + 0x12C) as *const u16).read_unaligned() } } else { at as u16 };
    OFF.lock().unwrap().push(id);
}
/// The game's controls, which can be switched off for a frame.
pub fn plant_controls() {
    let table = mem(0x2_0000);
    CONTROLS.store(table, Ordering::Relaxed);
    unsafe { put(base() + 0x0AB7_7B90 + 0x48, table) };
    plant(0x0501_BDD0, control_entry as *const () as usize);
    plant(0x0198_C900, control_off as *const () as usize);
}
/// Runs the control update of one frame: what the mod switched off in it.
pub fn controls_off() -> Vec<u16> {
    crate::mandy_sink::hook_control_update();
    std::mem::take(&mut *OFF.lock().unwrap())
}
static ON: Mutex<Vec<u16>> = Mutex::new(Vec::new());
extern "win64" fn all_off(_map: usize, why: *const u32) {
    assert_eq!(unsafe { *why }, 0x47);
    ON.lock().unwrap().clear();
}
extern "win64" fn control_on(_map: usize, c: *const [u8; 4]) {
    let [lo, hi, flag, last] = unsafe { *c };
    assert!(flag != 0 && last == 0);
    ON.lock().unwrap().push(u16::from_le_bytes([lo, hi]));
}
extern "win64" fn look_id(_map: usize, out: *mut [u8; 4], hash: u32) {
    let [lo, hi] = (hash as u16 | 1).to_le_bytes();
    unsafe { *out = [lo, hi, 1, 0] };
}
/// The game's calls that switch every control off and one of them on again.
pub fn plant_looks() {
    plant(0x00B1_B050, look_id as *const () as usize);
    plant(0x0000_8E10, all_off as *const () as usize);
    plant(0x01AC_AC90, control_on as *const () as usize);
}
/// Runs the control update of one frame of a scene: what is on again after everything was switched off.
pub fn controls_on() -> Vec<u16> {
    ON.lock().unwrap().clear();
    crate::mandy_sink::hook_control_update();
    ON.lock().unwrap().clone()
}
/// The game's calls where the mod looks for them.
pub fn plant_calls() {
    for (at, to) in sim_calls() {
        let mut c = [0xE8u8, 0, 0, 0, 0];
        c[1..].copy_from_slice(&((to as i64 - at as i64 - 5) as i32).to_le_bytes());
        unsafe { put(base() + at, c) };
    }
}
extern "win64" fn seat_manager(_h: u32) -> usize {
    MEM.load(Ordering::Relaxed)
}
extern "win64" fn in_seat(_m: usize, seat: u32) -> usize {
    SEATS.get(seat as usize).map_or(0, |s| s.load(Ordering::Relaxed))
}
extern "win64" fn into_seat(p: usize, _v: *const usize, seat: i32) {
    log(Call::Seat(idx(p), seat));
    if SEATING.load(Ordering::Relaxed) {
        set_seat(seat, Some(idx(p)));
    }
}
extern "win64" fn move_to(r: *const usize) {
    log(Call::Move(idx(unsafe { from_ref(r) })));
}
extern "win64" fn on_fire(_r: *const usize) -> u8 {
    ON_FIRE.load(Ordering::Relaxed) as u8
}
extern "win64" fn knocked_out(_p: usize) -> u8 {
    KNOCKED_OUT.load(Ordering::Relaxed) as u8
}
extern "win64" fn health_now(_r: *const usize) -> i32 {
    HEALTH.load(Ordering::Relaxed) as i32
}
extern "win64" fn health_max(_p: usize) -> i32 {
    100
}
extern "win64" fn health_set(r: *const usize, to: i32) {
    log(Call::Health(idx(unsafe { from_ref(r) }), to));
    HEALTH.store(to as u32, Ordering::Relaxed);
}
extern "win64" fn ability_of(_p: usize) -> usize {
    let at = MEM.load(Ordering::Relaxed) + 0x1_9800;
    for i in 0..2 {
        unsafe { put(at + 0x70 + i * 8, if i < SLOTS_THERE.load(Ordering::Relaxed) { at } else { 0 }) };
    }
    at
}
extern "win64" fn meter(_p: usize, i: i32) -> f32 {
    METERS[i as usize].load(Ordering::Relaxed) as f32
}
extern "win64" fn meter_set(p: usize, i: i32, share: f32) {
    log(Call::Meter(idx(p), i));
    METERS[i as usize].store((share * 100.0) as u32, Ordering::Relaxed);
}
static NO_BLOCKING: AtomicU32 = AtomicU32::new(0);
/// The next `n` times nobody has what blocks his reactions.
pub fn refuse_blocking(n: u32) {
    NO_BLOCKING.store(n, Ordering::Relaxed);
}
extern "win64" fn blocking_comp(h: u32) -> usize {
    if NO_BLOCKING.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1)).is_ok() {
        return 0;
    }
    0x10_0000 + by_handle(h)
}
extern "win64" fn set_blocking(comp: usize, on: u8, _: u32, _: f32, _: u8) {
    let i = comp - 0x10_0000;
    BLOCKED[i].store(on != 0, Ordering::Relaxed);
    log(Call::Block(i, on != 0));
}
extern "win64" fn face(r: *const usize, _e: usize, _ms: i32) {
    let i = idx(unsafe { from_ref(r) });
    TASK[i].store(TASK_ID_TURN_TO_FACE_ENTITY, Ordering::Relaxed);
    log(Call::Face(i));
}
extern "win64" fn still(r: *const usize, ms: i32) {
    assert_eq!(ms, -1);
    let i = idx(unsafe { from_ref(r) });
    TASK[i].store(TASK_ID_STAND_STILL, Ordering::Relaxed);
    log(Call::Still(i));
}
/// The game's bytes where they are looked at, and behind the beginning of the function a way to `still`.
pub fn plant_stand_still() {
    for (rva, bytes) in STAND_STILL_SIM {
        for (i, b) in bytes.iter().enumerate() {
            unsafe { put(base() + rva + i, *b) };
        }
    }
    // Undoes `push rsi, rdi, rbp, rbx; sub rsp, 0x68`.
    let back = [0x48u8, 0x83, 0xC4, 0x68, 0x5B, 0x5D, 0x5F, 0x5E];
    let at = RVA_TASK_STAND_STILL + STAND_STILL_SIM[2].1.len();
    unsafe { put(base() + at, back) };
    plant(at + back.len(), still as usize);
}
/// The game's mission byte; `None`: its function is another one.
pub fn set_mission(on: Option<bool>) {
    let (at, flag) = (base() + RVA_MISSION_FLAG_SETTER, base() + 0x9E4_0E38);
    let to = |end: usize| ((flag - at - end) as u32).to_le_bytes();
    unsafe {
        put(at, [0x38u8, 0x0D]);
        put(at + 2, to(6));
        put(at + 6, [0x74u8, 0x06, 0x88, 0x0D]);
        put(at + 10, to(14));
        put(at + 14, if on.is_some() { 0xC3u8 } else { 0x90 });
        put(flag, u8::from(on == Some(true)));
    }
}
pub fn set_paused(on: bool) {
    unsafe { put(base() + RVA_TIMER_PAUSE_COUNTS, u64::from(on)) };
}
pub fn set_phone(on: bool) {
    let m = MEM.load(Ordering::Relaxed) + 0x1_9000;
    unsafe {
        put(m + 0x20, m + 0x100);
        put(m + 0x28, 1u16);
        put(m + 0x100, CELLPHONE_APP_HASH);
        put(m + 0x108, m + 0x200);
        put(m + 0x200 + 0x3A, if on { 2u8 } else { 0 });
        put(base() + RVA_UIAPP_MGR_PTR, m);
    }
}
extern "win64" fn wander(r: *const usize, _h: f32, _f: u32) {
    let i = idx(unsafe { from_ref(r) });
    TASK[i].store(0xFFFF, Ordering::Relaxed);
    log(Call::Wander(i));
}
extern "win64" fn clear(p: usize) {
    TASK[idx(p)].store(0, Ordering::Relaxed);
    log(Call::Clear(idx(p)));
}
extern "win64" fn nav(r: *const usize) {
    let i = idx(unsafe { from_ref(r) });
    TASK[i].store(0x41, Ordering::Relaxed);
    log(Call::Nav(i));
}
extern "win64" fn enter(r: *const usize, _v: *const usize, _t: i32, seat: i32, _s: f32, _f: u32) {
    let i = idx(unsafe { from_ref(r) });
    TASK[i].store(TASK_ID_ENTER_VEHICLE, Ordering::Relaxed);
    log(Call::Enter(i, seat));
}
extern "win64" fn leave(r: *const usize) {
    let i = idx(unsafe { from_ref(r) });
    TASK[i].store(0x35, Ordering::Relaxed);
    log(Call::Leave(i));
}
extern "win64" fn drive(r: *const usize) {
    log(Call::Drive(idx(unsafe { from_ref(r) })));
}
extern "win64" fn task_status(r: *const usize, id: u32) -> i32 {
    if TASK[idx(unsafe { from_ref(r) })].load(Ordering::Relaxed) == id { 1 } else { 7 }
}
/// The player's group, and one that somebody else leads with the player in it.
const GROUP: [u64; 2] = [0, 0x5_0001];
const HERS: [u64; 2] = [0, 0x5_0002];
static LEADER: AtomicUsize = AtomicUsize::new(0);
static NO_GROUP: AtomicBool = AtomicBool::new(false);
/// Only what `set_in_group` says: `Join` does not put anybody in it.
static IN_GROUP: [AtomicBool; PEDS] = [const { AtomicBool::new(false) }; PEDS];
static GROUP_READS: AtomicUsize = AtomicUsize::new(0);
pub fn set_in_group(i: usize, on: bool) {
    IN_GROUP[i].store(on, Ordering::Relaxed);
}
/// Whether the game gives a group at all.
pub fn set_player_group(on: bool) {
    NO_GROUP.store(!on, Ordering::Relaxed);
}
/// Ped `i` leads a group and the player is in it, instead of in his own.
pub fn set_leads(i: usize, on: bool) {
    LEADER.store(if on { i } else { 0 }, Ordering::Relaxed);
}
/// How many times the game was asked about groups. Not among the calls, as it changes nothing.
pub fn group_reads() -> usize {
    GROUP_READS.load(Ordering::Relaxed)
}
extern "win64" fn group_of(out: *mut [u64; 2], p: usize) {
    GROUP_READS.fetch_add(1, Ordering::Relaxed);
    let (i, leader) = (idx(p), LEADER.load(Ordering::Relaxed));
    let none = if i == 0 { NO_GROUP.load(Ordering::Relaxed) } else { !IN_GROUP[i].load(Ordering::Relaxed) };
    unsafe {
        *out = match () {
            _ if leader != 0 && (i == 0 || i == leader) => HERS,
            _ if none => [0, 0],
            _ => GROUP,
        }
    };
}
extern "win64" fn in_group(p: usize, group: *const [u64; 2], or_leads: u8) -> u8 {
    GROUP_READS.fetch_add(1, Ordering::Relaxed);
    let (i, group, leader) = (idx(p), unsafe { *group }, LEADER.load(Ordering::Relaxed));
    let (member, leads) = if group == HERS { (leader != 0 && i == 0, i == leader) } else { (IN_GROUP[i].load(Ordering::Relaxed), i == 0) };
    (member || or_leads != 0 && leads) as u8
}
/// `(ped, number)` of each task the game was asked for.
static TASKS_ASKED: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());
pub fn tasks_asked() -> Vec<(usize, u32)> {
    std::mem::take(&mut *TASKS_ASKED.lock().unwrap())
}
static TASKS_ON: Mutex<[Vec<u32>; PEDS]> = Mutex::new([const { Vec::new() }; PEDS]);
/// What each ped has for a mind: the tree of its tasks at the place where `is_ped_task_active` reads it.
static MINDS: AtomicUsize = AtomicUsize::new(0);
extern "win64" fn mind_of(h: u32) -> usize {
    MINDS.load(Ordering::Relaxed) + by_handle(h) * 0x1000
}
extern "win64" fn find_task(tree: usize, id: u32, _priority: u32) -> usize {
    let i = (tree - MINDS.load(Ordering::Relaxed)) / 0x1000;
    TASKS_ASKED.lock().unwrap().push((i, id));
    if !TASKS_ON.lock().unwrap()[i].contains(&id) {
        return 0;
    }
    unsafe { put(tree + 0x100 + 0xD0, id) };
    tree + 0x100
}
/// From here on `is_ped_task_active` finds what `set_tasks` says.
pub fn plant_tasks() {
    let m = mem(PEDS * 0x1000);
    MINDS.store(m, Ordering::Relaxed);
    for i in 0..PEDS {
        unsafe { put(m + i * 0x1000 + 0x650, m + i * 0x1000 + 0x800) };
    }
    plant(RVA_GET_PED_INTELLIGENCE, mind_of as *const () as usize);
    plant(RVA_FIND_TASK_ACTIVE_BY_TYPE, find_task as *const () as usize);
}
pub fn set_tasks(i: usize, ids: &[u32]) {
    TASKS_ON.lock().unwrap()[i] = ids.to_vec();
}
static REL_GROUPS: AtomicUsize = AtomicUsize::new(0);
extern "win64" fn rel_group_of(p: usize) -> usize {
    REL_GROUPS.load(Ordering::Relaxed) + idx(p) * 0x100
}
/// From here on everyone has a relationship group, which `set_rel_group` names.
pub fn plant_rel_groups() {
    REL_GROUPS.store(mem(PEDS * 0x100), Ordering::Relaxed);
    plant(RVA_GET_REL_GROUP, rel_group_of as *const () as usize);
}
pub fn set_rel_group(i: usize, hash: u32) {
    unsafe { put(rel_group_of(ped(i)) + 0x10, hash) };
}
/// Everyone's memory as it is now.
pub fn people() -> Vec<u8> {
    unsafe { std::slice::from_raw_parts(ped(0) as *const u8, PEDS * STRIDE) }.to_vec()
}
/// Ped `i` is an adult with a model of its own, the third one in the table.
pub fn as_model(i: usize, key: u64) {
    let rec = MEM.load(Ordering::Relaxed) + OWN_REC + i * 0x1000;
    let t = MEM.load(Ordering::Relaxed) + 0x1_8000;
    write_model(rec, Data::Adult);
    unsafe {
        put(rec + MI_KEY64_OFF, key);
        put(ped(i) + ENT_MODEL_INFO_OFF, rec);
        put(t + 2 * 8, key);
        put(t + 0x100 + 2 * 4, 2u32);
        put(t + 0x300 + 2 * 8, rec);
        put(base() + MAP_BUCKETS + 4, 3u32);
    }
}
extern "win64" fn join(a: usize, _b: usize) {
    let i = if (ped(0)..ped(PEDS)).contains(&a) { idx(a) } else { idx(unsafe { from_ref(a as *const usize) }) };
    log(Call::Join(i));
}
extern "win64" fn seats(_v: usize) -> u32 {
    4
}

pub unsafe fn put<T>(addr: usize, v: T) {
    unsafe { (addr as *mut T).write_unaligned(v) };
}

/// Makes the function at `rva` a jump to `f`.
pub fn plant(rva: usize, f: usize) {
    let mut c = [0x48u8, 0xB8, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xE0];
    c[2..10].copy_from_slice(&(f as u64).to_le_bytes());
    unsafe { put(BASE.load(Ordering::Relaxed) + rva, c) };
}

pub fn mem(len: usize) -> usize {
    let p = unsafe { VirtualAlloc(std::ptr::null(), len, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) };
    assert!(!p.is_null());
    p as usize
}

/// What the player presses in the game's window, for `tick_frame`: buttons of the controller and one key.
pub mod input {
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::Relaxed};
    static ON: AtomicBool = AtomicBool::new(false);
    static PAD: AtomicU32 = AtomicU32::new(0);
    static KEY: AtomicI32 = AtomicI32::new(0);
    pub fn set(pad: u32, key: i32) {
        PAD.store(pad, Relaxed);
        KEY.store(key, Relaxed);
        ON.store(true, Relaxed);
    }
    pub fn on() -> bool {
        ON.load(Relaxed)
    }
    pub fn pad() -> u32 {
        PAD.load(Relaxed)
    }
    pub fn key() -> i32 {
        KEY.load(Relaxed)
    }
}

/// The player's cash.
pub mod wallet {
    use super::*;
    use std::sync::atomic::AtomicI64;

    pub const FINE: u32 = 0;
    pub const NO_INVENTORY: u32 = 1;
    pub const NO_ITEMS: u32 = 2;
    /// Asked, the game gives no number for it, and the cash is the same.
    pub const SAYS_NOTHING: u32 = 3;
    static CASH: AtomicI64 = AtomicI64::new(0);
    static ASKED: AtomicU32 = AtomicU32::new(0);
    static STATE: AtomicU32 = AtomicU32::new(FINE);

    fn thing() -> usize {
        MEM.load(Ordering::Relaxed)
    }
    extern "win64" fn inventory(_h: u32) -> usize {
        if STATE.load(Ordering::Relaxed) == NO_INVENTORY { 0 } else { thing() }
    }
    extern "win64" fn find(_db: usize, _item: u32) -> usize {
        if STATE.load(Ordering::Relaxed) == NO_ITEMS { 0 } else { thing() }
    }
    extern "win64" fn has() -> i64 {
        cash()
    }
    extern "win64" fn single(_i: usize) -> u8 {
        1
    }
    fn moves(op: *mut u32, usd: i64) {
        let n = ASKED.fetch_add(1, Ordering::Relaxed) + 1;
        if STATE.load(Ordering::Relaxed) == SAYS_NOTHING {
            return;
        }
        CASH.fetch_add(usd, Ordering::Relaxed);
        unsafe { *op = n };
    }
    extern "win64" fn add(_i: usize, op: *mut u32, _item: u32, usd: i64) {
        moves(op, usd);
    }
    extern "win64" fn remove(_i: usize, op: *mut u32, _item: u32, usd: i64) {
        moves(op, -usd);
    }
    pub fn plant(usd: i64) {
        for (at, f) in [
            (RVA_GET_PED_INVENTORY, inventory as usize),
            (RVA_GET_LOCAL_INVENTORY, inventory as usize),
            (RVA_ITEM_DEF_MGR_FIND, find as usize),
            (RVA_GET_TOTAL_CASH, has as usize),
            (RVA_GET_CURRENCY_BALANCE, has as usize),
            (RVA_IS_SP_CURRENCY_INV, single as usize),
            (RVA_INV_ADD_ITEM_AUTO, add as usize),
            (RVA_INV_REMOVE_ITEM_AUTO, remove as usize),
        ] {
            super::plant(at, f);
        }
        unsafe { put(base() + RVA_ITEM_DEF_DB_PTR, thing()) };
        CASH.store(usd, Ordering::Relaxed);
        ASKED.store(0, Ordering::Relaxed);
        set(FINE);
    }
    pub fn set(state: u32) {
        STATE.store(state, Ordering::Relaxed);
    }
    pub fn cash() -> i64 {
        CASH.load(Ordering::Relaxed)
    }
    /// How many times the game was asked to move money.
    pub fn asked() -> u32 {
        ASKED.load(Ordering::Relaxed)
    }
    pub fn forget_asked() {
        ASKED.store(0, Ordering::Relaxed);
    }
}

/// Runs `body` in a process of its own: the fake game is global and must not reach other tests.
pub fn isolated(name: &str, body: fn()) {
    if std::env::var("VISF_SIM").as_deref() == Ok(name) {
        boot();
        body();
        return;
    }
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([name, "--exact", "--test-threads=1", "--nocapture"])
        .env("VISF_SIM", name)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && text.contains("1 passed"),
        "{:?}\n{text}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Ped 0 is Jason at x=0, ped 1 is her at x=2; the car is empty.
fn boot() {
    let b = mem(IMAGE);
    BASE.store(b, Ordering::Release);
    for src in [include_str!("rva.rs"), include_str!("prompt.rs"), include_str!("undress.rs"), include_str!("native_ui.rs")] {
        for line in src.lines() {
            let line = line.strip_prefix("pub ").unwrap_or(line);
            let Some((_, v)) = line.strip_prefix("const RVA_").and_then(|l| l.split_once(": usize = 0x")) else { continue };
            let Ok(rva) = usize::from_str_radix(&v[..v.find(';').unwrap()].replace('_', ""), 16) else { continue };
            if rva < CODE_END {
                plant(rva, zero as usize);
            }
        }
    }
    for (rva, f) in [
        (RVA_ENTITY_TO_REF16, to_ref as usize),
        (RVA_IS_PED_DEAD_OR_DYING, dead as usize),
        (RVA_GET_PED_VEHICLE, vehicle_of as usize),
        (RVA_GET_PED_EVENT_BLOCKING_COMP, blocking_comp as usize),
        (RVA_SET_PED_EVENT_BLOCKING, set_blocking as usize),
        (RVA_TASK_TURN_PED_TO_FACE_ENTITY, face as usize),
        (RVA_TASK_WANDER_STANDARD, wander as usize),
        (RVA_CLEAR_PED_TASKS, clear as usize),
        (RVA_CLEAR_PED_TASKS_PRIMARY, stop as usize),
        (RVA_TASK_FOLLOW_NAV_MESH_TO_COORD, nav as usize),
        (RVA_TASK_ENTER_VEHICLE, enter as usize),
        (RVA_TASK_LEAVE_VEHICLE, leave as usize),
        (RVA_TASK_VEH_WANDER, drive as usize),
        (RVA_GET_SCRIPT_TASK_STATUS, task_status as usize),
        (RVA_GET_PED_GROUP_INDEX, group_of as usize),
        (RVA_SET_PED_AS_GROUP_MEMBER, join as usize),
        (RVA_IS_PED_IN_GROUP_OF, in_group as usize),
        (RVA_VEH_GET_NUM_SEATS, seats as usize),
        (RVA_GET_SEAT_MANAGER, seat_manager as usize),
        (RVA_GET_PED_IN_SEAT, in_seat as usize),
        (RVA_SET_PED_INTO_VEHICLE, into_seat as usize),
        (RVA_SET_ENTITY_COORDS, move_to as usize),
        (RVA_VEHICLE_ON_FIRE, on_fire as usize),
        (RVA_ENTITY_ON_FIRE, zero as usize),
        (RVA_INCAPACITATED, knocked_out as usize),
        (RVA_HEALTH_NOW, health_now as usize),
        (RVA_HEALTH_MAX, health_max as usize),
        (RVA_HEALTH_SET, health_set as usize),
        (RVA_ABILITY_OF, ability_of as usize),
        (RVA_ABILITY_METER, meter as usize),
        (RVA_ABILITY_METER_SET, meter_set as usize),
        (RVA_GET_REQ_INFO, req_info as usize),
        (RVA_FOCUS_TARGET, focus_target as usize),
        (RVA_FOCUS_HELD, focus_held as usize),
        (RVA_PED_ARMED, armed as usize),
        (RVA_GET_CURRENT_SCRIPT_HANDLER, script_handler as usize),
        (RVA_HAS_ANIM_DICT_LOADED, dict_loaded as usize),
        (RVA_GET_ANIM_CLIP, clip as usize),
        (RVA_TASK_SCRIPTED_ANIM, anim as usize),
        (RVA_PED_CREATE_PARAMS_INIT, params_init as usize),
        (RVA_PED_CREATE_DIRECT, create as usize),
        (RVA_ITEM_DEF, item_def as usize),
        (RVA_DEFAULT_LOOK, default_look as usize),
        (RVA_LOAD_LOOK, load_look as usize),
        // The private ones in `undress.rs`: component, alloc, attach, remove, add, submit.
        (0x00FE_83B0, ped_comp as usize),
        (0x01AD_8D40, req_alloc as usize),
        (0x01AD_8A60, req_attach as usize),
        (0x0277_7040, req_remove as usize),
        (0x01D8_E120, req_add as usize),
        (0x0279_93D0, req_submit as usize),
    ] {
        plant(rva, f);
    }
    let d = mem(0x4_0000);
    let (pool, veh, rec_j, rec_h) = (d, d + 0x1_0000, d + 0x1_4000, d + REC_H);
    POOL.store(pool, Ordering::Relaxed);
    MEM.store(d, Ordering::Relaxed);
    VEH.store(veh, Ordering::Relaxed);
    unsafe {
        let gens = d + GENS;
        for i in 0..PEDS {
            put(gens + i * 4, u32::from(i < 2));
            put(ped(i) + ENT_KIND_OFF, 3u8);
            put(ped(i) + ENT_HANDLE_OFF, 0x6_0100u32 + i as u32);
            put(ped(i) + ENT_MODEL_INFO_OFF, if i == 0 { rec_j } else { rec_h });
            set_pos(i, i as f32 * 2.0);
        }
        put(veh + ENT_KIND_OFF, 2u8);
        put(veh + ENT_HANDLE_OFF, 0x110u32);
        put(veh + ENT_RIGHT_OFF, [1.0f32, 0.0, 0.0]);
        put(veh + ENT_FWD_OFF, [0.0f32, 1.0, 0.0]);
        put(veh + ENT_UP_OFF, [0.0f32, 0.0, 1.0]);
        write_model(rec_h, Data::Adult);
        write_model(rec_j, Data::Adult);
        for i in 0..PEDS {
            put(info_at(i), 1u32);
            put(info_at(i) + crate::adult::REQ_INFO_AGE_CLASS_OFF, 3u32);
        }
        put(rec_j + MI_KEY64_OFF, JASON_MODEL_KEY);
        for (n, rva, items, count) in [(0, RVA_PED_POOL, pool, PEDS), (1, RVA_VEHICLE_POOL, veh, 1)] {
            let p = d + 0x1_7000 + n * 0x100;
            put(p, items);
            put(p + 8, STRIDE as u32);
            put(p + 0xC, count as u32);
            put(p + 0x28, gens);
            put(p + 0x30, 1u32);
            put(b + rva, p);
        }
        put(b + RVA_PLAYER_PED, pool);
        // Model table with one bucket: number 0 = Jason, 1 = her.
        let t = d + 0x1_8000;
        put(t, [JASON_MODEL_KEY, HER_KEY]);
        put(t + 0x100, [0u32, 1]);
        put(t + 0x200, 0xFFu8);
        put(t + 0x300, [rec_j, rec_h]);
        put(b + MAP_COUNT, 1u32);
        put(b + MAP_BUCKETS + 4, 2u32);
        put(b + MAP_BUCKETS + 8, t);
        put(b + MAP_BUCKETS + 0x18, t + 0x100);
        put(b + IN_USE, t + 0x200);
        put(b + RECORDS, t + 0x300);
        put(b + REC_STRIDE, 8u32);
    }
    let w = mem(PEDS * WORN_STRIDE + 0x1000);
    WORN_MEM.store(w, Ordering::Relaxed);
    let (table, pool) = (w + PEDS * WORN_STRIDE, w + PEDS * WORN_STRIDE + 0x800);
    unsafe {
        for i in 0..PEDS {
            put(table + (0x100 + i + 7) * 2, i as u16);
            // The same after `reuse_slot`.
            put(table + (0x200 + i + 7) * 2, i as u16);
        }
        put(pool + 0x78, WORN_STRIDE as u64);
        put(pool + 0x70, w as u64);
        put(b + RVA_COMP_MUL, 1u32);
        put(b + RVA_COMP_TABLE, table);
        put(b + RVA_COMP_POOL, pool);
    }
    crate::ENABLED.store(true, Ordering::Release);
    crate::strangers::set_enabled(false);
    take_calls();
}

/// The objective bar as the game has it: two texts in the provider itself, the time left and whether it is up.
pub mod bar {
    use super::*;
    static AT: AtomicUsize = AtomicUsize::new(0);

    unsafe fn write(at: usize, t: *const i8) {
        let t = unsafe { std::ffi::CStr::from_ptr(t) }.to_bytes_with_nul();
        unsafe { std::ptr::copy_nonoverlapping(t.as_ptr(), at as *mut u8, t.len().min(0x200)) };
    }
    fn text(at: usize) -> String {
        unsafe { std::ffi::CStr::from_ptr((AT.load(Ordering::Relaxed) + at) as *const i8) }.to_str().unwrap().to_owned()
    }
    extern "win64" fn set(p: usize, t: *const i8) {
        unsafe { write(p + 0x130, t) };
    }
    extern "win64" fn save(p: usize, t: *const i8) {
        unsafe { write(p + 0x330, t) };
    }
    extern "win64" fn forget(p: usize) {
        unsafe { put(p + 0x330, 0u8) };
    }
    extern "win64" fn show(p: usize, _: u32) {
        if unsafe { rd::<u8>(p + 0x130) } != Some(0) {
            unsafe { put(p + 0x535, 1u8) };
        }
    }
    extern "win64" fn hide(p: usize) {
        unsafe { put(p + 0x535, 0u8) };
    }
    extern "win64" fn clear(p: usize) {
        unsafe { put(p + 0x130, 0u8) };
        hide(p);
    }
    pub fn plant() {
        let p = mem(0x1000);
        AT.store(p, Ordering::Relaxed);
        unsafe {
            put(base() + RVA_OBJ_PROVIDER_PTR, p);
            put(base() + RVA_UIFEED_TYPE4_AUX_PTR, p + 0x800);
        }
        for (rva, f) in [
            (RVA_OBJ_SET_STRING, set as usize),
            (RVA_OBJ_SET_CACHED, save as usize),
            (RVA_OBJ_CLEAR_CACHED, forget as usize),
            (RVA_OBJ_SHOW, show as usize),
            (RVA_OBJ_HIDE, hide as usize),
            (RVA_OBJ_CLEAR, clear as usize),
        ] {
            super::plant(rva, f);
        }
    }
    /// Both places hold something else than a text.
    pub fn spoil() {
        let p = AT.load(Ordering::Relaxed);
        unsafe {
            put(p + 0x130, [0xFFu8; 0x200]);
            put(p + 0x330, [0xFFu8; 0x200]);
        }
    }
    /// The time is over, or the game hides it.
    pub fn run_out() {
        hide(AT.load(Ordering::Relaxed));
    }
    /// What the player sees when the game shows its objective again.
    pub fn asked_for() -> Option<String> {
        show(AT.load(Ordering::Relaxed), 0);
        now()
    }
    pub fn now() -> Option<String> {
        (unsafe { rd::<u8>(AT.load(Ordering::Relaxed) + 0x535) } == Some(1)).then(|| text(0x130))
    }
    pub fn saved() -> String {
        text(0x330)
    }
    /// The game, or another mod, puts its own there.
    pub fn game_sets(t: &str) {
        let c = std::ffi::CString::new(t).unwrap();
        let p = AT.load(Ordering::Relaxed);
        set(p, c.as_ptr());
        save(p, c.as_ptr());
        show(p, 0);
    }
}

/// The game's physics rays: `plant` says what each one hits.
pub mod rays {
    use super::*;
    type Ray = (Vec3, Vec3);
    static WORLD: Mutex<Option<fn(Vec3, Vec3) -> Option<Vec3>>> = Mutex::new(None);
    static SEEN: Mutex<Vec<Ray>> = Mutex::new(Vec::new());
    static HIT: AtomicUsize = AtomicUsize::new(0);

    extern "win64" fn ctor(_d: *mut u8) {}
    extern "win64" fn get(d: *mut u8) -> *mut u8 {
        d
    }
    extern "win64" fn ends(_p: *mut u8, s: *const [f32; 4], e: *const [f32; 4]) {
        let v = |p: *const [f32; 4]| unsafe { Vec3::new((*p)[0], (*p)[1], (*p)[2]) };
        SEEN.lock().unwrap().push((v(s), v(e)));
    }
    extern "win64" fn result(_p: *mut u8, hit: *mut u8, _n: u32, _x: u32) {
        HIT.store(hit as usize, Ordering::Relaxed);
    }
    extern "win64" fn submit(_d: *mut u8, _flags: u64, _types: u64, _x: u64) -> i32 {
        let (s, e) = *SEEN.lock().unwrap().last().unwrap();
        let Some(p) = WORLD.lock().unwrap().and_then(|w| w(s, e)) else { return 0 };
        unsafe { put(HIT.load(Ordering::Relaxed), [p.x, p.y, p.z]) };
        1
    }

    pub fn plant(world: fn(Vec3, Vec3) -> Option<Vec3>) {
        *WORLD.lock().unwrap() = Some(world);
        SEEN.lock().unwrap().clear();
        super::plant(RVA_WORLD_PROBE_CTOR, ctor as *const () as usize);
        super::plant(RVA_WORLD_PROBE_GET, get as *const () as usize);
        super::plant(RVA_WORLD_PROBE_SET_SE, ends as *const () as usize);
        super::plant(RVA_WORLD_PROBE_SET_RES, result as *const () as usize);
        super::plant(RVA_WORLD_PROBE_SUBMIT, submit as *const () as usize);
    }
    pub fn seen() -> Vec<Ray> {
        SEEN.lock().unwrap().clone()
    }
}
