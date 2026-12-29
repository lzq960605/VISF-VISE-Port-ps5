//! Fork: what VISF does about the game's missions, by the game's own mark (`rva::mission_byte`).
//!
//! - Nobody is invited from the phone while the mark says that a mission is on. It is refused, not kept for later.
//! - `intimacy.mission_dismiss` (on, read when the game starts): whoever VISF has with the player leaves when a mission
//!   begins, and nothing is paid for it. The mark has to last `HOLD_MS`, and it is done once in each mission: who comes
//!   later stays.
//! - With that option on, "Dismiss All Followers" during a mission is free too (`dismiss_all_is_free`).
//! - Every change of the mark is in the log. When it cannot be read, everything goes on as without it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

use crate::rva;

pub const KEY: &str = "intimacy.mission_dismiss";
const HOLD_MS: u64 = 2_000;
const LINE_MS: u64 = 1_000;
pub const REFUSED: &str = "Not during a mission.";

static DISMISS: AtomicBool = AtomicBool::new(true);

struct State {
    /// The byte as it was last read, once it was looked for.
    byte: Option<Option<u8>>,
    /// How often it changed since the last line in the log, and when that was.
    changes: u32,
    line_at: Option<u64>,
    /// A mission is on since then.
    since: Option<u64>,
    done: bool,
}
static STATE: Mutex<State> = Mutex::new(State { byte: None, changes: 0, line_at: None, since: None, done: false });

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn init() {
    let on = bbc_mods::switches::saved_value(KEY).unwrap_or(true);
    DISMISS.store(on, Ordering::Relaxed);
    tracing::info!("intimacy/mission: {KEY} = {}: who is with the player {} when a mission begins", u8::from(on), if on { "leaves" } else { "stays" });
}

/// Whether an invitation of `name`'s may not be accepted now. The player is told why.
pub fn refuses(name: &str) -> bool {
    let byte = rva::mission_byte();
    if !byte.is_some_and(|b| b != 0) {
        return false;
    }
    tracing::info!("intimacy/mission: the invitation of {name} is refused: the mission mark is {byte:?}");
    crate::notices::now(REFUSED, 3_500);
    true
}

/// Once per frame.
pub fn tick(now: u64) {
    let byte = rva::mission_byte();
    let mut s = state();
    if s.byte != Some(byte) {
        s.byte = Some(byte);
        s.changes += 1;
    }
    // A mark that comes and goes in every frame is one line per second.
    if s.changes > 0 && s.line_at.is_none_or(|at| now.saturating_sub(at) >= LINE_MS) {
        let what = match byte {
            None => "cannot be read",
            Some(0) => "says no mission",
            Some(_) => "says a mission is on",
        };
        tracing::info!(
            "intimacy/mission: the mark {what} ({byte:?}), {} change(s) since the last line; with the player: {}; {KEY} = {}",
            s.changes,
            crate::bootycall::try_company().unwrap_or("not known now"),
            u8::from(DISMISS.load(Ordering::Relaxed))
        );
        s.changes = 0;
        s.line_at = Some(now);
    }
    if byte.is_some_and(|b| b != 0) {
        let since = *s.since.get_or_insert(now);
        // Nobody to leave. Who comes during the mission stays.
        if now.saturating_sub(since) >= HOLD_MS && !s.done && crate::bootycall::try_idle() == Some(true) {
            s.done = true;
        }
    } else {
        s.since = None;
        s.done = false;
    }
}

/// Whether who is with the player has to leave now, as a mission began. Until `done`.
pub fn due(now: u64) -> bool {
    if !DISMISS.load(Ordering::Relaxed) || rva::mission_flag() != Some(true) {
        return false;
    }
    let s = state();
    !s.done && s.since.is_some_and(|t| now.saturating_sub(t) >= HOLD_MS)
}
/// Whether whoever leaves with "Dismiss All Followers" now pays and is paid nothing, as when a mission begins.
pub fn dismiss_all_is_free() -> bool {
    DISMISS.load(Ordering::Relaxed) && rva::mission_flag() == Some(true)
}
pub fn done() {
    state().done = true;
}

#[cfg(test)]
pub fn sim_dismiss(on: bool) -> bool {
    DISMISS.swap(on, Ordering::Relaxed)
}
