//! Fork: writes in the log what the game does with Mandy at her house, to learn who puts her back there. It only
//! listens: nothing of the game is changed or held back. Off unless `mods.ini` has `intimacy.mandy_log = 1`; it is read
//! when the game starts and has no row in the menu. Every line starts with `PREFIX`.
//!
//! - Off, its hooks are not in the way at all: `detour` gives the mod's own.
//! - Memory of others is read through Windows, which says no where a plain read would end the game.
//! - Only changes are written, with a limit for each kind. All of it is for less than `NEAR` metres from the house,
//!   but the mark of a mission and whether Pipework is done.

use std::collections::{BTreeSet, HashMap};
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::math::{Vec3, unpack_world_pos};
use crate::rva::{self, base, is_valid_ptr};

pub const KEY: &str = "intimacy.mandy_log";
const PREFIX: &str = "VISF-MANDY";
const NEAR: f32 = 60.0;
const LOOK_MS: u64 = 250;
const SLOW_MS: u64 = 1_000;
const WHO: usize = 4;
const CALLERS: usize = 8;
const JUMPS: usize = 8;
/// Shorter ones are how she walks.
const JUMP: f32 = 0.5;
/// Lines of the animated scenes: of each one, in a minute, and in a visit. She has some that begin again all the time.
const ONE_SCENE: u32 = 3;
const MINUTE: u32 = 12;
const VISIT: u32 = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Kind {
    Mission,
    Ped,
    Task,
    Order,
    Script,
    Scene,
}
impl Kind {
    /// Lines of one run of the game.
    fn most(self) -> u32 {
        match self {
            Self::Mission => 60,
            Self::Ped | Self::Task | Self::Order => 150,
            Self::Script => 100,
            Self::Scene => 300,
        }
    }
}

static ON: AtomicBool = AtomicBool::new(false);
/// The Mandys near the house, for the hooks. They are only compared.
static MANDYS: [AtomicUsize; WHO] = [const { AtomicUsize::new(0) }; WHO];
/// The types of the tasks that ran since the last look, one bit for each.
static TASKS: [[AtomicU64; 32]; WHO] = [const { [const { AtomicU64::new(0) }; 32] }; WHO];
/// Orders since the last look: with a matrix, with a position.
static ORDERS: [[AtomicU32; 2]; WHO] = [const { [const { AtomicU32::new(0) }; 2] }; WHO];
/// Who gave them, in this run of the game.
static FROM: [AtomicUsize; CALLERS] = [const { AtomicUsize::new(0) }; CALLERS];
static FAR: Mutex<Vec<Jump>> = Mutex::new(Vec::new());
static STATE: Mutex<Option<State>> = Mutex::new(None);

#[derive(Clone, Copy)]
struct Jump {
    slot: usize,
    caller: usize,
    from: Vec3,
    to: Vec3,
}

#[derive(Default)]
struct State {
    looked: u64,
    slow: u64,
    near: bool,
    lines: HashMap<Kind, u32>,
    peds: [Option<Seen>; WHO],
    scripts: Option<BTreeSet<u32>>,
    scenes: HashMap<usize, (u32, f32)>,
    mission: Option<Option<bool>>,
    pipework: Option<bool>,
    callers: usize,
    /// The time in the game.
    time: Option<String>,
    told: Told,
    /// What could not be read, told once.
    unread: BTreeSet<&'static str>,
}

/// How much was written of the scenes in this visit.
#[derive(Default)]
struct Told {
    each: HashMap<usize, u32>,
    all: u32,
    /// When this minute began, the lines in it, and the changes without one since the last line.
    since: u64,
    minute: u32,
    more: u32,
}

struct Seen {
    ped: usize,
    pos: Vec3,
    visible: bool,
    tasks: BTreeSet<u16>,
    rate: [u8; 2],
}

/// When the mod starts, before its hooks are made.
pub fn init() {
    if bbc_mods::switches::saved_value(KEY).unwrap_or(false) {
        ON.store(true, Ordering::Release);
        tracing::info!("{PREFIX} on: only listening, nothing is changed");
    }
}

/// `own` is a hook of the mod. When we listen, one of ours that calls it.
pub fn detour(own: usize) -> usize {
    if !ON.load(Ordering::Acquire) {
        return own;
    }
    match own {
        _ if own == crate::mandy_sink::hook_ai_task_update as *const () as usize => ai_task_update as *const () as usize,
        _ if own == crate::undress::hook_ped_set_matrix as *const () as usize => ped_set_matrix as *const () as usize,
        _ if own == crate::undress::hook_entity_set_position as *const () as usize => entity_set_position as *const () as usize,
        _ => own,
    }
}

fn slot(ped: usize) -> Option<usize> {
    if ped == 0 { None } else { MANDYS.iter().position(|m| m.load(Ordering::Relaxed) == ped) }
}

/// The bytes at `at`, or nothing when they cannot be read.
fn read<T: Copy>(at: usize) -> Option<T> {
    use windows_sys::Win32::System::{Diagnostics::Debug::ReadProcessMemory, Threading::GetCurrentProcess};
    if !is_valid_ptr(at) {
        return None;
    }
    let mut out = std::mem::MaybeUninit::<T>::uninit();
    // SAFETY: only used for numbers and arrays of them, and Windows checks the address.
    unsafe {
        let ok = ReadProcessMemory(GetCurrentProcess(), at as *const c_void, out.as_mut_ptr().cast(), size_of::<T>(), std::ptr::null_mut());
        (ok != 0).then(|| out.assume_init())
    }
}

// The hooks --------------------------------------------------------------------------------------

extern "win64" fn ai_task_update(tree: usize, task: usize, dt: f32) -> i32 {
    // The same places the mod's own hook and `is_ped_task_active` read.
    if is_valid_ptr(task)
        && let Some(i) = unsafe { rva::rd::<usize>(task + 0x10) }.and_then(slot)
        && let Some(kind) = unsafe { rva::rd::<u32>(task + 0xD0) }
    {
        let kind = (kind & 0x7FF) as usize;
        TASKS[i][kind / 64].fetch_or(1 << (kind % 64), Ordering::Relaxed);
    }
    crate::mandy_sink::hook_ai_task_update(tree, task, dt)
}

#[inline(never)]
extern "win64" fn ped_set_matrix(this: usize, mat: usize, phys: u8, bounds: u8, warp: u8) {
    if let Some(i) = slot(this) {
        order(i, 0, this, read::<[u32; 4]>(mat.wrapping_add(0x30)).map(unpack_world_pos));
    }
    crate::undress::hook_ped_set_matrix(this, mat, phys, bounds, warp);
}

#[inline(never)]
extern "win64" fn entity_set_position(this: usize, pos: usize, phys: u8, bounds: u8, warp: u8) {
    if let Some(i) = slot(this) {
        order(i, 1, this, read::<[f32; 3]>(pos).map(|v| Vec3::new(v[0], v[1], v[2])));
    }
    crate::undress::hook_entity_set_position(this, pos, phys, bounds, warp);
}

/// One order for the place of Mandy `slot`. Called by the two above and nobody else: it counts the calls to its caller.
#[inline(never)]
fn order(slot: usize, how: usize, ped: usize, to: Option<Vec3>) {
    use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
    ORDERS[slot][how].fetch_add(1, Ordering::Relaxed);
    let mut at = [std::ptr::null_mut::<c_void>(); 1];
    // SAFETY: one address at most is written. Two calls are left out: this one and the hook.
    let n = unsafe { RtlCaptureStackBackTrace(2, 1, at.as_mut_ptr(), std::ptr::null_mut()) };
    let caller = if n == 1 { at[0] as usize } else { 0 };
    for f in &FROM {
        match f.compare_exchange(0, caller, Ordering::Relaxed, Ordering::Relaxed) {
            Err(had) if had != caller => {}
            _ => break,
        }
    }
    if let (Some(to), Some(from)) = (to, rva::entity_world_pos(ped))
        && from.dist(to) > JUMP
        && let Ok(mut far) = FAR.try_lock()
        && far.len() < JUMPS
    {
        far.push(Jump { slot, caller, from, to });
    }
}

// What is written --------------------------------------------------------------------------------

/// `module+offset`, as it is found again in the game's file.
fn place(at: usize) -> String {
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW,
    };
    let mut m = std::ptr::null_mut();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    if at == 0 || unsafe { GetModuleHandleExW(flags, at as *const u16, &mut m) } == 0 || m.is_null() {
        return format!("{at:#x}");
    }
    let off = at - m as usize;
    if m as usize == base() {
        return format!("game+{off:#x}");
    }
    let mut path = [0u16; 512];
    let n = unsafe { GetModuleFileNameW(m, path.as_mut_ptr(), path.len() as u32) } as usize;
    let path = String::from_utf16_lossy(&path[..n.min(path.len())]);
    // Only the name: the folders are the player's.
    format!("{}+{off:#x}", path.rsplit(['\\', '/']).next().unwrap_or("?"))
}

fn at(p: Vec3) -> String {
    format!("({:.2}, {:.2}, {:.2})", p.x, p.y, p.z)
}

fn list<T: std::fmt::Display>(l: impl IntoIterator<Item = T>, sign: &str) -> String {
    l.into_iter().map(|v| format!(" {sign}{v}")).collect()
}

/// Metres from the house, on the ground.
fn away(p: Vec3) -> f32 {
    let out = |v: f32, lo: f32, hi: f32| (lo - v).max(v - hi).max(0.0);
    let (x, y) = (out(p.x, -2238.0, -2196.0), out(p.y, -5470.0, -5444.0));
    (x * x + y * y).sqrt()
}

/// None, a few, less than one in each frame, more.
fn rate(n: u32) -> u8 {
    match n {
        0 => 0,
        1..=3 => 1,
        4..=20 => 2,
        _ => 3,
    }
}

impl State {
    fn put(&mut self, out: &mut Vec<String>, kind: Kind, text: String) {
        let n = self.lines.entry(kind).or_default();
        if *n < kind.most() {
            *n += 1;
            let end = if *n == kind.most() { " (the last of this kind)" } else { "" };
            let time = self.time.as_ref().filter(|_| matches!(kind, Kind::Mission | Kind::Ped)).map(|t| format!(", {t} in the game")).unwrap_or_default();
            out.push(format!("{PREFIX} {}: {text}{time}{end}", format!("{kind:?}").to_lowercase()));
        }
    }

    fn unread(&mut self, out: &mut Vec<String>, what: &'static str) {
        if self.unread.insert(what) {
            out.push(format!("{PREFIX} cannot be read: {what}"));
        }
    }

    fn mission(&mut self, out: &mut Vec<String>, flag: Option<bool>, player: Option<Vec3>) {
        let place = player.map_or_else(|| "nowhere".to_owned(), at);
        if self.mission != Some(flag) {
            self.mission = Some(flag);
            match flag {
                Some(on) => self.put(out, Kind::Mission, format!("the mark of a mission is {}, player at {place}", if on { "ON" } else { "off" })),
                None => self.unread(out, "the mark of a mission"),
            }
        }
    }

    fn pipework(&mut self, out: &mut Vec<String>, done: bool) {
        if self.pipework != Some(done) {
            self.pipework = Some(done);
            self.put(out, Kind::Mission, format!("Pipework is {}", if done { "done" } else { "not done" }));
        }
    }

    fn peds(&mut self, out: &mut Vec<String>, now: &[(usize, Vec3, bool)]) {
        for i in 0..WHO {
            if let Some(p) = self.peds[i].as_ref().map(|s| s.ped)
                && !now.iter().any(|n| n.0 == p)
            {
                self.peds[i] = None;
                MANDYS[i].store(0, Ordering::Relaxed);
                self.put(out, Kind::Ped, format!("Mandy {i} {p:#x} is gone"));
            }
        }
        for &(ped, pos, visible) in now {
            if let Some(i) = self.peds.iter().position(|s| s.as_ref().is_some_and(|s| s.ped == ped)) {
                let Some(s) = self.peds[i].as_mut() else { continue };
                let (seen, moved) = (s.visible != visible, s.pos.dist(pos));
                if seen || moved > 1.0 {
                    (s.visible, s.pos) = (visible, pos);
                    self.put(out, Kind::Ped, format!("Mandy {i} at {} moved {moved:.1} m, {}", at(pos), if visible { "visible" } else { "NOT visible" }));
                }
            } else if let Some(i) = self.peds.iter().position(Option::is_none) {
                self.peds[i] = Some(Seen { ped, pos, visible, tasks: BTreeSet::new(), rate: [0; 2] });
                TASKS[i].iter().for_each(|t| t.store(0, Ordering::Relaxed));
                ORDERS[i].iter().for_each(|o| o.store(0, Ordering::Relaxed));
                MANDYS[i].store(ped, Ordering::Relaxed);
                self.put(out, Kind::Ped, format!("Mandy {i} {ped:#x} is here, at {}, {}", at(pos), if visible { "visible" } else { "NOT visible" }));
            }
        }
    }

    /// What the hooks heard in the last second.
    fn heard(&mut self, out: &mut Vec<String>) {
        for i in 0..WHO {
            let bits: Vec<u64> = TASKS[i].iter().map(|t| t.swap(0, Ordering::Relaxed)).collect();
            let n = [0, 1].map(|k| ORDERS[i][k].swap(0, Ordering::Relaxed));
            let Some(s) = self.peds[i].as_mut() else { continue };
            let tasks: BTreeSet<u16> = (0..2_048u16).filter(|&t| bits[usize::from(t) / 64] >> (t % 64) & 1 != 0).collect();
            let (more, less) = (list(tasks.difference(&s.tasks), "+"), list(s.tasks.difference(&tasks), "-"));
            let new_rate = n.map(rate);
            let changed = std::mem::replace(&mut s.rate, new_rate) != new_rate;
            s.tasks = tasks;
            if !more.is_empty() || !less.is_empty() {
                self.put(out, Kind::Task, format!("Mandy {i}{more}{less}"));
            }
            if changed {
                self.put(out, Kind::Order, format!("Mandy {i} is placed {} times a second by matrix and {} by position", n[0], n[1]));
            }
        }
        while let Some(at) = FROM.get(self.callers).map(|f| f.load(Ordering::Relaxed)).filter(|&a| a != 0) {
            self.callers += 1;
            self.put(out, Kind::Order, format!("placed from {}", place(at)));
        }
        let far = FAR.try_lock().map(|mut f| std::mem::take(&mut *f)).unwrap_or_default();
        for j in far {
            let text = format!("Mandy {} from {} to {}, {:.1} m, by {}", j.slot, at(j.from), at(j.to), j.from.dist(j.to), place(j.caller));
            self.put(out, Kind::Order, text);
        }
    }

    fn scripts(&mut self, out: &mut Vec<String>, now: Option<BTreeSet<u32>>) {
        let Some(now) = now else { return self.unread(out, "the scripts") };
        let hex = |h: &u32| format!("{h:#010x}");
        match self.scripts.take() {
            None => {
                for part in now.iter().map(hex).collect::<Vec<_>>().chunks(24) {
                    self.put(out, Kind::Script, format!("running:{}", list(part, "")));
                }
            }
            Some(was) => {
                let (more, less) = (list(now.difference(&was).map(hex), "+"), list(was.difference(&now).map(hex), "-"));
                if !more.is_empty() || !less.is_empty() {
                    self.put(out, Kind::Script, format!("{more}{less}").trim_start().to_owned());
                }
            }
        }
        self.scripts = Some(now);
    }

    fn scenes(&mut self, out: &mut Vec<String>, now: Option<HashMap<usize, (u32, f32)>>, at: u64) {
        let Some(now) = now else { return self.unread(out, "the animated scenes") };
        let mut told: Vec<(usize, bool, String)> = Vec::new();
        for (&s, &(state, time)) in &now {
            match self.scenes.get(&s) {
                None if state != 0 || time > 0.0 => told.push((s, false, format!("{s:#x} is here, state {state} at {time:.1}s"))),
                Some(&(was, _)) if was != state => told.push((s, false, format!("{s:#x} state {was} -> {state} at {time:.1}s"))),
                Some(&(_, before)) if time + 0.5 < before => told.push((s, false, format!("{s:#x} goes back from {before:.1}s to {time:.1}s, state {state}"))),
                _ => {}
            }
        }
        for (&s, &(state, time)) in &self.scenes {
            if !now.contains_key(&s) && (state != 0 || time > 0.0) {
                told.push((s, true, format!("{s:#x} is gone, was state {state} at {time:.1}s")));
            }
        }
        self.scenes = now;
        told.sort();
        for (s, gone, mut text) in told {
            let t = &mut self.told;
            if at.saturating_sub(t.since) >= 60_000 {
                (t.since, t.minute) = (at, 0);
            }
            let each = t.each.entry(s).or_default();
            if (!gone && *each >= ONE_SCENE) || t.minute >= MINUTE || t.all >= VISIT {
                t.more += 1;
                continue;
            }
            *each += u32::from(!gone);
            (t.minute, t.all) = (t.minute + 1, t.all + 1);
            match std::mem::take(&mut t.more) {
                0 => {}
                n => text += &format!(" ({n} more changes before)"),
            }
            if t.all == VISIT {
                text += " (no more of them in this visit)";
            }
            self.put(out, Kind::Scene, text);
        }
    }

    fn leave(&mut self) {
        self.near = false;
        MANDYS.iter().for_each(|m| m.store(0, Ordering::Relaxed));
        self.peds = Default::default();
        self.scripts = None;
        self.scenes.clear();
        self.told = Told::default();
    }
}

fn scripts_now() -> Option<BTreeSet<u32>> {
    let b = base();
    let data: usize = read(b + rva::RVA_SCR_THREADS_DATA)?;
    let count = usize::from(read::<u16>(b + rva::RVA_SCR_THREADS_COUNT)?).min(512);
    let mut out = BTreeSet::new();
    for i in 0..count {
        let Some(t) = read::<usize>(data + i * 8).filter(|&t| is_valid_ptr(t)) else { continue };
        let (Some(id), Some(state)) = (read::<u32>(t + rva::SCR_THREAD_ID_OFF), read::<u8>(t + rva::SCR_THREAD_STATE_OFF)) else { continue };
        // As the mod counts those that are alive.
        if id != 0 && state != 5 && state != 6 {
            out.extend(read::<u32>(t + rva::SCR_THREAD_HASH_OFF).filter(|&h| h != 0));
        }
    }
    Some(out)
}

fn scenes_now() -> Option<HashMap<usize, (u32, f32)>> {
    let pool: usize = read(base() + rva::RVA_ANIM_SCENE_POOL_PTR)?;
    let count = read::<u32>(pool + 0x1C)?.min(256) as usize;
    if count == 0 {
        return Some(HashMap::new());
    }
    let all: usize = read(pool + 0x20)?;
    let one = |i: usize| {
        let s = read::<usize>(all + i * 8).filter(|&s| is_valid_ptr(s))?;
        Some((s, (read::<u32>(s + 0x43C)?, read::<f32>(s + 0x460).filter(|t| t.is_finite())?)))
    };
    Some((0..count).filter_map(one).collect())
}

/// Once a frame, from the mod's tick: the only place that writes.
pub fn tick(now: u64) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    let Ok(mut guard) = STATE.lock() else { return };
    let s = guard.get_or_insert_default();
    if now.saturating_sub(s.looked) < LOOK_MS {
        return;
    }
    s.looked = now;
    let slow = now.saturating_sub(s.slow) >= SLOW_MS;
    if slow {
        s.slow = now;
        s.time = crate::client_notice::game_time(now);
    }
    let mut out = Vec::new();
    let player = rva::local_player_ped();
    let pos = player.and_then(rva::entity_world_pos);
    s.mission(&mut out, rva::mission_flag(), pos);
    // Before a game is loaded it would always say no.
    if slow && rva::get_progression_mgr().is_some() {
        s.pipework(&mut out, rva::is_pipework_completed());
    }
    let near = pos.is_some_and(|p| away(p) < NEAR) && player.is_some_and(rva::is_jason_ped);
    let arrived = near && !s.near;
    if near != s.near {
        s.put(&mut out, Kind::Ped, format!("Jason is {} the house", if near { "near" } else { "away from" }));
        if near { s.near = true } else { s.leave() }
    }
    if near {
        let mut all = Vec::new();
        rva::for_each_live_ped(player.unwrap_or(0), |ped, p, _| {
            if away(p) < NEAR && rva::is_mandy_ped(ped) {
                all.push((ped, p, rva::entity_is_visible(ped)));
            }
        });
        if arrived && all.is_empty() {
            s.put(&mut out, Kind::Ped, "no Mandy is loaded".to_owned());
        }
        s.peds(&mut out, &all);
        s.scenes(&mut out, scenes_now(), now);
        if slow {
            s.heard(&mut out);
            s.scripts(&mut out, scripts_now());
        }
    }
    drop(guard);
    for line in out {
        tracing::info!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: Vec3 = Vec3 { x: -2210.0, y: -5450.0, z: 3.0 };

    #[test]
    fn off_it_is_not_there() {
        assert!(!ON.load(Ordering::Relaxed));
        for own in [
            crate::mandy_sink::hook_ai_task_update as *const () as usize,
            crate::undress::hook_ped_set_matrix as *const () as usize,
            crate::undress::hook_entity_set_position as *const () as usize,
        ] {
            assert_eq!(detour(own), own);
        }
        tick(1_000_000);
        assert!(STATE.lock().unwrap().is_none());
        assert!(!bbc_mods::switches::saved_value(KEY).unwrap_or(false));
    }

    #[test]
    fn the_house_and_around() {
        assert!(away(HOME) == 0.0 && crate::mandy_sink::is_in_mandy_house(HOME));
        assert!(away(Vec3::new(-2238.0 - 59.0, -5450.0, 3.0)) < NEAR && away(Vec3::new(-2196.0 + 61.0, -5450.0, 3.0)) > NEAR);
    }

    #[test]
    fn only_changes_are_written() {
        let mut s = State::default();
        let mut said = |f: &mut dyn FnMut(&mut State, &mut Vec<String>)| {
            let mut out = Vec::new();
            f(&mut s, &mut out);
            out
        };
        let mark = |v| move |s: &mut State, o: &mut Vec<String>| s.mission(o, v, Some(HOME));
        assert_eq!(said(&mut mark(Some(false))), ["VISF-MANDY mission: the mark of a mission is off, player at (-2210.00, -5450.00, 3.00)"]);
        assert!(said(&mut mark(Some(false))).is_empty());
        assert_eq!(said(&mut mark(Some(true))).len(), 1);
        assert_eq!(said(&mut mark(None)), ["VISF-MANDY cannot be read: the mark of a mission"]);
        assert_eq!(said(&mut mark(Some(true))).len(), 1);
        assert!(said(&mut mark(None)).is_empty(), "once");

        assert_eq!(said(&mut |s, o| s.scripts(o, Some([1, 2].into()))), ["VISF-MANDY script: running: 0x00000001 0x00000002"]);
        assert!(said(&mut |s, o| s.scripts(o, Some([1, 2].into()))).is_empty());
        assert_eq!(said(&mut |s, o| s.scripts(o, Some([2, 3].into()))), ["VISF-MANDY script: +0x00000003 -0x00000001"]);

        let scene = |state, time| move |s: &mut State, o: &mut Vec<String>| s.scenes(o, Some([(0x10, (state, time))].into()), 0);
        assert!(said(&mut scene(0, 0.0)).is_empty(), "an empty place");
        assert_eq!(said(&mut scene(3, 0.0)), ["VISF-MANDY scene: 0x10 state 0 -> 3 at 0.0s"]);
        assert!(said(&mut scene(3, 8.0)).is_empty());
        assert_eq!(said(&mut scene(3, 0.2)), ["VISF-MANDY scene: 0x10 goes back from 8.0s to 0.2s, state 3"]);
        assert_eq!(said(&mut |s, o| s.scenes(o, Some(HashMap::new()), 0)), ["VISF-MANDY scene: 0x10 is gone, was state 3 at 0.2s"]);
    }

    #[test]
    fn the_log_stays_short() {
        let mut s = State::default();
        let mut out = Vec::new();
        for i in 0..5_000u32 {
            s.mission(&mut out, Some(i % 2 == 0), None);
            s.scripts(&mut out, Some([i + 1].into()));
            s.scenes(&mut out, Some([(0x10, (i + 1, 0.0))].into()), 0);
        }
        assert_eq!(out.len(), 60 + 100 + ONE_SCENE as usize);
        assert_eq!(out.iter().filter(|l| l.ends_with("(the last of this kind)")).count(), 2);
    }

    /// Scenes that begin again all the time leave room for what comes later, in this visit and in the next one.
    #[test]
    fn scenes_do_not_use_it_all_up() {
        let mut s = State::default();
        let count = |out: &[String]| out.iter().filter(|l| l.contains(" scene: ")).count();
        let mut out = Vec::new();
        let mut state = 0;
        // Twenty scenes that change four times a second.
        let mut minute = |s: &mut State, out: &mut Vec<String>, from: u64| {
            for t in (from..from + 60_000).step_by(250) {
                state += 1;
                s.scenes(out, Some((1..=20usize).map(|i| (i * 0x10, (state, 1.0))).collect()), t);
            }
        };
        minute(&mut s, &mut out, 60_000);
        assert_eq!(count(&out), MINUTE as usize);
        minute(&mut s, &mut out, 120_000);
        assert_eq!(count(&out), 2 * MINUTE as usize);
        assert!(out[MINUTE as usize].contains(" more changes before)"), "{out:?}");
        minute(&mut s, &mut out, 180_000);
        minute(&mut s, &mut out, 240_000);
        assert_eq!(count(&out), VISIT as usize);
        assert!(out.last().unwrap().ends_with("(no more of them in this visit)"));
        s.leave();
        out.clear();
        minute(&mut s, &mut out, 300_000);
        assert_eq!(count(&out), MINUTE as usize, "the next visit");
        // Each other kind has all of its own.
        out.clear();
        s.time = Some("21:05".into());
        s.put(&mut out, Kind::Ped, "no Mandy is loaded".into());
        s.put(&mut out, Kind::Task, "x".into());
        assert_eq!(out, ["VISF-MANDY ped: no Mandy is loaded, 21:05 in the game", "VISF-MANDY task: x"]);
    }

    /// He comes to a house without her, and she is there later.
    #[test]
    fn it_says_that_she_is_not_there() {
        crate::sim::isolated("mandy_log::tests::it_says_that_she_is_not_there", || {
            use crate::sim;
            sim::set_at(0, HOME);
            sim::set_at(1, HOME);
            ON.store(true, Ordering::Release);
            let lines = |k: Kind| STATE.lock().unwrap().as_ref().and_then(|s| s.lines.get(&k).copied()).unwrap_or(0);
            tick(10_000);
            assert_eq!(lines(Kind::Ped), 2, "he is near, and she is not");
            tick(10_300);
            assert_eq!(lines(Kind::Ped), 2, "once");
            sim::set_model_key(rva::MANDY_MODEL_KEY);
            tick(10_600);
            assert_eq!(lines(Kind::Ped), 3);
            ON.store(false, Ordering::Release);
        });
    }

    /// A game in memory with Mandy in it: what is heard and written, and that all of it still gets to the game.
    #[test]
    fn it_only_listens() {
        crate::sim::isolated("mandy_log::tests::it_only_listens", || {
            use crate::sim;
            let her = sim::ped(1);
            let mut s = State::default();
            let mut out = Vec::new();
            let p = rva::entity_world_pos(her).unwrap();
            s.peds(&mut out, &[(her, p, true)]);
            assert!(out[0].starts_with("VISF-MANDY ped: Mandy 0 0x") && out[0].ends_with("visible"), "{out:?}");
            s.peds(&mut out, &[(her, p, true)]);
            assert_eq!(out.len(), 1);
            s.peds(&mut out, &[(her, p, false)]);
            assert!(out[1].ends_with("NOT visible"));

            // The hooks: the originals are called with the same, and nothing of what they get is touched.
            static CALLED: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
            extern "win64" fn moved(this: usize, to: usize, _: u8, _: u8, _: u8) {
                CALLED.lock().unwrap().push((this, to));
            }
            extern "win64" fn ran(tree: usize, task: usize, _: f32) -> i32 {
                CALLED.lock().unwrap().push((tree, task));
                77
            }
            crate::undress::ORIG_ENTITY_SET_POSITION.store(moved as *const () as usize, Ordering::Release);
            crate::undress::ORIG_PED_SET_MATRIX.store(moved as *const () as usize, Ordering::Release);
            crate::mandy_sink::ORIG_AI_TASK_UPDATE.store(ran as *const () as usize, Ordering::Release);
            let to = [p.x + 3.0, p.y, p.z];
            let mut matrix = [0u32; 16];
            matrix[12..].copy_from_slice(&crate::math::pack_world_pos(p));
            let mut task = [0u8; 0x100];
            task[0x10..0x18].copy_from_slice(&her.to_le_bytes());
            task[0xD0..0xD4].copy_from_slice(&(0x108u32 | 0x8000).to_le_bytes());
            let was = (to, matrix, task);
            for _ in 0..5 {
                entity_set_position(her, to.as_ptr() as usize, 1, 1, 1);
                ped_set_matrix(her, matrix.as_ptr() as usize, 1, 1, 1);
                assert_eq!(ai_task_update(5, task.as_ptr() as usize, 0.1), 77);
            }
            // Somebody else is not looked at, nor is what cannot be read.
            entity_set_position(sim::ped(2), to.as_ptr() as usize, 1, 1, 1);
            entity_set_position(her, 0, 1, 1, 1);
            assert_eq!(ai_task_update(5, 0, 0.1), 77);
            assert_eq!((to, matrix, task), was);
            assert_eq!(CALLED.lock().unwrap().len(), 18);

            out.clear();
            s.heard(&mut out);
            assert_eq!(out[0], "VISF-MANDY task: Mandy 0 +264");
            assert_eq!(out[1], "VISF-MANDY order: Mandy 0 is placed 5 times a second by matrix and 6 by position");
            let from: Vec<_> = out.iter().filter(|l| l.contains("order: placed from ")).collect();
            // As many places as the compiler made of the loop, and at most `CALLERS`.
            assert!((2..=CALLERS).contains(&from.len()) && from.iter().all(|l| l.contains(".exe+0x") && !l.contains('\\')), "{out:?}");
            assert_eq!(out.iter().filter(|l| l.contains("3.0 m, by ")).count(), 5, "{out:?}");
            out.clear();
            s.heard(&mut out);
            assert_eq!(out, ["VISF-MANDY task: Mandy 0 -264", "VISF-MANDY order: Mandy 0 is placed 0 times a second by matrix and 0 by position"]);
            s.leave();
            assert!(slot(her).is_none());
            // A place that is taken but has nothing in it.
            use windows_sys::Win32::System::Memory::{MEM_RESERVE, PAGE_NOACCESS, VirtualAlloc};
            let empty = unsafe { VirtualAlloc(std::ptr::null(), 0x1_0000, MEM_RESERVE, PAGE_NOACCESS) } as usize;
            assert!(empty != 0 && read::<u64>(empty).is_none() && read::<u64>(0).is_none(), "no, and no crash");
        });
    }
}
