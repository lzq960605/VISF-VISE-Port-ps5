//! Fork: "Move (hold RB + sticks)" in the game's list at the bottom right while Lucia is on the pole or gives a lap dance
//! and a controller is in use. It only informs: the buttons are read where they always were (`lib.rs`), and the row has
//! the button that is really set for it. The keyboard has nothing for this, so there is no row with it.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::keybinds::pad_btn_to_name;
use crate::prompt;

const REFRESH_MS: u64 = 200;

/// What is wanted: the button of the icon, and all that are held.
static WANT: Mutex<Option<(u32, String)>> = Mutex::new(None);
static WANTED: AtomicBool = AtomicBool::new(false);
static SHOWN: AtomicBool = AtomicBool::new(false);
static DRAWN: AtomicBool = AtomicBool::new(false);
static LAST_MS: AtomicU64 = AtomicU64::new(0);

fn want() -> Option<(u32, String)> {
    WANT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn names(mask: u32) -> String {
    (0..32).map(|b| mask & 1 << b).filter(|&b| b != 0).map(pad_btn_to_name).collect::<Vec<_>>().join(" + ")
}

/// Once a frame. `dancing`: she can be moved. `mask`: the buttons to hold for that.
pub fn tick(dancing: bool, mask: u32) {
    let on = dancing
        && mask != 0
        && !crate::is_kbm_input_active()
        && !crate::is_scene_active()
        && !crate::rva::is_game_paused()
        && !crate::native_ui::is_modal_open()
        && !crate::rva::is_cellphone_active();
    if !on && !WANTED.load(Ordering::Relaxed) {
        return;
    }
    // Of two, the icon is the lower one; the text has both.
    *WANT.lock().unwrap_or_else(|e| e.into_inner()) = on.then(|| (1 << mask.trailing_zeros(), names(mask)));
    WANTED.store(on, Ordering::Release);
}

#[inline]
pub fn has_work(now: u64) -> bool {
    let (want, shown) = (WANTED.load(Ordering::Acquire), SHOWN.load(Ordering::Acquire));
    (shown && !want) || (want && now.saturating_sub(LAST_MS.load(Ordering::Relaxed)) >= REFRESH_MS)
}

/// Shows or hides the row. Must run under the natives lock.
pub fn pump_locked(now: u64) {
    LAST_MS.store(now, Ordering::Relaxed);
    let want = want();
    let text = want.as_ref().map(|(b, held)| (format!("Move (hold {held} + sticks)"), *b));
    // Busy: asked again.
    let Some(row) = prompt::set_move_row(text.as_ref().map(|(t, b)| (t.as_str(), *b))) else { return };
    if row.on != SHOWN.swap(row.on, Ordering::AcqRel) {
        tracing::info!("intimacy/move_row: {}", text.as_ref().filter(|_| row.on).map_or("hidden", |t| t.0.as_str()));
    }
    let drawn = row.on && row.why == 0;
    if drawn != DRAWN.swap(drawn, Ordering::AcqRel) && row.on {
        tracing::info!("intimacy/move_row: {} (reason {})", prompt::why_hidden(row.why), row.why);
    }
}

pub fn drawn_or_not_wanted() -> bool {
    !WANTED.load(Ordering::Acquire) || DRAWN.load(Ordering::Acquire)
}

/// The buttons that are held to move, or nothing when she cannot be moved now.
pub fn hold() -> String {
    want().map_or(String::new(), |w| w.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamepad::{BTN_LB, BTN_RB};
    use crate::prompt::sim_prompts;
    use crate::sim;

    #[test]
    fn only_with_a_controller_and_with_the_real_button() {
        sim::isolated("move_row::tests::only_with_a_controller_and_with_the_real_button", || {
            sim_prompts::install();
            let mut now = 10_000;
            let mut step = |dancing, mask| {
                now += 250;
                tick(dancing, mask);
                if has_work(now) {
                    pump_locked(now);
                }
                sim_prompts::move_row()
            };
            crate::ACTIVE_INPUT_KBM.store(true, Ordering::Relaxed);
            assert_eq!(step(true, BTN_RB), None);
            crate::ACTIVE_INPUT_KBM.store(false, Ordering::Relaxed);
            assert_eq!(step(false, BTN_RB), None);
            assert_eq!(step(true, BTN_RB), Some(("Move (hold RB + sticks)".into(), sim_prompts::control_of(BTN_RB))));
            sim_prompts::hide_move_row(3);
            step(true, BTN_RB);
            assert!(!drawn_or_not_wanted());
            sim_prompts::hide_move_row(0);
            step(true, BTN_RB);
            assert!(drawn_or_not_wanted());
            assert_eq!(step(true, BTN_LB), Some(("Move (hold LB + sticks)".into(), sim_prompts::control_of(BTN_LB))));
            assert_eq!(step(true, 0), None);
            // Everything that hides it, and then it is back.
            let off: [fn(bool); 4] = [
                |on| crate::ACTIVE_INPUT_KBM.store(on, Ordering::Relaxed),
                |on| crate::SCENE_ACTIVE.store(on, Ordering::Release),
                sim::set_paused,
                sim::set_phone,
            ];
            for f in off {
                assert!(step(true, BTN_RB).is_some());
                f(true);
                assert_eq!(step(true, BTN_RB), None);
                f(false);
            }
            assert!(step(true, BTN_RB).is_some());
            assert_eq!(step(false, BTN_RB), None);
            assert!(!has_work(now + 1_000));
        });
    }
}
