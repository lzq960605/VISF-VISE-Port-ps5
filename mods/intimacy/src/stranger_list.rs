//! Fork: the people of Strangers in the game's own Contacts, with Jason (`phone.rs` puts the rows there).
//!
//! - Below Mandy: a "Strangers" row, the last `RECENT` people he met and whoever has written to him.
//! - The "Strangers" row fills that same list with everybody, the last one first. The back button undoes it.
//! - Y, the key VODKA draws for it (`remove_prompt.rs`) or Delete, twice, removes the person who is focused.
//! - While somebody goes up and down the list, the game only says in which place he is, not on whom. So it is remembered
//!   from which place on ours are. "All contacts" and the box of buttons count their places too, and other apps as well:
//!   then nobody is focused.
//! - The game fills its list again when it is told that it changed. If it does not, the page cannot be shown: from
//!   then on everybody is in the first list, without the "Strangers" row, the next time that Contacts opens.
//! - Nothing of this is written in the saved game.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

use crate::strangers::{self, CAPACITY};

/// The "Strangers" row. The rows of the people go by their photo slot, below this.
pub const ALL: usize = CAPACITY;
pub const ROWS: usize = CAPACITY + 1;
pub const OBJ_ID: u32 = 0x5354_5200; // "STR", and the row
const RECENT: usize = 3;
const NONE: usize = usize::MAX;
/// How long the game has to fill the list again.
const FILL_MS: u64 = 1_000;
const CONFIRM_MS: u64 = 4_000;
const REPEAT_MS: u64 = 250;

const FOCUSED: u32 = 0x9847_50E7;
const UNFOCUSED: u32 = 0xDA4D_50F6;

/// Everybody is on the screen, or about to be.
static PAGE: AtomicBool = AtomicBool::new(false);
/// The page did not come up when it was asked for.
static NO_PAGE: AtomicBool = AtomicBool::new(false);
/// The list has to be filled again.
static STALE: AtomicBool = AtomicBool::new(false);
/// When the game was told so, or 0.
static ASKED: AtomicU64 = AtomicU64::new(0);
/// The row that is focused, when the game said which one.
static FOCUS: AtomicUsize = AtomicUsize::new(NONE);
/// Its place, when the game said only that.
static PLACE: AtomicUsize = AtomicUsize::new(NONE);
/// The place of the first of `SHOWN`, and how many rows the list has with ours.
static FIRST: AtomicUsize = AtomicUsize::new(NONE);
static HOLDS: AtomicUsize = AtomicUsize::new(NONE);
/// The list with ours is on the screen, maybe under something else of Contacts.
static OPEN: AtomicBool = AtomicBool::new(false);
/// "All contacts" is over it.
static OTHER: AtomicBool = AtomicBool::new(false);
/// The box of one of the game's people: 1 after the press, 2 once its buttons were seen.
static BOX: AtomicU8 = AtomicU8::new(0);
/// The "All contacts" row, and a letter in that list.
const ALL_CONTACTS: u32 = 0x7454_CBFF;
const LETTER: u32 = 0x0289_47F0;
/// What is focused is a row of the game's own.
static THEIRS: AtomicBool = AtomicBool::new(false);
/// The row to be on once the list is filled.
static NEXT: AtomicUsize = AtomicUsize::new(NONE);
static SHOWN: Mutex<Vec<usize>> = Mutex::new(Vec::new());
/// Whom the first press was for, and when.
static ARMED: Mutex<Option<(usize, u64)>> = Mutex::new(None);

fn lock<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn row_of(id: u32) -> Option<usize> {
    let row = id.wrapping_sub(OBJ_ID) as usize;
    (row < ROWS).then_some(row)
}

pub fn unread(row: usize) -> bool {
    if row == ALL { strangers::slots().into_iter().any(strangers::unread) } else { strangers::unread(row) }
}

/// The rows below Mandy.
pub fn suggested() -> Vec<usize> {
    let people = strangers::slots();
    if people.is_empty() {
        return people;
    }
    if NO_PAGE.load(Ordering::Acquire) {
        return people;
    }
    let of_them = people.into_iter().enumerate().filter(|&(i, p)| i < RECENT || strangers::unread(p)).map(|p| p.1);
    std::iter::once(ALL).chain(of_them).collect()
}

pub fn page() -> bool {
    PAGE.load(Ordering::Acquire)
}
/// Between the press and the new list: what is pressed now was not meant for it.
pub fn turning() -> bool {
    STALE.load(Ordering::Acquire) || ASKED.load(Ordering::Acquire) != 0
}

fn nowhere() {
    FOCUS.store(NONE, Ordering::Release);
    PLACE.store(NONE, Ordering::Release);
}
fn turn(page: bool, next: usize) {
    PAGE.store(page, Ordering::Release);
    NEXT.store(next, Ordering::Release);
    nowhere();
    THEIRS.store(false, Ordering::Release);
    *lock(&ARMED) = None;
    STALE.store(true, Ordering::Release);
}
pub fn open_page() {
    turn(true, strangers::slots().first().copied().unwrap_or(NONE));
}
/// Back to the first list, on the "Strangers" row.
pub fn close_page() {
    turn(false, ALL);
}
/// The people are others now.
pub fn changed() {
    STALE.store(true, Ordering::Release);
}
/// A chat or another app is over Contacts. It comes back to the list it was on.
pub fn covered() {
    OPEN.store(false, Ordering::Release);
    OTHER.store(false, Ordering::Release);
    BOX.store(0, Ordering::Release);
    nowhere();
}
pub fn open() -> bool {
    OPEN.load(Ordering::Acquire)
}
/// Contacts is not on the screen any more: the next time it starts with the first list.
pub fn left() {
    covered();
    ASKED.store(0, Ordering::Release);
    if page() {
        turn(false, NONE);
    }
}

/// The game fills the list with these, from place `first` on. Returns the row to be on.
pub fn filled(rows: Vec<usize>, first: usize) -> Option<usize> {
    *lock(&SHOWN) = rows;
    FIRST.store(first, Ordering::Release);
    nowhere();
    // Contacts comes up, and not because we asked for its list.
    if ASKED.load(Ordering::Acquire) == 0 && !OPEN.swap(true, Ordering::AcqRel) {
        OTHER.store(false, Ordering::Release);
        BOX.store(0, Ordering::Release);
    }
    STALE.store(false, Ordering::Release);
    ASKED.store(0, Ordering::Release);
    Some(NEXT.swap(NONE, Ordering::AcqRel)).filter(|&n| n != NONE)
}
/// How many rows the list has. `ours`: with ours just put there. If the game changes that later, the places are not known.
pub fn holds(n: Option<u32>, ours: bool) {
    let n = n.map_or(NONE, |n| n as usize);
    if ours {
        HOLDS.store(n, Ordering::Release);
    } else if n != HOLDS.swap(n, Ordering::AcqRel) {
        FIRST.store(NONE, Ordering::Release);
        nowhere();
    }
}
pub fn shown() -> Vec<usize> {
    lock(&SHOWN).clone()
}

/// Whether to tell the game now that the list changed. Once each time.
pub fn tell(now: u64) -> bool {
    if STALE.swap(false, Ordering::AcqRel) {
        ASKED.store(now.max(1), Ordering::Release);
        return true;
    }
    let asked = ASKED.load(Ordering::Acquire);
    if asked != 0 && now.saturating_sub(asked) > FILL_MS {
        ASKED.store(0, Ordering::Release);
        if PAGE.swap(false, Ordering::AcqRel) {
            NO_PAGE.store(true, Ordering::Release);
            tracing::warn!("intimacy/stranger_list: the game did not fill its list again: everybody goes in the first one");
        }
    }
    false
}

/// `id`: 0 when the game says only the place, `at`. `button`: one of the buttons in the box of a person.
pub fn focus_event(event: u32, id: u32, at: i32, button: bool) {
    let place = usize::try_from(at).unwrap_or(NONE);
    match event {
        FOCUSED => {
            FOCUS.store(row_of(id).unwrap_or(NONE), Ordering::Release);
            THEIRS.store(row_of(id).is_none() && id != 0, Ordering::Release);
            PLACE.store(if id == 0 { place } else { NONE }, Ordering::Release);
            if id == LETTER && open() {
                OTHER.store(true, Ordering::Release);
            }
            // The box is there, and later one is on a row again: it was closed.
            if button {
                _ = BOX.compare_exchange(1, 2, Ordering::AcqRel, Ordering::Acquire);
            } else if id == 0 && !OTHER.load(Ordering::Acquire) {
                _ = BOX.compare_exchange(2, 0, Ordering::AcqRel, Ordering::Acquire);
            }
        }
        UNFOCUSED if id == 0 => _ = PLACE.compare_exchange(place, NONE, Ordering::AcqRel, Ordering::Acquire),
        UNFOCUSED => _ = row_of(id).map(|r| FOCUS.compare_exchange(r, NONE, Ordering::AcqRel, Ordering::Acquire)),
        _ => {}
    }
}

/// Something of the game's was chosen in Contacts. `goes`: it goes to another app.
pub fn theirs_pressed(id: u32, goes: bool) {
    if row_of(id).is_some() || !open() {
        return;
    }
    if goes {
        covered();
    } else if id == ALL_CONTACTS && BOX.load(Ordering::Acquire) == 0 {
        OTHER.store(true, Ordering::Release);
    } else {
        BOX.store(1, Ordering::Release);
    }
    nowhere();
}
/// The way out was pressed. Whether it was out of what is over our list.
pub fn back_to_ours() -> bool {
    nowhere();
    open() && (BOX.swap(0, Ordering::AcqRel) != 0 || OTHER.swap(false, Ordering::AcqRel))
}

/// The row that is focused, or `NONE`.
fn focused() -> usize {
    let row = FOCUS.load(Ordering::Acquire);
    let (place, first) = (PLACE.load(Ordering::Acquire), FIRST.load(Ordering::Acquire));
    if row != NONE || place == NONE || first == NONE || !open() || OTHER.load(Ordering::Acquire) || BOX.load(Ordering::Acquire) != 0 {
        return row;
    }
    place.checked_sub(first).and_then(|i| lock(&SHOWN).get(i).copied()).unwrap_or(NONE)
}
/// The photo slot of the person on whose row he is, whatever else there is.
pub fn on_person() -> Option<usize> {
    Some(focused()).filter(|&s| s < CAPACITY)
}
/// For the log: what the game said, and what is known of the list.
pub fn seen() -> String {
    let n = |v: &AtomicUsize| match v.load(Ordering::Acquire) {
        NONE => "?".to_owned(),
        v => v.to_string(),
    };
    format!(
        "place {}, ours from {} on ({} of {}), open={} all_contacts={} box={}",
        n(&PLACE),
        n(&FIRST),
        lock(&SHOWN).len(),
        n(&HOLDS),
        open(),
        OTHER.load(Ordering::Relaxed),
        BOX.load(Ordering::Relaxed)
    )
}

pub fn on_theirs() -> bool {
    THEIRS.load(Ordering::Acquire)
}

/// The rows whose picture is needed first: round the one that is focused.
pub fn near_focus() -> Vec<usize> {
    let mut rows = shown();
    let focus = focused();
    let at = rows.iter().position(|&r| r == focus).unwrap_or(0);
    let mut order: Vec<(usize, usize)> = rows.drain(..).enumerate().map(|(i, r)| (i.abs_diff(at), r)).filter(|r| r.1 != ALL).collect();
    order.sort_by_key(|r| r.0);
    order.into_iter().map(|r| r.1).collect()
}

/// The person who is focused in Contacts.
pub fn person() -> Option<usize> {
    let slot = on_person()?;
    (crate::phone::contacts_open() && !turning() && strangers::saved(slot)).then_some(slot)
}

/// `None` without a person focused. Otherwise, whether the next press removes her.
pub fn remove_armed(now: u64) -> Option<bool> {
    let who = person()?;
    Some(lock(&ARMED).is_some_and(|(p, at)| p == who && now.saturating_sub(at) <= CONFIRM_MS))
}

/// The first press asks, the second one removes her.
pub fn on_remove_pressed(now: u64) {
    let Some(who) = person() else { return };
    let mut armed = lock(&ARMED);
    if let Some((_, at)) = armed.filter(|a| a.0 == who && now.saturating_sub(a.1) <= CONFIRM_MS) {
        // The key repeats while it is down.
        if now.saturating_sub(at) < REPEAT_MS {
            return;
        }
        *armed = None;
        drop(armed);
        let rows = shown();
        let at = rows.iter().position(|&r| r == who).unwrap_or(0);
        strangers::forget(strangers::SLOT_TEX[who]);
        let next = rows[(at + 1).min(rows.len())..].iter().chain(rows[..at].iter().rev()).copied().find(|&r| r != who);
        turn(page() && !strangers::slots().is_empty(), next.unwrap_or(NONE));
        return;
    }
    *armed = Some((who, now));
    drop(armed);
    // The row says it for as long as it lasts.
    if !crate::remove_prompt::says_it(now) && let Some(p) = strangers::chat_card(who) {
        crate::notices::now(format!("Press again to remove {}", p.display_name), 3_500);
    }
}
