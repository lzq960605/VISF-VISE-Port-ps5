//! Fork: the options inside a car ("Use Front Seat", "Use Backseat", the bed of a truck and their second step) can be
//! hidden and shown again with a key or a button, `Action::CarOptions` and `PadAction::CarOptions`.
//!
//! - Hidden, they are not drawn and their keys do nothing, on both ways they are shown: the rows of `car_rows.rs` and the
//!   seats' own prompts (`bootycall.rs`). `hiding` is what both ask. The street client has prompts of his own, which stay,
//!   and so do the options outside a car.
//! - They come hidden, and stay so until he shows them once. A value in `mods.ini` goes before that, 0 or 1.
//! - It stays as it was left, in another car and the next time the game starts too: `intimacy.car_options` in `mods.ini`.
//!   Without a key on the device in use nothing is hidden, as nothing would bring them back.
//! - While they are hidden and there would be some, a small box says which key shows them (`car_box.rs`).
//! - While they are there, "Hide" is the last line of the game's list, with the icon of the key. It only informs, and it
//!   never takes a button from another option. A key that the game has no icon for (Numpad ., for one) has no line: with
//!   the icon of another key it would be wrong, and without a control it would not be drawn: the game's list is made from
//!   lists by button, and a prompt with no control gets into none (`0x0097_CC80` leaves when the count is 0). That was
//!   read in its code, not tried in the game.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::keybinds::{self, Action, PadAction, PadBind};
use crate::prompt;
use crate::rva::{is_cellphone_active, is_game_paused, local_player_ped, ped_current_vehicle};

pub const KEY: &str = "intimacy.car_options";
const TEXT: &str = "Hide";
const NOTICE_MS: u64 = 4_000;
const LOOK_MS: u64 = 100;

/// Until he shows them once, or as `mods.ini` says.
const HIDDEN_AT_FIRST: bool = true;
static HIDDEN: AtomicBool = AtomicBool::new(HIDDEN_AT_FIRST);
static LAST_MS: AtomicU64 = AtomicU64::new(0);
static SHOWN: AtomicBool = AtomicBool::new(false);
static WHY: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// As he left them, for `mods.ini`.
pub fn visible() -> bool {
    !HIDDEN.load(Ordering::Relaxed)
}
/// Called while the game starts too: it only keeps the value.
pub fn set_visible(on: bool) {
    HIDDEN.store(!on, Ordering::Relaxed);
}

fn in_car() -> bool {
    local_player_ped().and_then(ped_current_vehicle).is_some()
}

/// The name of the key or button of the device in use. `None`: it has none.
fn key_name() -> Option<String> {
    let binds = keybinds::current();
    if crate::is_kbm_input_active() {
        crate::scene_panel::chord(binds.get(Action::CarOptions))
    } else {
        Some(binds.get_pad(PadAction::CarOptions)).filter(|b| b.button != 0).map(PadBind::format_display)
    }
}

/// Whether the options of the car he is in are hidden now.
pub fn hiding() -> bool {
    HIDDEN.load(Ordering::Relaxed) && in_car() && key_name().is_some()
}

/// The car whose seats were found free last, and when. Both ways of showing them go by this same search, which goes on
/// while they are hidden.
static OFFERED: std::sync::Mutex<(u64, usize)> = std::sync::Mutex::new((0, 0));
/// The search is made ten times a second. When it stops, nothing is offered any more.
const OFFER_MS: u64 = 400;

/// What the search found this time, for whoever is with him.
pub fn note_offer(now: u64, found: Option<crate::furniture::FurnitureTarget>) {
    let car = found.filter(|t| t.kind.is_car()).map_or(0, |t| t.entity);
    *OFFERED.lock().unwrap_or_else(|e| e.into_inner()) = (now, car);
}

/// They are hidden, and there would be some now.
pub fn missing(now: u64) -> bool {
    if visible() || !crate::is_enabled() || !hiding() || crate::focus::blocked().is_some() || crate::escort::is_active_dance_or_solicit_fast() {
        return false;
    }
    let (at, car) = *OFFERED.lock().unwrap_or_else(|e| e.into_inner());
    car != 0 && now.saturating_sub(at) < OFFER_MS && local_player_ped().and_then(ped_current_vehicle) == Some(car)
}

/// Once a frame, before the options read their keys.
pub fn tick_frame(pressed: bool) {
    if !pressed
        || !crate::is_enabled()
        || crate::is_scene_active()
        || is_game_paused()
        || crate::native_ui::is_modal_open()
        || is_cellphone_active()
        || !in_car()
    {
        return;
    }
    let Some(key) = key_name() else { return };
    let show = !visible();
    // From the menu's list, so that it is saved as the rest.
    if !bbc_mods::switches::set(KEY, show) {
        set_visible(show);
    }
    tracing::info!("intimacy/car_hide: the options inside a car are {} ({key})", if show { "shown" } else { "hidden" });
    LAST_MS.store(0, Ordering::Relaxed);
    crate::car_rows::look_again();
    crate::bootycall::refresh_prompts();
    crate::notices::now(
        if show { format!("Car options shown. {key} hides them.") } else { format!("Car options hidden. {key} shows them again.") },
        NOTICE_MS,
    );
}

/// The options are asked for now, in one way or the other.
fn offered() -> bool {
    crate::car_rows::on() || crate::bootycall::furniture_prompt_visible()
}

/// What "Hide" is drawn with, when it has to be there.
fn want() -> Option<PadBind> {
    if !offered() || !in_car() || crate::focus::blocked().is_some() {
        return None;
    }
    let binds = keybinds::current();
    let bind = if crate::is_kbm_input_active() {
        keybinds::crib_kb_to_icon_pad(binds.get(Action::CarOptions))?
    } else {
        binds.get_pad(PadAction::CarOptions)
    };
    (bind.button != 0).then_some(bind)
}

#[inline]
pub fn has_work(now: u64) -> bool {
    if now.saturating_sub(LAST_MS.load(Ordering::Relaxed)) < LOOK_MS {
        return false;
    }
    let work = SHOWN.load(Ordering::Acquire) || offered();
    if !work {
        LAST_MS.store(now, Ordering::Relaxed);
    }
    work
}

/// The key for which the log already says that there is no line.
static NO_LINE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Shows or hides the line. Must run under the natives lock.
pub fn pump_locked(now: u64) {
    LAST_MS.store(now, Ordering::Relaxed);
    let want = want();
    if want.is_none()
        && offered()
        && crate::is_kbm_input_active()
        && let binds = keybinds::current()
        && keybinds::crib_kb_to_icon_pad(binds.get(Action::CarOptions)).is_none()
        && let Some(key) = key_name()
        && let Ok(mut said) = NO_LINE.lock()
        && said.as_ref() != Some(&key)
    {
        tracing::info!("intimacy/car_hide: no '{TEXT}' line: the game has no icon for {key}, and it draws no line without one");
        *said = Some(key);
    }
    // Busy: asked again.
    let Some(row) = prompt::set_hide_row(want.map(|b| (TEXT, b))) else { return };
    if row.on != SHOWN.swap(row.on, Ordering::AcqRel) {
        tracing::info!("intimacy/car_hide: '{TEXT}' {}", if row.on { "asked for" } else { "gone" });
    } else if row.on && WHY.swap(row.why, Ordering::Relaxed) != row.why {
        tracing::info!("intimacy/car_hide: '{TEXT}': {} (reason {})", prompt::why_hidden(row.why), row.why);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::car_rows::HOLD_MS;
    use crate::car_rows::tests::{FRONT, R, SEATS, UP, X, choose, parked, pass, quiet, setup_as_left};
    use crate::gamepad::{BTN_DPAD_DOWN, BTN_DPAD_RIGHT, BTN_LB};
    use crate::prompt::sim_prompts;
    use crate::{notices, sim};

    const USUAL: [&str; 2] = ["Use Front Seat with Valeria", "Use Backseat with Valeria"];

    /// Files of his own, before anything reads them. Then the car, with everything on and the options shown.
    pub(crate) fn begin(keys: &str, mods: &str) {
        files(keys, mods);
        set_visible(true);
        register();
        in_the_car();
    }
    /// The same, with the options as the game starts with them.
    pub(crate) fn begin_as_it_comes(keys: &str, mods: &str) {
        files(keys, mods);
        start_again();
        in_the_car();
    }
    fn in_the_car() {
        setup_as_left();
        pass(300, UP);
        let _ = notices::sim_take();
    }
    fn register() {
        bbc_mods::switches::register(bbc_mods::switches::Switch { group: "Intimacy", key: KEY, label: "", help: "", get: visible, set: set_visible });
    }
    /// As the game starts: what the mod comes with, and then `mods.ini`.
    fn start_again() {
        HIDDEN.store(HIDDEN_AT_FIRST, Ordering::Relaxed);
        register();
    }
    fn files(keys: &str, mods: &str) {
        let dir = std::env::temp_dir().join(format!("visf-car-hide-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (var, name, text) in [("BBC_INTIMACY_KEYS_INI", "keys.ini", keys), ("BBC_MODS_INI", "mods.ini", mods)] {
            std::fs::write(dir.join(name), text).unwrap();
            // SAFETY: before any other thread of this process reads it.
            unsafe { std::env::set_var(var, dir.join(name)) };
        }
    }
    fn read(var: &str) -> String {
        std::fs::read_to_string(std::env::var(var).unwrap()).unwrap()
    }
    pub(crate) fn press() {
        tick_frame(true);
    }
    pub(crate) fn nothing() -> bool {
        sim_prompts::car().is_empty() && sim_prompts::others().is_empty() && sim_prompts::hide().is_none()
    }

    #[test]
    fn the_rows_go_and_their_keys_do_nothing() {
        sim::isolated("car_hide::tests::the_rows_go_and_their_keys_do_nothing", || {
            begin("preset = vodka_safe\n", "");
            assert_eq!(sim_prompts::car(), SEATS, "they are there at first");
            // Half way through a hold.
            pass(HOLD_MS - 500, X);
            press();
            pass(20, X);
            pass(HOLD_MS + 500, X);
            assert!(nothing());
            for key in [X, R] {
                pass(200, UP);
                pass(HOLD_MS + 500, key);
                assert!(nothing());
            }
            quiet();
            // Shown again with the key down: that is no press.
            press();
            pass(HOLD_MS + 500, R);
            assert_eq!(sim_prompts::car(), SEATS);
            choose(X);
            assert_eq!(sim_prompts::car(), FRONT);
            // The second step goes too, in the very same frame, and it begins again at the seats.
            pass(300, UP);
            press();
            pass(10, X);
            quiet();
            pass(300, X);
            assert!(nothing());
            press();
            pass(300, UP);
            assert_eq!(sim_prompts::car(), SEATS);
            quiet();
        });
    }

    #[test]
    fn the_seats_own_prompts_go_too() {
        sim::isolated("car_hide::tests::the_seats_own_prompts_go_too", || {
            begin("preset = vodka_safe\n", "");
            crate::focus::set_direct(false);
            pass(400, UP);
            assert_eq!(sim_prompts::others(), USUAL);
            assert!(crate::bootycall::furniture_prompt_visible());
            press();
            assert!(!crate::bootycall::furniture_prompt_visible(), "their keys, at once");
            crate::bootycall::tick_frame(false, false, true, true, false);
            quiet();
            pass(400, UP);
            assert!(nothing());
            press();
            pass(400, UP);
            assert_eq!(sim_prompts::others(), USUAL);
            // A paying client has the same two.
            crate::focus::set_direct(true);
            crate::bootycall::sim_paying();
            pass(400, UP);
            assert_eq!(sim_prompts::others(), USUAL);
            press();
            pass(400, UP);
            assert!(nothing());
        });
    }

    /// In another car it is the same, and on foot nothing is hidden.
    #[test]
    fn it_stays_and_is_only_for_the_car() {
        sim::isolated("car_hide::tests::it_stays_and_is_only_for_the_car", || {
            begin("preset = vodka_safe\n", "");
            press();
            assert!(hiding() && crate::focus::replaces_place_prompts());
            for i in [0, 1] {
                sim::set_in_car(i, false);
            }
            assert!(!hiding());
            press();
            assert!(!visible(), "the key is for the car");
            for i in [0, 1] {
                sim::set_in_car(i, true);
            }
            parked(true);
            pass(500, UP);
            assert!(hiding() && nothing());
        });
    }

    #[test]
    fn the_key_only_counts_in_the_car_with_nothing_else_going_on() {
        sim::isolated("car_hide::tests::the_key_only_counts_in_the_car_with_nothing_else_going_on", || {
            begin("preset = vodka_safe\n", "");
            let ask = |on: bool| {
                if on {
                    crate::native_ui::open_focus_modal(crate::adult::pin(sim::ped(1), "t").unwrap(), "V")
                } else {
                    crate::native_ui::dismiss_kitchen_choice_modal()
                }
            };
            let ways: [(&str, &dyn Fn(bool)); 5] = [
                ("on foot", &|on| sim::set_in_car(0, !on)),
                ("scene", &crate::sim_scene),
                ("paused", &sim::set_paused),
                ("phone", &sim::set_phone),
                ("a question", &ask),
            ];
            for (why, set) in ways {
                set(true);
                press();
                assert!(visible(), "{why}");
                set(false);
            }
            tick_frame(false);
            assert!(visible() && notices::sim_take().is_empty());
            press();
            assert!(!visible());
        });
    }

    #[test]
    fn it_says_how_to_get_them_back() {
        sim::isolated("car_hide::tests::it_says_how_to_get_them_back", || {
            begin("preset = vodka_safe\n", "");
            press();
            assert_eq!(notices::sim_take(), ["Car options hidden. Num . shows them again."]);
            pass(6_000, UP);
            assert!(notices::sim_take().is_empty() && nothing(), "once, and then nothing");
            press();
            assert_eq!(notices::sim_take(), ["Car options shown. Num . hides them."]);
            crate::sim_kbm(false);
            press();
            assert_eq!(notices::sim_take(), ["Car options hidden. L1/LB+DpadDown shows them again."]);
            for l in crate::lang::Lang::ALL.into_iter().skip(1) {
                crate::lang::sim::with(l, || {
                    for en in ["Car options hidden. Num . shows them again.", "Car options shown. L1/LB+DpadDown hides them."] {
                        let own = crate::lang::text(crate::lang::Way::Painted, en);
                        assert!(own != en && (own.contains("Num .") || own.contains("L1/LB+DpadDown")), "{own}");
                    }
                    assert_ne!(crate::lang::text(crate::lang::Way::Prompt, TEXT), TEXT);
                });
            }
        });
    }

    #[test]
    fn the_line_has_the_icon_of_its_key_and_takes_none() {
        sim::isolated("car_hide::tests::the_line_has_the_icon_of_its_key_and_takes_none", || {
            begin("preset = vodka_safe\n", "");
            assert_eq!(sim_prompts::hide(), None, "the game has no icon for Numpad .");
            assert_eq!(NO_LINE.lock().unwrap().as_deref(), Some("Num ."), "and the log says so");
            let line = |buttons: &[u32]| Some((TEXT.to_owned(), buttons.iter().map(|&b| sim_prompts::control_of(b)).collect(), 0.0));
            crate::sim_kbm(false);
            pass(300, UP);
            assert_eq!(sim_prompts::hide(), line(&[BTN_LB, BTN_DPAD_DOWN]));
            assert_eq!(sim_prompts::car(), SEATS);
            // With the seats' own prompts as well.
            crate::focus::set_direct(false);
            pass(400, UP);
            assert_eq!(sim_prompts::others(), USUAL);
            assert_eq!(sim_prompts::hide(), line(&[BTN_LB, BTN_DPAD_DOWN]));
            // Nothing to hide.
            parked(false);
            pass(400, UP);
            assert!(nothing());
            parked(true);
            crate::focus::set_direct(true);
            pass(400, UP);
            assert!(sim_prompts::hide().is_some());
            // A key with an icon.
            crate::sim_kbm(true);
            keybinds::set_action_keys(Action::CarOptions, keybinds::KeyPair::single(b'E' as i32));
            pass(300, UP);
            assert_eq!(sim_prompts::hide(), line(&[BTN_DPAD_RIGHT]));
            // Without a key.
            keybinds::set_action_keys(Action::CarOptions, keybinds::KeyPair::NONE);
            pass(300, UP);
            assert_eq!(sim_prompts::hide(), None);
            assert_eq!(sim_prompts::car(), SEATS);
            crate::sim_kbm(false);
            pass(300, UP);
            assert!(sim_prompts::hide().is_some());
            press();
            pass(300, UP);
            assert!(nothing());
        });
    }

    /// The key is taken away while they are hidden: they are back. With the other device its own key counts.
    #[test]
    fn without_a_key_nothing_is_hidden() {
        sim::isolated("car_hide::tests::without_a_key_nothing_is_hidden", || {
            begin("preset = vodka_safe\n", "");
            press();
            pass(300, UP);
            assert!(nothing());
            keybinds::set_action_keys(Action::CarOptions, keybinds::KeyPair::NONE);
            pass(400, UP);
            assert_eq!(sim_prompts::car(), SEATS);
            press();
            assert!(!visible(), "there is no key to press");
            crate::sim_kbm(false);
            pass(400, UP);
            assert!(nothing());
            keybinds::set_pad_bind(PadAction::CarOptions, PadBind::NONE);
            pass(400, UP);
            assert_eq!(sim_prompts::car(), SEATS);
        });
    }

    /// Nothing written: hidden. Shown once, they are there the next time, and hidden again, they are not.
    #[test]
    fn they_come_hidden_and_he_decides() {
        sim::isolated("car_hide::tests::they_come_hidden_and_he_decides", || {
            const MODS: &str = "intimacy.enabled = 1\r\n";
            let saved = || {
                std::thread::sleep(std::time::Duration::from_millis(900));
                read("BBC_MODS_INI")
            };
            begin_as_it_comes("preset = vodka_safe\n", MODS);
            assert!(!visible() && hiding() && nothing());
            for key in [X, R] {
                pass(HOLD_MS + 500, key);
                pass(200, UP);
                assert!(nothing());
            }
            quiet();
            assert_eq!(saved(), MODS, "nothing is written until he changes it");
            for (on, value) in [(true, 1), (false, 0), (true, 1)] {
                press();
                pass(400, UP);
                assert_eq!((visible(), nothing()), (on, !on));
                assert_eq!(saved(), format!("{MODS}{KEY} = {value}\r\n"));
                start_again();
                pass(400, UP);
                assert_eq!((visible(), nothing()), (on, !on), "the next time");
            }
        });
    }

    /// Who has a value keeps it.
    #[test]
    fn a_saved_1_goes_before_it() {
        sim::isolated("car_hide::tests::a_saved_1_goes_before_it", || {
            begin_as_it_comes("preset = vodka_safe\n", "intimacy.car_options = 1\r\n");
            assert!(visible() && !hiding());
            assert_eq!(sim_prompts::car(), SEATS);
        });
    }
    #[test]
    fn a_saved_0_is_hidden() {
        sim::isolated("car_hide::tests::a_saved_0_is_hidden", || {
            begin_as_it_comes("preset = vodka_safe\n", "intimacy.car_options = 0\r\n");
            assert!(!visible() && hiding() && nothing());
        });
    }

    /// `mods.ini` gets one line and keeps the rest, and the next start reads it.
    #[test]
    fn it_is_kept_for_the_next_time() {
        sim::isolated("car_hide::tests::it_is_kept_for_the_next_time", || {
            const MODS: &str = "; notes\r\nintimacy.enabled = 1\r\nof.another = x\r\n";
            const KEYS: &str = "; mine\r\npreset = vodka_safe\r\nfold_panel = F11\r\n";
            let saved = || {
                std::thread::sleep(std::time::Duration::from_millis(900));
                (read("BBC_MODS_INI"), read("BBC_INTIMACY_KEYS_INI"))
            };
            begin(KEYS, MODS);
            assert_eq!(saved(), (MODS.to_owned(), KEYS.to_owned()), "a file of 1.2.5 stays as it is");
            press();
            assert_eq!(saved(), (format!("{MODS}{KEY} = 0\r\n"), KEYS.to_owned()));
            // As the game starts again.
            for (line, on) in [("", false), ("intimacy.car_options = 0\r\n", false), ("intimacy.car_options = 1\r\n", true)] {
                std::fs::write(std::env::var("BBC_MODS_INI").unwrap(), format!("{MODS}{line}")).unwrap();
                start_again();
                assert_eq!(visible(), on, "{line}");
            }
        });
    }
}
