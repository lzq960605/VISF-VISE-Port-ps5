//! Fork: the round faces of the phone's notices (`notices.rs`). They are 256x256 with nothing outside the circle, made on
//! a thread of their own from the picture the person has in the phone already, and handed to VISE as pictures of ours:
//!
//! - the men of `men_photos.rs`, the PNG files of Pester (both only with their switches on) and the photos of strangers;
//! - else the game's own picture, read from the player's copy of the game.
//!
//! VISE keeps 64 pictures for every mod together, so there are `NAMES` places and the one unused for longest goes. A
//! place keeps its key, and VISE lets go at once of what was in it: the one of the notice on the phone is not taken.
//! Without a face the key is 0, which is the phone's own round picture of nobody.

use std::collections::HashMap;
use std::ffi::{CStr, c_void};
use std::sync::{Mutex, MutexGuard};

use crate::blocks::Plane;
use crate::photos::Image;
use crate::sprite::{FULL, OK, UNAVAILABLE};
use crate::{men_photos, photos, strangers, strangers_textures};

const NAMES: [&CStr; 4] = [c"visf.face.0", c"visf.face.1", c"visf.face.2", c"visf.face.3"];
const SIDE: usize = 256;
/// Where the face is in pictures of 512 by 1024: middle and radius.
type Circle = [usize; 3];
const PESTER: Circle = [258, 235, 150];
/// By how `strangers_photo.rs` aims at the head.
const STRANGER: Circle = [256, 275, 185];
/// The head alone, in the round face of a stranger, and where that is in the whole photo.
const HEAD: Circle = [128, 120, 60];
pub const HEAD_IN_PHOTO: Circle = [256, 263, 87];
/// She hangs from the pole head down: her face is turned over.
const VANESSA: u64 = 0xF25D_F05B_BA81_00D7;
/// The game's cards, each with its own pose.
const CARDS: [(u64, Circle); 10] = [
    (0xB709_8AE7_3F56_FB6C, [276, 167, 100]), // Pricilla
    (0x03C6_6C11_6EC7_8520, [235, 225, 125]), // Jada
    (0x33D7_0497_4970_EB74, [320, 235, 110]), // Malena
    (0xFA7F_8EFC_38EA_66C0, [328, 240, 110]), // Serena
    (0x9CFF_D019_BA19_BEF0, [256, 195, 95]),  // Monalisa
    (0x4A07_524D_4663_AD30, [352, 420, 95]),  // Vicki
    (0xC071_7576_C9A7_6A75, [170, 372, 112]), // Lexi
    (0xE697_5375_22C8_CF9C, [248, 300, 95]),  // Zaria
    (VANESSA, [280, 590, 100]),
    (0x4463_C1C0_394E_F267, [232, 290, 105]), // Nicole
];

#[derive(Clone, Copy, Default)]
struct Place {
    who: u64,
    key: u64,
    used: u64,
    /// The phone shows it until then, by the clock of the PC.
    busy: u64,
}

struct Faces {
    places: [Place; NAMES.len()],
    /// Being made, or made and not in VISE yet.
    work: Option<HashMap<u64, Option<Image>>>,
    clock: u64,
    /// VISE has no room for another name.
    full: bool,
    /// Those of whom none could be made.
    none: Vec<u64>,
}

static FACES: Mutex<Faces> = Mutex::new(Faces { places: [Place { who: 0, key: 0, used: 0, busy: 0 }; NAMES.len()], work: None, clock: 0, full: false, none: Vec::new() });

fn faces() -> MutexGuard<'static, Faces> {
    FACES.lock().unwrap_or_else(|e| e.into_inner())
}

/// The slot of the photo, if `tex` is one of a stranger's and it is there. `Err`: a stranger without one, and whether it is
/// on its way. That of a contact who was removed is not there any more, whatever was made of it before.
fn stranger(tex: u64) -> Result<(), bool> {
    match strangers::slot_of_tex(tex) {
        Some(slot) if !strangers_textures::has_photo(slot) => Err(crate::strangers_photo::coming(slot)),
        _ => Ok(()),
    }
}

/// Starts on the face of `name`, who has `tex` in the phone.
pub fn ask(name: &str, tex: u64) {
    // A photo that is still being taken: `face` starts on it.
    if stranger(tex).is_err() {
        return;
    }
    let who = men_photos::round_of(name, tex);
    let mut f = faces();
    f.clock += 1;
    let now = f.clock;
    // It is there, and has to be until the message is told: another face takes the place unused for longest.
    if who != 0 && let Some(p) = f.places.iter_mut().find(|p| p.who == who) {
        p.used = now;
        return;
    }
    if who == 0 || f.work.as_ref().is_some_and(|w| w.contains_key(&who)) {
        return;
    }
    f.work.get_or_insert_default().insert(who, None);
    drop(f);
    let make = move || {
        let made = std::panic::catch_unwind(|| read(who)).unwrap_or_else(|_| Err("it failed".into()));
        let mut f = faces();
        let work = f.work.get_or_insert_default();
        match made {
            Ok(i) => _ = work.insert(who, Some(i)),
            Err(why) => {
                tracing::info!("intimacy/round_faces: no face from {who:016X}: {why}");
                work.remove(&who);
                f.none.push(who);
            }
        }
    };
    if std::thread::Builder::new().name("intimacy-face".into()).spawn(make).is_err() {
        let mut f = faces();
        f.work.get_or_insert_default().remove(&who);
        f.none.push(who);
    }
}

/// What to show for them, or `None` while it is being made. 0: there is no face.
pub fn face(name: &str, tex: u64) -> Option<u64> {
    let vise = crate::vise_phone::picture_api().is_some();
    if let Err(coming) = stranger(tex) {
        return (!(coming && vise)).then_some(0);
    }
    let who = men_photos::round_of(name, tex);
    let mut f = faces();
    f.clock += 1;
    let now = f.clock;
    if who != 0 && let Some(p) = f.places.iter_mut().find(|p| p.who == who) {
        p.used = now;
        return Some(p.key);
    }
    if who == 0 || !vise {
        return Some(0);
    }
    if f.work.as_ref().is_some_and(|w| w.contains_key(&who)) {
        return None;
    }
    // The photo ended after the message was written: now.
    if strangers::slot_of_tex(tex).is_some() && !f.none.contains(&who) {
        drop(f);
        ask(name, tex);
        return None;
    }
    Some(0)
}

/// A notice of the phone has their face, until `until`.
pub fn keep(name: &str, tex: u64, until: u64) {
    let who = men_photos::round_of(name, tex);
    if who != 0 && let Some(p) = faces().places.iter_mut().find(|p| p.who == who) {
        p.busy = until;
    }
}

/// Hands VISE one that is made. Only while a script of the game runs, ours or another.
pub fn upload(now: u64) {
    let Some((ctx, put)) = crate::vise_phone::picture_api() else { return };
    let (who, image, i) = {
        let Ok(mut f) = FACES.try_lock() else { return };
        let Some(who) = f.work.as_ref().and_then(|w| w.iter().find(|w| w.1.is_some()).map(|w| *w.0)) else { return };
        let ours = |i: &usize| !f.full || f.places[*i].who != 0;
        let i = (0..NAMES.len()).filter(ours).filter(|&i| now >= f.places[i].busy).min_by_key(|&i| f.places[i].used);
        if i.is_none() && (0..NAMES.len()).any(|i| ours(&i)) {
            // Once the phone is done with one.
            return;
        }
        let Some(image) = f.work.as_mut().and_then(|w| w.remove(&who)).flatten() else { return };
        let Some(i) = i else { return };
        // Still coming, for whoever asks meanwhile.
        f.work.get_or_insert_default().insert(who, None);
        (who, image, i)
    };
    let mut key = 0;
    // SAFETY: entry checked against the table's size; VISE copies the pixels during the call.
    let status = unsafe { put(ctx as *mut c_void, NAMES[i].as_ptr(), image.width, image.height, image.rgba.as_ptr(), image.rgba.len(), &mut key) };
    let f = &mut *faces();
    let work = f.work.get_or_insert_default();
    match status {
        OK if key != 0 => {
            work.remove(&who);
            f.clock += 1;
            f.places[i] = Place { who, key, used: f.clock, busy: 0 };
        }
        UNAVAILABLE => _ = work.insert(who, Some(image)),
        // One of our own places can still be filled again.
        FULL if !f.full && f.places.iter().any(|p| p.who != 0) => {
            f.full = true;
            work.insert(who, Some(image));
        }
        _ => {
            work.remove(&who);
            f.none.push(who);
            f.full |= status == FULL;
            tracing::warn!("intimacy/round_faces: VISE did not take a face (status {status})");
        }
    }
}

/// The face itself, for what we paint. It reads files: not for the game's threads.
pub fn image(name: &str, tex: u64) -> Option<Image> {
    // A stranger whose photo is not there, or who is not a contact any more.
    stranger(tex).ok()?;
    let who = men_photos::round_of(name, tex);
    if who == 0 {
        return None;
    }
    let made = std::panic::catch_unwind(|| read(who)).unwrap_or_else(|_| Err("it failed".into()));
    made.inspect_err(|why| tracing::info!("intimacy/round_faces: no face from {who:016X}: {why}")).ok()
}

// The pictures -----------------------------------------------------------------------------------

fn read(who: u64) -> Result<Image, String> {
    if men_photos::round(who).is_some() {
        return men_photos::Archive::open()?.picture(who);
    }
    if let Some(slot) = strangers::slot_of_tex(who) {
        let bytes = strangers_textures::photo(slot).ok_or("a stranger without a photo")?;
        return Ok(of_photo(bytes).0);
    }
    if photos::enabled()
        && crate::pester::PESTER_PROFILES.iter().any(|p| p.portrait_tex_id == who)
        && let Ok(i) = photos::portrait(who)
    {
        let px = i.rgba.chunks_exact(4).map(|p| std::array::from_fn(|c| f32::from(p[c]))).collect();
        return Ok(round(&Plane { w: i.width as usize, h: i.height as usize, px }, PESTER));
    }
    let p = men_photos::of_the_game(who)?;
    if p.w == p.h {
        // One of the phone's own round ones.
        return Ok(round(&p, [256; 3]));
    }
    let circle = CARDS.iter().find(|c| c.0 == who).ok_or("it is not known where the face is")?.1;
    let mut face = round(&p, circle);
    if who == VANESSA {
        face.rgba = face.rgba.chunks_exact(4).rev().flatten().copied().collect();
    }
    Ok(face)
}

/// The round face in the photo of a stranger, and whether it had to be made lighter. That is for those taken before it was
/// done with the photo itself (`strangers_photo.rs`): only here, their files stay as they are.
fn of_photo(bytes: &[u8]) -> (Image, bool) {
    let mut face = round(&men_photos::tall(bytes), STRANGER);
    let dark = crate::photo_light::lift(face.rgba.as_chunks_mut::<4>().0, SIDE, HEAD).is_some();
    (face, dark)
}
/// How light the face is when it is shown, and whether it was made lighter for that.
#[cfg(test)]
pub fn sim_shown(bytes: &[u8]) -> (u8, bool) {
    let (mut face, dark) = of_photo(bytes);
    (crate::photo_light::middle(face.rgba.as_chunks_mut::<4>().0, SIDE, HEAD), dark)
}

/// The circle of `p` alone. `circle` is for a picture 512 wide.
fn round(p: &Plane<4>, circle: Circle) -> Image {
    let [x, y, r] = circle.map(|v| v * p.w / 512);
    let mut face = p.cut(x - r, y - r, 2 * r, 2 * r);
    // By how solid they are, so that nothing shines through from what cannot be seen.
    face.px.iter_mut().for_each(|p| (0..3).for_each(|c| p[c] *= p[3] / 255.0));
    let face = face.sized(SIDE, SIDE);
    let half = SIDE as f32 / 2.0;
    let mut rgba = Vec::with_capacity(SIDE * SIDE * 4);
    for (i, p) in face.px.iter().enumerate() {
        let (dx, dy) = ((i % SIDE) as f32 + 0.5 - half, (i / SIDE) as f32 + 0.5 - half);
        let inside = (half - dx.hypot(dy) + 0.5).clamp(0.0, 1.0);
        let solid = p[3].clamp(0.0, 255.0) / 255.0;
        let byte = |v: f32| v.round().clamp(0.0, 255.0) as u8;
        rgba.extend([0, 1, 2].map(|c| byte(p[c] / solid.max(0.01))));
        rgba.push(byte(solid.min(inside) * 255.0));
    }
    Image { width: SIDE as u32, height: SIDE as u32, rgba }
}

/// One is being made.
#[cfg(test)]
pub fn sim_busy() -> bool {
    faces().work.as_ref().is_some_and(|w| !w.is_empty())
}

#[cfg(test)]
pub use tests::alpha_is_a_circle;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photos::held_names;

    /// Clear corners, solid in the middle, and half of the square at most a little more than a circle.
    pub fn alpha_is_a_circle(rgba: &[u8]) -> bool {
        let at = |x: usize, y: usize| rgba[(y * SIDE + x) * 4 + 3];
        let solid = rgba.chunks_exact(4).filter(|p| p[3] > 127).count() as f32 / (SIDE * SIDE) as f32;
        [(0, 0), (255, 0), (0, 255), (255, 255), (36, 36)].iter().all(|&(x, y)| at(x, y) == 0)
            && [(128, 128), (128, 2), (2, 128), (253, 128), (40, 40)].iter().all(|&(x, y)| at(x, y) == 255)
            && (solid - std::f32::consts::FRAC_PI_4).abs() < 0.01
    }

    /// Script ticks until the face of `name` is there or will not be.
    fn wait(name: &str, tex: u64) -> Option<u64> {
        for _ in 0..1_000 {
            upload(crate::now_ms());
            if let Some(k) = face(name, tex) {
                return Some(k);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        None
    }

    fn get(name: &str, tex: u64) -> u64 {
        ask(name, tex);
        wait(name, tex).expect("never made")
    }

    #[test]
    fn a_face_is_a_circle() {
        let p = Plane { w: 512, h: 1024, px: vec![[10.0, 200.0, 30.0, 255.0]; 512 * 1024] };
        for c in CARDS.iter().map(|c| c.1).chain([PESTER, STRANGER]) {
            let i = round(&p, c);
            assert!((i.width, i.height, i.rgba.len()) == (256, 256, 256 * 256 * 4) && alpha_is_a_circle(&i.rgba), "{c:?}");
            assert_eq!(i.rgba[(128 * 256 + 128) * 4..][..4], [10, 200, 30, 255]);
        }
        // What is clear in the game's own small ones stays clear, and its colour does not show.
        let px = (0..128 * 128).map(|i| if i % 128 < 64 { [255.0, 0.0, 0.0, 0.0] } else { [0.0, 0.0, 255.0, 255.0] }).collect();
        let i = round(&Plane { w: 128, h: 128, px }, [256; 3]);
        assert_eq!(i.rgba[(128 * 256 + 40) * 4 + 3], 0);
        assert!(i.rgba.chunks_exact(4).all(|p| p[3] < 100 || (p[2] > 230 && p[0] < 25)));
    }

    #[test]
    fn everyone_has_a_face_or_none() {
        photos::sim("round_faces::tests::everyone_has_a_face_or_none", || {
            photos::start();
            let women = &crate::pester::PESTER_PROFILES;
            let of = |i: usize| (women[i].display_name, women[i].portrait_tex_id);
            // More of them than places: each gets her own, and the last ones are still there.
            for i in (0..7).chain(3..7) {
                let (name, tex) = of(i);
                let key = get(name, tex);
                assert_eq!(photos::drawn(key).unwrap()[3], 0, "clear outside the circle");
                assert_eq!(face(name, tex), Some(key));
            }
            assert_eq!(held_names().iter().filter(|n| n.starts_with("visf.face.")).count(), NAMES.len());
            // Nobody, a stranger without a photo, and the game's file missing.
            assert_eq!(get("Nobody", 0), 0);
            assert_eq!(get("Stranger", crate::strangers::SLOT_TEX[3]), 0);
            assert_eq!(get("Lexi", 0xC071_7576_C9A7_6A75), 0);
            // Without the PNG files she would have the game's.
            photos::set_enabled(false);
            assert_eq!(get(of(20).0, of(20).1), 0);
            photos::set_enabled(true);
        });
    }

    /// A face that is there and asked for again is still there after others came, though nobody has seen it yet.
    #[test]
    fn asked_for_it_stays() {
        photos::sim("round_faces::tests::asked_for_it_stays", || {
            photos::start();
            let of = |i: usize| (crate::pester::PESTER_PROFILES[i].display_name, crate::pester::PESTER_PROFILES[i].portrait_tex_id);
            let keys: Vec<u64> = (0..NAMES.len()).map(|i| get(of(i).0, of(i).1)).collect();
            // The first is the one unused for longest.
            ask(of(0).0, of(0).1);
            for i in NAMES.len()..2 * NAMES.len() - 1 {
                assert_ne!(get(of(i).0, of(i).1), keys[0]);
            }
            assert!(faces().places.iter().any(|p| p.who == men_photos::round_of(of(0).0, of(0).1) && p.key == keys[0]));
            assert_eq!(face(of(0).0, of(0).1), Some(keys[0]));
        });
    }

    /// `VISF_TEST_RUNNER`: vodka.exe. `VISF_TEST_UI`: the game's ttdb_ui.ttpf. `VISF_TEST_OUT`: where the faces go.
    #[test]
    #[ignore = "requires a local game file and VODKA, read-only"]
    fn the_six_cards_packed_the_other_way() {
        men_photos::use_archive(std::env::var_os("VISF_TEST_UI").unwrap().into());
        let out = std::path::PathBuf::from(std::env::var_os("VISF_TEST_OUT").unwrap());
        for (who, _) in &CARDS[4..] {
            let i = read(*who).unwrap();
            assert!(alpha_is_a_circle(&i.rgba));
            std::fs::write(out.join(format!("{who:016X}.rgba")), &i.rgba).unwrap();
        }
    }

    /// `VISF_TEST_PHOTOS`: a folder with copies of photos of strangers. `VISF_TEST_OUT`: where the faces go.
    #[test]
    #[ignore = "requires photos of a player, read-only"]
    fn photos_of_a_player() {
        let out = std::path::PathBuf::from(std::env::var_os("VISF_TEST_OUT").unwrap());
        for f in std::fs::read_dir(std::env::var_os("VISF_TEST_PHOTOS").unwrap()).unwrap().map(|f| f.unwrap().path()) {
            let (face, dark) = of_photo(&std::fs::read(&f).unwrap());
            println!("{}: lighter={dark}, now {}", f.file_name().unwrap().display(), sim_shown(&std::fs::read(&f).unwrap()).0);
            std::fs::write(out.join(f.file_name().unwrap()).with_extension("rgba"), &face.rgba).unwrap();
        }
    }

    #[test]
    fn no_room_in_vise() {
        photos::sim("round_faces::tests::no_room_in_vise", || {
            photos::start();
            let of = |i: usize| {
                let p = &crate::pester::PESTER_PROFILES[i];
                get(p.display_name, p.portrait_tex_id)
            };
            photos::set_room(0);
            assert_eq!(of(0), 0);
            photos::set_room(1);
            // `full` lasts: a new name is not tried again, and the phone shows nobody.
            assert_eq!(of(1), 0);
            faces().full = false;
            let first = of(2);
            assert_ne!(first, 0);
            // Only that place is left, and it is used again.
            assert_eq!((of(3), of(4)), (first, first));
        });
    }

    #[test]
    fn men_have_theirs_from_the_game() {
        photos::sim("round_faces::tests::men_have_theirs_from_the_game", || {
            photos::start();
            men_photos::use_test_archive();
            let devon = crate::pester::PESTER_MALE_PROFILES.iter().find(|p| p.display_name == "Devon").unwrap().portrait_tex_id;
            men_photos::set_enabled(true);
            assert_eq!(photos::drawn(get("Devon", devon)).unwrap()[3], 0);
            // A small picture of the game, all clear in the test file. What is not in it has no face.
            men_photos::set_enabled(false);
            assert_ne!(get("Juicy J", 0x8354_75D2_46C0_D639), 0);
            assert_eq!(get("Mario", 0x8718_D2E7_FC0D_5072), 0);
            // 512x512 is not a kind that is used as it is.
            assert_eq!(get("X", 0xA932_89E7_26B1_0FDC), 0);
        });
    }
}
