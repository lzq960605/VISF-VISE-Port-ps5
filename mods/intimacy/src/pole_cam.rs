//! Fork: the camera of the pole dance (`escort.rs`) no longer tells the game that every one of its frames is a cut.
//!
//! - `SET_CAM_COORD`, as it is called here, and `POINT_CAM_AT_COORD` mark the camera's frame as a cut (bits 4 and 8 of
//!   `cam + 0xC4`). With a cut in each frame, what the game builds up over several of them starts again and again, and
//!   the picture is full of grain. The game takes the two bits off every camera once per frame, after it has used them.
//! - So they come off right after the camera is put in its place, but for a real cut: the first time, and when what it
//!   looks at jumps. Those that were there before stay: that cut has not been drawn yet.
//! - Only those two bits are written, and only on the camera of the script itself and with the game's own code as
//!   expected. It is looked for again after it is put in its place: it has to be the same one. If not, nothing is written, and the camera is as it always was. Where it is and how it moves never changes.

use std::sync::{Mutex, MutexGuard};

use crate::math::Vec3;
use crate::rva::*;

const CUTS: u8 = 4 | 8;
const AT_CUTS: usize = 0xC4;
/// The camera with this handle, or null: what the `SET_CAM_...` ask first.
const RVA_CAM_OF_HANDLE: usize = 0x01B3_A9E0;
/// `camScriptedCamera`. Its variant that flies does look at the cut for its height, and is another table.
const RVA_VT_SCRIPTED_CAMERA: usize = 0x063D_9D00;
/// The code this rests on: the look for the camera, and who sets the bits.
const CODE: [(usize, &[u8]); 3] = [
    (RVA_CAM_OF_HANDLE, &[0x85, 0xC9, 0x78, 0x2F, 0x48, 0x8B, 0x15]),
    (0x05DA_D538, &[0x80, 0x8E, 0xC4, 0x00, 0x00, 0x00, 0x04]),
    (0x0322_7560, &[0x80, 0x8E, 0xC4, 0x00, 0x00, 0x00, 0x08]),
];
/// Lines in the log, all together.
const LINES: u32 = 40;

static RUN: Mutex<Run> = Mutex::new(Run { cuts: 0, frames: 0, said: None, lines: 0 });

struct Run {
    /// Since the camera is there: cuts let through, and frames without one.
    cuts: u32,
    frames: u32,
    /// What the log said last of this camera: `Some("")` is that it works.
    said: Option<&'static str>,
    lines: u32,
}

fn run() -> MutexGuard<'static, Run> {
    RUN.lock().unwrap_or_else(|e| e.into_inner())
}

impl Run {
    fn may_say(&mut self) -> bool {
        self.lines += 1;
        self.lines <= LINES
    }
}

/// Where the bits of this camera are, or why nothing may be written.
unsafe fn cuts_of(cam_id: i32) -> Result<usize, &'static str> {
    let b = base();
    if b == 0 || cam_id < 0 {
        return Err("there is no camera");
    }
    if !CODE.iter().all(|(at, code)| check_bytes(b + at, code)) {
        return Err("the game's code is another one");
    }
    let find: extern "win64" fn(i32) -> usize = unsafe { std::mem::transmute(b + RVA_CAM_OF_HANDLE) };
    let cam = find(cam_id);
    if !is_valid_ptr(cam) || cam % 8 != 0 {
        return Err("the game does not give the camera");
    }
    if unsafe { rd::<usize>(cam) } != Some(b + RVA_VT_SCRIPTED_CAMERA) {
        return Err("it is not a camera of the script");
    }
    Ok(cam + AT_CUTS)
}

/// What to write so that only the cuts from before stay. `None`: nothing, also when it is not known what was there.
fn without_cuts(before: Option<u8>, now: u8) -> Option<u8> {
    let without = now & !(CUTS & !before?);
    (without != now).then_some(without)
}

/// Puts the camera in its place, as `script_cam_configure_locked`. `cut`: it does not come from where it was.
pub unsafe fn place_locked(cam_id: i32, pos: Vec3, look_at: Vec3, fov: f32, near_clip: f32, cut: bool) {
    let found = unsafe { cuts_of(cam_id) };
    let before = found.ok().and_then(|at| unsafe { rd::<u8>(at) });
    unsafe { script_cam_configure_locked(cam_id, pos, look_at, fov, near_clip) };
    let mut r = run();
    if cut {
        r.cuts += 1;
    } else {
        r.frames += 1;
        // The game was called in between: only if it still gives the same camera.
        if let Ok(at) = found
            && unsafe { cuts_of(cam_id) } == Ok(at)
            && let Some(now) = unsafe { rd::<u8>(at) }
            && let Some(without) = without_cuts(before, now)
        {
            unsafe { wr(at, without) };
        }
    }
    let say = found.err().unwrap_or("");
    if r.said != Some(say) {
        r.said = Some(say);
        if r.may_say() {
            match found {
                Ok(_) => tracing::info!("intimacy/pole_cam: ON: only real cuts of the camera are told to the game"),
                Err(why) => tracing::warn!("intimacy/pole_cam: OFF, the camera is as before: {why}"),
            }
        }
    }
}

/// The camera is gone.
pub fn gone() {
    let mut r = run();
    let (cuts, frames, on) = (r.cuts, r.frames, r.said == Some(""));
    (r.cuts, r.frames, r.said) = (0, 0, None);
    if cuts + frames > 0 && r.may_say() {
        tracing::info!("intimacy/pole_cam: end: {cuts} cuts let through, {frames} moves without one{}", if on { "" } else { " asked for, but it was OFF" });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicI32, AtomicU32, AtomicUsize, Ordering::Relaxed};

    use super::*;
    use crate::{escort, sim};

    static CAM: AtomicUsize = AtomicUsize::new(0);
    static GIVES: AtomicUsize = AtomicUsize::new(0);
    static PLACED: AtomicU32 = AtomicU32::new(0);
    static RENDERS: Mutex<Vec<(u8, u8, i32)>> = Mutex::new(Vec::new());
    static LAST: Mutex<[Vec3; 2]> = Mutex::new([Vec3::new(0.0, 0.0, 0.0); 2]);
    static ID: AtomicI32 = AtomicI32::new(7);
    /// What the game gives for the camera from the last of the four calls on, or 0: the same.
    static THEN_GIVES: AtomicUsize = AtomicUsize::new(0);
    /// Of the game itself: they have to stay.
    const OTHERS: u16 = 0x0843;

    fn word() -> u16 {
        unsafe { rd(CAM.load(Relaxed) + AT_CUTS) }.unwrap()
    }
    fn set_word(v: u16) {
        unsafe { sim::put(CAM.load(Relaxed) + AT_CUTS, v) };
    }
    fn mark(bit: u16) {
        set_word(word() | bit);
    }
    unsafe fn vec(p: *const f32) -> Vec3 {
        unsafe { Vec3::new(*p, *p.add(1), *p.add(2)) }
    }
    extern "win64" fn find(_id: i32) -> usize {
        GIVES.load(Relaxed)
    }
    extern "win64" fn coord(_id: i32, p: *const f32, cut: u8) {
        PLACED.fetch_add(1, Relaxed);
        LAST.lock().unwrap()[0] = unsafe { vec(p) };
        if cut != 0 {
            mark(4);
        }
    }
    extern "win64" fn point(_id: i32, p: *const f32) {
        LAST.lock().unwrap()[1] = unsafe { vec(p) };
        mark(8);
    }
    extern "win64" fn number(_id: i32, _v: f32) {}
    extern "win64" fn last_number(_id: i32, _v: f32) {
        match THEN_GIVES.load(Relaxed) {
            0 => {}
            other => GIVES.store(other, Relaxed),
        }
    }
    extern "win64" fn exists(_id: i32) -> u8 {
        1
    }
    extern "win64" fn active(_id: i32, _on: u8) {}
    extern "win64" fn director() -> usize {
        CAM.load(Relaxed)
    }
    extern "win64" fn create(_dir: usize, _meta: u32) -> i32 {
        ID.load(Relaxed)
    }
    extern "win64" fn end(_dir: usize, _id: i32) {}
    extern "win64" fn render(on: u8, ease: u8, ms: i32, _a: u8, _b: u8, _c: i32) {
        RENDERS.lock().unwrap().push((on, ease, ms));
    }

    /// The game's code and one camera. The look for it is the real beginning, and then a jump to `find`.
    fn plant() {
        let cam = sim::mem(0x1000);
        CAM.store(cam, Relaxed);
        GIVES.store(cam, Relaxed);
        unsafe { sim::put(cam, base() + RVA_VT_SCRIPTED_CAMERA) };
        set_word(OTHERS);
        for (at, f) in [
            (RVA_SET_CAM_COORD, coord as *const () as usize),
            (RVA_POINT_CAM_AT_COORD, point as *const () as usize),
            (RVA_SET_CAM_FOV, number as *const () as usize),
            (RVA_SET_CAM_NEAR_CLIP, last_number as *const () as usize),
            (RVA_DOES_CAM_EXIST, exists as *const () as usize),
            (RVA_SET_CAM_ACTIVE, active as *const () as usize),
            (RVA_GET_SCRIPT_DIRECTOR, director as *const () as usize),
            (RVA_CAM_CREATE, create as *const () as usize),
            (RVA_CAM_DEACTIVATE, end as *const () as usize),
            (RVA_RENDER_SCRIPT_CAMS, render as *const () as usize),
        ] {
            sim::plant(at, f);
        }
        for (at, code) in CODE {
            for (i, c) in code.iter().enumerate() {
                unsafe { sim::put(base() + at + i, *c) };
            }
        }
        // `test ecx, ecx; js +0x2F; mov rdx, [rip + 0]`, and the rest of the look for it.
        unsafe { sim::put(base() + RVA_CAM_OF_HANDLE + 7, 0u32) };
        sim::plant(RVA_CAM_OF_HANDLE + 11, find as *const () as usize);
    }
    /// The game used the bits of the frame, as at `0x55BAF3F`.
    fn drawn() {
        set_word(word() & 0xFFB3);
    }
    fn place(cut: bool) -> u16 {
        let at = Vec3::new(1.0, 2.0, 3.0);
        unsafe { place_locked(7, at, Vec3::new(0.0, 0.0, 1.0), 45.0, 0.08, cut) };
        assert_eq!(*LAST.lock().unwrap(), [at, Vec3::new(0.0, 0.0, 1.0)], "it is in its place all the same");
        word()
    }
    const CUT: u16 = OTHERS | 12;
    fn counted() -> (u32, u32) {
        let r = run();
        (r.cuts, r.frames)
    }

    #[test]
    fn only_a_real_cut_is_one_and_the_other_bits_stay() {
        sim::isolated("pole_cam::tests::only_a_real_cut_is_one_and_the_other_bits_stay", || {
            plant();
            assert_eq!(place(true), CUT);
            // Twice before the game draws: the cut is still to come.
            assert_eq!(place(false), CUT);
            // The game's own cleaning takes bit 0x40 too.
            let others = OTHERS & 0xFFB3;
            for _ in 0..3 {
                drawn();
                assert_eq!(place(false), others);
            }
            // Of the game itself, one of the two.
            drawn();
            mark(4);
            assert_eq!(place(false), others | 4);
            drawn();
            assert_eq!(place(true), others | 12);
            let r = run();
            assert_eq!((r.cuts, r.frames, r.said, r.lines), (2, 5, Some(""), 1));
            drop(r);
            gone();
            gone();
            assert_eq!((counted(), run().lines), ((0, 0), 2));
        });
    }

    #[test]
    fn without_the_right_camera_nothing_is_written() {
        sim::isolated("pole_cam::tests::without_the_right_camera_nothing_is_written", || {
            plant();
            let cam = CAM.load(Relaxed);
            for (gives, why) in [(0, "the game does not give the camera"), (0x10, "the game does not give the camera"), (cam + 4, "the game does not give the camera"), (sim::mem(0x1000), "it is not a camera of the script")] {
                GIVES.store(gives, Relaxed);
                set_word(OTHERS);
                assert_eq!(place(false), CUT, "{why}: as before");
                assert_eq!(run().said, Some(why));
            }
            GIVES.store(cam, Relaxed);
            // The one that flies.
            unsafe { sim::put(cam, base() + 0x063D_9E10) };
            set_word(OTHERS);
            assert_eq!(place(false), CUT);
            unsafe { sim::put(cam, base() + RVA_VT_SCRIPTED_CAMERA) };
            for (at, code) in CODE {
                unsafe { sim::put(base() + at + 3, !code[3]) };
                assert_eq!(unsafe { cuts_of(7) }, Err("the game's code is another one"));
                unsafe { sim::put(base() + at + 3, code[3]) };
            }
            assert_eq!(unsafe { cuts_of(-1) }, Err("there is no camera"));
            assert_eq!(unsafe { cuts_of(7) }, Ok(cam + AT_CUTS));
            // However often it goes on and off, the log has an end.
            let before = PLACED.load(Relaxed);
            for i in 0..100 {
                GIVES.store(if i % 2 == 0 { 0 } else { cam }, Relaxed);
                place(false);
            }
            assert_eq!(PLACED.load(Relaxed), before + 100);
            assert!(run().lines > LINES);
        });
    }

    /// The game takes the camera away, or puts another one in its place, while it is being put in its place.
    #[test]
    fn a_camera_that_changes_in_between_is_not_written() {
        sim::isolated("pole_cam::tests::a_camera_that_changes_in_between_is_not_written", || {
            plant();
            let cam = CAM.load(Relaxed);
            let other = sim::mem(0x1000);
            unsafe { sim::put(other, base() + RVA_VT_SCRIPTED_CAMERA) };
            unsafe { sim::put(other + AT_CUTS, CUT) };
            // Another camera, none, and one that is not of the script.
            for then in [other, 0x10, sim::mem(0x1000)] {
                GIVES.store(cam, Relaxed);
                THEN_GIVES.store(then, Relaxed);
                set_word(OTHERS);
                assert_eq!(place(false), CUT, "the old one is left alone");
                assert_eq!(unsafe { rd::<u16>(other + AT_CUTS) }, Some(CUT), "and so is the new one");
            }
            THEN_GIVES.store(0, Relaxed);
            GIVES.store(cam, Relaxed);
            set_word(OTHERS);
            assert_eq!(place(false), OTHERS, "with the same one, as ever");
        });
    }

    #[test]
    fn what_could_not_be_read_is_not_zero() {
        assert_eq!(without_cuts(None, 0x4F), None);
        assert_eq!(without_cuts(Some(0), 0x4F), Some(0x43));
        assert_eq!(without_cuts(Some(4), 0x4F), Some(0x47));
        assert_eq!(without_cuts(Some(12), 0x4F), None);
        assert_eq!(without_cuts(Some(0), 0x43), None);
    }

    /// The dance itself, by the script thread: first a cut, then none, one when she is suddenly far, and the way in and
    /// out is as it was.
    #[test]
    fn a_whole_dance() {
        sim::isolated("pole_cam::tests::a_whole_dance", || {
            plant();
            sim::play_as(LUCIA_MODEL_KEY);
            escort::set_enabled(true);
            escort::sim_pole_dance(Vec3::new(0.0, 0.0, 0.0));
            let others = OTHERS & 0xFFB3;
            let turn = || {
                drawn();
                unsafe { escort::pump_script_thread_locked(crate::now_ms()) };
                word()
            };
            assert_eq!(turn(), others | 12, "the first");
            assert_eq!(*RENDERS.lock().unwrap(), [(1, 1, 250)]);
            for _ in 0..5 {
                assert_eq!(turn(), others);
            }
            // 3 m is followed smoothly, and it is no cut.
            escort::sim_pole_dance(Vec3::new(3.0, 0.0, 0.0));
            assert_eq!(turn(), others);
            escort::sim_pole_dance(Vec3::new(40.0, 0.0, 0.0));
            assert_eq!(turn(), others | 12, "a jump");
            assert_eq!(turn(), others);
            assert_eq!(counted(), (2, 7));
            escort::request_abort("test");
            turn();
            assert_eq!(*RENDERS.lock().unwrap(), [(1, 1, 250), (0, 1, 250)]);
            assert_eq!(counted(), (0, 0));
        });
    }
}
