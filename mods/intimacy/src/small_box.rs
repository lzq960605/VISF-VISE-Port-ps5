//! Fork: the small box of the mod at the bottom right, a key and what it does, drawn by the mod itself: the folded panel
//! of a scene with other words (`scene_panel::Small`). `car_box.rs` and `stop_box.rs` say when and with which words.
//!
//! - Its picture is its own, painted on a worker thread and handed to VISE, which keeps 64 for every mod together. It goes
//!   back as soon as the box is not needed. A new one, for another key, device or language, goes under the other name, and
//!   the one before stays until the game can draw it.
//! - Without VISE or ViceHook, or if something fails, it is not there, and it is tried again later.

use std::ffi::{CStr, c_void};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use crate::math::joaat32;
use crate::scene_panel::{Small, SmallPicture};
use crate::sprite::{FULL, Hook, N_FRAME, N_IN_DICT, NOT_FOUND, OK, Sprite, UNAVAILABLE};

/// No frame can still hold a picture this long after its last use.
pub(crate) const RELEASE_AFTER_MS: u64 = 300;
const RETRY_MS: u64 = 50;
/// VISE has no room: somebody may give one back.
const FULL_RETRY_MS: u64 = 500;
/// Other words have to be asked for this long before the box follows them: the two devices at once do not move it.
const FOLLOW_MS: u64 = 400;
/// After a fault it is tried again, but not at once.
pub(crate) const REST_MS: u64 = 10_000;

#[derive(Clone, Copy)]
struct Held {
    key: u64,
    label: &'static str,
    size: (u32, u32),
    sprite: Sprite,
    used: u64,
    next_release: u64,
    checked: bool,
}

pub(crate) struct Run {
    /// The words of the picture asked for last.
    pub(crate) words: Option<Small>,
    /// Since when they should be others, 0 when they should not.
    other_since: u64,
    pub(crate) painting: bool,
    pub(crate) painted: Option<(SmallPicture, &'static str)>,
    /// What VISE holds under each of the names.
    held: [Option<Held>; 2],
    /// Which one is the newest.
    place: usize,
    /// VISE has no room for the other name: the box goes away for a moment and the same one is used.
    alone: bool,
    last_frame: Option<u32>,
    /// When the game last took it.
    drawn_at: u64,
    told: bool,
    said: String,
}

impl Run {
    const fn new() -> Self {
        Self { words: None, other_since: 0, painting: false, painted: None, held: [None; 2], place: 0, alone: false, last_frame: None, drawn_at: 0, told: false, said: String::new() }
    }

    /// Where the next picture goes. `None` while the game may still draw what is there.
    fn next_place(&self, now: u64) -> Option<usize> {
        let to = if self.held[self.place].is_none() || self.alone { self.place } else { 1 - self.place };
        self.held[to].is_none_or(|h| now >= h.used + RELEASE_AFTER_MS).then_some(to)
    }
}

pub(crate) struct SmallBox {
    /// For the log and the thread.
    who: &'static str,
    names: [(&'static CStr, &'static str); 2],
    run: Mutex<Run>,
    /// A painted picture waits for VISE.
    pending: AtomicBool,
    holds: AtomicBool,
    rest_until: AtomicU64,
    busy: AtomicBool,
    /// Not handed over before this: from the natives of the game's scripts, and from ours.
    next: [AtomicU64; 2],
}

impl SmallBox {
    pub(crate) const fn new(who: &'static str, names: [(&'static CStr, &'static str); 2]) -> Self {
        Self {
            who,
            names,
            run: Mutex::new(Run::new()),
            pending: AtomicBool::new(false),
            holds: AtomicBool::new(false),
            rest_until: AtomicU64::new(0),
            busy: AtomicBool::new(false),
            next: [const { AtomicU64::new(0) }; 2],
        }
    }

    pub(crate) fn run(&self) -> MutexGuard<'_, Run> {
        self.run.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn count(&self, r: &Run) {
        self.holds.store(r.held.iter().any(Option::is_some), Ordering::Release);
    }

    /// VISE has a picture of the box that it is going to get back.
    pub(crate) fn holds(&self) -> bool {
        self.holds.load(Ordering::Acquire) && crate::vise_phone::picture_release_api().is_some()
    }
    /// Something failed a moment ago.
    pub(crate) fn rests(&self, now: u64) -> bool {
        now < self.rest_until.load(Ordering::Relaxed)
    }
    /// The game has the picture with these words, in whatever language, and can draw it in this frame.
    pub(crate) fn ready(&self, now: u64, label: &str) -> bool {
        let r = self.run();
        !self.rests(now) && !r.alone && r.held.iter().flatten().any(|h| h.checked && h.label == label)
    }
    #[cfg(test)]
    pub(crate) fn sim_rested(&self) {
        self.rest_until.store(0, Ordering::Relaxed);
    }
    pub(crate) fn drawn_at(&self) -> u64 {
        self.run().drawn_at
    }

    pub(crate) fn fail(&self, now: u64, why: &str) {
        self.rest_until.store(now + REST_MS, Ordering::Relaxed);
        let mut r = self.run();
        r.words = None;
        if r.said != why {
            r.said = why.to_owned();
            tracing::warn!("intimacy/{}: NOT DRAWN: {why}", self.who);
        }
    }

    /// Once per frame from the mod's own tick, while it is wanted: gets the script and the picture going.
    pub(crate) fn prepare(&'static self, now: u64, words: impl FnOnce() -> Option<Small>) {
        if let Err(why) = self.try_prepare(now, words) {
            self.fail(now, &why);
        }
    }

    fn try_prepare(&'static self, now: u64, words: impl FnOnce() -> Option<Small>) -> Result<(), String> {
        if crate::vise_phone::picture_api().is_none() {
            return Err("there is no VISE that takes pictures".into());
        }
        crate::sprite::start()?;
        let Some(words) = words() else { return Ok(()) };
        let mut r = self.run();
        if r.words.as_ref() == Some(&words) {
            r.other_since = 0;
            return Ok(());
        }
        if r.painting || r.painted.is_some() {
            return Ok(());
        }
        if r.words.is_some() {
            if r.other_since == 0 {
                r.other_since = now.max(1);
            }
            if now.saturating_sub(r.other_since) < FOLLOW_MS {
                return Ok(());
            }
        }
        r.other_since = 0;
        r.words = Some(words.clone());
        r.painting = true;
        drop(r);
        let work = move || {
            let done = words.paint();
            let mut r = self.run();
            r.painting = false;
            match done {
                Ok(p) => {
                    r.painted = Some((p, words.label()));
                    self.pending.store(true, Ordering::Release);
                }
                Err(why) => {
                    drop(r);
                    self.fail(crate::now_ms(), &why);
                }
            }
        };
        std::thread::Builder::new().name(format!("intimacy-{}", self.who)).spawn(work).map(drop).map_err(|e| {
            self.run().painting = false;
            format!("no painting thread ({e})")
        })
    }

    /// From natives that game scripts run. Free when idle.
    #[inline]
    pub(crate) fn script_tick(&self, wanted: impl FnOnce(u64) -> bool) {
        if self.pending.load(Ordering::Acquire) {
            let now = crate::now_ms();
            if wanted(now) {
                self.upload(now, &self.next[0]);
            }
        }
    }

    /// Hands the painted picture to VISE. Each caller has its own `next`, as in `scene_panel.rs`.
    fn upload(&self, now: u64, next: &AtomicU64) {
        if now < next.load(Ordering::Relaxed) || self.busy.swap(true, Ordering::AcqRel) {
            return;
        }
        if let Some((ctx, put)) = crate::vise_phone::picture_api()
            && let Some((place, (p, label))) = self.run.try_lock().ok().and_then(|mut r| Some((r.next_place(now)?, r.painted.take()?)))
        {
            self.pending.store(false, Ordering::Release);
            let mut key = 0;
            // SAFETY: entry checked against the table's size; VISE copies the pixels during the call.
            let status = unsafe { put(ctx as *mut c_void, self.names[place].0.as_ptr(), p.size.0, p.size.1, p.rgba.as_ptr(), p.rgba.len(), &mut key) };
            let mut r = self.run();
            match status {
                OK if key != 0 => {
                    r.held[place] = Some(Held { key, label, size: p.size, sprite: p.sprite, used: now, next_release: 0, checked: false });
                    r.place = place;
                    r.alone = false;
                    self.count(&r);
                }
                FULL | UNAVAILABLE => {
                    next.store(now + if status == FULL { FULL_RETRY_MS } else { RETRY_MS }, Ordering::Relaxed);
                    if status == FULL && r.held[r.place].is_some() && !r.alone {
                        r.alone = true;
                        next.store(now, Ordering::Relaxed);
                    }
                    r.painted.get_or_insert((p, label));
                    self.pending.store(true, Ordering::Release);
                }
                _ => {
                    drop(r);
                    self.fail(now, &format!("VISE refused the picture (status {status})"));
                }
            }
        }
        self.busy.store(false, Ordering::Release);
    }

    /// One turn of the script. Returns how long to wait, in ms; 0 is the next frame. `place` says where the picture goes,
    /// given its size and its usual sprite. `None`: it only gets ready.
    pub(crate) fn script_step(&self, now: u64, want: bool, place: impl Fn(&Hook, (u32, u32), Sprite) -> Option<Sprite>) -> u32 {
        self.give_back(now, want);
        if !want {
            return if self.holds.load(Ordering::Acquire) { 50 } else { 100 };
        }
        if self.pending.load(Ordering::Acquire) {
            self.upload(now, &self.next[1]);
        }
        let Some(hook) = crate::sprite::hook() else { return 100 };
        let (held, newest, last) = {
            let r = self.run();
            if r.alone {
                // Not drawn until the new one has its place.
                return 0;
            }
            (r.held, r.place, r.last_frame)
        };
        if held[newest].is_none() {
            return 0;
        }
        let Some(frame) = hook.native(N_FRAME, &[]).map(|v| v as u32) else {
            self.fail(now, "the game's frame number cannot be read");
            return 0;
        };
        if Some(frame) == last {
            return 0;
        }
        // The newest one the game has.
        for i in [newest, 1 - newest] {
            let Some(h) = held[i] else { continue };
            let name = self.names[i].1;
            if !h.checked && hook.native(N_IN_DICT, &[h.key, u64::from(joaat32(name))]).is_none_or(|v| v & 0xFF == 0) {
                continue;
            }
            let at = place(&hook, h.size, h.sprite);
            // Written down first: it is not given back while this frame may have it.
            if let Some(h) = &mut self.run().held[i] {
                h.checked = true;
                if at.is_some() {
                    h.used = now;
                }
            }
            let Some(at) = at else { break };
            if !hook.draw(h.key, name, &at, 1.0) {
                self.fail(now, "the game's sprite call was refused");
                return 0;
            }
            let mut r = self.run();
            r.last_frame = Some(frame);
            r.drawn_at = now;
            if !std::mem::replace(&mut r.told, true) {
                tracing::info!("intimacy/{}: DRAWING: the game has the picture and got the first frame", self.who);
            }
            break;
        }
        0
    }

    /// VISE gets back what is not used any more: the picture before the newest one, and without the box both.
    fn give_back(&self, now: u64, want: bool) {
        for i in 0..2 {
            let key = {
                let mut r = self.run();
                if !want && !r.painting {
                    (r.painted, r.words, r.other_since, r.alone, r.told) = (None, None, 0, false, false);
                    self.pending.store(false, Ordering::Release);
                }
                let newest = r.place == i;
                let Some(h) = r.held[i].as_mut().filter(|h| !(want && newest) && now >= h.used + RELEASE_AFTER_MS && now >= h.next_release) else { continue };
                h.next_release = now + 1_000;
                h.key
            };
            // An older VISE keeps it: the next picture goes in the same place.
            let Some((ctx, release)) = crate::vise_phone::picture_release_api() else { continue };
            let status = unsafe { release(ctx as *mut c_void, key) };
            if status == OK || status == NOT_FOUND {
                let mut r = self.run();
                r.held[i] = None;
                self.count(&r);
            }
        }
    }
}
