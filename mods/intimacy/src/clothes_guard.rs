//! Fork: other mods that dress people do not get in between while VISF undresses somebody or gives the clothes back
//! (`intimacy.clothes_guard`, on by default; with it off nothing here does anything).
//!
//! A character swap mod with its own wardrobe puts itself in front of the game's `APPLY_OUTFIT` and gives it the look picked
//! in its menu instead of the one asked for. So what VISF asked for was never worn (`undress.rs`, `may_ask`, is what ends the asking, on or off).
//! With this on:
//! - what VISF itself asks for goes straight to the game's function (`direct`). What anybody else asks for goes the same
//!   way as ever, with every mod in it. No other mod is changed;
//! - after the scene she gets back what she wore when it began, and nothing of what was put on her in between;
//! - nobody else dresses her until that is done. That hold (`Hold`) ends with the job in `undress.rs`, whatever its end,
//!   and by itself after `DRESSING_MS`: the time is looked at by whoever asks, so it needs nobody to end it.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::rva::{ENTRY_APPLY_OUTFIT, RVA_APPLY_OUTFIT, entity_handle, rd};

/// How it is without a line in `mods.ini`. The help in `lib.rs`, `release/mods.ini` and the README say the same.
pub const BY_DEFAULT: bool = true;
static ON: AtomicBool = AtomicBool::new(BY_DEFAULT);
/// Another mod had its hook on `APPLY_OUTFIT` before ours.
static FOREIGN: AtomicBool = AtomicBool::new(false);
/// The first bytes of the function once ours was there.
static OURS: AtomicU64 = AtomicU64::new(0);
/// Outfits of others that were turned away since the last scene ended.
static BLOCKED: AtomicU64 = AtomicU64::new(0);
static STRAIGHT: AtomicU64 = AtomicU64::new(0);
/// The log has it that another mod came after us.
static SAID_AFTER: AtomicBool = AtomicBool::new(false);
/// Lucia on her shift at the club may change at any wardrobe: what she puts on there is hers to keep.
static FREE: AtomicUsize = AtomicUsize::new(0);

/// What comes after `ENTRY_APPLY_OUTFIT`, in version 1.0.2.1 of the game: `mov rsi, rcx; mov r14, rdx; mov ecx, [..]`.
const AFTER_ENTRY: [u8; 8] = [0x48, 0x89, 0xCE, 0x49, 0x89, 0xD6, 0x8B, 0x0D];

/// If the player picks another look in the middle of a scene, what she wears after it. `true`: what she wore when it began.
/// `false`: a piece that has another one in its place now is left alone, unless VISF took it off.
pub const BACK_TO_THE_START: bool = true;

/// From the end of the scene until anybody may dress her again, at most.
const DRESSING_MS: u64 = 20_000;
/// While she is undressed: renewed all the time in a scene, so it is over this long after a scene that nobody ended; and
/// after she was undressed anywhere else.
const SCENE_MS: u64 = 60_000;
const ELSEWHERE_MS: u64 = 600_000;

struct Hold {
    ped: usize,
    handle: u32,
    until: u64,
    /// The scene is over and she is getting her clothes back.
    dressing: bool,
}
static HOLDS: Mutex<Vec<Hold>> = Mutex::new(Vec::new());

#[cfg(test)]
pub static SIM_LATER: AtomicU64 = AtomicU64::new(0);
fn now() -> u64 {
    #[cfg(test)]
    return crate::now_ms() + SIM_LATER.load(Ordering::Relaxed);
    #[cfg(not(test))]
    crate::now_ms()
}
fn holds() -> MutexGuard<'static, Vec<Hold>> {
    HOLDS.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}
pub fn set_enabled(on: bool) {
    ON.store(on, Ordering::Relaxed);
    holds().clear();
}

// Straight to the game ---------------------------------------------------------------------------

/// Before our own hook is placed.
pub fn before_hook(base: usize) {
    FOREIGN.store(!crate::rva::check_bytes(base + RVA_APPLY_OUTFIT, ENTRY_APPLY_OUTFIT), Ordering::Release);
}
/// And after it.
pub fn after_hook(base: usize) {
    OURS.store(unsafe { rd::<u64>(base + RVA_APPLY_OUTFIT) }.unwrap_or(0), Ordering::Release);
}

/// The game's own function without anybody's hook, for what VISF asks for. `None`: the way it always was.
pub fn direct() -> Option<usize> {
    static AT: OnceLock<Option<usize>> = OnceLock::new();
    if !enabled() {
        return None;
    }
    // With or without one before ours.
    if hooked_after_ours() && !SAID_AFTER.swap(true, Ordering::Relaxed) {
        tracing::warn!("intimacy/clothes: a mod placed its hook after ours, so it comes first and may still change what VISF asks for");
    }
    if !FOREIGN.load(Ordering::Acquire) {
        return None;
    }
    let at = *AT.get_or_init(|| {
        let made = make_direct(crate::rva::base());
        match &made {
            Ok(_) => tracing::info!("intimacy/clothes: another mod placed its hook before ours where people are dressed: what VISF asks for goes past it"),
            Err(why) => tracing::warn!("intimacy/clothes: {why}: another mod may change what VISF asks for"),
        }
        made.ok()
    });
    if at.is_some() {
        let n = STRAIGHT.fetch_add(1, Ordering::Relaxed) + 1;
        if n <= 3 || n % 100 == 0 {
            tracing::info!("intimacy/clothes: outfit {n} of VISF straight to the game");
        }
    }
    at
}

/// The first instructions of the function, which are where the hooks are, and a jump to the rest of it.
fn make_direct(base: usize) -> Result<usize, String> {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE, VirtualAlloc, VirtualProtect};
    let rest = base + RVA_APPLY_OUTFIT + ENTRY_APPLY_OUTFIT.len();
    if base == 0 || !crate::rva::check_bytes(rest, &AFTER_ENTRY) {
        return Err("the game's function is not the known one".into());
    }
    let mut code = ENTRY_APPLY_OUTFIT.to_vec();
    code.extend([0xFF, 0x25, 0, 0, 0, 0]);
    code.extend((rest as u64).to_le_bytes());
    unsafe {
        let p = VirtualAlloc(std::ptr::null(), 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
        if p.is_null() {
            return Err("no memory".into());
        }
        std::ptr::copy_nonoverlapping(code.as_ptr(), p.cast(), code.len());
        let mut old = 0;
        if VirtualProtect(p, 0x1000, PAGE_EXECUTE_READ, &mut old) == 0 {
            return Err("the memory cannot be used".into());
        }
        Ok(p as usize)
    }
}

/// The function does not begin as it did once our hook was there.
fn hooked_after_ours() -> bool {
    let ours = OURS.load(Ordering::Acquire);
    ours != 0 && unsafe { rd::<u64>(crate::rva::base() + RVA_APPLY_OUTFIT) } != Some(ours)
}
/// Another mod's hook is there, before or after ours.
fn foreign() -> bool {
    FOREIGN.load(Ordering::Acquire) || hooked_after_ours()
}
/// Whether there is somebody else who dresses people: a hook before ours, an outfit turned away since the scene began, or
/// Kerosene. Without any of them the clothes come back as they always did.
pub fn needed(ped: usize) -> bool {
    enabled() && FREE.load(Ordering::Relaxed) != ped && (foreign() || BLOCKED.load(Ordering::Relaxed) != 0 || kerosene())
}
fn kerosene() -> bool {
    let name: Vec<u16> = "Kerosene.asi\0".encode_utf16().collect();
    !unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(name.as_ptr()) }.is_null()
}

// Nobody else dresses her ------------------------------------------------------------------------

/// She may dress as she likes (see `FREE`). `0`: the shift is over.
pub fn free(ped: usize) {
    FREE.store(ped, Ordering::Relaxed);
    if ped != 0 {
        let_go(ped);
    }
}
/// She is being undressed.
pub fn hold(ped: usize) {
    if !enabled() {
        return;
    }
    let Some(handle) = entity_handle(ped) else { return };
    let mut h = holds();
    h.retain(|h| h.ped != ped);
    h.push(Hold { ped, handle, until: now() + ELSEWHERE_MS, dressing: false });
}
/// The scene goes on: called for as long as VISF keeps her undressed.
pub fn renew(ped: usize) {
    if enabled() && crate::is_scene_active() {
        let until = now() + SCENE_MS;
        holds().iter_mut().filter(|h| h.ped == ped && !h.dressing).for_each(|h| h.until = until);
    }
}
/// The scene is over: only until she is dressed.
pub fn dressing(ped: usize) {
    let until = now() + DRESSING_MS;
    if let Some(handle) = entity_handle(ped) {
        let mut h = holds();
        h.retain(|h| h.ped != ped);
        h.push(Hold { ped, handle, until, dressing: true });
    }
}
/// Anybody may dress her. `0`: all of them.
pub fn let_go(ped: usize) {
    if enabled() {
        holds().retain(|h| ped != 0 && h.ped != ped);
    }
}
/// Whoever is not being dressed any more, for any reason. `busy`: those who still are.
pub fn dressed(busy: impl Fn(usize) -> bool) {
    if !enabled() {
        return;
    }
    let mut h = holds();
    let n = h.len();
    h.retain(|h| !h.dressing || busy(h.ped));
    if h.len() < n && !h.iter().any(|h| h.dressing) {
        drop(h);
        say_blocked("until she was dressed");
    }
}

/// Whether nobody else may dress `ped` now. `undressed`: VISF keeps her so, as far as it knows.
pub fn held(ped: usize, undressed: bool) -> bool {
    if !enabled() {
        return undressed;
    }
    match holds().iter().find(|h| h.ped == ped) {
        Some(h) => entity_handle(ped) == Some(h.handle) && now() < h.until,
        None => undressed,
    }
}

/// One of others was turned away.
pub fn blocked() {
    if enabled() {
        BLOCKED.fetch_add(1, Ordering::Relaxed);
    }
}
pub fn say_blocked(when: &str) {
    let n = BLOCKED.swap(0, Ordering::Relaxed);
    if enabled() && n != 0 {
        tracing::info!("intimacy/clothes: {n} outfit(s) from the game or from other mods were turned away {when}");
    }
}

#[cfg(test)]
pub fn sim_holds() -> usize {
    holds().len()
}
#[cfg(test)]
pub fn sim_said_after() -> bool {
    SAID_AFTER.load(Ordering::Relaxed)
}
#[cfg(test)]
pub fn sim_straight() -> u64 {
    STRAIGHT.load(Ordering::Relaxed)
}
#[cfg(test)]
pub const SIM_LIMITS: (u64, u64, u64) = (DRESSING_MS, SCENE_MS, ELSEWHERE_MS);
