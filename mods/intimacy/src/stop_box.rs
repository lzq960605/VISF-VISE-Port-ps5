//! Fork: on the keyboard the key of `Action::Twerk` (T as it comes, and "T" below) stops a dance on the pole or a twerk, and
//! the game's list has icons for its own keys only. So "Stop Dancing" or "Stop Twerking" is a small box of the mod over
//! that list (`small_box.rs`) instead of its option with R.
//!
//! - One of the two is always there. The option only goes once the game has the picture of the box, and the box is only
//!   drawn once the option is gone. Without VISE, or when the box could not be drawn for `LOST_MS`, the option is back,
//!   and with it R: `prompt.rs` reads no key of an option that is not there.
//! - With a controller there is only the option, as before. So it is without a key, or with one that the other options of
//!   the dance are on (`Bindings::twerk_keys`).
//! - Where the options of the dance are not asked for there is no box: a question, a scene, the private dance of the club.
//!   Nor while the game is paused or the phone is out.
//! - The box is right over the topmost option the game draws, whoever asked for it (`prompt::count_rows`), or, when
//!   they cannot be counted, over as many as the mod asks for. Without room up there, below the small lines of the mod,
//!   the option is back too.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::keybinds::KeyPair;
use crate::prompt;
use crate::scene_panel::Small;
use crate::small_box::SmallBox;
use crate::sprite::{Part, SCALE, Sprite};
use crate::talk_ui::{screen_w, sprite_at};

/// The key now, if there is one that stops a dance.
fn key() -> Option<KeyPair> {
    Some(crate::keybinds::current().twerk_keys(true)).filter(|k| !k.is_none())
}
/// As it is written in the box.
pub fn key_name() -> Option<String> {
    crate::scene_panel::chord(key()?)
}
/// The options T does the same as.
const STOPS: [&str; 2] = ["Stop Dancing", "Stop Twerking"];
/// It is asked for in every frame of the dance. After this long without that, it is over.
const STALE_MS: u64 = 250;
/// The box may be missing for this long before the option comes back.
const LOST_MS: u64 = 500;

// The game's list, measured on screenshots 1080 high: the keys end 40 from the right, an option is 52 high, and the middle
// of the lowest one is 43 from the bottom. With the aim held there is one more line under it, for whoever is aimed at.
const RIGHT: f32 = 40.0;
const ROW_H: f32 = 52.0;
const LOWEST: f32 = 43.0;
const AIM_H: f32 = 68.0;
const GAP: f32 = 8.0;
/// The small lines of the mod (`notices.rs`) end over this.
const CEILING: f32 = 430.0;
/// The next step and the outfit are there in every dance.
const FEWEST: usize = 2;
/// Up at once, so that nothing is ever covered, and down only when it stays so.
const DOWN_MS: u64 = 600;

static BOX: SmallBox = SmallBox::new("stop_box", [(c"visf.stop.box", "visf.stop.box"), (c"visf.stop.box.b", "visf.stop.box.b")]);
static ASKED: Mutex<Asked> = Mutex::new(Asked { label: None, at: 0, gone: None });
static BOTTOM: Mutex<Bottom> = Mutex::new(Bottom { y: 0.0, lower: None });
/// There is no room for it over the list.
static CROWDED: AtomicBool = AtomicBool::new(false);
/// The option is not asked for: the box is there for it.
static INSTEAD: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy)]
struct Asked {
    label: Option<&'static str>,
    at: u64,
    /// Since when the option is not asked for.
    gone: Option<u64>,
}

struct Bottom {
    y: f32,
    /// It could be lower since then.
    lower: Option<u64>,
}

fn asked() -> std::sync::MutexGuard<'static, Asked> {
    ASKED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Something else has the screen.
fn blocked() -> bool {
    crate::rva::is_game_paused() || crate::rva::is_cellphone_active() || crate::is_scene_active() || crate::native_ui::is_modal_open()
}

/// What of `cancel`, the third option of the dances, goes in the game's list. Asked in every frame in which there are any.
pub fn row(cancel: Option<&'static str>, now: u64) -> Option<&'static str> {
    let label = cancel.filter(|c| STOPS.contains(c));
    let mut a = asked();
    if now.saturating_sub(a.at) >= STALE_MS {
        // The game was paused, or stood still.
        a.gone = None;
    }
    (a.label, a.at) = (label, now);
    let there = label.is_some_and(|l| crate::is_kbm_input_active() && key().is_some() && !blocked() && !CROWDED.load(Ordering::Acquire) && BOX.ready(now, l));
    let gone = there.then(|| *a.gone.get_or_insert(now)).filter(|&since| now.saturating_sub(since.max(BOX.drawn_at())) < LOST_MS);
    if there && gone.is_none() {
        BOX.fail(now, "the game does not draw it any more: the option is back");
    }
    a.gone = gone;
    INSTEAD.store(gone.is_some(), Ordering::Release);
    if gone.is_some() { None } else { cancel }
}

/// The box is there instead of the option.
pub fn instead() -> bool {
    INSTEAD.load(Ordering::Acquire)
}

/// VISE has a picture of the box that it is going to get back.
pub fn holds() -> bool {
    BOX.holds()
}

fn label_now(now: u64) -> Option<&'static str> {
    let a = *asked();
    a.label.filter(|_| now.saturating_sub(a.at) < STALE_MS && !BOX.rests(now) && !blocked())
}

/// On the controller, and without a key, only until the option is there.
fn wanted(now: u64) -> bool {
    label_now(now).is_some() && (crate::is_kbm_input_active() && key().is_some() || !prompt::cancel_row_on())
}

/// Once per frame from the mod's own tick: gets the script and the picture going.
pub fn frame(now: u64) {
    if crate::is_kbm_input_active()
        && let Some(label) = label_now(now)
        && let Some(key) = key()
    {
        BOX.prepare(now, || Small::key(key, label));
    }
}

/// From natives that game scripts run. Free when idle.
#[inline]
pub fn script_tick() {
    BOX.script_tick(wanted);
}

/// One turn of the script. Returns how long to wait, in ms; 0 is the next frame.
pub fn script_step(now: u64) -> u32 {
    BOX.script_step(now, wanted(now), |hook, size, _| {
        let high = size.1 as f32 / SCALE;
        let (rows, aim, balloon) = (prompt::count_rows(), prompt::aim_down(), crate::notices::balloon_top());
        // The mod's own are right there at the bottom; what else there may be is not known.
        let over = rows.unwrap_or_else(|_| prompt::own_rows());
        let bottom = settle(now, bottom_over(over, aim, balloon));
        say(rows, over, aim, balloon, bottom);
        CROWDED.store(bottom - high < CEILING, Ordering::Release);
        (bottom - high >= CEILING && !prompt::cancel_row_on()).then(|| place(screen_w(hook), size, bottom))
    })
}

fn place(w: f32, size: (u32, u32), bottom: f32) -> Sprite {
    let all = Part { x: 0.0, y: 0.0, w: size.0 as f32, h: size.1 as f32 };
    sprite_at(w, all, size, w - RIGHT - all.w / SCALE, bottom - all.h / SCALE)
}

type Seen = (Result<usize, &'static str>, usize, bool, Option<i32>, i32);

/// Where it is and why, when that changes.
fn say(rows: Result<usize, &'static str>, over: usize, aim: bool, balloon: Option<f32>, bottom: f32) {
    static LAST: Mutex<Option<Seen>> = Mutex::new(None);
    static LINES: AtomicU32 = AtomicU32::new(0);
    let seen = (rows, over, aim, balloon.map(|b| b as i32), bottom as i32);
    let Ok(mut last) = LAST.try_lock() else { return };
    if last.replace(seen) != Some(seen) && LINES.fetch_add(1, Ordering::Relaxed) < 120 {
        tracing::info!("intimacy/stop_box: place: rows={rows:?} over={over} aim={aim} balloon={balloon:?} bottom={bottom:.0}");
    }
}

/// Where the box ends, over `rows` options.
fn bottom_over(rows: usize, aim: bool, balloon: Option<f32>) -> f32 {
    let rows = rows.max(FEWEST) as f32;
    let list = 1_080.0 - LOWEST - if aim { AIM_H } else { 0.0 } - ROW_H * (rows - 0.5);
    balloon.map_or(list, |b| b.min(list)) - GAP
}

fn settle(now: u64, want: f32) -> f32 {
    let mut b = BOTTOM.lock().unwrap_or_else(|e| e.into_inner());
    if want > b.y && b.y != 0.0 {
        if now.saturating_sub(*b.lower.get_or_insert(now)) < DOWN_MS {
            return b.y;
        }
    }
    (b.y, b.lower) = (want, None);
    want
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::car_box::tests::{AT, DRAWN, GAME_FRAME, REFUSE_DRAW, STATUS, in_vise, pretend};
    use crate::gamepad::BTN_B;
    use crate::lang::{self, Lang};
    use crate::prompt::sim_prompts::{self, escort_read, press_escort_row};
    use crate::sim::{self, input};
    use crate::sprite::{FULL, OK};
    use crate::{escort, notices};

    const R: i32 = b'R' as i32;
    const RMB: i32 = 2;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Dance {
        Pole,
        Twerk,
        /// On the pole for a paying client.
        Client,
    }
    const DANCES: [Dance; 3] = [Dance::Pole, Dance::Twerk, Dance::Client];
    impl Dance {
        fn label(self) -> &'static str {
            STOPS[usize::from(self == Dance::Twerk)]
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum On {
        Nothing,
        Row,
        Box,
        Both,
    }

    fn setup() {
        while crate::now_ms() < 1_000 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        sim_prompts::install();
        crate::keybinds::sim_vodka_icons();
        crate::focus::sim_game_ok();
        sim::play_as(crate::rva::LUCIA_MODEL_KEY);
        sim::set_pos(1, 1.5);
        escort::set_enabled(true);
        crate::sim_kbm(true);
        input::set(0, 0);
        pretend();
    }
    fn begin(d: Dance) {
        match d {
            Dance::Pole => escort::sim_pole_dance(crate::math::Vec3::ZERO),
            Dance::Twerk => escort::sim_twerk(),
            Dance::Client => {
                crate::bootycall::request_adopt_live_companion(sim::ped(1), "Raul", false);
                for t in [1_000, 1_200, 1_400] {
                    unsafe { crate::bootycall::pump_script_thread_locked(t) };
                }
                crate::bootycall::sim_paying();
                escort::sim_pole_dance(crate::math::Vec3::ZERO);
            }
        }
    }
    fn dances() -> bool {
        escort::is_pole_dancing().is_some() || escort::is_floor_dancing().is_some()
    }

    /// One frame of the mod, and of the script unless `dead`.
    fn frame(t: bool, dead: bool) -> On {
        let now = crate::now_ms();
        crate::car_rows::tests::clock().store(now, Ordering::Relaxed);
        GAME_FRAME.fetch_add(1, Ordering::Relaxed);
        DRAWN.lock().unwrap().clear();
        escort::tick_frame(true, crate::rva::is_game_paused(), crate::is_scene_active(), t, false, false);
        super::frame(now);
        if escort::has_script_work() {
            unsafe { escort::pump_script_thread_locked(now) };
        }
        if !dead {
            script_step(now);
        }
        std::thread::sleep(std::time::Duration::from_millis(3));
        let drawn = DRAWN.lock().unwrap().clone();
        assert!(drawn.len() <= 1 && drawn.iter().all(|n| n.starts_with("visf.stop.box")), "{drawn:?}");
        let row = escort_read().iter().any(|t| STOPS.iter().any(|s| *t == lang::text(lang::Way::Prompt, s)));
        match (row, !drawn.is_empty()) {
            (false, false) => On::Nothing,
            (true, false) => On::Row,
            (false, true) => On::Box,
            (true, true) => On::Both,
        }
    }
    fn step() -> On {
        frame(false, false)
    }
    /// Frames until there is `to`, with `from` in each one before it.
    fn until(from: On, to: On) {
        for _ in 0..600 {
            match step() {
                on if on == to => return,
                on => assert_eq!(on, from, "before {to:?}"),
            }
        }
        panic!("{to:?} never came");
    }
    fn stays(on: On, ms: u64) {
        let end = crate::now_ms() + ms;
        while crate::now_ms() < end {
            assert_eq!(step(), on);
        }
    }
    /// The key or button of the option: up, down for some frames, and up again.
    fn stop_key(pad: u32, key: i32) {
        for down in [false, true, true, false] {
            input::set(if down { pad } else { 0 }, if down { key } else { 0 });
            press_escort_row(2, down);
            step();
        }
    }
    fn words() -> Vec<String> {
        BOX.run().words.as_ref().expect("no box").words()
    }

    #[test]
    fn t_has_its_box_and_r_is_gone() {
        sim::isolated("stop_box::tests::t_has_its_box_and_r_is_gone", || {
            setup();
            for d in DANCES {
                begin(d);
                until(On::Row, On::Box);
                assert_eq!(words(), ["T", d.label()]);
                stays(On::Box, 700);
                assert_eq!(escort_read().len(), 2, "the next step and the outfit stay");
                assert_eq!(notices::sim_pole_keys(true), "F: next move, Space: strip, T: stop");
                assert_eq!(notices::sim_pole_keys(false), "Y: next move, X: strip, B: stop");
                stop_key(0, R);
                assert!(dances(), "{d:?}: R stops nothing");
                assert_eq!(step(), On::Box);
                assert_eq!(frame(true, false), On::Nothing, "{d:?}: gone with the dance");
                assert!(!dances(), "{d:?}: T stops it");
                stays(On::Nothing, 500);
                assert_eq!(in_vise(), 0, "given back");
            }
        });
    }

    #[test]
    fn the_controller_has_its_option_and_one_goes_for_the_other() {
        sim::isolated("stop_box::tests::the_controller_has_its_option_and_one_goes_for_the_other", || {
            setup();
            for d in DANCES {
                crate::sim_kbm(false);
                begin(d);
                stays(On::Row, 700);
                assert_eq!(in_vise(), 0, "no picture for the controller");
                crate::sim_kbm(true);
                until(On::Row, On::Box);
                // Back with R down, and with B down: that press is not for the option that comes.
                for (pad, key) in [(0, R), (BTN_B, 0)] {
                    input::set(pad, key);
                    press_escort_row(2, true);
                    step();
                    crate::sim_kbm(false);
                    // Our script goes first this time: the option is not asked for yet, and the box waits for it.
                    GAME_FRAME.fetch_add(1, Ordering::Relaxed);
                    DRAWN.lock().unwrap().clear();
                    script_step(crate::now_ms());
                    assert_eq!(DRAWN.lock().unwrap().len(), 1);
                    for _ in 0..20 {
                        assert_eq!(step(), On::Row, "at once, and never both");
                    }
                    assert!(dances(), "{d:?}: half a press");
                    input::set(0, 0);
                    press_escort_row(2, false);
                    step();
                    crate::sim_kbm(true);
                    until(On::Row, On::Box);
                }
                // From one to the other all the time: always one of them.
                for i in 0..200 {
                    crate::sim_kbm(i % 7 < 3);
                    assert!(matches!(step(), On::Row | On::Box));
                }
                crate::sim_kbm(false);
                step();
                stop_key(BTN_B, 0);
                assert!(!dances(), "{d:?}: B stops it");
                stays(On::Nothing, 500);
            }
        });
    }

    /// The client of the street waits at her side: his two options, and how to stop. He goes on waiting.
    #[test]
    fn there_too_with_a_client_at_her_side() {
        sim::isolated("stop_box::tests::there_too_with_a_client_at_her_side", || {
            setup();
            const HIS: [&str; 2] = ["Negotiate with Client", "Wave Client Off"];
            let him = sim::ped(1);
            let at = |near: bool| {
                sim::set_pos(1, if near { 1.5 } else { 20.0 });
                sim::set_car_pos(if near { 3.0 } else { 20.0 });
            };
            let come = |d: Dance, near: bool| {
                begin(d);
                at(near);
                escort::sim_undressed(Some(true));
                escort::sim_waits(him);
            };
            let waits = |why: &str| assert!(!dances() && escort::sim_still_waits(him) && escort::sim_undressed(None), "{why}");
            for d in [Dance::Pole, Dance::Twerk] {
                crate::sim_kbm(true);
                come(d, true);
                until(On::Row, On::Box);
                assert_eq!((escort_read(), words()), (HIS.map(String::from).to_vec(), vec!["T".to_owned(), d.label().to_owned()]));
                // In and out of his reach the box stays.
                for near in [false, true, false, true] {
                    at(near);
                    stays(On::Box, 100);
                    assert_eq!(escort_read().iter().any(|t| t == HIS[0]), near);
                }
                stop_key(0, R);
                assert!(dances() && escort::sim_still_waits(him), "R does nothing");
                assert_eq!(frame(true, false), On::Nothing);
                waits("T");
                stays(On::Nothing, 400);
                assert_eq!(escort_read(), HIS, "without a dance, as before");
                // The controller.
                crate::sim_kbm(false);
                come(d, true);
                stays(On::Row, 100);
                assert_eq!(escort_read(), [HIS[0], HIS[1], d.label()]);
                stop_key(BTN_B, 0);
                waits("B");
                step();
                assert_eq!(escort_read(), HIS);
                // No box: the option, with R.
                crate::sim_kbm(true);
                crate::vise_phone::set_picture_api(None);
                come(d, true);
                stays(On::Row, 100);
                stop_key(0, R);
                waits("R");
                pretend();
                BOX.sim_rested();
                // A press for the next step goes on while he comes near and while he goes: it is not for his options.
                for near in [true, false] {
                    come(d, !near);
                    (0..3).for_each(|_| drop(step()));
                    for i in [0, 1] {
                        press_escort_row(i, false);
                    }
                    input::set(0, 0);
                    step();
                    input::set(0, b'F' as i32);
                    press_escort_row(0, true);
                    if !near {
                        // This one is for him: it asks the price, and nothing else.
                        step();
                        assert!(crate::native_ui::is_modal_open() && dances());
                        crate::native_ui::drop_question("test");
                        come(d, true);
                    } else {
                        step();
                    }
                    at(near);
                    for _ in 0..10 {
                        step();
                        assert!(dances() && escort::sim_still_waits(him), "{d:?}, near {near}: the same press again");
                    }
                    press_escort_row(0, false);
                    input::set(0, 0);
                    step();
                }
                assert!(dances());
                frame(true, false);
                (0..150).for_each(|_| drop(step()));
            }
        });
    }

    /// There is always a way to stop on the screen, and it works.
    #[test]
    fn without_the_box_the_option_is_back() {
        sim::isolated("stop_box::tests::without_the_box_the_option_is_back", || {
            setup();
            let hook = crate::sprite::hook();
            type Set<'a> = &'a dyn Fn(bool);
            let faults: [(&str, Set); 4] = [
                ("no VISE", &|on| if on { crate::vise_phone::set_picture_api(None) } else { pretend() }),
                ("refused", &|on| STATUS.store(if on { 3 } else { OK }, Ordering::Relaxed)),
                ("full", &|on| STATUS.store(if on { FULL } else { OK }, Ordering::Relaxed)),
                ("the sprite call", &|on| REFUSE_DRAW.store(on, Ordering::Relaxed)),
            ];
            for (why, set) in faults {
                set(true);
                begin(Dance::Pole);
                // Only a refused sprite is known too late, for a frame.
                let mut none = 0;
                for _ in 0..200 {
                    match step() {
                        On::Row => {}
                        On::Nothing => none += 1,
                        on => panic!("{why}: {on:?}"),
                    }
                }
                assert!(none <= usize::from(why == "the sprite call"), "{why}: {none} frames without");
                assert_eq!(notices::sim_pole_keys(true), "F: next move, Space: strip, R: stop");
                stop_key(0, R);
                assert!(!dances(), "{why}: R stops it");
                set(false);
                BOX.sim_rested();
                (0..200).for_each(|_| drop(step()));
            }
            // It was there and stops being drawn: ViceHook is gone, or the script does not run any more.
            for dead in [false, true] {
                begin(Dance::Twerk);
                until(On::Row, On::Box);
                stays(On::Box, 300);
                if !dead {
                    crate::sprite::sim_hook(None);
                }
                let from = crate::now_ms();
                while frame(false, dead) != On::Row {
                    assert!(crate::now_ms() < from + LOST_MS + 200, "the option is not back");
                }
                assert!(BOX.rests(crate::now_ms()), "and the box is not tried again at once");
                stop_key(0, R);
                assert!(!dances());
                crate::sprite::sim_hook(hook);
                BOX.sim_rested();
                (0..200).for_each(|_| drop(step()));
            }
        });
    }

    #[test]
    fn not_there_where_t_stops_nothing() {
        sim::isolated("stop_box::tests::not_there_where_t_stops_nothing", || {
            setup();
            let ask = |on: bool| {
                if on {
                    crate::native_ui::open_club_clockin_modal("x")
                } else {
                    crate::native_ui::drop_question("test")
                }
            };
            let ways: [(&str, On, &dyn Fn(bool)); 4] = [
                ("a question", On::Nothing, &ask),
                ("paused", On::Nothing, &sim::set_paused),
                ("scene", On::Nothing, &crate::sim_scene),
                // The option is asked for as before, and what the game does with it is its own.
                ("phone", On::Row, &sim::set_phone),
            ];
            begin(Dance::Pole);
            until(On::Row, On::Box);
            for (why, there, set) in ways {
                set(true);
                for _ in 0..200 {
                    assert_eq!(step(), there, "{why}");
                }
                assert_eq!(in_vise(), 0, "{why}: given back");
                if why == "a question" {
                    frame(true, false);
                    assert!(dances(), "T is not for the dance");
                }
                set(false);
                let _ = crate::native_ui::take_club_clockin_choice();
                until(On::Row, On::Box);
                // For a moment only: it is no fault of the box.
                set(true);
                step();
                std::thread::sleep(std::time::Duration::from_millis(LOST_MS + 50));
                set(false);
                let _ = crate::native_ui::take_club_clockin_choice();
                until(On::Row, On::Box);
                assert!(!BOX.rests(crate::now_ms()), "{why}");
            }
            // The other options on that key keep it.
            for other in ["Finish Show", "Finish Dance & Reset Outfit", "Cancel & Send Client Away"] {
                assert_eq!(row(Some(other), crate::now_ms()), Some(other));
                assert!(!instead() && !wanted(crate::now_ms()));
            }
        });
    }

    /// Top and bottom of what was drawn last, and its right end, on a screen of 1920 x 1080.
    fn drawn_at() -> (f32, f32, f32) {
        let [x, y, w, h] = *AT.lock().unwrap();
        ((y - h / 2.0) * 1_080.0, (y + h / 2.0) * 1_080.0, (x + w / 2.0) * 1_920.0)
    }
    /// Where `n` options begin.
    fn list_top(n: usize, aim: bool) -> f32 {
        1_080.0 - LOWEST - ROW_H / 2.0 - ROW_H * (n - 1) as f32 - if aim { AIM_H } else { 0.0 }
    }

    #[test]
    fn it_is_over_the_list_and_covers_nothing() {
        sim::isolated("stop_box::tests::it_is_over_the_list_and_covers_nothing", || {
            setup();
            begin(Dance::Pole);
            until(On::Row, On::Box);
            for (others, aim) in [(0, false), (1, false), (4, false), (2, true), (1, true), (0, false)] {
                sim_prompts::game_list(Some((others, 3)));
                input::set(0, if aim { RMB } else { 0 });
                assert_eq!(prompt::count_rows(), Ok(2 + others));
                for i in 0..400 {
                    assert_eq!(step(), On::Box);
                    let (_, bottom, right) = drawn_at();
                    assert!(bottom <= list_top(2 + others, aim) - GAP + 0.1, "{others} {aim}: {bottom} in frame {i}");
                    assert!((right - 1_880.0).abs() < 0.6, "{right}");
                }
                assert!((drawn_at().1 - (list_top(2 + others, aim) - GAP)).abs() < 0.6, "right over it: {:?}", drawn_at());
            }
            input::set(0, 0);
            // It cannot be counted, or it is not the list the options of the mod are in: right over the mod's own.
            let own = |why: &str| {
                assert_eq!(prompt::count_rows(), Err(why));
                stays(On::Box, DOWN_MS + 200);
                assert_eq!(prompt::own_rows(), 2);
                assert!((drawn_at().1 - (list_top(2, false) - GAP)).abs() < 0.6, "{why}: {:?}", drawn_at());
            };
            for bad in [None, Some(())] {
                sim_prompts::game_list(Some((4, 0)));
                step();
                assert!(drawn_at().1 < list_top(6, false));
                match bad {
                    None => {
                        sim_prompts::game_list(None);
                        own("no list (+0x118)");
                    }
                    Some(()) => {
                        sim_prompts::strangers_list(6);
                        own("the options of the mod are not in the list");
                    }
                }
            }
            // So many that it would be among the small lines: the option, and R.
            sim_prompts::game_list(Some((12, 0)));
            step();
            stays(On::Row, LOST_MS + 200);
            assert!(!BOX.rests(crate::now_ms()), "it is no fault");
            stop_key(0, R);
            assert!(!dances());
            // Over the balloon of what the player sent.
            assert!(bottom_over(2, false, Some(700.0)) <= 700.0 - GAP);
            assert_eq!(bottom_over(2, false, Some(1_000.0)), bottom_over(2, false, None));
            assert_eq!(bottom_over(0, false, None), bottom_over(FEWEST, false, None));
            assert_eq!(notices::balloon_top(), None);
        });
    }

    /// The box and the small line have the key he chose, at once. Without one the option is back with R, and stops it.
    #[test]
    fn it_shows_the_key_he_chose() {
        sim::isolated("stop_box::tests::it_shows_the_key_he_chose", || {
            use crate::keybinds::{Action, set_action_keys};
            crate::keybinds::sim_file("preset = vodka_safe\r\ntwerk = N\r\n");
            setup();
            let line = |k: &str| assert_eq!(notices::sim_pole_keys(true), format!("F: next move, Space: strip, {k}: stop"));
            for d in DANCES {
                set_action_keys(Action::Twerk, KeyPair::single(b'N' as i32));
                begin(d);
                until(On::Row, On::Box);
                assert_eq!(words(), ["N", d.label()]);
                line("N");
                // Another one in the middle of the dance.
                set_action_keys(Action::Twerk, KeyPair::single(b'H' as i32));
                let end = crate::now_ms() + 3_000;
                while words() != ["H", d.label()] {
                    assert!(crate::now_ms() < end, "{d:?}: the old key stays");
                    assert!(matches!(step(), On::Row | On::Box), "always one of them");
                }
                until(On::Row, On::Box);
                line("H");
                // None, and one that the other options of the dance are on: R.
                for none in [KeyPair::NONE, KeyPair::single(b'F' as i32), KeyPair::single(0x20)] {
                    set_action_keys(Action::Twerk, none);
                    until(On::Box, On::Row);
                    stays(On::Row, 600);
                    line("R");
                    set_action_keys(Action::Twerk, KeyPair::single(b'H' as i32));
                    until(On::Row, On::Box);
                }
                set_action_keys(Action::Twerk, KeyPair::NONE);
                until(On::Box, On::Row);
                stop_key(0, R);
                assert!(!dances(), "{d:?}: R stops it");
                stays(On::Nothing, 400);
            }
        });
    }

    #[test]
    fn in_every_language_also_when_it_changes() {
        sim::isolated("stop_box::tests::in_every_language_also_when_it_changes", || {
            setup();
            begin(Dance::Pole);
            until(On::Row, On::Box);
            for d in [Dance::Pole, Dance::Twerk] {
                begin(d);
                let mut seen = Vec::new();
                for l in Lang::ALL {
                    lang::sim::with(l, || {
                        let own = lang::text(lang::Way::Painted, d.label()).into_owned();
                        let mut painted = false;
                        for _ in 0..600 {
                            assert!(matches!(step(), On::Box | On::Row));
                            let r = BOX.run();
                            if r.words.as_ref().is_some_and(|w| w.lang() == lang::stamp() && w.words() == ["T", &own]) && !r.painting && r.painted.is_none() {
                                painted = true;
                                break;
                            }
                        }
                        assert!(painted, "a new picture for {l:?}");
                        assert_eq!(words(), ["T", &own]);
                        until(On::Row, On::Box);
                        stays(On::Box, 400);
                        assert_eq!(in_vise(), 1, "the one before is given back");
                        seen.push(own);
                    });
                }
                seen.sort();
                seen.dedup();
                assert!(seen.len() >= 5, "{seen:?}");
            }
        });
    }

    /// Writes the box alone into the file `VISF_STOP_PNG`, in Spanish and at 1080, and says where it goes over two options.
    #[test]
    fn sample_picture() {
        if std::env::var_os("VISF_STOP_PNG").is_none() {
            return;
        }
        sim::isolated("stop_box::tests::sample_picture", || {
            lang::sim::with(Lang::Es, || {
                let p = Small::key(key().unwrap(), STOPS[0]).unwrap().paint().unwrap();
                let s = place(1_920.0, p.size, bottom_over(2, false, None));
                let raw: Vec<u8> = p.size.0.to_le_bytes().into_iter().chain(p.size.1.to_le_bytes()).chain(s.at.iter().flat_map(|v| v.to_le_bytes())).chain(p.rgba).collect();
                std::fs::write(std::env::var("VISF_STOP_PNG").unwrap(), raw).unwrap();
            });
        });
    }
}
