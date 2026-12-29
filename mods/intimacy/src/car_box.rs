//! Fork: a small box at the bottom right while the options inside a car are hidden and there would be some
//! (`car_hide::missing`): the key that shows them again. The box itself is `small_box.rs`, and it is there with the panel of
//! the scenes switched off too.
//!
//! - Its picture goes back as soon as the box is not needed, so also when a scene begins.
//! - It only informs. Without VISE or ViceHook, or if something fails, it is not there and nothing else changes.

use crate::keybinds::{Action, Bindings, PadAction};
use crate::scene_panel::Small;
use crate::small_box::SmallBox;

const TEXT: &str = "Show options";
static BOX: SmallBox = SmallBox::new("car_box", [(c"visf.car.box", "visf.car.box"), (c"visf.car.box.b", "visf.car.box.b")]);

/// VISE has a picture of the box that it is going to get back.
pub fn holds() -> bool {
    BOX.holds()
}

fn wanted(now: u64) -> bool {
    crate::car_hide::missing(now) && !BOX.rests(now)
}

/// Once per frame from the mod's own tick: gets the script and the picture going.
pub fn frame(now: u64, binds: &Bindings) {
    if wanted(now) {
        BOX.prepare(now, || {
            if crate::is_kbm_input_active() {
                Small::key(binds.get(Action::CarOptions), TEXT)
            } else {
                Small::button(binds.get_pad(PadAction::CarOptions), TEXT)
            }
        });
    }
}

/// From natives that game scripts run. Free when idle.
#[inline]
pub fn script_tick() {
    BOX.script_tick(wanted);
}

/// One turn of the script. Returns how long to wait, in ms; 0 is the next frame.
pub fn script_step(now: u64) -> u32 {
    BOX.script_step(now, wanted(now), |_, _, usual| Some(usual))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::car_hide::tests::{begin, begin_as_it_comes, nothing, press};
    use crate::car_rows::tests::{UP, X, clock, parked, pass};
    use crate::keybinds::{self, KeyPair, PadBind};
    use crate::lang::{self, Lang};
    use crate::sim;
    use crate::math::joaat32;
    use crate::small_box::{RELEASE_AFTER_MS, REST_MS};
    use crate::sprite::{FULL, Hook, N_DRAW, N_FRAME, N_IN_DICT, OK};
    use std::ffi::{CStr, c_void};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};

    // A pretended VISE, ViceHook and game, for the box and the scene panel together -------------------

    pub(crate) static STATUS: AtomicI32 = AtomicI32::new(OK);
    static ROOM: AtomicU32 = AtomicU32::new(64);
    pub(crate) static REFUSE_DRAW: AtomicBool = AtomicBool::new(false);
    pub(crate) static GAME_FRAME: AtomicU32 = AtomicU32::new(1);
    static UPLOADS: AtomicU32 = AtomicU32::new(0);
    static CALL: Mutex<(u64, Vec<u64>)> = Mutex::new((0, Vec::new()));
    /// The names VISE has, and until when the game may draw each one.
    static IN_VISE: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());
    /// Middle and size of the last one, as a share of the screen.
    pub(crate) static AT: Mutex<[f32; 4]> = Mutex::new([0.0; 4]);
    pub(crate) static DRAWN: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn key_of(name: &str) -> u64 {
        0x1_0000_0000 + u64::from(joaat32(name))
    }
    fn t() -> u64 {
        clock().load(Ordering::Relaxed)
    }
    unsafe extern "C" fn put(_: *mut c_void, name: *const i8, w: u32, h: u32, _: *const u8, len: usize, key: *mut u64) -> i32 {
        assert_eq!(len, (w * h * 4) as usize);
        let name = unsafe { CStr::from_ptr(name) }.to_str().unwrap().to_owned();
        let mut v = IN_VISE.lock().unwrap();
        let has = v.iter().position(|p| p.0 == name);
        if STATUS.load(Ordering::Relaxed) != OK {
            return STATUS.load(Ordering::Relaxed);
        }
        if has.is_none() && v.len() >= ROOM.load(Ordering::Relaxed) as usize {
            return FULL;
        }
        if let Some(i) = has {
            assert!(t() >= v.remove(i).1, "{name} replaced while the game may draw it");
        }
        unsafe { *key = key_of(&name) };
        v.push((name, 0));
        UPLOADS.fetch_add(1, Ordering::Relaxed);
        OK
    }
    unsafe extern "C" fn release(_: *mut c_void, key: u64) -> i32 {
        let mut v = IN_VISE.lock().unwrap();
        let i = v.iter().position(|p| key_of(&p.0) == key).expect("given back twice");
        assert!(t() >= v.remove(i).1, "given back while the game may draw it");
        OK
    }
    unsafe extern "C" fn register(_: *mut c_void, _: unsafe extern "C" fn()) {}
    unsafe extern "C" fn wait(_: u32) {}
    unsafe extern "C" fn init(h: u64) {
        *CALL.lock().unwrap() = (h, Vec::new());
    }
    unsafe extern "C" fn arg(v: u64) {
        CALL.lock().unwrap().1.push(v);
    }
    unsafe extern "C" fn call() -> *mut u64 {
        static ANSWER: AtomicU64 = AtomicU64::new(0);
        let (h, args) = CALL.lock().unwrap().clone();
        let v = match h {
            N_FRAME => u64::from(GAME_FRAME.load(Ordering::Relaxed)),
            N_IN_DICT => 1,
            N_DRAW if REFUSE_DRAW.load(Ordering::Relaxed) => return std::ptr::null_mut(),
            N_DRAW => {
                let mut v = IN_VISE.lock().unwrap();
                let p = v.iter_mut().find(|p| key_of(&p.0) == args[0]).expect("VISE does not have it");
                p.1 = t() + RELEASE_AFTER_MS;
                DRAWN.lock().unwrap().push(p.0.clone());
                *AT.lock().unwrap() = std::array::from_fn(|i| f32::from_bits(args[2 + i] as u32));
                0
            }
            crate::talk_ui::N_ASPECT => u64::from((16.0f32 / 9.0).to_bits()),
            _ => panic!("unknown call {h:#x}"),
        };
        ANSWER.store(v, Ordering::Relaxed);
        ANSWER.as_ptr()
    }
    unsafe extern "C" fn exists(_: u64) -> u8 {
        1
    }

    /// The car with everything on and VISE there.
    fn start() {
        begin("preset = vodka_safe\n", "");
        pretend();
    }
    pub(crate) fn pretend() {
        crate::vise_phone::set_picture_api(Some(put));
        crate::vise_phone::set_picture_release(Some(release));
        crate::sprite::sim_hook(Some(Hook { register, wait, init, push: arg, call, exists }));
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum On {
        Nothing,
        Box,
        Panel,
    }
    /// One frame of the mod and of the script. What was drawn in it.
    fn step() -> On {
        pass(10, UP);
        GAME_FRAME.fetch_add(1, Ordering::Relaxed);
        DRAWN.lock().unwrap().clear();
        let binds = keybinds::current();
        crate::scene_panel::frame(t(), crate::rva::is_game_paused(), &binds, false, crate::scene_panel::Target::Both);
        frame(t(), &binds);
        crate::scene_panel::script_step(t());
        script_step(t());
        let d = DRAWN.lock().unwrap().clone();
        assert!(d.len() <= 1, "one or the other, once: {d:?}");
        match d.first() {
            None => On::Nothing,
            Some(n) if n.starts_with("visf.car.box") => On::Box,
            Some(_) => On::Panel,
        }
    }
    /// Frames until there is `on`, and never anything else but nothing before it. The painting thread is waited for.
    fn until(on: On) -> usize {
        for i in 0..400 {
            let now = step();
            if now == on {
                return i;
            }
            assert_eq!(now, On::Nothing, "before {on:?}");
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        panic!("{on:?} never came");
    }
    /// The same thing for `ms`, in each of its frames.
    fn stays(on: On, ms: u64) {
        for i in 0..ms / 10 {
            assert_eq!(step(), on, "frame {i}");
        }
    }
    fn words() -> Vec<String> {
        BOX.run().words.as_ref().expect("no box").words()
    }
    pub(crate) fn in_vise() -> usize {
        IN_VISE.lock().unwrap().len()
    }

    /// The two ways of showing the seats, and a paying client, who has the usual prompts with both on.
    #[test]
    fn there_when_they_are_hidden_and_would_be_there() {
        sim::isolated("car_box::tests::there_when_they_are_hidden_and_would_be_there", || {
            start();
            for way in ["rows", "usual prompts", "paying client"] {
                crate::focus::set_direct(way != "usual prompts");
                if way == "paying client" {
                    crate::bootycall::sim_paying();
                }
                pass(400, UP);
                assert!(!nothing(), "{way}");
                stays(On::Nothing, 300);
                press();
                until(On::Box);
                assert_eq!(words(), ["Num .", TEXT]);
                // A long time, with the keys of the seats down too: only the box.
                stays(On::Box, 5_000);
                assert!(nothing(), "{way}");
                pass(crate::car_rows::HOLD_MS + 300, X);
                crate::car_rows::tests::quiet();
                assert_eq!((step(), nothing()), (On::Box, true));
                assert_eq!(in_vise(), 1);
                // Shown: gone in the same frame, and its picture goes back.
                press();
                stays(On::Nothing, 1_000);
                assert!(!nothing() && in_vise() == 0, "{way}");
            }
        });
    }

    #[test]
    fn not_there_when_there_would_be_no_options() {
        sim::isolated("car_box::tests::not_there_when_there_would_be_no_options", || {
            start();
            let ask = |on: bool| {
                if on {
                    crate::native_ui::open_focus_modal(crate::adult::pin(sim::ped(1), "t").unwrap(), "V")
                } else {
                    crate::native_ui::dismiss_kitchen_choice_modal()
                }
            };
            let foot = |on: bool| [0, 1].into_iter().for_each(|i| sim::set_in_car(i, !on));
            // What ends it at once, and what ends it as soon as the car is looked at again.
            let ways: [(&str, bool, &dyn Fn(bool)); 8] = [
                ("scene", true, &crate::sim_scene),
                ("paused", true, &sim::set_paused),
                ("phone", true, &sim::set_phone),
                ("a question", true, &ask),
                ("on a mission", true, &|on| sim::set_mission(Some(on))),
                ("on foot", true, &foot),
                ("driving", false, &|on| parked(!on)),
                ("alone in the car", false, &|on| sim::set_in_car(1, !on)),
            ];
            press();
            for direct in [true, false] {
                crate::focus::set_direct(direct);
                until(On::Box);
                for (why, at_once, set) in ways {
                    set(true);
                    if !at_once {
                        (0..OFFER_FRAMES).for_each(|_| drop(step()));
                    }
                    for _ in 0..80 {
                        assert_eq!(step(), On::Nothing, "{why}, direct {direct}");
                    }
                    assert_eq!(in_vise(), 0, "{why}: given back");
                    set(false);
                    // The search begins again after some of them.
                    parked(true);
                    until(On::Box);
                    stays(On::Box, 600);
                }
            }
            // Without a key nothing is hidden.
            keybinds::set_action_keys(Action::CarOptions, KeyPair::NONE);
            stays(On::Nothing, 600);
            assert!(!nothing());
        });
    }
    /// The mod as it comes, with nothing written: only the box, with the key or button of each one, and that one shows them.
    #[test]
    fn there_from_the_first_car_on() {
        sim::isolated("car_box::tests::there_from_the_first_car_on", || {
            begin_as_it_comes("preset = vodka_safe\n", "");
            pretend();
            for (kbm, names) in [(true, vec!["Num .", TEXT]), (false, vec!["L1/LB", "+", "D-pad \u{2193}", TEXT])] {
                crate::sim_kbm(kbm);
                for _ in 0..800 {
                    if step() == On::Box && words() == names {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                stays(On::Box, 1_000);
                assert_eq!(words(), names);
                assert!(nothing());
                press();
                stays(On::Nothing, 1_000);
                assert!(!nothing(), "they are there");
                press();
                until(On::Box);
            }
        });
    }

    /// Half a second.
    const OFFER_FRAMES: u32 = 50;

    #[test]
    fn says_the_real_key_or_button_in_every_language() {
        sim::isolated("car_box::tests::says_the_real_key_or_button_in_every_language", || {
            start();
            press();
            until(On::Box);
            let first = UPLOADS.load(Ordering::Relaxed);
            // The painting is waited for, and there is no frame without the box meanwhile.
            let change = |to: &[&str]| {
                for _ in 0..400 {
                    assert_eq!(step(), On::Box);
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    if words() == to && BOX.run().words.as_ref().is_some_and(|w| w.lang() == lang::stamp()) && !BOX.run().painting && BOX.run().painted.is_none() {
                        break;
                    }
                }
                assert_eq!(words(), to);
                stays(On::Box, 1_500);
                assert_eq!(in_vise(), 1, "the one before is given back");
            };
            crate::sim_kbm(false);
            change(&["L1/LB", "+", "D-pad \u{2193}", TEXT]);
            keybinds::set_pad_bind(PadAction::CarOptions, PadBind::combo(crate::gamepad::BTN_RB, crate::gamepad::BTN_DPAD_LEFT));
            change(&["R1/RB", "+", "D-pad \u{2190}", TEXT]);
            crate::sim_kbm(true);
            change(&["Num .", TEXT]);
            keybinds::set_action_keys(Action::CarOptions, KeyPair::single(0x7A));
            change(&["F11", TEXT]);
            assert_eq!(UPLOADS.load(Ordering::Relaxed), first + 4, "one picture for each");
            // The two devices at once: it does not move.
            for i in 0..300 {
                crate::sim_kbm(i % 3 == 0);
                assert_eq!(step(), On::Box);
            }
            crate::sim_kbm(true);
            stays(On::Box, 600);
            assert_eq!(UPLOADS.load(Ordering::Relaxed), first + 4);
            let mut seen = Vec::new();
            let all = [
                (Lang::Es, "Mostrar opciones"),
                (Lang::It, "Mostra opzioni"),
                (Lang::PtBr, "Mostrar op\u{e7}\u{f5}es"),
                (Lang::Ru, "\u{41f}\u{43e}\u{43a}\u{430}\u{437}\u{430}\u{442}\u{44c} \u{432}\u{430}\u{440}\u{438}\u{430}\u{43d}\u{442}\u{44b}"),
                (Lang::ZhHans, "\u{663e}\u{793a}\u{9009}\u{9879}"),
                (Lang::En, TEXT),
            ];
            for (l, own) in all {
                lang::sim::with(l, || change(&["F11", own]));
            }
            for l in Lang::ALL {
                lang::sim::with(l, || seen.push(lang::text(lang::Way::Painted, TEXT).into_owned()));
            }
            seen.sort();
            seen.dedup();
            assert_eq!(seen.len(), 6, "{seen:?}");
        });
    }

    /// From the box to the panel of the scene and back, also with VISE full: the scene comes first.
    #[test]
    fn a_scene_in_the_car_has_its_own_panel() {
        sim::isolated("car_box::tests::a_scene_in_the_car_has_its_own_panel", || {
            start();
            crate::scene_panel::set_enabled(true);
            press();
            for room in [64, 1, 64] {
                ROOM.store(room, Ordering::Relaxed);
                until(On::Box);
                stays(On::Box, 500);
                crate::sim_scene(true);
                until(On::Panel);
                assert!(crate::scene_panel::covers(t()), "no native prompts");
                stays(On::Panel, 2_000);
                assert_eq!(in_vise(), 1, "only the panel's");
                crate::sim_scene(false);
                parked(true);
                until(On::Box);
                stays(On::Box, 2_000);
                assert_eq!(in_vise(), 1, "only the box's");
            }
            // Back and forth faster than a picture is painted or given back.
            for i in 0..60 {
                crate::sim_scene(i % 2 == 0);
                parked(true);
                for _ in 0..(i % 7) * 6 {
                    let on = step();
                    assert_ne!(on, if i % 2 == 0 { On::Box } else { On::Panel });
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
            crate::sim_scene(false);
            parked(true);
            until(On::Box);
            // One name free only: away for a moment, and the new one comes.
            ROOM.store(1, Ordering::Relaxed);
            stays(On::Box, 1_000);
            keybinds::set_action_keys(Action::CarOptions, KeyPair::single(0x7A));
            for _ in 0..200 {
                step();
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            assert_eq!((step(), words()[0].as_str()), (On::Box, "F11"));
        });
    }

    #[test]
    fn it_does_not_need_the_scene_panel() {
        sim::isolated("car_box::tests::it_does_not_need_the_scene_panel", || {
            start();
            crate::scene_panel::set_enabled(false);
            press();
            until(On::Box);
            crate::sim_scene(true);
            stays(On::Nothing, 1_000);
            assert_eq!(in_vise(), 0);
            crate::sim_scene(false);
            parked(true);
            until(On::Box);
        });
    }

    /// The options are hidden and shown as ever, and the box is tried again later.
    #[test]
    fn a_fault_only_takes_the_box_away() {
        sim::isolated("car_box::tests::a_fault_only_takes_the_box_away", || {
            start();
            let faults: [(&str, fn(bool)); 5] = [
                ("no VISE", |on| crate::vise_phone::set_picture_api((!on).then_some(put))),
                ("no ViceHook", |on| crate::sprite::sim_hook((!on).then_some(Hook { register, wait, init, push: arg, call, exists }))),
                ("refused", |on| STATUS.store(if on { 3 } else { OK }, Ordering::Relaxed)),
                ("full", |on| STATUS.store(if on { FULL } else { OK }, Ordering::Relaxed)),
                ("the sprite call", |on| REFUSE_DRAW.store(on, Ordering::Relaxed)),
            ];
            for (why, set) in faults {
                set(true);
                press();
                for _ in 0..150 {
                    assert_eq!(step(), On::Nothing, "{why}");
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                assert!(nothing() && crate::car_hide::hiding(), "{why}");
                press();
                pass(400, UP);
                assert!(!nothing(), "{why}");
                press();
                set(false);
                pass(REST_MS, UP);
                until(On::Box);
                press();
                stays(On::Nothing, 1_000);
                assert_eq!(in_vise(), 0, "{why}");
            }
        });
    }
}
