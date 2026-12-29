//! Fork: the phone, taken out while one of our messages is on the screen, opens on the chat with who sent it.
//!
//! - No key is read: it is told by the phone coming out (`phone.rs`), so it is whatever key or button the phone has.
//! - Only for a notice that VISE took (`notices.rs`), for as long as it asked for, and only while it is the last one.
//!   The game's notices and the other mods' come in the same list of the screen; when it grows again after ours, the
//!   phone opens as ever. If the game does not tell of that list, which the log says, it cannot be known.
//! - Who has no chat of ours, or none now (a mission, a switch that is off, a contact removed): the phone as ever.

use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

use crate::phone::joaat_cs_const;

const ROOT: u32 = joaat_cs_const("UiNotificationsDataProvider");
const LIST: u32 = joaat_cs_const("_simpleNotificationDataList");
/// The list emptied and filled again within this is the same notice, drawn anew.
const REDRAWN_MS: u64 = 250;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Told {
    pub name: &'static str,
    pub portrait: u64,
    /// What they wrote.
    pub text: &'static CStr,
}

struct Last {
    told: Told,
    until: u64,
    /// How many notices there were when last seen. `None`: ours is not in the list yet.
    count: Option<u32>,
    emptied: u64,
}

static LAST: Mutex<Option<Last>> = Mutex::new(None);
/// So that the game's hooks cost nothing the rest of the time.
static WATCH: AtomicBool = AtomicBool::new(false);

fn last() -> MutexGuard<'static, Option<Last>> {
    LAST.lock().unwrap_or_else(|e| e.into_inner())
}

/// The words, for as long as the game runs: its texts keep the pointer. There are few different ones, and one for each person of Strangers.
pub fn kept(text: &str) -> Option<&'static CStr> {
    static KEPT: Mutex<Option<HashSet<&'static CStr>>> = Mutex::new(None);
    let text = CString::new(text).ok()?;
    let mut k = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let k = k.get_or_insert_default();
    if let Some(t) = k.get(text.as_c_str()) {
        return Some(t);
    }
    let t: &'static CStr = Box::leak(text.into_boxed_c_str());
    k.insert(t);
    Some(t)
}

/// VISE shows it from `now` on, for `ms`.
pub fn told(name: &'static str, portrait: u64, text: &str, now: u64, ms: u64) {
    let new = kept(text).map(|text| Last { told: Told { name, portrait, text }, until: now + ms, count: None, emptied: 0 });
    WATCH.store(new.is_some(), Ordering::Release);
    *last() = new;
}

/// Whether the list at this path is the one of the notices, and it matters now.
#[inline]
pub fn watched(root: u32, prop: u32) -> bool {
    root == ROOT && prop == LIST && watching()
}
#[inline]
pub fn watching() -> bool {
    WATCH.load(Ordering::Acquire)
}

/// There are `count` notices on the screen now.
pub fn seen(count: u32, now: u64) {
    let mut l = last();
    let Some(n) = l.as_mut() else { return };
    match n.count {
        None if count == 0 => return,
        None => tracing::info!("intimacy/notice_chat: the notice of {} is in the list ({count})", n.told.name),
        Some(was) if count > was && !(was == 0 && now.saturating_sub(n.emptied) < REDRAWN_MS) => {
            tracing::info!("intimacy/notice_chat: another notice came after the one of {}", n.told.name);
            *l = None;
            WATCH.store(false, Ordering::Release);
            return;
        }
        Some(_) => {}
    }
    if count == 0 && n.count != Some(0) {
        n.emptied = now;
    }
    n.count = Some(count);
}

/// The phone has just come out: whose message is on the screen, once.
pub fn take(now: u64) -> Option<Told> {
    if !WATCH.swap(false, Ordering::AcqRel) {
        return None;
    }
    let n = last().take().filter(|n| now < n.until)?;
    if n.count.is_none() {
        tracing::info!("intimacy/notice_chat: the game did not tell of its notices: another one could be there");
    }
    Some(n.told)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_notice_while_it_is_there() {
        let say = |t| told("Molly", 0, "Hi.", t, 8_000);
        let who = |t| take(t).map(|t| (t.name, t.text));
        let molly = Some(("Molly", c"Hi."));
        assert_eq!(who(1), None);
        say(1_000);
        assert_eq!(who(8_999), molly);
        assert_eq!(who(8_999), None, "once");
        say(1_000);
        assert_eq!(who(9_000), None, "it has gone");
        // Ours comes into the list, with one of before that goes; and is drawn anew.
        say(1_000);
        for (t, n) in [(1_010, 0), (1_020, 2), (2_000, 1), (3_000, 0), (3_100, 1), (3_200, 1)] {
            seen(n, t);
        }
        assert_eq!(who(4_000), molly);
        // Another one after ours: with it, or once ours has gone.
        for (t, n) in [(2_000, 2), (3_000, 1)] {
            say(1_000);
            seen(1, 1_020);
            if n == 1 {
                seen(0, 2_000);
            }
            seen(n, t);
            assert_eq!(who(4_000), None);
        }
        // And ours again after that.
        say(5_000);
        seen(3, 5_020);
        assert_eq!(who(6_000), molly);
        assert!(std::ptr::eq(kept("Hi.").unwrap(), kept("Hi.").unwrap()));
        assert_eq!((ROOT, LIST), (0x82EA_56E5, 0x2106_5664));
    }
}
