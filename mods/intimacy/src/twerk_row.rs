//! Fork: "Twerk" in the game's list at the bottom right while a woman is played and the aim control is held with empty
//! hands, whether somebody is there or not. It starts the same dance as the key of `Action::Twerk`
//! (T, and LB + d-pad down, as it comes: "T" below).
//!
//! - Next to a pole "Dance on Pole" is above it, on another key (`pole_row.rs`).
//! - However it is asked for, by the row or by those keys, she only starts with empty hands and with nothing else going on
//!   (`may_start_locked`). That is looked at after the press, by the script thread: `start` keeps the press, the next
//!   `pump_locked` answers it, and the dance begins in the frame after. What cannot be known is a no. To stop a dance
//!   nothing is asked: that is `escort::tick_frame` alone.
//!
//! - With a client of the street on his way or at her side it is there too: she may twerk for him again. His options are on
//!   other buttons, and where they are not (another `bindings.ini`), the row is not there.
//! - It follows `intimacy.escort_dance`. Who may, and when, is what T asks: `escort::could_twerk`, and `adult.rs` too.
//! - It is on the first key of the rows on whoever he focuses (`focus.rs`): E, or the d-pad's right. While those rows are
//!   there, or he focuses his companion or partner, it is not. It never takes that button from an option of the game or
//!   of somebody else: then it is not drawn, and the key does nothing here.
//! - The key only counts if it was seen up with the row drawn. While the row is drawn, what its button does in the game
//!   is held back, and until the key is up if it was pressed. VODKA gives the game a button for the key, so
//!   that is the same with the keyboard.
//! - Not during a scene, a question, a shift or a private dance in the club, a mission, with the phone or in the pause menu.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};

use crate::focus::{Keys, blocked, button, game_ok, on_pad};
use crate::prompt;
use crate::rva::*;

pub const TEXT: &str = "Twerk";
const POLL_MS: u64 = 200;
/// How often it is looked at whether the row on screen may still be there.
const CHECK_MS: u64 = 10;
/// The game may say for one frame that the focus is not held.
const MISSES: u8 = 2;
/// What was looked at longer ago than this says nothing about now.
pub(crate) const STALE_MS: u64 = 300;
/// The mod's state was in use: what is on screen stays until the next look.
pub(crate) const AGAIN: &str = "again";

static LAST_MS: AtomicU64 = AtomicU64::new(0);
static CHECK_AT: AtomicU64 = AtomicU64::new(0);
static MISSED: AtomicU8 = AtomicU8::new(0);
static SHOWN: AtomicBool = AtomicBool::new(false);
/// The button of the row while the game draws it, or 0.
static DRAWN: AtomicU32 = AtomicU32::new(0);
/// The button that went down with the row there, until it is up, and when the keys were last read.
static PRESSED: AtomicU32 = AtomicU32::new(0);
static KEYS_AT: AtomicU64 = AtomicU64::new(0);
/// The press that nobody has answered yet, and when it was answered with a yes. 0: none.
static ASKED_AT: AtomicU64 = AtomicU64::new(0);
static YES_AT: AtomicU64 = AtomicU64::new(0);
static STATE: Mutex<State> = Mutex::new(State { up: false, pad: false, hidden: 0, why: None, lines: 0, said: "" });

struct State {
    /// The key was seen up with the row drawn, on this device.
    up: bool,
    pad: bool,
    /// Looks in a row without being drawn, and what the log already says.
    hidden: u8,
    why: Option<u8>,
    lines: u8,
    said: &'static str,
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
    if !crate::escort::enabled() || !crate::is_enabled() || since(&LAST_MS) < POLL_MS {
        return false;
    }
    // With Jason the game is not asked anything.
    let hers = local_player_ped().is_some_and(is_lucia_ped);
    if !hers {
        LAST_MS.store(now, Ordering::Relaxed);
    }
    hers
}

/// Whether she may start to dance now, by a row or by T, and then who she is; or why not.
pub(crate) unsafe fn may_start_locked() -> Result<usize, &'static str> {
    if !crate::escort::could_twerk().ok_or(AGAIN)? {
        return Err("she cannot start it now, or it is not a woman of this mod");
    }
    if let Some(why) = blocked() {
        return Err(why);
    }
    if crate::strip_club::is_on_shift() || crate::strip_club::is_lap_dancing_fast() {
        return Err("at work in the club");
    }
    if !game_ok() {
        return Err("the game's functions are not the expected ones");
    }
    let player = local_player_ped().ok_or("no player")?;
    if unsafe { ped_is_armed_locked(player) } {
        return Err("armed");
    }
    Ok(player)
}

/// Whether the row may be there now, and then whether he focuses nobody; or why not.
unsafe fn look_locked() -> Result<bool, &'static str> {
    if button() == 0 {
        return Err("no key");
    }
    if crate::escort::option_has(button()).ok_or(AGAIN)? {
        return Err("an option of the mod has its key");
    }
    unsafe { may_show_locked() }
}

/// The same for "Dance on Pole" (`pole_row.rs`), whatever its key.
pub(crate) unsafe fn may_show_locked() -> Result<bool, &'static str> {
    unsafe { may_start_locked()? };
    if crate::focus::shown() {
        return Err("the focused one has options of her own");
    }
    unsafe {
        if !player_focus_held_locked() {
            return Err("not focusing");
        }
        let Some(target) = player_focus_target_locked() else { return Ok(true) };
        let with_her = [crate::bootycall::active_companion_ped(), crate::bootycall::live_partner_protag_ped()];
        if with_her.into_iter().flatten().any(|p| entity_to_ref16_locked(p).is_some_and(|r| r.0 == target.0)) {
            return Err("she focuses who is with her");
        }
    }
    Ok(false)
}

/// Answers the press that is waiting. Must run under the natives lock.
fn answer_locked(now: u64) {
    let asked = ASKED_AT.load(Ordering::Acquire);
    if asked == 0 {
        return;
    }
    if now.saturating_sub(asked) > STALE_MS {
        ASKED_AT.store(0, Ordering::Release);
        return;
    }
    match unsafe { may_start_locked() } {
        // The next time, while the press is new.
        Err(AGAIN) => return,
        Err(why) => tracing::info!("intimacy/twerk: she does not start: {why}"),
        Ok(_) => YES_AT.store(now.max(1), Ordering::Release),
    }
    ASKED_AT.store(0, Ordering::Release);
}

/// Every frame, with whether the row, T or LB + d-pad down was pressed in it. True when the dance has to start.
pub fn start(pressed: bool) -> bool {
    start_at(crate::now_ms(), pressed)
}

fn start_at(now: u64, pressed: bool) -> bool {
    let yes = YES_AT.swap(0, Ordering::AcqRel);
    let able = || blocked().is_none() && !crate::strip_club::is_on_shift() && crate::escort::could_twerk() == Some(true);
    if yes != 0 && now.saturating_sub(yes) <= STALE_MS && able() {
        ASKED_AT.store(0, Ordering::Release);
        return true;
    }
    // With a dance on, the press is the one that stops it.
    if pressed && !crate::escort::is_dancing() && blocked().is_none() && crate::escort::could_twerk() != Some(false) {
        ASKED_AT.store(now.max(1), Ordering::Release);
    }
    false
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
    let button = button();
    let was = SHOWN.load(Ordering::Acquire);
    if !was || now.saturating_sub(LAST_MS.load(Ordering::Relaxed)) >= POLL_MS || look.is_err() {
        LAST_MS.store(now, Ordering::Relaxed);
    } else {
        // Still there, and a whole look is not due yet.
        MISSED.store(0, Ordering::Relaxed);
        return;
    }
    let Some(row) = prompt::set_twerk_row(look.is_ok().then_some((TEXT, button)), alone) else {
        // The prompts were busy: nothing counts until it is known what is on screen.
        DRAWN.store(0, Ordering::Relaxed);
        LAST_MS.store(0, Ordering::Relaxed);
        st.up = false;
        return;
    };
    MISSED.store(0, Ordering::Relaxed);
    if row.on && !was {
        (st.up, st.hidden, st.why) = (false, 0, None);
        tracing::info!("intimacy/twerk: asking for '{TEXT}' ({}, {})", if on_pad() { "controller" } else { "keyboard" }, if alone { "nobody focused" } else { "somebody focused" });
    } else if row.on {
        watch(&mut st, row, alone);
    } else if let Err(why) = look
        && (was || st.said != why)
    {
        tracing::debug!("intimacy/twerk: nothing shown: {why}");
        st.said = why;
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
            tracing::info!("intimacy/twerk: the game DRAWS '{TEXT}' (control={:#x}, types={:#x}, order={})", row.control, row.types, row.place);
        } else {
            tracing::info!("intimacy/twerk: the game does NOT draw '{TEXT}': reason {} ({}) (control={:#x}, types={:#x})", row.why, prompt::why_hidden(row.why), row.control, row.types);
        }
    }
    if prompt::help_twerk_row(row, st.hidden, alone) {
        tracing::info!("intimacy/twerk: with nobody focused it is drawn without the game's checks from now on (type 18)");
        st.hidden = 0;
    }
}

/// Reads the key. True in the frame in which the row is taken: that is a press for `start`.
pub fn tick_frame(keys: Keys) -> bool {
    tick_at(crate::now_ms(), keys)
}

fn tick_at(now: u64, keys: Keys) -> bool {
    KEYS_AT.store(now, Ordering::Relaxed);
    if !keys.use_held {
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
        st.pad = pad;
        st.up = false;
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
    let drawn = fresh && mine != 0 && mine == button() && MISSED.load(Ordering::Relaxed) == 0 && prompt::twerk_drawn().unwrap_or(true);
    if drawn && keys.use_held {
        PRESSED.store(mine, Ordering::Relaxed);
    }
    let hit = keys.use_pressed && st.up && drawn;
    st.up = drawn && !keys.use_held && !keys.use_pressed;
    // Asked again: what the row stands for may have changed since the last look.
    if !hit || blocked().is_some() || crate::focus::shown() || crate::strip_club::is_on_shift() || crate::escort::could_twerk() != Some(true) || crate::escort::option_has(mine) != Some(false) {
        return false;
    }
    tracing::info!("intimacy/twerk: '{TEXT}' taken");
    true
}

/// The button whose own use in the game is held back in this frame.
pub fn held_back(now: u64) -> u32 {
    let fresh = |at: &AtomicU64| now.saturating_sub(at.load(Ordering::Relaxed)) <= STALE_MS;
    let pressed = if fresh(&KEYS_AT) { PRESSED.load(Ordering::Relaxed) } else { 0 };
    let there = SHOWN.load(Ordering::Acquire) && MISSED.load(Ordering::Relaxed) == 0 && fresh(&CHECK_AT);
    let mask = pressed | if there { DRAWN.load(Ordering::Relaxed) } else { 0 };
    if mask == 0 || crate::is_scene_active() || is_game_paused() || is_cellphone_active() {
        return 0;
    }
    mask
}

/// One whole look at the real time.
#[cfg(test)]
pub(crate) fn sim_look() {
    LAST_MS.store(0, Ordering::Relaxed);
    pump_locked(crate::now_ms());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamepad::{BTN_DPAD_RIGHT, BTN_LB, PadState};
    use crate::prompt::sim_prompts;
    use crate::{escort, focus, keybinds, sim};

    /// She plays with Lucia's model, holds the focus with empty hands, and nobody is there.
    fn setup() {
        sim_prompts::install();
        keybinds::sim_vodka_icons();
        focus::sim_game_ok();
        crate::sim_kbm(true);
        sim::play_as(LUCIA_MODEL_KEY);
        sim::set_pos(1, 1.5);
        sim::set_focus_on_nobody();
        escort::set_enabled(true);
        tick(false);
    }
    fn now() -> u64 {
        LAST_MS.load(Ordering::Relaxed).max(CHECK_AT.load(Ordering::Relaxed))
    }
    /// Looks as the script thread would, for longer than one whole look.
    fn look() -> bool {
        for _ in 0..4 {
            let t = now() + POLL_MS;
            if focus::has_work(t) {
                focus::pump_locked(t);
            }
        }
        sim_prompts::twerk().is_some()
    }
    fn at(t: u64, down: bool, pressed: bool) -> bool {
        tick_at(t, Keys { use_held: down, use_pressed: pressed, ..Keys::default() })
    }
    fn tick(down: bool) -> bool {
        at(now(), down, down)
    }
    /// The rest of a frame, as in `lib.rs`.
    fn frame(key: bool, row: bool) {
        let start = start_at(now(), key || row);
        escort::tick_frame(true, false, false, key, start, false);
    }
    /// The script thread answers what was asked for, and the next frame goes on with it.
    fn answer() {
        if focus::has_work(now()) {
            focus::pump_locked(now());
        }
        frame(false, false);
    }
    /// T, or LB + d-pad down. True if she dances then.
    fn t_key() -> bool {
        frame(true, false);
        answer();
        escort::is_active_dance_or_solicit()
    }
    /// The key goes up and down, and the frame goes on as in `lib.rs`.
    fn press() -> bool {
        tick(false);
        let taken = tick(true);
        frame(false, taken);
        answer();
        at(now(), true, false);
        at(now(), false, false);
        taken
    }
    fn stop() {
        escort::request_abort("test");
    }

    #[test]
    fn e_with_nobody_there_does_what_t_does() {
        sim::isolated("twerk_row::tests::e_with_nobody_there_does_what_t_does", || {
            setup();
            assert!(look());
            assert_eq!(sim_prompts::twerk(), Some((TEXT.to_owned(), sim_prompts::control_of(BTN_DPAD_RIGHT))));
            assert_eq!(focus::button_of(b'E' as i32), BTN_DPAD_RIGHT, "the icon is the key that answers");
            assert!(sim_prompts::focus().is_empty());
            assert!(press());
            assert!(escort::is_active_dance_or_solicit());
            // The dance has its own controls: the row is gone and the key does nothing.
            assert!(!look() && !press());
            assert!(escort::is_active_dance_or_solicit());
            // T stops it as always, and the row is back.
            assert!(!t_key());
            assert!(look());
            // Both in the same frame start it once.
            tick(false);
            let taken = tick(true);
            frame(true, taken);
            answer();
            assert!(taken && escort::is_active_dance_or_solicit());
        });
    }

    #[test]
    fn it_does_not_need_the_other_rows_nor_a_new_switch() {
        sim::isolated("twerk_row::tests::it_does_not_need_the_other_rows_nor_a_new_switch", || {
            setup();
            for (rows, direct) in [(false, false), (true, false), (true, true)] {
                focus::set_enabled(rows);
                focus::set_direct(direct);
                assert!(look());
            }
            escort::set_enabled(false);
            assert!(!look() && !press());
            escort::set_enabled(true);
            assert!(look());
        });
    }

    #[test]
    fn a_stranger_in_front_does_not_matter_unless_her_options_have_the_key() {
        sim::isolated("twerk_row::tests::a_stranger_in_front_does_not_matter_unless_her_options_have_the_key", || {
            setup();
            focus::set_enabled(true);
            focus::set_direct(true);
            sim::set_focus(Some(1));
            assert!(look());
            // An option of the game has the button.
            for why in [3, 36] {
                sim_prompts::hide_twerk(why);
                look();
                assert!(!press(), "not drawn, no key");
                assert_eq!(held_back(now()), 0, "the button is the game's");
                assert_eq!(sim_prompts::twerk_state().2, 0.0, "it never goes first");
                assert_eq!(sim_prompts::twerk_state().1 & 1 << 18, 0);
            }
            sim_prompts::hide_twerk(0);
            look();
            assert!(press());
        });
    }

    #[test]
    fn who_is_with_her_keeps_the_key() {
        sim::isolated("twerk_row::tests::who_is_with_her_keeps_the_key", || {
            setup();
            sim::set_focus(Some(1));
            assert!(look());
            crate::bootycall::request_adopt_live_companion(sim::ped(1), "Raul", false);
            for t in [1_000, 1_200, 1_400] {
                unsafe { crate::bootycall::pump_script_thread_locked(t) };
            }
            assert!(!look() && !press());
            // T does nothing with a companion: the row is not there anywhere else either.
            sim::set_focus_on_nobody();
            assert!(!look());
            assert!(!t_key());
            // With a paying client T works. The row too, but not on him.
            crate::bootycall::sim_paying();
            assert!(t_key(), "the private show");
            assert!(!t_key());
            assert!(look());
            sim::set_focus(Some(1));
            assert!(!look());
            focus::set_enabled(true);
            assert!(!look());
            assert!(!sim_prompts::focus().is_empty(), "he has his own");
        });
    }

    #[test]
    fn only_who_t_is_for_and_never_who_is_refused() {
        sim::isolated("twerk_row::tests::only_who_t_is_for_and_never_who_is_refused", || {
            setup();
            assert!(look());
            sim::play_as(JASON_MODEL_KEY);
            assert!(!look() && !press());
            sim::play_as(crate::sim::HER_KEY);
            assert!(!look(), "another model: T does nothing either");
            assert!(!t_key());
            sim::play_as(LUCIA_MODEL_KEY);
            assert!(look());
            let model = unsafe { rd::<usize>(sim::ped(0) + ENT_MODEL_INFO_OFF) }.unwrap();
            unsafe { sim::put(model + crate::adult::MI_AGE_FLAGS_OFF, 3u8) };
            assert!(!look() && !press());
            assert!(crate::adult::refusals().iter().any(|r| r.0 == "twerk option"));
        });
    }

    #[test]
    fn nothing_else_is_going_on() {
        sim::isolated("twerk_row::tests::nothing_else_is_going_on", || {
            setup();
            let ask = |on: bool| {
                if on {
                    crate::native_ui::open_focus_modal(crate::adult::pin(sim::ped(1), "t").unwrap(), "V")
                } else {
                    crate::native_ui::dismiss_kitchen_choice_modal()
                }
            };
            let ways: [(&str, &dyn Fn(bool)); 8] = [
                ("armed", &sim::set_armed),
                ("not aiming", &|on| sim::set_held(!on)),
                ("in a vehicle", &|on| sim::set_in_car(0, on)),
                ("phone", &sim::set_phone),
                ("paused", &sim::set_paused),
                ("scene", &crate::sim_scene),
                ("a question", &ask),
                ("club shift", &crate::strip_club::sim_shift),
            ];
            for (why, set) in ways {
                assert!(look(), "before {why}");
                tick(false);
                set(true);
                if why != "armed" && why != "not aiming" {
                    assert!(!tick(true), "{why}: before the next look");
                }
                assert!(!look(), "{why}");
                assert!(!press(), "{why}");
                set(false);
            }
            assert!(look());
            sim::set_mission(Some(true));
            assert!(!look());
            sim::set_mission(Some(false));
            assert!(look());
            stop();
        });
    }

    /// Without aiming, and with the row or without it.
    #[test]
    fn t_starts_with_empty_hands_and_nothing_else_going_on() {
        sim::isolated("twerk_row::tests::t_starts_with_empty_hands_and_nothing_else_going_on", || {
            setup();
            sim::set_held(false);
            assert!(!look());
            assert!(t_key());
            assert!(!t_key(), "and stops it");
            let ask = |on: bool| {
                if on {
                    crate::native_ui::open_focus_modal(crate::adult::pin(sim::ped(1), "t").unwrap(), "V")
                } else {
                    crate::native_ui::dismiss_kitchen_choice_modal()
                }
            };
            let ways: [(&str, &dyn Fn(bool)); 8] = [
                ("armed", &sim::set_armed),
                ("a mission", &|on| sim::set_mission(Some(on))),
                ("in a vehicle", &|on| sim::set_in_car(0, on)),
                ("phone", &sim::set_phone),
                ("paused", &sim::set_paused),
                ("scene", &crate::sim_scene),
                ("a question", &ask),
                ("club shift", &crate::strip_club::sim_shift),
            ];
            for (why, set) in ways {
                set(true);
                assert!(!t_key(), "{why}");
                set(false);
                answer();
                assert!(!escort::is_active_dance_or_solicit(), "{why}: the press is not kept");
                // It began between the press and the answer.
                frame(true, false);
                set(true);
                answer();
                assert!(!escort::is_active_dance_or_solicit(), "{why}: a moment later");
                set(false);
                answer();
                assert!(!escort::is_active_dance_or_solicit(), "{why}");
                assert!(t_key(), "after {why}");
                assert!(!t_key());
            }
        });
    }

    #[test]
    fn t_stops_the_dance_whatever_goes_on() {
        sim::isolated("twerk_row::tests::t_stops_the_dance_whatever_goes_on", || {
            setup();
            let ways: [&dyn Fn(bool); 4] = [&sim::set_armed, &|on| sim::set_mission(Some(on)), &sim::set_phone, &crate::strip_club::sim_shift];
            for set in ways {
                assert!(t_key());
                set(true);
                frame(true, false);
                assert!(!escort::is_active_dance_or_solicit(), "at once, without the script thread");
                set(false);
                answer();
                assert!(!escort::is_active_dance_or_solicit(), "it does not begin again");
            }
        });
    }

    /// Nobody looks, or the game is another one: she stays as she is.
    #[test]
    fn t_does_nothing_when_her_hands_cannot_be_seen() {
        sim::isolated("twerk_row::tests::t_does_nothing_when_her_hands_cannot_be_seen", || {
            setup();
            let t = now() + 1_000;
            assert!(!start_at(t, true));
            for later in [0, 50, STALE_MS + 1] {
                assert!(!start_at(t + later, false), "no answer yet");
            }
            pump_locked(t + STALE_MS + 1);
            assert!(!start_at(t + STALE_MS + 1, false), "too late");
            assert!(!start_at(t, true));
            pump_locked(t);
            assert!(!start_at(t + STALE_MS + 1, false), "an old answer");
            focus::sim_game_bad();
            assert!(!t_key());
            focus::sim_game_ok();
            assert!(t_key());
        });
    }

    /// The row was there, and she takes a weapon out before the key goes down.
    #[test]
    fn the_row_does_not_start_it_with_a_weapon_taken_out_meanwhile() {
        sim::isolated("twerk_row::tests::the_row_does_not_start_it_with_a_weapon_taken_out_meanwhile", || {
            setup();
            assert!(look());
            tick(false);
            sim::set_armed(true);
            assert!(tick(true), "the row is still there");
            frame(false, true);
            answer();
            assert!(!escort::is_active_dance_or_solicit());
        });
    }

    /// With a client on his way or at her side she may twerk again. A press is for one option, and only for that one.
    #[test]
    fn with_a_client_there_it_is_back() {
        sim::isolated("twerk_row::tests::with_a_client_there_it_is_back", || {
            while crate::now_ms() < 1_000 {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            keybinds::sim_file("preset = vodka_safe\r\n");
            setup();
            let him = sim::ped(1);
            let options = |near: bool| {
                sim::set_pos(1, if near { 1.5 } else { 20.0 });
                sim::set_car_pos(if near { 3.0 } else { 20.0 });
                escort::sim_waits(him);
                for _ in 0..3 {
                    frame(false, false);
                    unsafe { escort::pump_script_thread_locked(crate::now_ms()) };
                }
                assert_eq!(sim_prompts::escort_read().iter().any(|t| t == "Negotiate with Client"), near);
            };
            for near in [true, false] {
                options(near);
                assert!(look(), "near {near}");
                assert!(press());
                assert!(escort::is_dancing() && escort::sim_still_waits(him), "near {near}");
                assert!(!look(), "she dances");
                // And with T, which stops it too.
                frame(true, false);
                answer();
                assert!(!escort::is_dancing() && escort::sim_still_waits(him));
                frame(true, false);
                answer();
                assert!(escort::is_dancing() && escort::sim_still_waits(him));
                frame(true, false);
                answer();
                assert!(!escort::is_dancing());
            }
            // The row on the key of one of his options: not there while they are.
            keybinds::set_action_keys(keybinds::Action::FocusUse, keybinds::KeyPair::single(b'F' as i32));
            if button() == crate::gamepad::BTN_Y {
                options(true);
                assert!(!look() && !press());
                options(false);
                assert!(look());
            }
            stop();
        });
    }

    #[test]
    fn a_press_has_to_begin_with_the_row_there() {
        sim::isolated("twerk_row::tests::a_press_has_to_begin_with_the_row_there", || {
            setup();
            // Down since before.
            tick(true);
            assert!(look());
            assert!(!at(now(), true, false) && !at(now(), true, true));
            assert!(!at(now(), false, false));
            // One frame in which the game says no is nothing; two are the end.
            sim::set_held(false);
            focus::pump_locked(now() + CHECK_MS);
            assert!(sim_prompts::twerk().is_some());
            assert!(!tick(true), "not sure that he still aims");
            focus::pump_locked(now() + CHECK_MS);
            assert!(sim_prompts::twerk().is_none());
            sim::set_held(true);
            assert!(look());
            tick(false);
            assert!(!at(now() + STALE_MS + 50, true, true), "nobody looks any more");
            // Another device in the middle of it.
            look();
            tick(false);
            crate::sim_kbm(false);
            assert!(!tick(true));
            look();
            assert!(press());
        });
    }

    #[test]
    fn the_button_does_nothing_else_in_the_game() {
        sim::isolated("twerk_row::tests::the_button_does_nothing_else_in_the_game", || {
            setup();
            assert_eq!(held_back(now()), 0);
            for kbm in [true, false] {
                crate::sim_kbm(kbm);
                tick(false);
                assert!(look());
                look();
                assert_eq!(held_back(now()), BTN_DPAD_RIGHT);
                tick(false);
                assert!(tick(true));
                frame(false, true);
                answer();
                assert!(!look());
                let t = now();
                at(t, true, false);
                assert_eq!(held_back(t), BTN_DPAD_RIGHT, "until it is up");
                assert_eq!(held_back(t + STALE_MS + 1), 0);
                at(t, false, false);
                assert_eq!(held_back(t), 0);
                at(t, true, true);
                assert_eq!(held_back(t), 0, "a new press is the game's");
                at(t, false, false);
                stop();
            }
        });
    }

    #[test]
    fn with_a_controller_a_shoulder_button_makes_it_something_else() {
        sim::isolated("twerk_row::tests::with_a_controller_a_shoulder_button_makes_it_something_else", || {
            setup();
            crate::sim_kbm(false);
            tick(false);
            assert!(look());
            let keys = |before: u32, down: u32| Keys::of_pad(&PadState::sim(before, down), true);
            tick_at(now(), keys(0, 0));
            assert!(!tick_at(now(), keys(BTN_LB, BTN_LB | BTN_DPAD_RIGHT)));
            tick_at(now(), keys(0, 0));
            assert!(tick_at(now(), keys(0, BTN_DPAD_RIGHT)));
        });
    }

    #[test]
    fn without_a_target_it_gets_the_way_of_the_other_rows() {
        sim::isolated("twerk_row::tests::without_a_target_it_gets_the_way_of_the_other_rows", || {
            setup();
            sim::set_mission(Some(false));
            assert!(look());
            let always = || sim_prompts::twerk_state().1 & 1 << 18 != 0;
            sim_prompts::hide_twerk(9);
            look();
            look();
            assert!(always());
            // Somebody there: it is drawn only if the game wants it.
            sim::set_focus(Some(1));
            look();
            assert!(!always());
            sim::set_focus_on_nobody();
            look();
            assert!(always());
            sim::set_paused(true);
            tick(false);
            assert!(!always(), "at once, before the script thread runs");
        });
    }

    /// Through the game's control update, with the keyboard too: VODKA gives the game the d-pad's right for E.
    #[test]
    fn the_games_controls_on_that_button_are_off_for_the_frame() {
        sim::isolated("twerk_row::tests::the_games_controls_on_that_button_are_off_for_the_frame", || {
            while crate::now_ms() < 1_000 {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            setup();
            sim::plant_controls();
            let own = sim_prompts::control_of(BTN_DPAD_RIGHT);
            sim::plant_pad_controls(&[(own, &[0x3001]), (0x120, &[0x1005, 0x3001]), (0x122, &[0x3002])]);
            assert!(sim::controls_off().is_empty());
            // Two whole looks at the real time: the row, and that it is drawn.
            for _ in 0..2 {
                LAST_MS.store(0, Ordering::Relaxed);
                pump_locked(crate::now_ms());
            }
            let off = sim::controls_off();
            assert!(off.contains(&0x120), "{off:x?}");
            assert!(!off.contains(&own) && !off.contains(&0x122), "{off:x?}");
            sim::set_held(false);
            pump_locked(crate::now_ms());
            pump_locked(crate::now_ms());
            assert!(sim::controls_off().is_empty());
        });
    }

    /// The pole's prompt is on another button, and each key starts its own dance.
    #[test]
    fn the_pole_has_another_button() {
        sim::isolated("twerk_row::tests::the_pole_has_another_button", || {
            setup();
            assert_ne!(button(), crate::gamepad::BTN_Y);
            assert_eq!(focus::button_of(b'F' as i32), crate::gamepad::BTN_Y);
            escort::sim_near_pole();
            assert!(look());
            assert!(press());
            assert!(escort::is_pole_dancing().is_none() && escort::is_active_dance_or_solicit());
        });
    }
}
