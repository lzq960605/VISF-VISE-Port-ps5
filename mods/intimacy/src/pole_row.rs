//! Fork: "Dance on Pole" in the game's list at the bottom right, while a woman who is on her own holds the aim control
//! with empty hands next to a pole. Nothing is there for only walking up to one, so nobody starts it by accident.
//!
//! - It is there together with "Twerk" and under the same conditions (`twerk_row::may_show_locked`), and only next to a
//!   pole that `escort.rs` found. It is on the second key of the rows on whoever he focuses (`focus.rs`): C, or the click
//!   of the right stick. With the usual keys the game draws it above "Twerk".
//! - Pressed, her hands are looked at again by the script thread, as for the twerk, and the dance begins in the next frame.
//! - It goes before any other option on its key from its first frame on, as the rows on whoever he focuses: "Inspect" of
//!   the game is on C too, and is back as soon as the row goes. "Twerk" still takes nothing from anybody.
//! - The key only counts if it was seen up with the row drawn. On a controller, letting go of a shoulder button is no
//!   press: the button itself has to be up first. While the row is there, what the key does in the game (C
//!   looks behind) is held back, and until it is up if it was pressed.
//! - In the club and for a paying client the pole has its own options, as ever: `strip_club.rs` and `escort.rs`.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};

use crate::focus::{Keys, blocked, button, on_pad, second_button};
use crate::keybinds::{self, Action};
use crate::prompt;
use crate::rva::*;
use crate::twerk_row::{AGAIN, STALE_MS, may_show_locked, may_start_locked};

pub const TEXT: &str = "Dance on Pole";
const POLL_MS: u64 = 200;
/// While it is not there and a pole is near: "Inspect" would be on screen until the row is.
const NEAR_MS: u64 = 50;
/// How often it is looked at whether the row on screen may still be there.
const CHECK_MS: u64 = 10;
/// How soon it is looked at whether the game draws a row that was just asked for.
const FIRST_LOOK_MS: u64 = 30;
/// The game may say for one frame that the focus is not held.
const MISSES: u8 = 2;

static LAST_MS: AtomicU64 = AtomicU64::new(0);
static CHECK_AT: AtomicU64 = AtomicU64::new(0);
static MISSED: AtomicU8 = AtomicU8::new(0);
static SHOWN: AtomicBool = AtomicBool::new(false);
/// When it was asked for.
static SHOWN_AT: AtomicU64 = AtomicU64::new(0);
/// The button of the row while the game draws it, or 0.
static DRAWN: AtomicU32 = AtomicU32::new(0);
/// The button that went down with the row there, until it is up, and when the keys were last read.
static PRESSED: AtomicU32 = AtomicU32::new(0);
static KEYS_AT: AtomicU64 = AtomicU64::new(0);
/// The press that nobody has answered yet, and when it was answered with a yes. 0: none.
static ASKED_AT: AtomicU64 = AtomicU64::new(0);
static YES_AT: AtomicU64 = AtomicU64::new(0);
static STATE: Mutex<State> = Mutex::new(State { up: false, pad: false, hidden: 0, why: None, lines: 0 });

struct State {
    /// The key was seen up with the row drawn, on this device.
    up: bool,
    pad: bool,
    /// Looks in a row without being drawn, and what the log already says.
    hidden: u8,
    why: Option<u8>,
    lines: u8,
}

#[inline]
pub fn has_work(now: u64) -> bool {
    let since = |at: &AtomicU64| now.saturating_sub(at.load(Ordering::Relaxed));
    if ASKED_AT.load(Ordering::Acquire) != 0 {
        return true;
    }
    if SHOWN.load(Ordering::Acquire) {
        return since(&CHECK_AT) >= CHECK_MS;
    }
    crate::escort::is_near_pole_fast() && crate::escort::enabled() && crate::is_enabled() && since(&LAST_MS) >= NEAR_MS
}

/// Whether the row may be there now, and then whether she focuses nobody; or why not.
unsafe fn look_locked() -> Result<bool, &'static str> {
    if !crate::escort::pole_of_her_own() {
        return Err("no pole of her own nearby");
    }
    if !crate::escort::no_client().ok_or(AGAIN)? {
        return Err("a client is on his way or here");
    }
    let button = second_button();
    if button == 0 || button == crate::focus::button() {
        return Err("no key of its own");
    }
    unsafe { may_show_locked() }
}

/// Answers the press that is waiting. Must run under the natives lock.
fn answer_locked(now: u64) {
    let asked = ASKED_AT.load(Ordering::Acquire);
    if asked == 0 {
        return;
    }
    if now.saturating_sub(asked) <= STALE_MS {
        match unsafe { may_start_locked() } {
            // The next time, while the press is new.
            Err(AGAIN) => return,
            Err(why) => tracing::info!("intimacy/pole: she does not start: {why}"),
            Ok(_) => YES_AT.store(now.max(1), Ordering::Release),
        }
    }
    ASKED_AT.store(0, Ordering::Release);
}

/// Every frame, with whether the row was taken in it. True when the dance has to start.
pub fn start(pressed: bool) -> bool {
    start_at(crate::now_ms(), pressed)
}

fn start_at(now: u64, pressed: bool) -> bool {
    let yes = YES_AT.swap(0, Ordering::AcqRel);
    if yes != 0 && now.saturating_sub(yes) <= STALE_MS && able() {
        ASKED_AT.store(0, Ordering::Release);
        return true;
    }
    if pressed {
        ASKED_AT.store(now.max(1), Ordering::Release);
    }
    false
}

/// What can be known from any thread.
fn able() -> bool {
    blocked().is_none() && !crate::strip_club::is_on_shift() && crate::escort::pole_of_her_own() && crate::escort::no_client() == Some(true) && crate::escort::could_twerk() == Some(true)
}

/// Shows or hides the row. Must run under the natives lock.
pub fn pump_locked(now: u64) {
    answer_locked(now);
    CHECK_AT.store(now, Ordering::Relaxed);
    let look = unsafe { look_locked() };
    if look == Err(AGAIN) {
        return;
    }
    if look == Err("not focusing") && SHOWN.load(Ordering::Acquire) && MISSED.fetch_add(1, Ordering::Relaxed) + 1 < MISSES {
        return;
    }
    let Ok(mut st) = STATE.try_lock() else { return };
    let alone = look == Ok(true);
    let button = second_button();
    let was = SHOWN.load(Ordering::Acquire);
    if was && look.is_ok() && now.saturating_sub(LAST_MS.load(Ordering::Relaxed)) < POLL_MS {
        // Still there, and a whole look is not due yet.
        MISSED.store(0, Ordering::Relaxed);
        return;
    }
    LAST_MS.store(now, Ordering::Relaxed);
    let Some(row) = prompt::set_pole_row(look.is_ok().then_some((TEXT, button)), alone) else {
        // The prompts were busy: nothing counts until it is known what is on screen.
        DRAWN.store(0, Ordering::Relaxed);
        LAST_MS.store(0, Ordering::Relaxed);
        st.up = false;
        return;
    };
    MISSED.store(0, Ordering::Relaxed);
    if row.on && !was {
        (st.up, st.hidden, st.why) = (false, 0, None);
        SHOWN_AT.store(now, Ordering::Relaxed);
        LAST_MS.store((now + FIRST_LOOK_MS).saturating_sub(POLL_MS), Ordering::Relaxed);
        tracing::info!("intimacy/pole: asking for '{TEXT}' ({})", if on_pad() { "controller" } else { "keyboard" });
    } else if row.on {
        watch(&mut st, row, alone);
    }
    DRAWN.store(if row.on && row.why == 0 { button } else { 0 }, Ordering::Relaxed);
    SHOWN.store(row.on, Ordering::Release);
}

/// Writes down whether the game draws the row, and helps it if it does not.
fn watch(st: &mut State, row: prompt::Row, alone: bool) {
    st.hidden = if row.why == 0 { 0 } else { st.hidden.saturating_add(1) };
    if st.why != Some(row.why) && st.lines < 20 {
        st.why = Some(row.why);
        st.lines += 1;
        if row.why == 0 {
            tracing::info!("intimacy/pole: the game DRAWS '{TEXT}' (control={:#x}, types={:#x}, order={})", row.control, row.types, row.place);
        } else {
            tracing::info!("intimacy/pole: the game does NOT draw '{TEXT}': reason {} ({}) (control={:#x}, types={:#x})", row.why, prompt::why_hidden(row.why), row.control, row.types);
        }
    }
    if let Some(done) = prompt::help_pole_row(row, st.hidden, alone) {
        tracing::info!("intimacy/pole: '{TEXT}': {done}");
        st.hidden = 0;
    }
}

/// Reads the key. True in the frame in which the row is taken: that is a press for `start`.
pub fn tick_frame(keys: Keys) -> bool {
    tick_at(crate::now_ms(), keys.second_held, keys.second_down)
}

/// `held`: the key is down and is the row's. `down`: it is down, maybe for something else.
fn tick_at(now: u64, held: bool, down: bool) -> bool {
    KEYS_AT.store(now, Ordering::Relaxed);
    if !held {
        PRESSED.store(0, Ordering::Relaxed);
    }
    let shown = SHOWN.load(Ordering::Acquire);
    if shown && blocked().is_some() {
        // The script thread may be standing still, as in the pause menu.
        prompt::focus_rows_yield();
    }
    let Ok(mut st) = STATE.try_lock() else { return false };
    let pad = on_pad();
    if st.pad != pad {
        // Half a press on one device is none on the other. The other icon at once.
        (st.pad, st.up) = (pad, false);
        DRAWN.store(0, Ordering::Relaxed);
        PRESSED.store(0, Ordering::Relaxed);
        LAST_MS.store(0, Ordering::Relaxed);
        return false;
    }
    if !shown {
        return false;
    }
    let fresh = now.saturating_sub(CHECK_AT.load(Ordering::Relaxed)) <= STALE_MS;
    let mine = DRAWN.load(Ordering::Relaxed);
    let drawn = fresh
        && mine != 0
        && mine == second_button()
        && mine != button()
        && MISSED.load(Ordering::Relaxed) == 0
        && prompt::pole_drawn().unwrap_or(true);
    if drawn && held {
        PRESSED.store(mine, Ordering::Relaxed);
    }
    let hit = held && st.up && drawn;
    st.up = drawn && !held && !down;
    // Asked again: what the row stands for may have changed since the last look.
    if !hit || crate::focus::shown() || !able() {
        return false;
    }
    tracing::info!("intimacy/pole: '{TEXT}' taken");
    true
}

/// What is held back in the game in this frame: the button on a controller, or the key.
pub fn held_back(now: u64) -> (u32, Option<i32>) {
    let fresh = |at: &AtomicU64| now.saturating_sub(at.load(Ordering::Relaxed)) <= STALE_MS;
    let pressed = if fresh(&KEYS_AT) { PRESSED.load(Ordering::Relaxed) } else { 0 };
    let there = SHOWN.load(Ordering::Acquire) && MISSED.load(Ordering::Relaxed) == 0 && fresh(&CHECK_AT);
    // Just asked for, it is as good as drawn: a key that is quicker than the first look is not the game's.
    let new = now.saturating_sub(SHOWN_AT.load(Ordering::Relaxed)) <= POLL_MS;
    let mask = pressed | if !there { 0 } else if new { second_button() } else { DRAWN.load(Ordering::Relaxed) };
    if mask == 0 || crate::is_scene_active() || is_game_paused() || is_cellphone_active() {
        return (0, None);
    }
    if on_pad() { (mask, None) } else { (0, Some(keybinds::current().get(Action::FocusSecond).0.key)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamepad::{BTN_DPAD_RIGHT, BTN_LB, BTN_RB, BTN_RTHUMB, PadState};
    use crate::prompt::sim_prompts;
    use crate::{escort, focus, sim, twerk_row};

    /// She plays with Lucia's model next to a pole, holds the aim with empty hands, and nobody is there.
    fn setup() {
        // The real clock: `escort.rs` and `twerk_row.rs` read it too.
        while crate::now_ms() < 1_000 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        sim_prompts::install();
        keybinds::sim_vodka_icons();
        focus::sim_game_ok();
        crate::sim_kbm(true);
        sim::play_as(LUCIA_MODEL_KEY);
        sim::set_pos(1, 1.5);
        sim::set_focus_on_nobody();
        escort::set_enabled(true);
        escort::sim_near_pole();
        frame(Keys::default());
    }
    /// The script thread, `n` whole looks.
    fn look() {
        for _ in 0..3 {
            for at in [&LAST_MS, &CHECK_AT] {
                at.store(0, Ordering::Relaxed);
            }
            let now = crate::now_ms();
            if has_work(now) {
                pump_locked(now);
            }
            // Its own looks are at its own pace: far enough apart.
            twerk_row::sim_look();
        }
    }
    /// One frame, as in `lib.rs`.
    fn frame(keys: Keys) {
        let twerk = twerk_row::tick_frame(keys);
        let pole = tick_frame(keys);
        let pole_start = start(pole);
        let twerk_start = twerk_row::start(twerk && !pole);
        escort::tick_frame(true, false, false, false, twerk_start, pole_start);
    }
    const NONE: Keys = Keys { use_pressed: false, use_held: false, second_held: false, second_down: false, home_held: false };
    const C: Keys = Keys { second_held: true, second_down: true, ..NONE };
    const E: Keys = Keys { use_pressed: true, use_held: true, ..NONE };
    const BOTH: Keys = Keys { second_held: true, second_down: true, ..E };
    /// The keys go up, down and up, with the script thread in between.
    fn press(keys: Keys) {
        frame(NONE);
        frame(keys);
        look();
        frame(Keys { use_pressed: false, ..keys });
        look();
        frame(NONE);
    }
    fn on_pole() -> bool {
        escort::is_pole_dancing().is_some()
    }
    fn dances() -> bool {
        escort::is_active_dance_or_solicit()
    }
    fn stop() {
        escort::request_abort("test");
        escort::sim_near_pole();
        look();
    }
    fn rows() -> (bool, bool) {
        look();
        (sim_prompts::pole().is_some(), sim_prompts::twerk().is_some())
    }

    #[test]
    fn only_while_she_aims_and_above_the_twerk() {
        sim::isolated("pole_row::tests::only_while_she_aims_and_above_the_twerk", || {
            setup();
            sim::set_held(false);
            assert_eq!(rows(), (false, false), "next to it, and nothing");
            // The dance's own first key, on which it was: nothing there, and nothing happens.
            assert!(prompt::set_escort_prompts(Some(TEXT), None, None) && prompt::set_escort_prompts(None, None, None));
            for down in [false, true, false, true] {
                frame(NONE);
                unsafe { escort::pump_script_thread_locked(crate::now_ms()) };
                assert!(sim_prompts::others().is_empty(), "{:?}", sim_prompts::others());
                sim_prompts::press_escort(down);
                frame(NONE);
                assert!(!dances());
            }
            press(C);
            assert!(!dances(), "C without aiming is the game's");
            assert_eq!(held_back(crate::now_ms()), (0, None));

            sim::set_held(true);
            assert_eq!(rows(), (true, true));
            assert_eq!(sim_prompts::pole(), Some((TEXT.to_owned(), sim_prompts::control_of(BTN_RTHUMB))));
            assert_eq!(focus::button_of(b'C' as i32), BTN_RTHUMB, "the icon is the key that answers");
            assert_eq!(sim_prompts::pole_state(), (1.0e6, 0), "it goes first, and the game puts it in its place");
            assert_eq!(sim_prompts::twerk_state().2, 0.0, "the twerk takes no button");
            frame(NONE);
            assert_eq!(held_back(crate::now_ms()), (0, Some(b'C' as i32)));
            for down in [false, true, false] {
                sim_prompts::press_escort(down);
                frame(NONE);
                assert!(!dances(), "Y / E does not start it here either");
            }
            press(C);
            assert!(on_pole());
            assert_eq!(rows(), (false, false), "the dance has its own controls");
            stop();
            // Away from it, only the twerk. With E it is that one, as ever.
            escort::sim_no_pole();
            assert_eq!(rows(), (false, true));
            press(C);
            assert!(!dances());
            escort::sim_near_pole();
            assert_eq!(rows(), (true, true));
            press(E);
            assert!(dances() && !on_pole());
        });
    }

    /// With a client on his way or at her side there is the twerk, and no pole, as ever.
    #[test]
    fn not_with_a_client_there() {
        sim::isolated("pole_row::tests::not_with_a_client_there", || {
            setup();
            assert_eq!(rows(), (true, true));
            sim::set_pos(1, 20.0);
            sim::set_car_pos(20.0);
            escort::sim_waits(sim::ped(1));
            escort::sim_near_pole();
            assert_eq!(rows(), (false, true));
            press(C);
            assert!(!escort::is_dancing());
            press(E);
            assert!(escort::is_dancing() && !on_pole());
            stop();
        });
    }

    #[test]
    fn both_keys_at_once_start_one_thing() {
        sim::isolated("pole_row::tests::both_keys_at_once_start_one_thing", || {
            setup();
            assert_eq!(rows(), (true, true));
            press(BOTH);
            assert!(on_pole(), "the one on top");
            stop();
            // One frame apart, before anything is answered: one of them, and it goes on.
            assert_eq!(rows(), (true, true));
            for (first, name) in [(C, "C"), (E, "E")] {
                frame(NONE);
                frame(first);
                frame(Keys { use_pressed: name != "E", ..BOTH });
                look();
                frame(Keys { use_pressed: false, ..BOTH });
                assert!(dances(), "{name}");
                let pole = on_pole();
                for _ in 0..3 {
                    look();
                    frame(Keys { use_pressed: false, ..BOTH });
                    assert!(dances() && on_pole() == pole, "{name}");
                }
                frame(NONE);
                stop();
                assert_eq!(rows(), (true, true), "{name}");
            }
        });
    }

    #[test]
    fn nothing_else_is_going_on() {
        sim::isolated("pole_row::tests::nothing_else_is_going_on", || {
            setup();
            let ask = |on: bool| {
                if on {
                    crate::native_ui::open_focus_modal(crate::adult::pin(sim::ped(1), "t").unwrap(), "V")
                } else {
                    crate::native_ui::dismiss_kitchen_choice_modal()
                }
            };
            let ways: [(&str, &dyn Fn(bool)); 11] = [
                ("armed", &sim::set_armed),
                ("not aiming", &|on| sim::set_held(!on)),
                ("a mission", &|on| sim::set_mission(Some(on))),
                ("phone", &sim::set_phone),
                ("paused", &sim::set_paused),
                ("scene", &crate::sim_scene),
                ("a question", &ask),
                ("club shift", &crate::strip_club::sim_shift),
                ("the club's own options", &crate::strip_club::sim_owns_prompts),
                ("the option turned off", &|on| escort::set_enabled(!on)),
                ("Jason", &|on| sim::play_as(if on { JASON_MODEL_KEY } else { LUCIA_MODEL_KEY })),
            ];
            for (why, set) in ways {
                escort::sim_near_pole();
                assert!(rows().0, "before {why}");
                // It begins with the row there, before the next look: the press is answered with a no.
                frame(NONE);
                set(true);
                // Only letting go of the aim is no reason: the row was there when she pressed.
                if why != "not aiming" {
                    frame(C);
                    look();
                    frame(C);
                    assert!(!dances(), "{why}, a moment later");
                }
                frame(NONE);
                assert!(!rows().0, "{why}");
                press(C);
                assert!(!dances(), "{why}");
                set(false);
                stop();
            }
            assert!(rows().0);
            press(C);
            assert!(on_pole());
        });
    }

    /// Whoever she aims at: as with "Twerk". With somebody with her it is not there at all, and a paying client has his own.
    #[test]
    fn who_is_there_and_who_is_with_her() {
        sim::isolated("pole_row::tests::who_is_there_and_who_is_with_her", || {
            setup();
            sim::set_focus(Some(1));
            assert_eq!(rows(), (true, true), "a stranger without options");
            // If the game does not give it the button after all, it is no option, and the key is the game's.
            std::thread::sleep(std::time::Duration::from_millis(POLL_MS + 50));
            for why in [3, 36] {
                sim_prompts::hide_pole(why);
                look();
                press(C);
                assert!(!dances(), "it is not on screen");
                assert_eq!(held_back(crate::now_ms()), (0, None));
            }
            sim_prompts::hide_pole(0);
            crate::bootycall::request_adopt_live_companion(sim::ped(1), "Raul", false);
            for t in [1_000, 1_200, 1_400] {
                unsafe { crate::bootycall::pump_script_thread_locked(t) };
            }
            for alone in [false, true] {
                if alone {
                    sim::set_focus_on_nobody();
                }
                escort::sim_near_pole();
                assert_eq!(rows(), (false, false));
                press(C);
                assert!(!dances());
            }
            // The paying client: without aiming, on the dance's own first key.
            crate::bootycall::sim_paying();
            sim::set_held(false);
            escort::sim_near_pole();
            frame(NONE);
            unsafe { escort::pump_script_thread_locked(crate::now_ms()) };
            assert!(sim_prompts::others().iter().any(|t| t == "Dance on Pole for Client"), "{:?}", sim_prompts::others());
            sim::set_held(true);
            assert!(!rows().0, "not twice");
            press(C);
            assert!(!dances());
            for down in [false, true] {
                sim_prompts::press_escort(down);
                frame(NONE);
            }
            assert!(on_pole());
        });
    }

    /// Out of the club and still next to a pole: what the club had on screen goes, and only the aim brings the option.
    #[test]
    fn nothing_of_the_club_stays_next_to_a_pole() {
        sim::isolated("pole_row::tests::nothing_of_the_club_stays_next_to_a_pole", || {
            setup();
            sim::set_held(false);
            crate::strip_club::sim_owns_prompts(true);
            frame(NONE);
            assert!(prompt::set_escort_prompts(Some(TEXT), Some("Clock In"), None));
            assert_eq!(sim_prompts::others().len(), 2);
            crate::strip_club::sim_owns_prompts(false);
            escort::sim_near_pole();
            for _ in 0..2 {
                frame(NONE);
                unsafe { escort::pump_script_thread_locked(crate::now_ms()) };
            }
            assert!(sim_prompts::others().is_empty(), "{:?}", sim_prompts::others());
            assert_eq!(rows(), (false, false));
            sim::set_held(true);
            assert_eq!(rows(), (true, true));
        });
    }

    /// In the letters of the game, so in Russian and Chinese as `intimacy.language_game_font` says.
    #[test]
    fn it_is_in_the_language_of_the_mod() {
        use crate::lang::{Lang, Way, sim as lang_sim, text};
        let all = Lang::ALL.map(|l| lang_sim::with(l, || text(Way::Prompt, TEXT).into_owned()));
        for (i, t) in all.iter().enumerate() {
            assert_eq!(t == TEXT, Lang::ALL[i] == Lang::En, "{t}");
            assert!(!all[..i].contains(t), "{t}");
        }
    }

    /// "Inspect" of the game is on C with a score of some ten thousands.
    #[test]
    fn it_goes_before_inspect_and_gives_it_back() {
        sim::isolated("pole_row::tests::it_goes_before_inspect_and_gives_it_back", || {
            setup();
            const INSPECT: f32 = 20_801.9;
            let theirs = || sim_prompts::rival_of_pole(INSPECT);
            sim::set_held(false);
            look();
            assert!(theirs());
            // One pass of the script thread is enough, and it is so from the first frame of the row.
            sim::set_held(true);
            LAST_MS.store(0, Ordering::Relaxed);
            pump_locked(crate::now_ms());
            assert_eq!(sim_prompts::pole_score_at_birth(), 1.0e6);
            assert!(!theirs(), "at once");
            assert_eq!(held_back(crate::now_ms()), (0, Some(b'C' as i32)), "C is the row's before the first look at it");
            assert!(rows().0 && !theirs());
            let ways: [(&str, &dyn Fn(bool)); 6] = [
                ("let go", &|on| sim::set_held(!on)),
                ("away from it", &|on| if on { escort::sim_no_pole() } else { escort::sim_near_pole() }),
                ("armed", &sim::set_armed),
                ("a mission", &|on| sim::set_mission(Some(on))),
                ("phone", &sim::set_phone),
                ("paused", &sim::set_paused),
            ];
            for (why, set) in ways {
                assert!(!theirs(), "before {why}");
                set(true);
                for _ in 0..MISSES {
                    CHECK_AT.store(0, Ordering::Relaxed);
                    pump_locked(crate::now_ms());
                }
                assert!(theirs(), "{why}: it has its button back");
                frame(NONE);
                assert_eq!(held_back(crate::now_ms()), (0, None), "{why}");
                set(false);
                assert!(rows().0);
            }
            // It wins again after another key too.
            let other = keybinds::choice_options_for(Action::FocusSecond)
                .iter()
                .copied()
                .find(|k| ![focus::button(), BTN_RTHUMB, 0].contains(&focus::button_of(k.0.key)))
                .unwrap();
            keybinds::set_action_keys(Action::FocusSecond, other);
            assert!(rows().0 && !theirs());
            keybinds::set_action_keys(Action::FocusSecond, keybinds::KeyPair::single(b'C' as i32));
            assert!(rows().0 && !theirs());
            // Pressed: only the dance, and C is not the game's until it is up.
            frame(NONE);
            frame(C);
            look();
            frame(C);
            assert!(on_pole());
            look();
            assert!(sim_prompts::pole().is_none());
            assert_eq!(held_back(crate::now_ms()), (0, Some(b'C' as i32)));
            frame(NONE);
            assert_eq!(held_back(crate::now_ms()), (0, None));
        });
    }

    /// What `strip_club.rs` asks for does not go through the row.
    #[test]
    fn the_club_starts_it_as_ever() {
        sim::isolated("pole_row::tests::the_club_starts_it_as_ever", || {
            setup();
            sim::set_held(false);
            crate::strip_club::sim_shift(true);
            assert!(escort::request_start_nearby_pole_dance());
            assert!(on_pole());
        });
    }

    #[test]
    fn with_a_controller_and_with_other_keys() {
        sim::isolated("pole_row::tests::with_a_controller_and_with_other_keys", || {
            setup();
            assert!(rows().0);
            // Half a press with the keyboard is none with the controller.
            frame(NONE);
            crate::sim_kbm(false);
            frame(C);
            look();
            assert!(!dances());
            let keys = |before: u32, down: u32| Keys::of_pad(&PadState::sim(before, down), true);
            frame(keys(0, 0));
            assert!(rows().0);
            assert_eq!(sim_prompts::pole().unwrap().1, sim_prompts::control_of(BTN_RTHUMB));
            frame(keys(0, 0));
            assert_eq!(held_back(crate::now_ms()), (BTN_RTHUMB, None));
            // "Inspect" is on the right stick click too.
            assert!(!sim_prompts::rival_of_pole(20_801.9));
            sim::set_held(false);
            for _ in 0..MISSES {
                CHECK_AT.store(0, Ordering::Relaxed);
                pump_locked(crate::now_ms());
            }
            assert!(sim_prompts::rival_of_pole(20_801.9), "it has its button back");
            assert_eq!(held_back(crate::now_ms()), (0, None));
            sim::set_held(true);
            assert!(rows().0 && !sim_prompts::rival_of_pole(20_801.9));
            frame(keys(0, 0));
            press(keys(BTN_LB, BTN_LB | BTN_RTHUMB));
            assert!(!dances(), "with a shoulder button it is something else");
            press(keys(0, BTN_RTHUMB));
            assert!(on_pole());
            stop();
            // The ones he has chosen.
            crate::sim_kbm(true);
            frame(NONE);
            let other = keybinds::choice_options_for(Action::FocusSecond)
                .iter()
                .copied()
                .find(|k| ![focus::button(), BTN_RTHUMB, 0].contains(&focus::button_of(k.0.key)))
                .unwrap();
            keybinds::set_action_keys(Action::FocusSecond, other);
            assert!(rows().0);
            assert_eq!(sim_prompts::pole().unwrap().1, sim_prompts::control_of(focus::button_of(other.0.key)));
            frame(NONE);
            assert_eq!(held_back(crate::now_ms()).1, Some(other.0.key));
            assert_ne!(focus::button(), 0);
            assert_eq!(focus::button(), BTN_DPAD_RIGHT);
        });
    }

    /// Down since a shoulder button was held: it is not pressed again by letting go of that one.
    #[test]
    fn letting_go_of_a_shoulder_button_is_no_press() {
        sim::isolated("pole_row::tests::letting_go_of_a_shoulder_button_is_no_press", || {
            // A file of its own: the button chosen below is saved.
            let ini = std::env::temp_dir().join(format!("visf-pole-row-{}.ini", std::process::id()));
            unsafe { std::env::set_var("BBC_INTIMACY_KEYS_INI", &ini) };
            setup();
            crate::sim_kbm(false);
            let keys = |before: u32, down: u32| Keys::of_pad(&PadState::sim(before, down), true);
            let own = keybinds::pad_choice_options_for(keybinds::PadAction::FocusSecond)
                .iter()
                .copied()
                .find(|b| b.button != 0 && !keybinds::focus_pad_buttons().contains(&b.button))
                .unwrap();
            for chosen in [None, Some(own)] {
                if let Some(bind) = chosen {
                    keybinds::set_pad_bind(keybinds::PadAction::FocusSecond, bind);
                }
                let button = chosen.map_or(BTN_RTHUMB, |b| b.button);
                for shoulder in [BTN_LB, BTN_RB, BTN_LB | BTN_RB] {
                    let what = format!("{button:#x} with {shoulder:#x}");
                    frame(keys(0, 0));
                    assert!(rows().0, "{what}");
                    frame(keys(0, 0));
                    frame(keys(0, shoulder));
                    frame(keys(shoulder, shoulder | button));
                    look();
                    frame(keys(shoulder | button, shoulder | button));
                    let mut before = shoulder | button;
                    for _ in 0..4 {
                        frame(keys(before, button));
                        look();
                        before = button;
                        assert!(!dances(), "{what}: only the shoulder button is up");
                    }
                    // Up and down again: that is a press.
                    press(keys(0, button));
                    assert!(on_pole(), "{what}");
                    stop();
                }
                // The shoulder button up before the press, as ever.
                frame(keys(0, 0));
                assert!(rows().0);
                frame(keys(0, BTN_LB));
                frame(keys(BTN_LB, 0));
                frame(keys(0, button));
                look();
                frame(keys(button, button));
                assert!(on_pole());
                frame(keys(button, 0));
                stop();
            }
            let _ = std::fs::remove_file(&ini);
        });
    }

    #[test]
    fn the_key_has_to_be_seen_up_with_the_row_there() {
        sim::isolated("pole_row::tests::the_key_has_to_be_seen_up_with_the_row_there", || {
            setup();
            sim::set_held(false);
            look();
            frame(C);
            sim::set_held(true);
            assert!(rows().0);
            for _ in 0..3 {
                frame(C);
                look();
            }
            assert!(!dances(), "down since before");
            press(C);
            assert!(on_pole());
        });
    }
}
