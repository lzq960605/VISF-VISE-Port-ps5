//! Fork: everything the mod used to say in the big message at the top is one small line at the right of the
//! screen, one after the other. A line is a message (somebody says something), a payment or tip, or what is going on.
//!
//! - Payments and tips come first, each with its own amount, and are never dropped or added up: one that cannot be drawn
//!   is tried again. Errors are kept in the same way, and are amber. Of the others at most `MOST` wait. A new one of `status` or `change` takes the place of the last.
//! - All of them wait while the game is paused, a scene, a question, the phone or the camera is there, or on a mission,
//!   and that time does not count. What was going on before a scene is not told after it.
//! - `now` is for what only makes sense at once: it is there during a scene, and with the phone open, then at the left.
//!   The last one takes the place of the one before, and a line that had to make room for it comes back.
//! - With `intimacy.phone_notices` on, a `Message` is a notice of the phone instead, in the words and with the round face
//!   (`round_faces.rs`) of who sends it. When the phone does not take it, it is the small line. It comes in turn with the
//!   others, and two of them are never there together.
//! - What the player sends from the chat is a balloon of ours (`sent_bubble.rs`), with the same switch. It waits like the
//!   others, so it comes once the phone is away; what is said to him after it comes after it, never over it.
//! - `keys` is for the messages that only named keys: nothing is shown when the game draws the rows with those keys.
//!
//! A line that cannot be drawn is in the log, and its tone was heard. The mod has no way to show the big message any more.

use std::collections::VecDeque;
use std::ffi::{CStr, CString, c_void};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::gamepad::{BTN_B, BTN_X, BTN_Y};
use crate::math::joaat32;
use crate::sent_bubble::{self, Plan, Sent};
use crate::sprite::{self, Hook, N_FRAME, N_IN_DICT, NOT_FOUND, OK, Part, UNAVAILABLE};
use crate::talk_ui::{EDGE, Painted, Tint, paint_line, screen_w, sprite_at};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Class {
    Message,
    /// The player wrote it. With its own time.
    Sent(u64),
    Payment,
    Tip,
    Status,
    /// An outfit or a position: short.
    Change,
    Keys,
    /// Something went wrong.
    Error,
    /// For this moment only, with its own time.
    Now(u64),
}

impl Class {
    fn show_ms(self) -> u64 {
        match self {
            Self::Now(ms) | Self::Sent(ms) => ms,
            Self::Message | Self::Keys | Self::Error => 4_500,
            Self::Payment => 4_000,
            Self::Tip | Self::Status => 3_000,
            Self::Change => 2_000,
        }
    }
    /// Never dropped, and before the others.
    fn kept(self) -> bool {
        matches!(self, Self::Payment | Self::Tip | Self::Error)
    }
    fn at_once(self) -> bool {
        matches!(self, Self::Now(_))
    }
    fn sent(self) -> bool {
        matches!(self, Self::Sent(_))
    }
    /// What is going on now: only the last one counts.
    fn passing(self) -> bool {
        matches!(self, Self::Status | Self::Change | Self::Keys)
    }
    /// Later than this it is no longer worth telling.
    fn wait_ms(self) -> u64 {
        match self {
            Self::Message => 60_000,
            // For what is sent see `SENT_MS`.
            Self::Payment | Self::Tip | Self::Error | Self::Sent(_) => u64::MAX,
            Self::Now(_) => 6_000,
            _ => 10_000,
        }
    }
}

/// What was sent this long ago is not shown any more, by the clock of the PC: the phone may stay open.
const SENT_MS: u64 = 60_000;
const MOST: usize = 3;
const GAP_MS: u64 = 300;
const FADE_MS: u64 = 250;
/// Not on the screen by then: it is not going to be.
const GIVE_UP_MS: u64 = 3_000;
const AGAIN_MS: u64 = 5_000;
/// The game may still draw a picture this long after our last sprite, by the clock of the PC. `AGAIN_MS` is for a line.
const RELEASE_AFTER_MS: u64 = 300;
/// VISE did not take it back: asked again then.
const RELEASE_AGAIN_MS: u64 = 1_000;
const RIGHT: f32 = 54.0;
const TOP: f32 = 330.0;
/// This long for the face. Then it is the phone's picture of nobody.
const FACE_MS: u64 = 3_000;
const NAME: (&CStr, &str) = (c"visf.notice", "visf.notice");

/// Somebody says something.
#[derive(Clone, Debug)]
pub struct Message {
    pub name: &'static str,
    /// The picture in the phone, or 0.
    pub portrait: u64,
    /// In the words of who sends it.
    pub phone: String,
    /// The small line. Empty: only for the phone.
    pub small: String,
    /// With the phone's tone, ours or VISE's.
    pub tone: bool,
}

struct Item {
    class: Class,
    text: String,
    tint: Tint,
    phone: Option<Message>,
    balloon: Option<Balloon>,
    /// By `State::time`, as every time here.
    asked: u64,
    not_before: u64,
}

/// What was sent, painted since it was asked for.
struct Balloon {
    painted: Arc<Mutex<Option<Result<sent_bubble::Painted, String>>>>,
    /// When it was first seen here.
    since: Option<u64>,
}

impl Balloon {
    fn ready(&self) -> bool {
        self.painted.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }
}

struct Notice {
    id: u32,
    item: Item,
    begun: u64,
    painted: Option<Painted>,
    /// How a balloon is drawn.
    plan: Option<Arc<Plan>>,
    /// In VISE: its size and where the words are.
    held: Option<((u32, u32), Part)>,
    failed: bool,
    ready: bool,
    from: Option<u64>,
}

struct State {
    ids: u32,
    /// Time in which a line could be seen, and when it was last counted.
    live: u64,
    /// The same for those that come at once.
    clock: u64,
    last: Option<u64>,
    waiting: VecDeque<Item>,
    now: Option<Notice>,
    next: u64,
    /// The last notice of the phone is gone by then, by the clock of the PC.
    phone_next: u64,
    /// What VISE has of ours.
    key: u64,
    /// When it was last drawn, or taken by VISE, by the clock of the PC.
    used: u64,
    /// Its line is over. All lines have the same name in VISE, so no other one begins until `give_back` is done with it.
    leaving: bool,
    /// Not asked to take it back before this; 0 when it has not refused.
    again: u64,
    frame: Option<u32>,
}

impl State {
    fn time(&self, class: Class) -> u64 {
        if class.at_once() { self.clock } else { self.live }
    }
}

static STATE: Mutex<State> =
    Mutex::new(State { ids: 0, live: 0, clock: 0, last: None, waiting: VecDeque::new(), now: None, next: 0, phone_next: 0, key: 0, used: 0, leaving: false, again: 0, frame: None });
/// There is something to do for the script.
static WORK: AtomicBool = AtomicBool::new(false);

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

// What is told -----------------------------------------------------------------------------------

/// For whoever has something to say, with or without a small line.
pub fn message(m: Message) {
    tracing::info!("intimacy/notices: {} (picture {:#x}): '{}'", m.name, m.portrait, m.small);
    if m.tone && !(phone_on() && vise_has_tone()) {
        crate::rva::play_text_alert_sound();
    }
    if !m.small.is_empty() || phone_on() {
        ask(Class::Message, m.small.clone(), Some(m));
    }
}
/// What the player has just sent. Nothing when the phone's notices are off or nothing can be drawn.
pub fn sent(b: Sent) {
    let text = format!("to {}: {}", b.to.name, b.text);
    if !phone_on() || crate::vise_phone::picture_api().is_none() || sprite::start().is_err() {
        tracing::info!("intimacy/notices: no balloon (switch {}): '{text}'", phone_on());
        return;
    }
    let mut s = state();
    if s.waiting.iter().any(|i| i.class.sent() && i.text == text) {
        return;
    }
    tracing::info!("intimacy/notices: sent '{text}'");
    let painted = Arc::new(Mutex::new(None));
    let to = painted.clone();
    let work = move || {
        let p = std::panic::catch_unwind(|| sent_bubble::paint(&b)).unwrap_or_else(|_| Err("it failed".into()));
        *to.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
    };
    // Without it the time runs out.
    let _ = std::thread::Builder::new().name("intimacy-sent".into()).spawn(work);
    let asked = s.live;
    let class = Class::Sent(sent_bubble::show_ms(b.text));
    s.waiting.push_back(Item { class, text, tint: Tint::None, phone: None, balloon: Some(Balloon { painted, since: None }), asked, not_before: 0 });
    WORK.store(true, Ordering::Release);
}
/// `text` has the exact amount.
pub fn payment(text: String) {
    ask(Class::Payment, text, None);
}
pub fn tip(text: String) {
    ask(Class::Tip, text, None);
}
pub fn status(text: impl Into<String>) {
    ask(Class::Status, text.into(), None);
}
pub fn change(text: impl Into<String>) {
    ask(Class::Change, text.into(), None);
}
/// "<name> <what>", with the name in pink.
pub fn status_of(name: &str, what: &str) {
    ask_in(Class::Status, format!("{name} {what}"), Tint::Name(name.len()), None);
}
/// Something went wrong.
pub fn error(text: impl Into<String>) {
    ask_in(Class::Error, text.into(), Tint::Error, None);
}
/// What only makes sense at this moment, for so many ms.
pub fn now(text: impl Into<String>, ms: u64) {
    ask(Class::Now(ms), text.into(), None);
}

/// For the log, which has one line for each.
fn flat(text: &str) -> String {
    text.replace('\n', " | ")
}

fn ask(class: Class, text: String, phone: Option<Message>) {
    ask_in(class, text, Tint::None, phone);
}

fn ask_in(class: Class, text: String, tint: Tint, phone: Option<Message>) {
    #[cfg(test)]
    ASKED.lock().unwrap().push(text.clone());
    let to_phone = phone_on() && phone.is_some();
    if (!to_phone && class != Class::Error && crate::vise_phone::picture_api().is_none()) || sprite::start().is_err() {
        tracing::info!("intimacy/notices: nothing can be drawn here: {class:?} '{}'", flat(&text));
        return;
    }
    tracing::info!("intimacy/notices: {class:?} '{}'", flat(&text));
    if to_phone && let Some(m) = &phone {
        crate::round_faces::ask(m.name, m.portrait);
    }
    let mut s = state();
    if class.passing() {
        s.waiting.retain(|i| !i.class.passing());
    }
    if class.at_once() {
        s.waiting.retain(|i| !i.class.at_once());
    }
    if class == Class::Error && (s.waiting.iter().any(|i| i.text == text) || s.now.as_ref().is_some_and(|n| n.item.text == text)) {
        return;
    }
    let one_of_many = |c: Class| !c.kept() && !c.at_once() && !c.sent();
    if one_of_many(class) && s.waiting.iter().filter(|i| one_of_many(i.class)).count() >= MOST {
        let i = s.waiting.iter().position(|i| i.class.passing()).or_else(|| s.waiting.iter().position(|i| one_of_many(i.class)));
        if let Some(old) = i.and_then(|i| s.waiting.remove(i)) {
            tracing::info!("intimacy/notices: too many at once, not shown: '{}'", old.text);
        }
    }
    let asked = s.time(class);
    s.waiting.push_back(Item { class, text, tint, phone, balloon: None, asked, not_before: 0 });
    WORK.store(true, Ordering::Release);
}

// The line ---------------------------------------------------------------------------------------

/// Whether a mission is on. When the game's own byte is not where it should be, nothing waits for it.
fn mission() -> bool {
    static SAID: AtomicBool = AtomicBool::new(false);
    let on = crate::rva::mission_flag();
    if on.is_none() && !SAID.swap(true, Ordering::Relaxed) {
        tracing::warn!("intimacy/notices: it cannot be told whether a mission is on: the lines do not wait for its end");
    }
    on == Some(true)
}

/// Nothing of ours may be on the screen now, or a question is.
fn blocked() -> bool {
    crate::rva::is_game_paused() || crate::talk_ui::is_open() || crate::strangers_photo::busy()
}

/// Something else has the screen.
fn hidden() -> bool {
    blocked() || crate::is_scene_active() || crate::rva::is_cellphone_active() || mission()
}

/// From natives that game scripts run, the other way VISE may take a picture. Free when idle.
#[inline]
pub fn script_tick() {
    if WORK.load(Ordering::Acquire) {
        let now = crate::now_ms();
        crate::round_faces::upload(now);
        upload(now);
    }
}

fn upload(now: u64) {
    let Some((ctx, put)) = crate::vise_phone::picture_api() else { return };
    let Some((id, p)) = STATE.try_lock().ok().filter(|s| !s.leaving).and_then(|mut s| s.now.as_mut().and_then(|n| Some((n.id, n.painted.take()?)))) else { return };
    let mut key = 0;
    // SAFETY: entry checked against the table's size; VISE copies the pixels during the call.
    let status = unsafe { put(ctx as *mut c_void, NAME.0.as_ptr(), p.w, p.h, p.rgba.as_ptr(), p.rgba.len(), &mut key) };
    let mut s = state();
    if status == OK && key != 0 {
        (s.key, s.used) = (key, now);
        if s.now.as_ref().is_none_or(|n| n.id != id) {
            // Its line is over already.
            s.leaving = true;
            WORK.store(true, Ordering::Release);
        }
    }
    let Some(n) = s.now.as_mut().filter(|n| n.id == id) else { return };
    match status {
        OK if key != 0 => n.held = Some(((p.w, p.h), p.at.line)),
        UNAVAILABLE => n.painted = Some(p),
        _ => {
            tracing::warn!("intimacy/notices: VISE refused the picture (status {status})");
            n.failed = true;
        }
    }
}

/// VISE gets the picture of a line that is over back, once the game is done with it. Until then no other one is handed over:
/// VISE lets go at once of what it had under the same name.
fn give_back(now: u64) {
    let (key, since, first) = {
        let mut s = state();
        if !s.leaving || now < s.used + RELEASE_AFTER_MS || now < s.again {
            return;
        }
        // Taken out: it cannot be given back twice.
        (std::mem::take(&mut s.key), now - s.used, s.again == 0)
    };
    let Some((ctx, release)) = crate::vise_phone::picture_release_api() else {
        // An older VISE keeps it: the next one goes in the same place.
        state().leaving = false;
        return;
    };
    // SAFETY: entry checked against the table's size; the key is one VISE gave us.
    let status = unsafe { release(ctx as *mut c_void, key) };
    let done = status == OK || status == NOT_FOUND;
    if done || first {
        let what = if done { "given back to VISE" } else { "NOT taken back by VISE, asked again every second" };
        tracing::info!("intimacy/notices: picture {what} (key {key:#018x}, {since} ms after it was last drawn, status {status})");
    }
    let mut s = state();
    if done {
        (s.leaving, s.again) = (false, 0);
    } else {
        (s.key, s.again) = (key, now + RELEASE_AGAIN_MS);
    }
}

/// Counts the time, ends what is over and begins the next. Returns how long to wait when there is nothing to draw.
fn turn(hook: &Hook, now: u64) -> Option<u32> {
    let (hidden, blocked, scene) = (hidden(), blocked(), crate::is_scene_active());
    // `hidden` is asked first: what is hidden for a moment later is seen in the next turn.
    let hidden = hidden || blocked;
    let mut s = state();
    let step = now.saturating_sub(s.last.replace(now).unwrap_or(now)).min(1_000);
    if scene {
        s.waiting.retain(|i| !i.class.passing());
    }
    let phone = phone_on();
    s.waiting.retain_mut(|i| {
        let keep = i.balloon.as_mut().is_none_or(|b| phone && now.saturating_sub(*b.since.get_or_insert(now)) <= SENT_MS);
        if !keep {
            tracing::info!("intimacy/notices: too late, or the switch is off now, not shown: '{}'", i.text);
        }
        keep
    });
    // The one on the screen too.
    let late = s.now.as_ref().is_some_and(|n| n.item.balloon.as_ref().is_some_and(|b| !phone || b.since.is_some_and(|t| now.saturating_sub(t) > SENT_MS)));
    if late && let Some(n) = &s.now {
        tracing::info!("intimacy/notices: too late, or the switch is off now, taken away: '{}'", flat(&n.item.text));
    }
    let dropped = late || scene && s.now.as_ref().is_some_and(|n| n.item.class.passing());
    let asked_now = s.waiting.iter().any(|i| i.class.at_once());
    let shows_now = s.now.as_ref().is_some_and(|n| n.item.class.at_once());
    if hidden && !dropped && (blocked || !(asked_now || shows_now)) {
        if s.waiting.is_empty() && s.now.is_none() {
            idle(&mut s);
        }
        return Some(100);
    }
    s.live += if hidden { 0 } else { step };
    s.clock += if blocked { 0 } else { step };
    let live = s.live;
    // One that comes at once does not wait for one that cannot be seen or that would be too old soon.
    let pushed = asked_now && !late && !blocked && s.now.as_ref().is_some_and(|n| hidden || n.item.class.at_once() || n.item.class.passing());
    let over = dropped
        || pushed
        || s.now.as_ref().is_some_and(|n| match n.from {
            Some(f) => s.time(n.item.class) - f >= n.item.class.show_ms(),
            None => n.failed || s.time(n.item.class) - n.begun >= GIVE_UP_MS,
        });
    if over && let Some(n) = s.now.take() {
        if pushed {
            let c = n.item.class;
            // Seen for half its time it has been read.
            if !c.at_once() && !c.passing() && n.from.is_none_or(|f| live - f < c.show_ms() / 2) {
                // The phone had its turn before.
                s.waiting.push_front(Item { phone: None, ..n.item });
            }
        } else if n.from.is_none() && !dropped {
            tracing::warn!("intimacy/notices: not drawn: '{}'{}", flat(&n.item.text), if n.item.class.kept() { ", again later" } else { "" });
            if n.item.class.kept() {
                s.waiting.push_front(Item { not_before: live + AGAIN_MS, ..n.item });
            }
        }
        s.next = live + GAP_MS;
        // The game may still draw it: see `give_back`.
        s.leaving |= s.key != 0;
        return Some(50);
    }
    if let Some(n) = &s.now {
        return if hidden && !n.item.class.at_once() { Some(100) } else { None };
    }
    let clock = s.clock;
    s.waiting.retain(|i| {
        let keep = if i.class.at_once() { clock } else { live } - i.asked <= i.class.wait_ms();
        if !keep {
            tracing::info!("intimacy/notices: too late, not shown: '{}'", flat(&i.text));
        }
        keep
    });
    if s.waiting.is_empty() {
        idle(&mut s);
        return Some(250);
    }
    if s.leaving {
        return Some(50);
    }
    // At once, unless there is something to be seen that may not be lost.
    let first = |s: &State| s.waiting.iter().position(|i| i.class.at_once());
    if hidden {
        let Some(item) = first(&s).and_then(|i| s.waiting.remove(i)) else { return Some(100) };
        begin(&mut s, item);
        return None;
    }
    if live < s.next {
        return Some(50);
    }
    // The words go to the phone when it is free and the face is there, or too late. What came after a message of the
    // player's waits for it, and that one for what the phone still shows.
    let sent = s.waiting.iter().position(|i| i.class.sent());
    let can = |(at, i): (usize, &Item)| {
        i.not_before <= live
            && i.balloon.as_ref().is_none_or(|b| s.phone_next <= now && (live - i.asked >= GIVE_UP_MS || b.ready()))
            && (i.class != Class::Message || sent.is_none_or(|s| at < s))
            // It is kept until VISE is there.
            && (i.class != Class::Error || crate::vise_phone::picture_api().is_some())
            && i.phone.as_ref().filter(|_| phone_on()).is_none_or(|m| {
                s.phone_next <= now && (live - i.asked >= FACE_MS || crate::round_faces::face(m.name, m.portrait).is_some())
            })
    };
    let any = |kept: bool| s.waiting.iter().enumerate().position(|(at, i)| (i.class.kept() || !kept) && can((at, i)));
    let Some(i) = any(true).or_else(|| first(&s)).or_else(|| any(false)) else { return Some(if sent.is_some() { 50 } else { 250 }) };
    let item = s.waiting.remove(i)?;
    if phone_on() && let Some(m) = &item.phone {
        drop(s);
        let told = to_phone(hook, m).is_some();
        s = state();
        let at = REPLY_AT.swap(0, Ordering::AcqRel);
        if told {
            TOLD_AT.store(now, Ordering::Release);
            if at != 0 {
                tracing::info!("intimacy/notices: one tone, VISE's, {} ms after the answer in the chat", now.saturating_sub(at));
            }
            s.phone_next = now + PHONE_MS + GAP_MS;
            crate::round_faces::keep(m.name, m.portrait, s.phone_next);
            crate::notice_chat::told(m.name, m.portrait, &m.phone, now, PHONE_MS);
        }
        if !told && (m.tone || at != 0) && vise_has_tone() {
            // It was left to VISE.
            crate::rva::play_text_alert_sound();
        }
        if told || item.text.is_empty() {
            return Some(50);
        }
    }
    begin(&mut s, item);
    None
}

fn idle(s: &mut State) {
    s.last = None;
    // Not while VISE has a picture to get back.
    if !s.leaving {
        WORK.store(false, Ordering::Release);
    }
}

/// `text` in the language of the mod, and the same tint for it.
fn shown(text: &str, tint: Tint) -> (String, Tint) {
    let own = crate::lang::text(crate::lang::Way::Painted, text).into_owned();
    let tint = match tint {
        // The name is first in every language.
        Tint::Name(n) if own != text && !text.get(..n).is_some_and(|name| own.starts_with(name)) => Tint::None,
        t => t,
    };
    (own, tint)
}

fn begin(s: &mut State, item: Item) {
    s.ids += 1;
    if let Some(b) = &item.balloon {
        let (mut painted, mut plan) = (None, None);
        match &*b.painted.lock().unwrap_or_else(|e| e.into_inner()) {
            Some(Ok(p)) => {
                painted = Some(Painted { w: p.w, h: p.h, rgba: p.rgba.clone(), at: Default::default() });
                plan = Some(Arc::new(p.plan.clone()));
            }
            Some(Err(why)) => tracing::warn!("intimacy/notices: '{}' cannot be painted: {why}", item.text),
            None => {}
        }
        let (id, begun, failed) = (s.ids, s.time(item.class), painted.is_none());
        s.now = Some(Notice { id, item, begun, painted, plan, held: None, failed, ready: false, from: None });
        return;
    }
    // The log and what is compared have the English.
    let (text, tint) = shown(&item.text, item.tint);
    let (id, begun) = (s.ids, s.time(item.class));
    s.now = Some(Notice { id, item, begun, painted: None, plan: None, held: None, failed: false, ready: false, from: None });
    let work = move || {
        let p = paint_line(&text, tint);
        if let Some(n) = state().now.as_mut().filter(|n| n.id == id) {
            match p {
                Ok(p) => n.painted = Some(p),
                Err(why) => {
                    tracing::warn!("intimacy/notices: '{}' cannot be painted: {why}", flat(&text));
                    n.failed = true;
                }
            }
        }
    };
    // Without it the time runs out.
    let _ = std::thread::Builder::new().name("intimacy-notice".into()).spawn(work);
}

/// One turn of our script. Returns how long to wait, in ms; 0 is the next frame.
pub fn script_step(now: u64) -> u32 {
    if !WORK.load(Ordering::Acquire) {
        return 250;
    }
    let Some(hook) = sprite::hook() else { return 250 };
    crate::round_faces::upload(now);
    give_back(now);
    if let Some(wait) = turn(&hook, now) {
        return if state().leaving { wait.min(50) } else { wait };
    }
    upload(now);
    let (key, live, look) = {
        let mut s = state();
        // Before it is drawn, never after.
        if s.now.as_ref().is_some_and(|n| n.held.is_some() && n.ready) {
            s.used = now;
        }
        let live = s.now.as_ref().map_or(s.live, |n| s.time(n.item.class));
        (s.key, live, s.now.as_ref().and_then(|n| Some((n.held?, n.ready, n.from, n.id, n.item.class.show_ms(), n.plan.clone()))))
    };
    let Some((held, ready, from, id, show, plan)) = look else { return 0 };
    if !ready {
        let has = hook.native(N_IN_DICT, &[key, u64::from(joaat32(NAME.1))]).is_some_and(|v| v & 0xFF != 0);
        if let Some(n) = state().now.as_mut().filter(|n| n.id == id) {
            n.ready = has;
        }
        return 0;
    }
    let frame = hook.native(N_FRAME, &[]).map(|v| v as u32);
    if frame.is_some() && std::mem::replace(&mut state().frame, frame) == frame {
        return 0;
    }
    let age = from.map_or(0, |f| live - f);
    let drawn = match &plan {
        Some(p) => draw_balloon(&hook, key, p, age, show),
        None => draw(&hook, key, held, age, show),
    };
    if drawn
        && from.is_none()
        && let Some(n) = state().now.as_mut().filter(|n| n.id == id)
    {
        n.from = Some(live);
        tracing::info!("intimacy/notices: on the screen: '{}'", flat(&n.item.text));
    }
    0
}

/// Where the balloon of what the player sent begins, from the top of a screen 1080 high, while there is one.
pub fn balloon_top() -> Option<f32> {
    state().now.as_ref().and_then(|n| Some(n.plan.as_ref()?.top()))
}

fn faded(age: u64, show: u64) -> f32 {
    (age.min(show.saturating_sub(age)) as f32 / FADE_MS as f32).clamp(0.05, 1.0)
}

fn draw_balloon(hook: &Hook, key: u64, plan: &Plan, age: u64, show: u64) -> bool {
    let alpha = faded(age, show);
    plan.sprites(screen_w(hook), age).iter().fold(true, |all, s| hook.draw(key, NAME.1, s, alpha) && all)
}

fn draw(hook: &Hook, key: u64, (size, part): ((u32, u32), Part), age: u64, show: u64) -> bool {
    let w = screen_w(hook);
    let alpha = faded(age, show);
    // The phone is at the right.
    let x = if crate::rva::is_cellphone_active() { RIGHT - EDGE } else { w - RIGHT - part.w / sprite::SCALE + EDGE };
    hook.draw(key, NAME.1, &sprite_at(w, part, size, x, TOP), alpha)
}

// The tone of an answer --------------------------------------------------------------------------

/// VISE 0.9.8 has its own tone with each message. So the one of an answer in the chat is left to the message that follows
/// it, and is only ours when none does.
const REPLY_MS: u64 = 4_000;
/// A message of this long ago was already that one.
const JUST_MS: u64 = 1_500;
/// When the answer came, or 0; and when the phone took the last message.
static REPLY_AT: AtomicU64 = AtomicU64::new(0);
static TOLD_AT: AtomicU64 = AtomicU64::new(0);

/// Somebody has answered in the chat, or writes there.
pub fn reply_tone(now: u64) {
    if !(phone_on() && vise_has_tone()) {
        crate::rva::play_text_alert_sound();
    } else if now.saturating_sub(TOLD_AT.load(Ordering::Acquire)) > JUST_MS {
        REPLY_AT.store(now.max(1), Ordering::Release);
    }
}
fn tick_reply(now: u64) {
    let at = REPLY_AT.load(Ordering::Acquire);
    if at == 0 || now.saturating_sub(at) < REPLY_MS || (phone_on() && state().waiting.iter().any(|i| i.phone.is_some())) {
        return;
    }
    if REPLY_AT.swap(0, Ordering::AcqRel) != 0 {
        tracing::info!("intimacy/notices: no message came with the answer: our tone");
        crate::rva::play_text_alert_sound();
    }
}

// The phone --------------------------------------------------------------------------------------

static PHONE: AtomicBool = AtomicBool::new(true);
const N_PHONE_NOTIFY: u64 = 0x5649_5345_5048_4E31; // VISE::_PHONE_NOTIFY
const PHONE_MS: u64 = 8_000;
/// A message from a person: from VISE 0.9.8 on the game's light balloon, before it the dark notice as ever.
const PHONE_SMS: u64 = 1;
/// VISE::_START_GPS_ROUTE_TO_BLIP, never called: it is new in 0.9.8, which plays the phone's tone itself for `PHONE_SMS`.
const N_NEW_IN_098: u64 = 0x5649_5345_4750_5332;

fn vise_has_tone() -> bool {
    sprite::start().is_ok_and(|h| h.knows(N_NEW_IN_098))
}

pub fn phone_on() -> bool {
    PHONE.load(Ordering::Relaxed)
}
pub fn set_phone(on: bool) {
    PHONE.store(on, Ordering::Relaxed);
}

/// The only way out for what people say: another kind of message of the phone goes here, and nowhere else.
/// Shows `m` as a notice of the phone, with the picture. Only from our script. `None`: it was not taken, and the small
/// line is shown. We make no sound for it (`vise_has_tone`),
/// and it is only in memory: never `_ADD_TEXT_MESSAGE`, which the game saves.
fn to_phone(hook: &Hook, m: &Message) -> Option<u32> {
    let name = CString::new(m.name).ok()?;
    let body = CString::new(crate::lang::phone(&m.phone).as_ref()).ok().filter(|b| !b.is_empty())?;
    if !hook.knows(N_PHONE_NOTIFY) {
        return None;
    }
    let text = |s: &CStr| s.as_ptr() as u64;
    let face = crate::round_faces::face(m.name, m.portrait).unwrap_or(0);
    let args = [u64::from(joaat32(m.name)), text(&name), text(&name), text(&body), PHONE_SMS, face, PHONE_MS];
    let id = hook.native(N_PHONE_NOTIFY, &args).map(|v| v as u32).filter(|&id| id != 0);
    tracing::info!("intimacy/notices: to the phone: {}: '{}' (face {face:#x}, {id:?})", m.name, m.phone);
    id
}

// Keys -------------------------------------------------------------------------------------------

/// Where the player has keys of the mod's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Keys {
    Pole,
    /// For a client at home.
    Floor,
    Twerk,
    Lap,
    /// A client in the street waits for her answer.
    Client,
}

/// The rows have this long to be drawn.
const ROWS_MS: u64 = 2_000;

static KEYS: Mutex<Option<(Keys, u64, Option<u64>)>> = Mutex::new(None);
static KEYS_WORK: AtomicBool = AtomicBool::new(false);

/// The keys of `what` can be used from now on. They are only named when the game does not draw their rows.
pub fn keys(what: Keys) {
    *KEYS.lock().unwrap_or_else(|e| e.into_inner()) = Some((what, 0, None));
    KEYS_WORK.store(true, Ordering::Release);
}

fn still(what: Keys) -> bool {
    match what {
        Keys::Pole => crate::escort::is_pole_dancing().is_some(),
        Keys::Lap => crate::strip_club::is_lap_dancing_fast(),
        Keys::Floor | Keys::Twerk => crate::escort::is_active_dance_or_solicit_fast(),
        Keys::Client => crate::prompt::has_visible_escort_prompts(),
    }
}

/// Once a frame, from the mod's tick.
pub fn tick(now: u64) {
    tick_reply(now);
    if !KEYS_WORK.load(Ordering::Acquire) {
        return;
    }
    // Not kept while others are asked: they call `keys` with their own state in use.
    let Some((what, seen, last)) = *KEYS.lock().unwrap_or_else(|e| e.into_inner()) else { return };
    let mut seen = seen;
    if !hidden() {
        seen += now.saturating_sub(last.unwrap_or(now)).min(200);
    }
    let rows = crate::prompt::escort_rows_drawn();
    let moves = !matches!(what, Keys::Pole | Keys::Lap) || crate::move_row::drawn_or_not_wanted();
    let done = if hidden() {
        crate::is_scene_active()
    } else if rows == Some(true) && moves {
        tracing::info!("intimacy/notices: the game draws the keys of {what:?}");
        true
    } else if seen < ROWS_MS {
        false
    } else {
        if still(what) {
            tell_keys(what, rows == Some(true));
        }
        true
    };
    let mut k = KEYS.lock().unwrap_or_else(|e| e.into_inner());
    // Another one may have come.
    if k.is_some_and(|k| k.0 == what) {
        *k = (!done).then_some((what, seen, Some(now)));
        if done {
            KEYS_WORK.store(false, Ordering::Release);
        }
    }
}

fn tell_keys(what: Keys, rows: bool) {
    let text = keys_text(what, rows, crate::is_kbm_input_active(), &crate::move_row::hold());
    tracing::warn!("intimacy/notices: the game does not draw the keys of {what:?} (rows: {})", crate::prompt::escort_rows_why());
    crate::prompt::log_who_has_the_button();
    ask(Class::Keys, text, None);
}

/// `rows`: only the one for moving is missing. `hold`: the buttons held to move.
fn keys_text(what: Keys, rows: bool, kbm: bool, hold: &str) -> String {
    let moves = !kbm && matches!(what, Keys::Pole | Keys::Lap) && !hold.is_empty();
    if rows {
        return format!("Hold {hold} + sticks to move");
    }
    let [y, x, mut b] = [BTN_Y, BTN_X, BTN_B].map(|b| crate::keybinds::name_on_row(b, kbm));
    if kbm
        && matches!(what, Keys::Pole | Keys::Twerk)
        && crate::stop_box::instead()
        && let Some(key) = crate::stop_box::key_name()
    {
        b = key;
    }
    let mut t = match what {
        Keys::Pole => format!("{y}: next move, {x}: strip, {b}: stop"),
        Keys::Floor => format!("{y}: next dance, {x}: strip, {b}: finish"),
        Keys::Twerk => format!("{y}: next style, {x}: strip, {b}: stop"),
        Keys::Lap => format!("{y}: next move, {x}: VIP or strip, {b}: finish"),
        Keys::Client => format!("{y}: negotiate, {x}: wave him off"),
    };
    if moves {
        t += &format!(", {hold} + sticks: move");
    }
    t
}

// For the tests ----------------------------------------------------------------------------------

#[cfg(test)]
static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// What is said when the game does not draw the options of the pole.
#[cfg(test)]
pub fn sim_pole_keys(kbm: bool) -> String {
    keys_text(Keys::Pole, false, kbm, "")
}
/// Every line that was asked for, drawn or not.
#[cfg(test)]
pub fn sim_take() -> Vec<String> {
    std::mem::take(&mut *ASKED.lock().unwrap())
}
/// The one that is being painted or on the screen.
#[cfg(test)]
pub fn sim_now() -> Option<String> {
    state().now.as_ref().map(|n| n.item.text.clone())
}
#[cfg(test)]
pub fn sim_painted() -> bool {
    let s = state();
    s.waiting.iter().all(|i| i.balloon.as_ref().is_none_or(Balloon::ready)) && s.now.as_ref().is_none_or(|n| n.painted.is_some() || n.held.is_some() || n.failed)
}
/// The picture of a line that is over and VISE still has, or 0; and whether the script is asked for.
#[cfg(test)]
pub fn sim_leaving() -> (u64, bool) {
    let s = state();
    (if s.leaving { s.key } else { 0 }, WORK.load(Ordering::Acquire))
}
#[cfg(test)]
pub fn sim_waiting() -> usize {
    state().waiting.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_the_real_ones() {
        crate::keybinds::sim_vodka_icons();
        assert_eq!(keys_text(Keys::Pole, false, true, "RB"), "F: next move, Space: strip, R: stop");
        assert_eq!(keys_text(Keys::Pole, false, false, "RB"), "Y: next move, X: strip, B: stop, RB + sticks: move");
        assert_eq!(keys_text(Keys::Lap, true, false, "LB"), "Hold LB + sticks to move");
        assert_eq!(keys_text(Keys::Client, false, false, "RB"), "Y: negotiate, X: wave him off");
        assert_eq!(keys_text(Keys::Pole, false, false, ""), "Y: next move, X: strip, B: stop");
    }
}
