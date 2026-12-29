//! Fork: the round pictures of Strangers in Contacts and in their chats.
//!
//! - One is made from the photo when it is first needed, on a thread of its own, and kept while the game runs: not
//!   every time that it is shown. The large photo stays as it is.
//! - VISE keeps 64 pictures for every mod together, so there are few places: the people round the focused row have
//!   them. Without one there is the phone's own picture of nobody.

use std::ffi::{CStr, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::photos::Image;
use crate::sprite::{FULL, OK, UNAVAILABLE};
use crate::strangers::{CAPACITY, SLOT_TEX};
use crate::strangers_textures;

const NAMES: [&CStr; 8] = [
    c"visf.row.0", c"visf.row.1", c"visf.row.2", c"visf.row.3", c"visf.row.4", c"visf.row.5", c"visf.row.6", c"visf.row.7",
];
const LETTER: &CStr = c"visf.row.all";
const SIDE: usize = 256;

#[derive(Clone, Copy, Default)]
struct Place {
    slot: Option<usize>,
    key: u64,
    /// When it was taken from its last one, by the clock of the PC.
    freed: u64,
}

/// The game may still draw a picture this long after its row was told another one: VISE lets go of it when it is replaced.
const REUSE_AFTER_MS: u64 = 300;

#[derive(Clone, Default)]
enum Made {
    #[default]
    No,
    Image(Arc<Image>),
    Cannot,
}

#[derive(Default)]
struct Rows {
    places: [Place; NAMES.len()],
    made: Vec<Made>,
    letter: Made,
    letter_key: u64,
    /// The first ones go first. No more than there are places.
    want: Vec<usize>,
    making: bool,
    /// VISE has no room for another name.
    full: bool,
}

static ROWS: Mutex<Option<Rows>> = Mutex::new(None);
static WORK: AtomicBool = AtomicBool::new(false);

fn lock() -> MutexGuard<'static, Option<Rows>> {
    ROWS.lock().unwrap_or_else(|e| e.into_inner())
}

impl Rows {
    fn key(&self, slot: usize) -> Option<u64> {
        self.places.iter().find(|p| p.slot == Some(slot)).map(|p| p.key)
    }
    fn to_make(&self) -> Option<Option<usize>> {
        if matches!(self.letter, Made::No) && self.letter_key == 0 {
            return Some(None);
        }
        self.want.iter().find(|&&s| matches!(self.made[s], Made::No) && strangers_textures::has_photo(s)).map(|&s| Some(s))
    }
    /// Whether a place can have somebody at all.
    fn usable(&self, p: &Place) -> bool {
        !(self.full && p.key == 0)
    }
    /// Takes the places of those who are not wanted for the ones that are made and have none.
    fn make_room(&mut self, now: u64) {
        let need = self.want.iter().filter(|&&s| self.key(s).is_none() && matches!(self.made[s], Made::Image(_))).count();
        let empty = self.places.iter().filter(|p| p.slot.is_none() && self.usable(p)).count();
        let Self { places, want, .. } = self;
        for p in places.iter_mut().filter(|p| p.slot.is_some_and(|s| !want.contains(&s))).take(need.saturating_sub(empty)) {
            (p.slot, p.freed) = (None, now);
        }
    }
    /// Something for VISE, and where it goes.
    fn to_put(&self, now: u64) -> Option<(Option<usize>, usize, Arc<Image>)> {
        if let (Made::Image(i), 0) = (&self.letter, self.letter_key) {
            return Some((None, 0, i.clone()));
        }
        let (slot, image) = self.want.iter().filter(|&&s| self.key(s).is_none()).find_map(|&s| match &self.made[s] {
            Made::Image(i) => Some((s, i.clone())),
            _ => None,
        })?;
        let free = |p: &Place| p.slot.is_none() && self.usable(p) && (p.key == 0 || now >= p.freed + REUSE_AFTER_MS);
        Some((Some(slot), self.places.iter().position(free)?, image))
    }
}

/// The people to have a picture of now, the first ones first.
pub fn want(mut slots: Vec<usize>) {
    slots.truncate(NAMES.len());
    let mut l = lock();
    let r = l.get_or_insert_with(|| Rows { made: vec![Made::No; CAPACITY], ..Rows::default() });
    r.want = slots;
    let now = crate::now_ms();
    r.make_room(now);
    WORK.store(r.to_put(now).is_some(), Ordering::Release);
    let Some(what) = r.to_make().filter(|_| !r.making) else { return };
    r.making = true;
    drop(l);
    let make = move || {
        let image = match what {
            None => Some(letter()),
            Some(slot) => crate::round_faces::image("", SLOT_TEX[slot]),
        };
        done(what, image.map_or(Made::Cannot, |i| Made::Image(Arc::new(i))));
    };
    if std::thread::Builder::new().name("intimacy-rows".into()).spawn(make).is_err() {
        done(what, Made::Cannot);
    }
}

fn done(what: Option<usize>, made: Made) {
    if let Some(r) = lock().as_mut() {
        r.making = false;
        match what {
            None => r.letter = made,
            // Removed meanwhile.
            Some(slot) if !strangers_textures::has_photo(slot) => {}
            Some(slot) => r.made[slot] = made,
        }
    }
}

/// The picture of one of them, or 0. A place with a new person changes what its old one shows: ask every time.
pub fn key(slot: usize) -> u64 {
    lock().as_ref().and_then(|r| r.key(slot)).unwrap_or(0)
}
/// The one of the "Strangers" row, or 0.
pub fn letter_key() -> u64 {
    lock().as_ref().map_or(0, |r| r.letter_key)
}

/// She was removed.
pub fn forget(slot: usize) {
    if let Some(r) = lock().as_mut() {
        r.made[slot] = Made::No;
        r.want.retain(|&s| s != slot);
        r.places.iter_mut().filter(|p| p.slot == Some(slot)).for_each(|p| (p.slot, p.freed) = (None, crate::now_ms()));
    }
}

/// Hands VISE one that is made. Only while a script of the game runs, ours or another.
#[inline]
pub fn script_tick() {
    if WORK.load(Ordering::Acquire) {
        upload();
    }
}

#[cold]
fn upload() {
    let Some((ctx, put)) = crate::vise_phone::picture_api() else { return };
    let Ok(mut l) = ROWS.try_lock() else { return };
    let Some(r) = l.as_mut() else { return };
    let Some((slot, at, image)) = r.to_put(crate::now_ms()) else {
        WORK.store(false, Ordering::Release);
        return;
    };
    let name = if slot.is_some() { NAMES[at] } else { LETTER };
    let mut key = 0;
    // SAFETY: entry checked against the table's size; VISE copies the pixels during the call.
    let status = unsafe { put(ctx as *mut c_void, name.as_ptr(), image.width, image.height, image.rgba.as_ptr(), image.rgba.len(), &mut key) };
    match (status, slot) {
        (OK, Some(_)) if key != 0 => r.places[at] = Place { slot, key, freed: 0 },
        (OK, None) if key != 0 => r.letter_key = key,
        (UNAVAILABLE, _) => {}
        (FULL, Some(_)) if !r.full => r.full = true,
        _ => {
            tracing::warn!("intimacy/row_faces: VISE did not take a picture (status {status})");
            match slot {
                Some(s) => r.made[s] = Made::Cannot,
                None => r.letter = Made::Cannot,
            }
        }
    }
}

/// An S on a round background.
fn letter() -> Image {
    const BACK: [f32; 3] = [31.0, 155.0, 148.0];
    let mut rgba = Vec::with_capacity(SIDE * SIDE * 4);
    // The two halves of the letter: the middle of each arc, and what part of the circle it leaves out, in degrees.
    let (radius, thick) = (26.0f32, 9.5f32);
    let arc = |x: f32, y: f32, middle: f32, from: f32, to: f32| {
        let (dx, dy) = (x - 128.0, y - middle);
        let turn = (dy.atan2(dx).to_degrees() - from).rem_euclid(360.0);
        if turn <= to {
            return (dx.hypot(dy) - radius).abs();
        }
        let end = |a: f32| (dx - radius * a.to_radians().cos()).hypot(dy - radius * a.to_radians().sin());
        end(from).min(end(from + to))
    };
    for i in 0..SIDE * SIDE {
        let (x, y) = ((i % SIDE) as f32 + 0.5, (i / SIDE) as f32 + 0.5);
        // Down and to the right are positive: from the bottom of the upper circle, round by the left, to its right.
        let far = arc(x, y, 102.0, 90.0, 245.0).min(arc(x, y, 154.0, -90.0, 245.0));
        let ink = (thick - far + 0.5).clamp(0.0, 1.0);
        rgba.extend(BACK.map(|c| (c + (255.0 - c) * ink).round() as u8));
        rgba.push(((128.0 - (x - 128.0).hypot(y - 128.0) + 0.5).clamp(0.0, 1.0) * 255.0) as u8);
    }
    Image { width: SIDE as u32, height: SIDE as u32, rgba }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_letter_is_round_and_white() {
        let i = letter();
        assert!(crate::round_faces::alpha_is_a_circle(&i.rgba));
        let white = i.rgba.chunks_exact(4).filter(|p| p[0] == 255).count();
        assert!((3_000..9_000).contains(&white), "{white}");
        if let Ok(to) = std::env::var("VISF_LETTER") {
            std::fs::write(to, &i.rgba).unwrap();
        }
    }

    /// Few places: whoever loses hers has none, and nobody has another one's.
    #[test]
    fn places_go_to_the_ones_in_view() {
        let image = Made::Image(Arc::new(Image { width: 1, height: 1, rgba: vec![0; 4] }));
        let mut r = Rows { made: vec![image; CAPACITY], letter: Made::Cannot, ..Rows::default() };
        let (mut key, mut now) = (100, 1_000);
        for first in [0, 5, 20, 0] {
            r.want = (first..first + NAMES.len()).collect();
            r.make_room(now);
            // Whoever loses hers is told so first, and it is filled once the game is done with it.
            assert!(r.places.iter().filter(|p| p.key != 0 && p.slot.is_none()).all(|p| p.freed == now));
            if key != 100 {
                assert!(r.to_put(now + REUSE_AFTER_MS - 1).is_none());
            }
            now += REUSE_AFTER_MS;
            while let Some((slot, at, _)) = r.to_put(now) {
                assert!(r.places[at].slot.is_none());
                key += 1;
                r.places[at] = Place { slot, key, freed: 0 };
            }
            assert!(r.want.iter().all(|&s| r.key(s).is_some()));
            assert!((0..CAPACITY).filter(|s| r.key(*s).is_some()).count() == NAMES.len());
        }
        // No room for another name: only the places that there are.
        let mut r = Rows { made: r.made, letter: Made::Cannot, full: true, want: vec![1, 2], ..Rows::default() };
        assert!(r.to_put(now).is_none());
        r.places[3] = Place { slot: Some(9), key: 7, freed: 0 };
        r.make_room(now);
        assert_eq!(r.places[3].slot, None);
        now += REUSE_AFTER_MS;
        assert_eq!(r.to_put(now).map(|p| (p.0, p.1)), Some((Some(1), 3)));
    }
}
