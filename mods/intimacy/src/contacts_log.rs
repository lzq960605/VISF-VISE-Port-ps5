//! Fork: writes in the log what the game's Contacts app uses, to learn how its bottom panel (call, open WhatUp) works.
//! It only looks: nothing of the game is changed or held back. Off unless `mods.ini` has `intimacy.contacts_log = 1`; it is
//! read when the game starts and has no row in the menu. Every line starts with `PREFIX`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::c_char;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::phone::{HASH_CONVERSATIONS_DATA_LIST, HASH_UI_CONTACTS_APP, HASH_UI_TEXT_MESSENGER_APP, joaat_cs_const};
use crate::rva::{is_valid_ptr, rd};

pub const KEY: &str = "intimacy.contacts_log";
const PREFIX: &str = "VISF-CONTACTS";
/// Entries of one visit to Contacts, and visits of one run: the log stays short.
const VISIT_MAX: usize = 160;
const VISITS_MAX: u32 = 6;
const LINE_ENTRIES: usize = 12;
/// What comes together goes in one line: a line is written after this time with nothing new.
const QUIET_MS: u64 = 300;
/// Texts asked for this long before the list are of the page too.
const BEFORE_MS: u64 = 1_500;
const BEFORE_MAX: usize = 48;
const TEXT_MAX: usize = 48;

/// The names we know, to read the log without a table.
const PROPS: &[&str] = &[
    "_contactsDataList",
    "_contactsTabList",
    "_itemSourceAllContactsList",
    "_mainActionSheetVisible",
    "_showCallMainAction",
    "_actionSheetVisible",
    "_showCallContactsAction",
    "_contactDetailNameLabel",
    "_contactDetailIconTiledTextureId",
    "_contactDetailAddressLabel",
    "_contactDialNumber",
];
const EVENTS: &[(u32, &str)] = &[
    (0x9847_50E7, "FOCUSED"),
    (0xDA4D_50F6, "UNFOCUSED"),
    (0xB841_988C, "SELECTED"),
    (0x4A86_5EDE, "HOTKEY"),
    (0x5DAF_DC72, "ACCEPT"),
    (0xA67A_ED64, "ACCEPT"),
    (0x8FCC_FF07, "OPEN_WHATUP"),
    (0xBC08_B0B4, "OPEN_WHATUP"),
    (0x6273_D2ED, "CALL"),
    (0xE3ED_334C, "CALL"),
    (0x728E_4B44, "EXIT"),
    (0xBF6F_79CF, "EXIT"),
    (0xDE4D_21CB, "TEMP_EXIT"),
    (0x15CA_731E, "TEMP_EXIT"),
];

static ON: AtomicBool = AtomicBool::new(false);
static PHONE_UP: AtomicBool = AtomicBool::new(false);
/// What was not noted because another thread was noting something.
static MISSED: AtomicU32 = AtomicU32::new(0);
static STATE: Mutex<Option<State>> = Mutex::new(None);

#[derive(Default)]
struct State {
    open: bool,
    visit: u32,
    since: u64,
    last: u64,
    noted: usize,
    queue: Vec<String>,
    texts: HashSet<u32>,
    props: HashMap<u32, u8>,
    moves: u8,
    before: VecDeque<(u64, u32, String)>,
}

impl State {
    fn put(&mut self, now: u64, what: String) {
        if self.noted < VISIT_MAX {
            self.noted += 1;
            self.last = now;
            self.queue.push(what);
        }
    }

    fn open(&mut self, now: u64) {
        if self.open || self.visit >= VISITS_MAX {
            return;
        }
        let before = std::mem::take(&mut self.before);
        *self = State { open: true, visit: self.visit + 1, since: now, last: now, ..State::default() };
        for (_, hash, text) in before.into_iter().filter(|b| now.saturating_sub(b.0) <= BEFORE_MS) {
            self.text(now, hash, text);
        }
    }

    fn prop(&mut self, now: u64, hashes: &[u32]) {
        self.open(now);
        if !self.open {
            return;
        }
        let Some(&prop) = hashes.first() else { return };
        // The same one a few times: it may be told again when it changes.
        let times = self.props.entry(prop).or_default();
        if *times < 3 {
            *times += 1;
            let rest: String = hashes[1..].iter().map(|h| format!(".{h:#010x}")).collect();
            self.put(now, format!("prop {}{rest}", prop_name(prop)));
        }
    }

    fn text(&mut self, now: u64, hash: u32, text: String) {
        if self.open {
            if self.texts.insert(hash) {
                self.put(now, format!("text {hash:#010x} '{text}'"));
            }
            return;
        }
        self.before.retain(|b| b.1 != hash);
        if self.before.len() >= BEFORE_MAX {
            self.before.pop_front();
        }
        self.before.push_back((now, hash, text));
    }

    fn event(&mut self, now: u64, event: u32, int: i32, param: u32) {
        if !self.open {
            return;
        }
        // Going up and down the list is not what we look for.
        if matches!(name_of(event), Some("FOCUSED" | "UNFOCUSED")) {
            if self.moves >= 12 {
                return;
            }
            self.moves += 1;
        }
        let named = |h| name_of(h).map_or_else(|| format!("{h:#010x}"), |n| format!("{n}({h:#010x})"));
        self.put(now, format!("event {} int={int} param={}", named(event), named(param)));
    }

    /// The lines to write now.
    fn lines(&mut self, now: u64, phone_up: bool) -> Vec<String> {
        let leaving = self.open && !phone_up;
        if leaving {
            self.open = false;
        }
        let mut out = Vec::new();
        if !self.queue.is_empty() && (leaving || !self.open || now.saturating_sub(self.last) >= QUIET_MS) {
            let at = self.last.saturating_sub(self.since) as f32 / 1000.0;
            let queue = std::mem::take(&mut self.queue);
            out.extend(queue.chunks(LINE_ENTRIES).map(|c| format!("{PREFIX} visit {} +{at:.1}s: {}", self.visit, c.join(" | "))));
        }
        if leaving {
            let full = if self.noted >= VISIT_MAX { ", full" } else { "" };
            out.push(format!("{PREFIX} visit {} closed: {} noted{full}, {} missed", self.visit, self.noted, MISSED.swap(0, Ordering::Relaxed)));
        }
        out
    }
}

fn name_of(hash: u32) -> Option<&'static str> {
    EVENTS.iter().find(|e| e.0 == hash).map(|e| e.1)
}
fn prop_name(hash: u32) -> String {
    PROPS.iter().find(|n| joaat_cs_const(n) == hash).map_or_else(|| format!("{hash:#010x}"), |n| (*n).to_owned())
}

/// Never waits: the game's threads come through here.
fn with(f: impl FnOnce(&mut State)) {
    match STATE.try_lock() {
        Ok(mut s) => f(s.get_or_insert_default()),
        Err(_) => {
            MISSED.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[inline]
fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// When the mod starts.
pub fn init() {
    if !bbc_mods::switches::saved_value(KEY).unwrap_or(false) {
        return;
    }
    ON.store(true, Ordering::Relaxed);
    bbc_mods::pause_entries::watch_texts(text);
    tracing::info!("{PREFIX} on: only looking, nothing is changed");
}

/// The game links something of the screen to `path` (after the game has made it).
///
/// # Safety
/// `path` is the game's own path, as its function got it.
pub unsafe fn path(path: usize) {
    if !on() {
        return;
    }
    let (Some(span), Some(len)) = (unsafe { rd::<usize>(path) }, unsafe { rd::<usize>(path + 8) }) else { return };
    if !(2..=8).contains(&len) || unsafe { rd::<u32>(span) } != Some(HASH_UI_CONTACTS_APP) {
        return;
    }
    let hashes: Vec<u32> = (1..len).filter_map(|i| unsafe { rd::<u32>(span + i * 4) }).collect();
    with(|s| s.prop(crate::now_ms(), &hashes));
}

/// The game fills the list `root`.`prop`.
pub fn list(root: u32, prop: u32) {
    if !on() {
        return;
    }
    if root == HASH_UI_CONTACTS_APP {
        with(|s| s.prop(crate::now_ms(), &[prop]));
    } else if root == HASH_UI_TEXT_MESSENGER_APP && prop == HASH_CONVERSATIONS_DATA_LIST {
        with(|s| {
            if s.open {
                s.put(crate::now_ms(), "WhatUp opens".to_owned());
                s.open = false;
            }
        });
    }
}

/// The game asked for the text of `hash` and got `text`.
fn text(hash: u32, text: *const c_char) {
    if !PHONE_UP.load(Ordering::Relaxed) || !is_valid_ptr(text as usize) {
        return;
    }
    with(|s| {
        if s.open && s.texts.contains(&hash) {
            return;
        }
        let mut bytes = Vec::new();
        for i in 0..TEXT_MAX {
            // SAFETY: a text of the game ends in 0, and the read stops there.
            match unsafe { *text.add(i) } as u8 {
                0 => break,
                b => bytes.push(if b < 0x20 { b' ' } else { b }),
            }
        }
        s.text(crate::now_ms(), hash, String::from_utf8_lossy(&bytes).into_owned());
    });
}

/// An event of the phone, before anything else looks at it.
pub fn event(event: u32, int: i32, param: u32) {
    if on() {
        with(|s| s.event(crate::now_ms(), event, int, param));
    }
}

/// Once per frame, from our script: the only place that writes.
pub fn tick(now: u64) {
    if !on() {
        return;
    }
    let up = crate::rva::is_cellphone_active();
    PHONE_UP.store(up, Ordering::Relaxed);
    let mut lines = Vec::new();
    with(|s| lines = s.lines(now, up));
    for line in lines {
        tracing::info!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CALL_SHEET: u32 = joaat_cs_const("_mainActionSheetVisible");

    #[test]
    fn the_names_are_those_of_the_game() {
        let known = [
            0x08E2_EDBA, 0x7E8E_5556, 0x044C_BDE5, 0xC324_8D46, 0xC56B_C23D, 0x331A_6B23, 0x7522_99FF, 0xAB09_520B, 0x5D2A_9079, 0x5B73_6B50,
            0x4BC1_1587,
        ];
        assert_eq!(PROPS.iter().map(|n| joaat_cs_const(n)).collect::<Vec<_>>(), known);
        assert_eq!(prop_name(0x1234), "0x00001234");
    }

    #[test]
    fn a_visit_is_a_few_lines_and_ends_with_the_phone() {
        let mut s = State::default();
        s.text(100, 1, "Home".into());
        s.text(9_000, 2, "Contacts".into());
        s.event(9_000, 0xB841_988C, 0, 7);
        assert!(s.lines(9_500, true).is_empty(), "nothing before the app opens");
        s.prop(10_000, &[0x08E2_EDBA]);
        s.text(10_001, 2, "Contacts".into());
        assert!(s.lines(10_100, true).is_empty(), "more may come with it");
        assert_eq!(s.lines(10_400, true), ["VISF-CONTACTS visit 1 +0.0s: text 0x00000002 'Contacts' | prop _contactsDataList"]);
        // The panel: what is asked for with it is one line.
        for _ in 0..5 {
            s.prop(13_000, &[CALL_SHEET, 5]);
        }
        s.text(13_010, 3, "Call".into());
        s.event(13_020, 0x4A86_5EDE, -1, 0x6273_D2ED);
        let line = s.lines(13_400, true).remove(0);
        assert_eq!(line.matches("prop _mainActionSheetVisible.0x00000005").count(), 3);
        assert!(line.ends_with("text 0x00000003 'Call' | event HOTKEY(0x4a865ede) int=-1 param=CALL(0x6273d2ed)"), "{line}");
        assert_eq!(s.lines(14_000, false).len(), 1);
        assert!(!s.open);
        // Again: a visit of its own.
        s.prop(20_000, &[0x7E8E_5556]);
        assert!(s.lines(20_400, true)[0].starts_with("VISF-CONTACTS visit 2 +0.0s: prop _contactsTabList"));
    }

    #[test]
    fn the_log_stays_short() {
        let mut s = State::default();
        let mut lines = 0;
        for visit in 0..20u64 {
            let t = 100_000 * (visit + 1);
            for i in 0..1_000 {
                s.prop(t, &[i]);
                s.text(t, i, "x".into());
                s.event(t, 0x9847_50E7, 0, i);
            }
            lines += s.lines(t + 500, true).len() + s.lines(t + 600, false).len();
        }
        assert!(lines <= VISITS_MAX as usize * (VISIT_MAX / LINE_ENTRIES + 2), "{lines}");
        assert!(s.queue.is_empty() && s.before.len() <= BEFORE_MAX);
    }

    /// As the game's functions call us: off nothing is kept; on, the path and the text are only read.
    #[test]
    fn it_only_looks() {
        // The rest of the phone's tests run in this process too.
        assert!(!on());
        let hashes = [HASH_UI_CONTACTS_APP, CALL_SHEET];
        let path_buf = [hashes.as_ptr() as usize, 2];
        let was = (hashes, path_buf);
        unsafe { path(path_buf.as_ptr() as usize) };
        event(0xB841_988C, 0, 1);
        list(HASH_UI_CONTACTS_APP, 1);
        assert!(STATE.lock().unwrap().is_none());

        ON.store(true, Ordering::Relaxed);
        PHONE_UP.store(true, Ordering::Relaxed);
        unsafe {
            path(path_buf.as_ptr() as usize);
            path(0);
            path([0usize, 2].as_ptr() as usize);
            path([hashes.as_ptr() as usize, usize::MAX].as_ptr() as usize);
        }
        text(9, c"Open\nWhatUp".as_ptr());
        text(10, std::ptr::null());
        ON.store(false, Ordering::Relaxed);
        PHONE_UP.store(false, Ordering::Relaxed);
        assert_eq!((hashes, path_buf), was);
        let s = STATE.lock().unwrap().take().unwrap();
        assert_eq!(s.queue, ["prop _mainActionSheetVisible", "text 0x00000009 'Open WhatUp'"]);
    }
}
