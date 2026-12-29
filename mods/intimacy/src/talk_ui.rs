//! Fork: how a talk looks: what she says at the bottom of the screen, the answers next to her, and in the flirt chat
//! four hearts over her head. It takes the place of the game's box with a title in every dialog of the mod.
//!
//! - The answers float beside the person they are about. When they cannot (nobody in front, she is off the screen or
//!   too close, no room, a car, the phone, or drawing fails) the same three are the game's own rows on the bottom right.
//!   When the game does not draw those either, they are drawn there. Never two of them at once.
//! - The key shown is the key read: E, C and R (or Backspace), or A, X and B. A key only counts while its answer is on
//!   screen, once it has been seen up there, and exactly one answer comes out of each question.
//! - `tick_frame` decides, on the game's main thread; `script_step` draws, from our script in ViceHook; `pump_locked`
//!   has the native rows and the objective bar, under the natives lock. The lock of `TALK` is never held while the game
//!   is called.
//! - What is drawn is painted beforehand on a thread of its own and shown once the game has the picture, all together.
//! - If nothing can be shown the question ends by itself, as "Not Now" or, in the chat, without counting as a no.
//! - Without VISE's subtitle the sentence is on the objective bar, and what was there is put back.
//!
//! The letters are Windows' own Bahnschrift and Segoe UI, by name, or the nearest one there is; nothing of the game's font is copied. The numbers of
//! VISE's subtitle calls and of the game's "world to screen" are from hot-cofvie 1.4.0 (GPL-3.0-or-later).

use std::ffi::{CStr, CString, c_void};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use crate::gamepad;
use crate::math::{Vec3, joaat32};
use crate::rva::*;
use crate::sprite::{self, Canvas, Font, Hook, Ink, N_DRAW, N_FRAME, N_IN_DICT, NOT_FOUND, OK, Part, Pen, SCALE, Sprite, UNAVAILABLE};

pub(crate) const N_ASPECT: u64 = 0xF9F0_FE6C_2064_1BA6; // GRAPHICS::GET_ASPECT_RATIO
const N_W2S: u64 = 0x3374_F139_34AF_2850; // GRAPHICS::GET_SCREEN_COORD_FROM_WORLD_COORD
const N_VISE_SAY: u64 = 0x5649_5345_5355_4231; // VISE: subtitle, whatever the game's setting
const N_VISE_CLEAR: u64 = 0x5649_5345_5355_4230;
const VISE_MAX_MS: u64 = 30_000;

const HEAD_BONE: u32 = 0x34C5_3E77;

/// Everything comes together: that long at most is waited for the picture.
const READY_MS: u64 = 500;
/// The game's rows have this long to be drawn, and ours after them.
const ROWS_MS: u64 = 1_200;
const DRAWN_MS: u64 = 700;
/// Floating answers become rows after this long without a good place, and float again after that long with one.
const BAD_MS: u64 = 250;
const GOOD_MS: u64 = 700;
/// Without our script, or a frame of ours, for this long it is not coming back in this question.
const DEAD_MS: u64 = 600;
/// What was drawn that long ago is still on the screen.
const SEEN_MS: u64 = 250;
/// On screen for this long before a key counts.
const SETTLE_MS: u64 = 150;
/// The other device has to be in use for this long.
const FOLLOW_MS: u64 = 250;
const FADE_MS: u64 = 140;
const TURN_MS: u64 = 110;
/// The sentence is shown some other way after this long.
const LINE_MS: u64 = 1_300;
/// A key that answered is held back until it is up, for this long at most.
const HOLD_MS: u64 = 2_000;
const RELEASE_AFTER_MS: u64 = 1_500;
/// The game may still draw a picture this long after our last sprite: VISE lets go of it when another one takes its name.
const REUSE_AFTER_MS: u64 = 300;
const HELP_MS: u64 = 60;
/// Her answer comes that soon after his, and the hearts stay meanwhile.
const LINGER_MS: u64 = 400;
/// After a yes at the first try the hearts fill one by one, that far apart.
const FILL_MS: u64 = 170;
/// What was said goes away softly, sentence and hearts as one.
const LEAVE_MS: u64 = 300;

const VK_BACK: i32 = 0x08;

// What is asked -----------------------------------------------------------------------------------

/// A question with two answers and a way out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    /// For the log.
    pub kind: &'static str,
    /// Who it is about, 0 for nobody.
    pub ped: usize,
    /// Said small above the sentence.
    pub name: Option<String>,
    pub line: String,
    /// Accept, option, leave: the order of the codes in `native_ui.rs`.
    pub options: [String; 3],
    /// May float beside `ped`.
    pub float: bool,
    /// Her interest, in the flirt chat.
    pub hearts: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Accept,
    Option,
    Leave,
    /// Nothing could be shown.
    NotShown,
}
const ANSWERS: [Answer; 3] = [Answer::Accept, Answer::Option, Answer::Leave];

/// What one of the hearts does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beat {
    None,
    Up,
    Down,
    /// From none to all of them, one by one.
    Fill,
}

/// Something said for a while, with nothing to answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Say {
    pub ped: usize,
    pub line: String,
    /// Its last sentence stands out.
    pub accent: bool,
    pub ms: u64,
    pub hearts: Option<(u8, Beat)>,
    /// It is one of the small lines (`notices.rs`) when it cannot be drawn here.
    pub must_tell: bool,
}

/// Top to bottom on the screen: option, accept, leave.
const ORDER: [usize; 3] = [1, 0, 2];
const KEYS: [i32; 3] = [b'E' as i32, b'C' as i32, b'R' as i32];
const PADS: [u32; 3] = [gamepad::BTN_A, gamepad::BTN_X, gamepad::BTN_B];

/// The buttons whose icon the game draws as our keys, or 0. Backspace when R has none.
fn icons(pad: bool) -> [u32; 3] {
    if pad {
        return PADS;
    }
    let mut b = KEYS.map(crate::focus::button_of);
    if b[2] == 0 {
        b[2] = crate::focus::button_of(VK_BACK);
    }
    b
}

/// What is down now, as accept, option and leave.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Input {
    pub keys: [bool; 3],
    pub pad: [bool; 3],
    pub kbm: bool,
    pub front: bool,
}

impl Input {
    pub fn read(key: impl Fn(i32) -> bool, button: impl Fn(u32) -> bool, kbm: bool, front: bool) -> Self {
        let mut keys = KEYS.map(&key);
        keys[2] |= key(VK_BACK);
        Self { keys, pad: PADS.map(button), kbm, front }
    }
}

// The state ---------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Wait,
    Float,
    /// The game's rows.
    List,
    /// The same, drawn by us.
    Drawn,
}

/// How the sentence is on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Via {
    None,
    Drawn,
    Vise(u32),
    Bar,
}

/// What our script last saw and did, in the question's own time.
#[derive(Clone, Copy, Debug, Default)]
struct Seen {
    ran: Option<u64>,
    /// Why there is no place beside her now, or none.
    spot: Option<Result<(), &'static str>>,
    /// The same with more room asked for.
    roomy: bool,
    /// Something that will not mend.
    broken: Option<&'static str>,
    float: Option<u64>,
    list: Option<u64>,
    line: Option<u64>,
}

struct Open {
    ask: Ask,
    /// Hers when it was asked: her place in memory may be somebody else's later.
    handle: Option<u32>,
    seq: u32,
    pic: Shown,
    /// How long it has been there, without the time it was hidden.
    age: u64,
    mode: Mode,
    mode_at: u64,
    bad: Option<u64>,
    good: Option<u64>,
    seen: Seen,
    /// The game drew the rows.
    rows_ok: Option<u64>,
    rows_from: Option<u64>,
    pad: bool,
    other: Option<u64>,
    visible: Option<u64>,
    up: [bool; 3],
    /// He has been able to read it at least once.
    shown: bool,
    via: Via,
    vise_at: u64,
}

struct Saying {
    say: Say,
    seq: u32,
    pic: Shown,
    age: u64,
    drawn: Option<u64>,
    ran: Option<u64>,
    /// It has been on the screen since then.
    from: Option<u64>,
    via: Via,
}

/// Which picture has the words of a question, or of what is said.
#[derive(Clone, Copy, Debug)]
struct Shown {
    pic: u32,
    /// The same words in another size, on their way. Until they are ready the others stay.
    next: Option<u32>,
    size: u8,
    /// `lang::stamp` of the words.
    lang: u32,
}

/// A question's sentence on the objective bar, and what was there.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Bar {
    Off,
    /// It did not take the sentence: nothing was touched.
    Refused,
    On(String, Option<Objective>),
}

struct Rows {
    /// Asked of the game: for which question, device.
    on: Option<(u32, bool)>,
    looks: [u8; 3],
    helped: u64,
}

struct Tail {
    pad: bool,
    down: [bool; 3],
    until: u64,
}

struct Talk {
    seq: u32,
    last: u64,
    ask: Option<Open>,
    say: Option<Saying>,
    rows: Rows,
    bar: Bar,
    tail: Option<Tail>,
    pics: [Pic; 2],
    marks: Pic,
    /// The picture drawn last: the next words go in the other one.
    front: usize,
    clear_vise: Option<u32>,
    /// The hearts between one round and the next: whose, how many, until when.
    linger: Option<(usize, u8, u64)>,
    follow: Follow,
    frame: Option<u32>,
    idle_from: u64,
    stats: Stats,
}

#[derive(Default)]
struct Stats {
    frames: u32,
    missed: u32,
    total_us: u64,
    max_us: u64,
}

static TALK: Mutex<Talk> = Mutex::new(Talk {
    seq: 0,
    last: 0,
    ask: None,
    say: None,
    rows: Rows { on: None, looks: [0; 3], helped: 0 },
    bar: Bar::Off,
    tail: None,
    pics: [Pic::NEW, Pic::NEW],
    marks: Pic::NEW,
    front: 0,
    clear_vise: None,
    linger: None,
    follow: Follow::NEW,
    frame: None,
    idle_from: 0,
    stats: Stats { frames: 0, missed: 0, total_us: 0, max_us: 0 },
});
static OPEN: AtomicBool = AtomicBool::new(false);
/// `pump_locked` has something to do or to take away.
static WORK: AtomicBool = AtomicBool::new(false);
static PUMPED: AtomicU64 = AtomicU64::new(0);
/// A painted picture waits for VISE.
static PENDING: AtomicBool = AtomicBool::new(false);
static STEPPED: AtomicU64 = AtomicU64::new(0);
/// The same, from the usual tick only.
/// The buttons held back from the game, and whether C and R are.
static HELD: AtomicU32 = AtomicU32::new(0);
static HELD_KEYS: AtomicU32 = AtomicU32::new(0);

fn talk() -> MutexGuard<'static, Talk> {
    TALK.lock().unwrap_or_else(|e| e.into_inner())
}

/// A question is open.
pub fn is_open() -> bool {
    OPEN.load(Ordering::Acquire)
}

/// Asks. False when a question is already open.
pub fn open(ask: Ask) -> bool {
    let mut t = talk();
    if t.ask.is_some() {
        return false;
    }
    let kbm = crate::is_kbm_input_active();
    t.seq += 1;
    let seq = t.seq;
    tracing::info!("intimacy/talk_ui: OPEN #{seq} kind={} ped={:#x} interest={:?} float={} pad={}", ask.kind, ask.ped, ask.hearts, ask.float, !kbm);
    if let Some(s) = t.say.take() {
        t.drop_via(s.via);
    }
    if t.follow.ped != ask.ped {
        t.follow = Follow { ped: ask.ped, ..Follow::NEW };
    }
    t.tail = None;
    OPEN.store(true, Ordering::Release);
    WORK.store(true, Ordering::Release);
    let words = Words::of_ask(&ask);
    t.ask = Some(Open {
        handle: entity_handle(ask.ped),
        ask,
        seq,
        pic: Shown { pic: seq, next: None, size: words.size, lang: words.lang },
        age: 0,
        mode: Mode::Wait,
        mode_at: 0,
        bad: None,
        good: None,
        seen: Seen::default(),
        rows_ok: None,
        rows_from: None,
        pad: !kbm,
        other: None,
        visible: None,
        up: [false; 3],
        shown: false,
        via: Via::None,
        vise_at: 0,
    });
    t.want_picture(seq, words);
    true
}

/// Says something for a while. A question that is open goes first, and then this is not said.
pub fn say(say: Say) {
    let mut t = talk();
    if t.ask.is_some() {
        return;
    }
    if let Some(s) = t.say.take() {
        t.drop_via(s.via);
    }
    t.seq += 1;
    let seq = t.seq;
    if t.follow.ped != say.ped {
        t.follow = Follow { ped: say.ped, ..Follow::NEW };
    }
    let words = Words::of_say(&say);
    t.say = Some(Saying { say, seq, pic: Shown { pic: seq, next: None, size: words.size, lang: words.lang }, age: 0, drawn: None, ran: None, from: None, via: Via::None });
    t.want_picture(seq, words);
}

/// Takes the question away without an answer, and what is being said too. False when there was no question.
pub fn close(why: &str) -> bool {
    let mut t = talk();
    if let Some(s) = t.say.take() {
        t.drop_via(s.via);
        t.idle_from = t.last;
    }
    t.end(why).is_some()
}

impl Talk {
    fn drop_via(&mut self, via: Via) {
        if let Via::Vise(h) = via {
            self.clear_vise = Some(h);
        }
    }

    fn end(&mut self, why: &str) -> Option<Open> {
        let o = self.ask.take()?;
        self.drop_via(o.via);
        self.idle_from = self.last;
        self.linger = o.ask.hearts.filter(|_| matches!(why, "accept" | "option")).map(|h| (o.ask.ped, h, self.last + LINGER_MS));
        let s = std::mem::take(&mut self.stats);
        tracing::info!(
            "intimacy/talk_ui: CLOSED #{} reason={why} mode={:?} after {} ms, line={:?}, {} frames drawn, {} missed, {} us each (longest {})",
            o.seq,
            o.mode,
            o.age,
            o.via,
            s.frames,
            s.missed,
            s.total_us / u64::from(s.frames.max(1)),
            s.max_us
        );
        OPEN.store(false, Ordering::Release);
        WORK.store(true, Ordering::Release);
        Some(o)
    }
}

/// Why nothing of ours is on the screen now. The time does not count meanwhile.
fn hidden(t: &Talk, front: bool) -> Option<&'static str> {
    if !front {
        return Some("another window");
    }
    match &t.ask {
        _ if is_game_paused() => Some("paused"),
        Some(_) => None,
        None => crate::strangers_photo::busy().then_some("the photo"),
    }
}
static FRONT: AtomicBool = AtomicBool::new(true);

// Deciding ----------------------------------------------------------------------------------------

/// Once per frame, from the mod's tick. True when this frame's keys answered a question: nothing else may use them.
pub fn tick_frame(now: u64, input: Input) -> bool {
    static PROBED: AtomicBool = AtomicBool::new(false);
    if !PROBED.swap(true, Ordering::Relaxed) {
        probe();
    }
    step(now.max(1), input)
}

/// Gets the script going before it is needed, and writes down what there is.
fn probe() {
    let hook = sprite::start();
    let knows = |n| hook.as_ref().is_ok_and(|h| h.knows(n));
    tracing::info!(
        "intimacy/talk_ui: PROBE subtitle={} sprite={} w2s={} pictures={} ({})",
        u8::from(knows(N_VISE_SAY) && knows(N_VISE_CLEAR)),
        u8::from(knows(N_DRAW) && knows(N_IN_DICT) && knows(N_FRAME)),
        u8::from(knows(N_W2S)),
        u8::from(crate::vise_phone::picture_api().is_some()),
        hook.err().unwrap_or_else(|| "ViceHook ready".to_owned())
    );
}

fn step(now: u64, input: Input) -> bool {
    STEPPED.store(now, Ordering::Release);
    FRONT.store(input.front, Ordering::Relaxed);
    if !OPEN.load(Ordering::Acquire) && HELD.load(Ordering::Relaxed) | HELD_KEYS.load(Ordering::Relaxed) == 0 {
        let mut t = talk();
        let dt = now.saturating_sub(t.last).min(100);
        t.last = now;
        t.follow_size();
        if t.say.is_some() {
            tick_say(&mut t, dt, input.front);
        }
        return false;
    }
    let rows_of = { talk().ask.as_ref().filter(|o| o.mode == Mode::List).map(|o| o.pad) };
    let native = rows_of.and_then(crate::prompt::talk_rows_now);
    let mut t = talk();
    let dt = now.saturating_sub(t.last).min(100);
    t.last = now;
    t.follow_size();
    let hidden = hidden(&t, input.front);
    let answer = if t.ask.is_some() { tick_ask(&mut t, dt, input, native, hidden) } else { None };
    if let Some(a) = answer {
        let pad = t.ask.as_ref().is_some_and(|o| o.pad);
        if a != Answer::NotShown {
            t.tail = Some(Tail { pad, down: if pad { input.pad } else { input.keys }, until: now + HOLD_MS });
        }
        t.end(match a {
            Answer::Accept => "accept",
            Answer::Option => "option",
            Answer::Leave => "leave",
            Answer::NotShown => "nothing can be shown",
        });
    }
    if t.ask.is_none() && t.say.is_some() {
        tick_say(&mut t, dt, input.front);
    }
    hold_back(&mut t, now, input);
    drop(t);
    if let Some(a) = answer {
        crate::native_ui::answered(a);
    }
    answer.is_some()
}

/// What the keys of the answers do in the game is held back while they are on the screen, floating or not, and until a
/// key that answered is up.
fn hold_back(t: &mut Talk, now: u64, input: Input) {
    let (pad, which) = if let Some(o) = &t.ask {
        (o.pad, if o.mode == Mode::Wait || !input.front { [false; 3] } else { [true; 3] })
    } else if let Some(tail) = &mut t.tail {
        let down = if tail.pad { input.pad } else { input.keys };
        for (d, now_down) in tail.down.iter_mut().zip(down) {
            *d &= now_down;
        }
        if now >= tail.until {
            tail.down = [false; 3];
        }
        (tail.pad, tail.down)
    } else {
        (false, [false; 3])
    };
    if t.ask.is_none() && which == [false; 3] {
        t.tail = None;
    }
    let buttons = PADS;
    // As with the focus rows: the buttons on a controller, C and R on the keyboard.
    let mask = if pad { (0..3).filter(|&i| which[i]).fold(0, |m, i| m | buttons[i]) } else { 0 };
    let keys = if pad { 0 } else { u32::from(which[1]) | u32::from(which[2]) << 1 };
    HELD.store(mask, Ordering::Release);
    HELD_KEYS.store(keys, Ordering::Release);
}

/// For `mandy_sink::hook_control_update`: the buttons and the keys to hold back in this frame.
pub fn held_back(now: u64) -> (u32, [Option<i32>; 2]) {
    if now.saturating_sub(STEPPED.load(Ordering::Acquire)) > 500 {
        return (0, [None; 2]);
    }
    let keys = HELD_KEYS.load(Ordering::Acquire);
    (HELD.load(Ordering::Acquire), [(keys & 1 != 0).then_some(KEYS[1]), (keys & 2 != 0).then_some(KEYS[2])])
}

/// Whether the answers may float now. `Err` says why not, and whether that is for good.
fn may_float(o: &Open, pic: PicState) -> Result<(), (&'static str, bool)> {
    if !o.ask.float || o.ask.ped == 0 {
        return Err(("nobody in front", true));
    }
    if let Some(why) = o.seen.broken {
        return Err((why, true));
    }
    if pic == PicState::Failed {
        return Err(("no picture", true));
    }
    if o.age.saturating_sub(o.seen.ran.unwrap_or(0)) > DEAD_MS {
        return Err(("our script does not run", true));
    }
    if is_cellphone_active() {
        return Err(("the phone", false));
    }
    if local_player_ped().is_none_or(|p| ped_current_vehicle(p).is_some()) || !is_ped_live(o.ask.ped) || ped_current_vehicle(o.ask.ped).is_some() {
        return Err(("in a car", false));
    }
    if entity_handle(o.ask.ped) != o.handle {
        return Err(("she is gone", true));
    }
    match o.seen.spot {
        None => Err(("not looked yet", false)),
        Some(Err(why)) => Err((why, false)),
        Some(Ok(())) => Ok(()),
    }
}

impl Open {
    fn go(&mut self, mode: Mode, why: &str) {
        tracing::info!("intimacy/talk_ui: MODE #{} {:?} -> {mode:?}: {why} (at {} ms)", self.seq, self.mode, self.age);
        self.mode = mode;
        self.mode_at = self.age;
        (self.bad, self.good) = (None, None);
        (self.rows_ok, self.rows_from) = (None, None);
        // A key held while they moved is no answer.
        self.visible = None;
        self.up = [false; 3];
    }
}

type Native = Option<[(crate::prompt::Row, bool); 3]>;

fn tick_ask(t: &mut Talk, dt: u64, input: Input, native: Native, hidden: Option<&'static str>) -> Option<Answer> {
    let seq = t.ask.as_ref()?.pic.pic;
    // The words and the marks: neither is any use alone.
    let pic = match (t.picture_of(seq).map_or(PicState::Failed, |p| p.state()), t.marks.state()) {
        (PicState::Ready, PicState::Ready) => PicState::Ready,
        (PicState::Failed, _) | (_, PicState::Failed) => PicState::Failed,
        _ => PicState::Coming,
    };
    let rows_asked = t.rows.on.is_some();
    let o = t.ask.as_mut()?;
    if hidden.is_some() {
        o.visible = None;
        o.up = [false; 3];
        return None;
    }
    o.age += dt;
    // The device in use.
    if input.kbm != o.pad {
        o.other = None;
    } else {
        let since = *o.other.get_or_insert(o.age);
        if o.age - since >= FOLLOW_MS {
            o.pad = !input.kbm;
            o.other = None;
            o.visible = None;
            o.up = [false; 3];
            (o.rows_ok, o.rows_from) = (None, None);
            if matches!(o.mode, Mode::List | Mode::Drawn) {
                o.mode_at = o.age;
            }
            tracing::info!("intimacy/talk_ui: INPUT #{} {}", o.seq, if o.pad { "kbm->pad" } else { "pad->kbm" });
        }
    }
    // Where the answers are.
    let float = may_float(o, pic);
    let age = o.age;
    match o.mode {
        Mode::Wait => match float {
            Ok(()) if pic == PicState::Ready => o.go(Mode::Float, "she is in view"),
            // Everything comes together, the sentence too.
            _ if pic == PicState::Coming && age < READY_MS => {}
            Err(("not looked yet", _)) if age < READY_MS => {}
            Ok(()) => o.go(Mode::List, "the picture is late"),
            Err((why, _)) => o.go(Mode::List, why),
        },
        Mode::Float => {
            let drew = o.seen.float.unwrap_or(0).max(o.mode_at);
            match float {
                Err((why, true)) => o.go(Mode::List, why),
                Err((why, false)) => {
                    let since = *o.bad.get_or_insert(age);
                    if age - since >= BAD_MS {
                        o.go(Mode::List, why);
                    }
                }
                Ok(()) if age - drew > DEAD_MS => {
                    o.seen.broken = Some("not drawn");
                    o.go(Mode::List, "not drawn");
                }
                Ok(()) => o.bad = None,
            }
        }
        Mode::List | Mode::Drawn => {
            let back = float.is_ok() && o.seen.roomy && pic == PicState::Ready;
            if !back {
                o.good = None;
            }
            if back && age - *o.good.get_or_insert(age) >= GOOD_MS {
                o.go(Mode::Float, "there is room beside her again");
            } else if o.mode == Mode::List {
                if native.is_some_and(|r| r.iter().all(|(r, _)| r.on && r.why == 0)) {
                    if o.rows_ok.is_none() {
                        tracing::info!("intimacy/talk_ui: ROWS #{} drawn in {} ms (pad={})", o.seq, age - o.mode_at, o.pad);
                    }
                    o.rows_from.get_or_insert(age);
                    o.rows_ok = Some(age);
                }
                let since = o.rows_ok.unwrap_or(0).max(o.mode_at);
                if o.rows_ok.is_none_or(|ok| age - ok > 120) {
                    o.rows_from = None;
                }
                if age - since > ROWS_MS {
                    let whys = native.map_or([0xFF; 3], |r| r.map(|(r, _)| r.why));
                    if pic == PicState::Ready && o.seen.ran.is_some_and(|r| age - r <= DEAD_MS) && o.seen.broken != Some("the game refused the sprite") {
                        tracing::warn!("intimacy/talk_ui: FALLBACK #{} the game does not draw the rows (why={whys:?}, asked={rows_asked})", o.seq);
                        o.go(Mode::Drawn, "the game does not draw the rows");
                    } else {
                        tracing::warn!("intimacy/talk_ui: FALLBACK #{} neither rows (why={whys:?}, asked={rows_asked}) nor drawing ({pic:?})", o.seq);
                        return Some(Answer::NotShown);
                    }
                }
            } else if age - o.seen.list.unwrap_or(0).max(o.mode_at) > DRAWN_MS {
                tracing::warn!("intimacy/talk_ui: FALLBACK #{} the drawn answers are gone", o.seq);
                return Some(Answer::NotShown);
            }
        }
    }
    // Only what he can see can be answered.
    let recent = |at: Option<u64>, o: &Open| at.is_some_and(|a| a >= o.mode_at && age - a <= SEEN_MS);
    let on_screen = match o.mode {
        Mode::Wait => false,
        Mode::Float => recent(o.seen.float, o),
        Mode::List => o.rows_from.is_some_and(|f| age - f >= 60),
        Mode::Drawn => recent(o.seen.list, o),
    };
    if !on_screen {
        o.visible = None;
        o.up = [false; 3];
        return None;
    }
    o.shown = true;
    let since = *o.visible.get_or_insert(age);
    let pressed = if o.pad { input.pad } else { input.keys };
    let mut hit = None;
    for i in 0..3 {
        let row = ORDER.iter().position(|&x| x == i).unwrap_or(i);
        let down = pressed[i] || (o.mode == Mode::List && native.is_some_and(|r| r[row].1));
        if !down {
            o.up[i] = true;
        } else if o.up[i] && age - since >= SETTLE_MS {
            hit = hit.or(Some(ANSWERS[i]));
        }
    }
    hit
}

fn tick_say(t: &mut Talk, dt: u64, front: bool) {
    let hidden = hidden(t, front);
    let Some(s) = t.say.as_mut() else { return };
    if hidden.is_some() {
        return;
    }
    s.age += dt;
    let on = s.drawn.is_some() || !matches!(s.via, Via::None | Via::Drawn);
    if on {
        s.from.get_or_insert(s.age);
    }
    let done = s.from.is_some_and(|f| s.age - f >= s.say.ms);
    // Our script tries VISE's subtitle first, when the picture does not come.
    let lost = !on && s.age >= LINE_MS + 300;
    if !done && !lost {
        return;
    }
    let s = t.say.take().unwrap();
    t.drop_via(s.via);
    t.idle_from = t.last;
    if lost && s.say.must_tell {
        tracing::warn!("intimacy/talk_ui: FALLBACK #{} the sentence cannot be drawn: a small line", s.seq);
        crate::notices::status(s.say.line);
    }
}

// The game's rows and the objective bar -----------------------------------------------------------

#[inline]
pub fn has_work(now: u64) -> bool {
    WORK.load(Ordering::Acquire) && now.saturating_sub(PUMPED.load(Ordering::Relaxed)) >= 8
}

/// Under the natives lock.
pub fn pump_locked(now: u64) {
    PUMPED.store(now, Ordering::Relaxed);
    struct Todo {
        seq: u32,
        rows: Option<([String; 3], [u32; 3], bool)>,
        bar: Option<String>,
    }
    let (todo, bar, held) = {
        let t = talk();
        let todo = t.ask.as_ref().map(|o| {
            // Not in the same frame as the last floating answers.
            let list = o.mode == Mode::List && o.age > o.mode_at;
            let line = o.via == Via::Bar;
            Todo {
                seq: o.seq,
                rows: list.then(|| (ORDER.map(|i| plain(&o.ask.options[i])), { let b = icons(o.pad); ORDER.map(|i| b[i]) }, o.pad)),
                bar: line.then(|| o.ask.line.clone()),
            }
        });
        (todo, t.bar.clone(), t.rows.on)
    };
    let want_bar = todo.as_ref().and_then(|w| w.bar.clone());
    match (&bar, want_bar) {
        (Bar::Off, Some(line)) => {
            let before = objective_now();
            let taken = set_native_objective_text(&line, 120_000);
            // When it does not, the answers say enough by themselves.
            tracing::info!("intimacy/talk_ui: SUBTITLE on the objective bar: taken={taken}, what was on it is known={}", before.is_some());
            talk().bar = if taken { Bar::On(line, before) } else { Bar::Refused };
        }
        (Bar::On(line, before), None) => {
            match before {
                Some(b) => put_back_objective(b),
                None => _ = drop_objective_text(line),
            }
            talk().bar = Bar::Off;
        }
        (Bar::Refused, None) => talk().bar = Bar::Off,
        _ => {}
    }
    let want = todo.as_ref().and_then(|w| w.rows.as_ref());
    let on = crate::prompt::set_talk_rows(want.map(|(t, b, p)| ([t[0].as_str(), t[1].as_str(), t[2].as_str()], *b, *p)));
    if let Some(on) = on {
        let rows = want.filter(|_| on).map(|(_, _, pad)| (todo.as_ref().map_or(0, |w| w.seq), *pad));
        let mut t = talk();
        if t.rows.on != rows {
            t.rows = Rows { on: rows, looks: [0; 3], helped: now };
        }
    }
    if let Some((_, pad)) = held.filter(|_| want.is_some()) {
        help_rows(now, pad);
    }
    let t = talk();
    if t.ask.is_none() && t.rows.on.is_none() && t.bar == Bar::Off {
        WORK.store(false, Ordering::Release);
    }
}

/// In a pause, from the main thread: the scripts' way to `pump_locked` is closed. Free otherwise.
pub fn pump_main() {
    if WORK.load(Ordering::Acquire) {
        crate::undress::with_natives_lock(|| pump_locked(crate::now_ms()));
    }
}

fn help_rows(now: u64, pad: bool) {
    let (due, mut looks) = {
        let t = talk();
        (now.saturating_sub(t.rows.helped) >= HELP_MS, t.rows.looks)
    };
    if !due {
        return;
    }
    let Some(rows) = crate::prompt::talk_rows_now(pad) else { return };
    for (i, (row, _)) in rows.into_iter().enumerate() {
        looks[i] = if row.why == 0 { 0 } else { looks[i].saturating_add(1) };
        if let Some(what) = crate::prompt::help_talk_row(i, pad, row, looks[i]) {
            looks[i] = 0;
            tracing::info!("intimacy/talk_ui: ROWS row {i} not drawn (why={}, {}): {what}", row.why, crate::prompt::why_hidden(row.why));
        }
    }
    let mut t = talk();
    t.rows.looks = looks;
    t.rows.helped = now;
}

// The words and the picture -----------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct Words {
    line: String,
    accent: bool,
    name: Option<String>,
    options: Option<[String; 3]>,
    /// Of the sentence, one of `SIZES`.
    size: u8,
    /// For the small lines at the side: no wider than `SIDE_W`, and what comes after a line break is only there if it fits.
    side: Option<Tint>,
    /// `lang::stamp` when they were put in that language.
    lang: u32,
}

/// What stands out in a small line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tint {
    #[default]
    None,
    /// The name it begins with, this many letters long.
    Name(usize),
    /// All of it: something went wrong.
    Error,
}

impl Words {
    fn of_ask(a: &Ask) -> Self {
        let options = Some(ORDER.map(|i| plain(&painted(&a.options[i]))));
        Self { line: painted(&a.line), accent: false, name: a.name.as_deref().map(painted), options, size: text_size() as u8, side: None, lang: crate::lang::stamp() }
    }
    fn of_say(s: &Say) -> Self {
        Self { line: painted(&s.line), accent: s.accent, name: None, options: None, size: text_size() as u8, side: None, lang: crate::lang::stamp() }
    }
}

/// In the language of the mod. Everything else here has the English.
fn painted(en: &str) -> String {
    crate::lang::text(crate::lang::Way::Painted, en).into_owned()
}

/// An answer as it is written on the screen: a reply loses the quotes round it.
fn plain(text: &str) -> String {
    let t = text.trim();
    t.strip_prefix('"').and_then(|t| t.strip_suffix('"')).filter(|t| !t.contains('"')).unwrap_or(t).to_owned()
}

const WHITE: [u8; 3] = [255, 255, 255];
const SPEECH: [u8; 3] = [230, 223, 240];
const PINK: [u8; 3] = [255, 140, 192];
const AMBER: [u8; 3] = [255, 190, 92];

/// "Text Size": how big the sentence at the bottom is. The answers and the hearts are always the same.
const SIZES: [f32; 4] = [0.6, 0.8, 1.0, 1.2];
const NORMAL: u8 = 1;
static TEXT_SIZE: AtomicU8 = AtomicU8::new(NORMAL);

pub fn text_size() -> usize {
    TEXT_SIZE.load(Ordering::Relaxed).into()
}

/// The same as a share of "Normal".
pub(crate) fn text_scale() -> f32 {
    SIZES[text_size()] / SIZES[usize::from(NORMAL)]
}

/// What is on the screen changes with it at once.
pub fn set_text_size(i: usize) {
    TEXT_SIZE.store(if i < SIZES.len() { i as u8 } else { NORMAL }, Ordering::Relaxed);
}

const LINE_W: f32 = 1_240.0;
/// Of the small lines, so that the middle of the screen stays free.
const SIDE_W: f32 = 760.0;
/// These two are of the size 1.0.
const LINE_H: f32 = 44.5;
const NAME_H: f32 = 32.0;
const LINE_BOTTOM: f32 = 74.0;
const TEXT_W: f32 = 470.0;
const TEXT_H: f32 = 32.5;
const ICON: f32 = 50.0;
const ICON_GAP: f32 = 14.0;
const ROW_GAP: f32 = 14.0;
/// Room for the shadow round everything that is painted.
pub(crate) const EDGE: f32 = 8.0;

/// Where things are in the picture, without their edge.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Layout {
    pub line: Part,
    /// Texts of the answers, top to bottom.
    rows: [Part; 3],
}

pub(crate) struct Painted {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    pub at: Layout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PicState {
    Coming,
    Ready,
    Failed,
}

/// One of our pictures in VISE.
struct Pic {
    seq: u32,
    painted: Option<Painted>,
    failed: bool,
    /// What VISE holds: key and size.
    held: Option<(u64, (u32, u32))>,
    /// `held` is of `seq`, and the game has it.
    fresh: bool,
    ready: bool,
    at: Layout,
    /// When `held` was last drawn.
    drawn: u64,
}

impl Pic {
    const NEW: Self = Self { seq: 0, painted: None, failed: false, held: None, fresh: false, ready: false, at: Layout { line: Part { x: 0.0, y: 0.0, w: 0.0, h: 0.0 }, rows: [Part { x: 0.0, y: 0.0, w: 0.0, h: 0.0 }; 3] }, drawn: 0 };

    fn state(&self) -> PicState {
        if self.failed {
            PicState::Failed
        } else if self.ready {
            PicState::Ready
        } else {
            PicState::Coming
        }
    }
}

const NAMES: [(&CStr, &str); 3] = [(c"visf.talk.a", "visf.talk.a"), (c"visf.talk.b", "visf.talk.b"), (c"visf.talk.marks", "visf.talk.marks")];
const MARKS: usize = 2;
const MARKS_SEQ: u32 = 1;
static MARKS_LANG: AtomicU32 = AtomicU32::new(0);

impl Talk {
    fn pic(&mut self, i: usize) -> &mut Pic {
        if i == MARKS { &mut self.marks } else { &mut self.pics[i] }
    }
    fn picture_of(&self, seq: u32) -> Option<&Pic> {
        self.pics.iter().find(|p| p.seq == seq)
    }

    /// "Text Size" or the language was changed with words on the screen: the same ones are painted again.
    fn follow_size(&mut self) {
        let (size, lang) = (text_size() as u8, crate::lang::stamp());
        let old = |p: &Shown| p.size != size || p.lang != lang;
        let again = if let Some(o) = &self.ask {
            old(&o.pic).then(|| (Words::of_ask(&o.ask), o.pic))
        } else {
            self.say.as_ref().filter(|s| old(&s.pic)).map(|s| (Words::of_say(&s.say), s.pic))
        };
        let Some((words, mut now)) = again else { return };
        (now.size, now.lang) = (words.size, words.lang);
        if let Some(at) = self.pics.iter().position(|p| p.seq == now.pic).filter(|&i| !self.pics[i].failed) {
            self.seq += 1;
            if self.pics[at].ready {
                // The new one goes in the other place.
                self.front = at;
                now.next = Some(self.seq);
            } else {
                (now.pic, now.next) = (self.seq, None);
            }
            self.want_picture(self.seq, words);
        }
        self.set_shown(now);
    }
    fn set_shown(&mut self, to: Shown) {
        if let Some(o) = &mut self.ask {
            o.pic = to;
        } else if let Some(s) = &mut self.say {
            s.pic = to;
        }
    }
    /// The picture to draw: the one in the new size as soon as the game has it.
    fn shown(&mut self) -> Option<u32> {
        let mut p = self.ask.as_ref().map(|o| o.pic).or(self.say.as_ref().map(|s| s.pic))?;
        if let Some(next) = p.next {
            match self.picture_of(next).map_or(PicState::Failed, Pic::state) {
                PicState::Coming => return Some(p.pic),
                PicState::Ready => p.pic = next,
                PicState::Failed => {}
            }
            p.next = None;
            self.set_shown(p);
        }
        Some(p.pic)
    }

    /// Has the picture for `seq` painted, beside the one on the screen.
    fn want_picture(&mut self, seq: u32, words: Words) {
        if crate::vise_phone::picture_api().is_none() || sprite::start().is_err() {
            for p in &mut self.pics {
                p.seq = 0;
            }
            tracing::info!("intimacy/talk_ui: nothing can be drawn here (no VISE or no ViceHook)");
            return;
        }
        let i = 1 - self.front;
        let p = &mut self.pics[i];
        *p = Pic { seq, held: p.held, drawn: p.drawn, ..Pic::NEW };
        paint_later(i, seq, move || paint(&words));
        // Its words are painted again in another language.
        let lang = MARKS_LANG.swap(crate::lang::stamp(), Ordering::Relaxed);
        if self.marks.seq == 0 || self.marks.failed || lang != crate::lang::stamp() {
            self.marks = Pic { seq: MARKS_SEQ, held: self.marks.held, ..Pic::NEW };
            paint_later(MARKS, MARKS_SEQ, paint_marks);
        }
    }
}

fn paint_later(i: usize, seq: u32, job: impl FnOnce() -> Result<Painted, String> + Send + 'static) {
    let work = move || {
        let begun = Instant::now();
        let done = job();
        let mut t = talk();
        let p = t.pic(i);
        if p.seq != seq {
            return;
        }
        match done {
            Ok(d) => {
                tracing::info!("intimacy/talk_ui: painted {} {}x{} in {} ms", NAMES[i].1, d.w, d.h, begun.elapsed().as_millis());
                p.painted = Some(d);
                PENDING.store(true, Ordering::Release);
            }
            Err(why) => {
                tracing::warn!("intimacy/talk_ui: FALLBACK {} cannot be painted: {why}", NAMES[i].1);
                p.failed = true;
            }
        }
    };
    if std::thread::Builder::new().name("intimacy-talk".into()).spawn(work).is_err() {
        // The caller has the lock: the timeouts take it from here.
        tracing::warn!("intimacy/talk_ui: no painting thread");
    }
}

/// The first of `names` that Windows really has.
pub(crate) fn pick(what: &str, names: &[&'static str], size: f32, weight: i32) -> &'static str {
    let found = names.iter().copied().find(|&n| Pen::new(&[Font::new(n, size, weight)]).is_ok_and(|p| p.is(0, n)));
    tracing::info!("intimacy/talk_ui: {what} written in {}", found.unwrap_or("Arial"));
    found.unwrap_or("Arial")
}

/// The condensed letters of the answers.
pub(crate) fn narrow() -> Font {
    if let Some(name) = sprite::chinese_now() {
        return Font::new(name, 29.0, 700);
    }
    static NAME: OnceLock<&'static str> = OnceLock::new();
    let names = ["Bahnschrift SemiBold Condensed", "Bahnschrift Condensed", "Arial Narrow"];
    Font::new(NAME.get_or_init(|| pick("the answers are", &names, 29.0, 700)), 29.0, 700)
}

/// The letters of the sentence.
pub(crate) fn plain_letters() -> Font {
    if let Some(name) = sprite::chinese_now() {
        return Font::new(name, 33.0, 600);
    }
    static NAME: OnceLock<&'static str> = OnceLock::new();
    let names = ["Segoe UI Semibold", "Segoe UI Variable Text Semibold", "Segoe UI", "Segoe UI Variable Text", "Verdana"];
    Font::new(NAME.get_or_init(|| pick("the sentence is", &names, 33.0, 600)), 33.0, 600)
}

/// A soft dark edge, then the text itself.
fn shadowed(cv: &mut Canvas, ink: &Ink, x: f32, cy: f32, c: [u8; 3]) {
    let (x0, y0) = ((x * SCALE).round() as i32, (cy * SCALE - ink.h as f32 / 2.0).round() as i32);
    const NEAR: [(i32, i32, f32); 13] = [
        (-2, 0, 0.30), (2, 0, 0.30), (0, -2, 0.30), (0, 2, 0.30), (-2, -2, 0.2), (2, -2, 0.2), (-2, 2, 0.2), (2, 2, 0.2),
        (0, 4, 0.30), (-3, 5, 0.14), (3, 5, 0.14), (0, 7, 0.12), (0, -4, 0.1),
    ];
    let lit: Vec<(i32, i32, f32)> = ink
        .cover
        .iter()
        .enumerate()
        .filter(|(_, v)| **v != 0)
        .map(|(i, &v)| ((i % ink.w) as i32, (i / ink.w) as i32, f32::from(v) / 255.0))
        .collect();
    for (dx, dy, a) in NEAR {
        for &(px, py, v) in &lit {
            if let (Ok(x), Ok(y)) = (usize::try_from(x0 + px + dx), usize::try_from(y0 + py + dy)) {
                cv.blend(x, y, [0, 0, 0], a * v);
            }
        }
    }
    for &(px, py, v) in &lit {
        if let (Ok(x), Ok(y)) = (usize::try_from(x0 + px), usize::try_from(y0 + py)) {
            cv.blend(x, y, c, v);
        }
    }
}

/// What is painted at once: a word, or a letter of Chinese.
struct Bit {
    text: String,
    colour: [u8; 3],
    /// With a space before it.
    gap: bool,
}

/// Words with their colours: what is between quotes is hers, and gets the curved ones.
fn colours(line: &str, accent: bool) -> Vec<Bit> {
    const ENDS: [char; 6] = ['.', '!', '?', '。', '！', '？'];
    let mut out = Vec::new();
    let mut inside = false;
    let last = if accent {
        line.trim_end().trim_end_matches(ENDS).char_indices().rfind(|c| ENDS.contains(&c.1)).map_or(usize::MAX, |(i, c)| i + c.len_utf8())
    } else {
        usize::MAX
    };
    let mut at = 0;
    for word in line.split(' ') {
        // For each letter, where it is in the line and whether it is said.
        let mut letters = Vec::new();
        let mut w = String::new();
        for (i, c) in word.char_indices() {
            letters.push((at + i, inside || c == '"'));
            if c == '"' {
                w.push(if inside { '\u{201D}' } else { '\u{201C}' });
                inside = !inside;
            } else {
                w.push(c);
            }
        }
        let mut letters = letters.into_iter();
        for (i, (_, text)) in crate::lang::words(&w).into_iter().enumerate() {
            let Some((from, said)) = letters.next() else { break };
            letters.by_ref().take(text.chars().count() - 1).for_each(drop);
            let colour = if said { SPEECH } else if from >= last { PINK } else { WHITE };
            out.push(Bit { text: text.to_owned(), colour, gap: i == 0 });
        }
        at += word.len() + 1;
    }
    out
}

/// Breaks words as wide as `widths`, each with its gap before it, into lines of at most `max`.
fn wrap(widths: &[f32], gaps: &[f32], max: f32) -> Vec<std::ops::Range<usize>> {
    let mut lines = Vec::new();
    let (mut from, mut w) = (0, 0.0);
    for (i, &ww) in widths.iter().enumerate() {
        if i != from && w + gaps[i] + ww > max {
            lines.push(from..i);
            (from, w) = (i, ww);
        } else {
            w += if i == from { ww } else { gaps[i] + ww };
        }
    }
    if from < widths.len() {
        lines.push(from..widths.len());
    }
    lines
}

/// The same number of lines, but no word left alone on the last one.
fn even(widths: &[f32], gaps: &[f32], max: f32) -> Vec<std::ops::Range<usize>> {
    let mut best = wrap(widths, gaps, max);
    let n = best.len();
    let mut at = max;
    while n > 1 && at > max * 0.55 {
        at -= 10.0;
        let lines = wrap(widths, gaps, at);
        if lines.len() != n || widths.iter().any(|w| *w > at) {
            break;
        }
        best = lines;
    }
    best
}

fn width_of(widths: &[f32], gaps: &[f32]) -> f32 {
    widths.iter().sum::<f32>() + gaps.iter().skip(1).sum::<f32>()
}

/// One line in the letters of the sentence, at the size "Normal" whatever the setting.
pub(crate) fn paint_line(text: &str, tint: Tint) -> Result<Painted, String> {
    paint(&Words { line: text.into(), accent: false, name: None, options: None, size: NORMAL, side: Some(tint), lang: 0 })
}

fn paint(words: &Words) -> Result<Painted, String> {
    let k = SIZES[usize::from(words.size)];
    let (line_step, name_step) = (LINE_H * k, NAME_H * k);
    // The name over the sentence has the letters of the answers in the size of the sentence.
    let pen = Pen::new(&[plain_letters().times(k), narrow(), narrow().times(k)])?;
    // The sentence.
    let (line, below) = words.line.split_once('\n').unwrap_or((&words.line, ""));
    let mut parts = if line.is_empty() { Vec::new() } else { colours(line, words.accent) };
    let first = parts.len();
    if !below.is_empty() {
        parts.extend(colours(below, false));
    }
    match words.side.unwrap_or_default() {
        Tint::None => {}
        Tint::Name(n) => {
            let mut left = n;
            for b in &mut parts {
                if left < b.text.len() {
                    break;
                }
                left = left.saturating_sub(b.text.len() + 1);
                b.colour = PINK;
                if left == 0 {
                    break;
                }
            }
        }
        Tint::Error => parts.iter_mut().for_each(|p| p.colour = AMBER),
    }
    let inks = parts.iter().map(|b| pen.ink(&b.text, 0)).collect::<Result<Vec<_>, _>>()?;
    let space = pen.ink(" ", 0)?.units();
    let widths: Vec<f32> = inks.iter().map(Ink::units).collect();
    let gaps: Vec<f32> = parts.iter().map(|b| if b.gap { space } else { 0.0 }).collect();
    let lines = if words.side.is_some() {
        let mut lines = even(&widths[..first], &gaps[..first], SIDE_W);
        if first < widths.len() && width_of(&widths[first..], &gaps[first..]) <= SIDE_W {
            lines.push(first..widths.len());
        }
        lines
    } else {
        wrap(&widths, &gaps, LINE_W)
    };
    pen.space(1);
    let name = words.name.as_deref().map(|n| pen.ink(&n.to_uppercase(), 2)).transpose()?;
    let name_h = if name.is_some() { name_step } else { 0.0 };
    let line_w = lines.iter().map(|r| width_of(&widths[r.clone()], &gaps[r.clone()])).chain(name.as_ref().map(Ink::units)).fold(0.0, f32::max);
    let line_h = name_h + lines.len() as f32 * line_step;
    // The answers.
    let mut rows = Vec::new();
    for text in words.options.iter().flatten() {
        let text = text.to_uppercase();
        let bits = crate::lang::words(&text);
        let inks = bits.iter().map(|b| pen.ink(b.1, 1)).collect::<Result<Vec<_>, _>>()?;
        let gap = pen.ink(" ", 1)?.units();
        let gaps: Vec<f32> = bits.iter().map(|b| if b.0 { gap } else { 0.0 }).collect();
        let widths: Vec<f32> = inks.iter().map(Ink::units).collect();
        let lines = even(&widths, &gaps, TEXT_W);
        rows.push((inks, widths, gaps, lines));
    }
    let row_w = rows.iter().flat_map(|(_, w, g, l)| l.iter().map(move |r| width_of(&w[r.clone()], &g[r.clone()]))).fold(0.0, f32::max);
    let rows_h: f32 = rows.iter().map(|r| r.3.len() as f32 * TEXT_H + EDGE * 2.0).sum();
    let mut cv = Canvas::new(line_w.max(row_w) + EDGE * 2.0, line_h + EDGE * 2.0 + rows_h);
    let part = |y: f32, w: f32, h: f32| Part { x: 0.0, y: y * SCALE, w: (w + EDGE * 2.0) * SCALE, h: (h + EDGE * 2.0) * SCALE };
    let mut at = Layout::default();
    if line_h > 0.0 {
        at.line = part(0.0, line_w, line_h);
        if let Some(n) = &name {
            shadowed(&mut cv, n, EDGE + (line_w - n.units()) / 2.0, EDGE + name_step / 2.0, WHITE);
        }
        for (k, r) in lines.into_iter().enumerate() {
            // At the side each line ends at the same place.
            let mut x = EDGE + (line_w - width_of(&widths[r.clone()], &gaps[r.clone()])) / if words.side.is_some() { 1.0 } else { 2.0 };
            for i in r {
                shadowed(&mut cv, &inks[i], x, EDGE + name_h + (k as f32 + 0.5) * line_step, parts[i].colour);
                x += widths[i] + gaps.get(i + 1).copied().unwrap_or(0.0);
            }
        }
    }
    let mut top = line_h + EDGE * 2.0;
    for (n, (inks, widths, gaps, lines)) in rows.into_iter().enumerate() {
        let h = lines.len() as f32 * TEXT_H;
        let w = lines.iter().map(|r| width_of(&widths[r.clone()], &gaps[r.clone()])).fold(0.0, f32::max);
        at.rows[n] = part(top, w, h);
        for (k, r) in lines.into_iter().enumerate() {
            let mut x = EDGE;
            for i in r {
                shadowed(&mut cv, &inks[i], x, top + EDGE + (k as f32 + 0.5) * TEXT_H, WHITE);
                x += widths[i] + gaps.get(i + 1).copied().unwrap_or(0.0);
            }
        }
        top += h + EDGE * 2.0;
    }
    Ok(Painted { w: cv.w as u32, h: cv.h as u32, rgba: cv.px, at })
}

// The hearts and the keys -------------------------------------------------------------------------

/// Each in a square of its own on one strip.
const MARK: f32 = 116.0;
const FULL_HEART: usize = 0;
const EMPTY_HEART: usize = 1;
const BIG_HEART: usize = 2;
const BROKEN_HEART: usize = 3;
/// Accept, option and leave, for the keyboard and then for a controller.
const FIRST_KEY: usize = 4;
const TAG_AT: usize = 10;
const TAG_W: f32 = 260.0;
const HEART: (f32, f32) = (52.0, 50.0);
const HEART_GAP: f32 = 9.0;
const HEART_BIG: f32 = 1.32;

/// The heart of the drawing, as a closed line.
fn heart() -> Vec<(f32, f32)> {
    let mut p = vec![(26.0, 47.0)];
    let mut curve = |a: (f32, f32), b: (f32, f32), c: (f32, f32), d: (f32, f32)| {
        for i in 1..=14 {
            let t = i as f32 / 14.0;
            let u = 1.0 - t;
            let f = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
            p.push((f(a.0, b.0, c.0, d.0), f(a.1, b.1, c.1, d.1)));
        }
    };
    curve((26.0, 47.0), (10.0, 35.0), (2.0, 26.0), (2.0, 15.0));
    curve((2.0, 15.0), (2.0, 7.0), (8.0, 2.0), (15.0, 2.0));
    curve((15.0, 2.0), (20.0, 2.0), (24.0, 5.0), (26.0, 9.0));
    curve((26.0, 9.0), (28.0, 5.0), (32.0, 2.0), (37.0, 2.0));
    curve((37.0, 2.0), (44.0, 2.0), (50.0, 7.0), (50.0, 15.0));
    curve((50.0, 15.0), (50.0, 26.0), (42.0, 35.0), (26.0, 47.0));
    p
}

/// How far a point is from a line, and whether a closed one goes round it.
fn from_line(p: &[(f32, f32)], (x, y): (f32, f32)) -> (f32, bool) {
    let (mut best, mut inside) = (f32::MAX, false);
    for w in p.windows(2) {
        let ((ax, ay), (bx, by)) = (w[0], w[1]);
        let (dx, dy) = (bx - ax, by - ay);
        let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
        best = best.min((x - ax - dx * t).hypot(y - ay - dy * t));
        if (ay > y) != (by > y) && x < ax + (y - ay) / dy * dx {
            inside = !inside;
        }
    }
    (best, inside)
}

fn gradient(t: f32) -> [u8; 3] {
    let (a, b, k) = if t < 0.55 { ([255.0, 61.0, 154.0], [255.0, 92.0, 124.0], t / 0.55) } else { ([255.0, 92.0, 124.0], [255.0, 161.0, 74.0], (t - 0.55) / 0.45) };
    std::array::from_fn(|i| {
        let (a, b): ([f32; 3], [f32; 3]) = (a, b);
        (a[i] + (b[i] - a[i]) * k.clamp(0.0, 1.0)) as u8
    })
}

fn paint_heart(cv: &mut Canvas, tile: usize, full: bool, scale: f32, broken: bool) {
    let line = heart();
    let crack = [(27.0, 9.0), (21.0, 20.0), (30.0, 25.0), (23.0, 38.0)];
    let (sin, cos) = if broken { (-9f32).to_radians().sin_cos() } else { (0.0, 1.0) };
    let side = (MARK * SCALE) as usize;
    for py in 0..side {
        for px in 0..side {
            // From the middle of the tile to the heart's own units.
            let (dx, dy) = ((px as f32 + 0.5) / SCALE - MARK / 2.0, (py as f32 + 0.5) / SCALE - MARK / 2.0);
            let at = |dx: f32, dy: f32| ((dx * cos + dy * sin) / scale + HEART.0 / 2.0, (dy * cos - dx * sin) / scale + HEART.1 / 2.0);
            let p = at(dx, dy);
            let (d, inside) = from_line(&line, p);
            let d = if inside { -d } else { d } * scale;
            if d > 34.0 {
                continue;
            }
            let x = tile * side + px;
            // Shadow or glow, then the inside, then the white edge.
            let (ds, ins) = from_line(&line, at(dx, dy - 3.0));
            let ds = if ins { 0.0 } else { ds * scale };
            // Not below an empty one, which is seen through.
            let below = if full { 1.0 } else { (0.5 + d * SCALE).clamp(0.0, 1.0) };
            cv.blend(x, py, [0, 0, 0], 0.55 * below * (-(ds / 4.0).powi(2)).exp());
            if scale > 1.0 {
                cv.blend(x, py, [255, 79, 160], 0.75 * (-(d.max(0.0) / 11.0).powi(2)).exp());
            }
            let cover = |d: f32| (0.5 - d * SCALE).clamp(0.0, 1.0);
            if full {
                cv.blend(x, py, gradient((p.1 - 2.0) / 45.0), cover(d));
            } else {
                cv.blend(x, py, [12, 8, 20], 0.6 * cover(d));
            }
            cv.blend(x, py, WHITE, if full { 1.0 } else { 0.6 } * cover(d.abs() - 1.5 * scale));
            if broken {
                cv.blend(x, py, WHITE, cover(from_line(&crack, p).0 - 1.5));
            }
        }
    }
}

fn paint_marks() -> Result<Painted, String> {
    let mut cv = Canvas::new(MARK * TAG_AT as f32 + TAG_W + EDGE * 2.0, MARK);
    paint_heart(&mut cv, FULL_HEART, true, 1.0, false);
    paint_heart(&mut cv, EMPTY_HEART, false, 1.0, false);
    paint_heart(&mut cv, BIG_HEART, true, HEART_BIG, false);
    paint_heart(&mut cv, BROKEN_HEART, false, 1.0, true);
    let pen = Pen::new(&[Font::new("Bahnschrift", 23.0, 700), narrow()])?;
    let keys: [(&str, Option<[u8; 3]>); 6] =
        [("E", None), ("C", None), ("R", None), ("A", Some([95, 211, 95])), ("X", Some([74, 163, 255])), ("B", Some([255, 90, 90]))];
    let c = MARK / 2.0;
    for (i, (letter, colour)) in keys.into_iter().enumerate() {
        let x = (FIRST_KEY + i) as f32 * MARK + c;
        for (grow, a) in [(4.0, 0.10), (2.5, 0.14), (1.0, 0.18)] {
            let r = ICON / 2.0 + grow;
            cv.round_box(x - r, c - r + 2.0, r * 2.0, r * 2.0, r, [0, 0, 0], a);
        }
        let ring = |cv: &mut Canvas, r: f32, c0: [u8; 3], a: f32| cv.round_box(x - r, c - r, r * 2.0, r * 2.0, r, c0, a);
        ring(&mut cv, 25.0, [190, 190, 194], 0.80);
        ring(&mut cv, 22.0, [98, 98, 104], 0.94);
        match colour {
            None => cv.round_box(x - 16.0, c - 16.0, 32.0, 32.0, 6.0, WHITE, 1.0),
            Some(col) => {
                ring(&mut cv, 16.0, col, 1.0);
                ring(&mut cv, 13.5, [23, 24, 27], 1.0);
            }
        }
        let ink = pen.ink(letter, 0)?;
        cv.text(&ink, x - ink.units() / 2.0, c, colour.unwrap_or([17, 17, 17]));
    }
    pen.space(1);
    let tag = pen.ink(&painted("SHE'S INTO YOU"), 1)?;
    let tag_w = tag.units().min(TAG_W);
    shadowed(&mut cv, &tag, MARK * TAG_AT as f32 + EDGE, c, WHITE);
    let at = Layout {
        line: Part { x: MARK * TAG_AT as f32 * SCALE, y: (c - TEXT_H / 2.0 - EDGE) * SCALE, w: (tag_w + EDGE * 2.0) * SCALE, h: (TEXT_H + EDGE * 2.0) * SCALE },
        ..Layout::default()
    };
    Ok(Painted { w: cv.w as u32, h: cv.h as u32, rgba: cv.px, at })
}

// Where it goes -----------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Left,
    Right,
}

/// What of the world matters for the place, in units of a screen 1080 high.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    w: f32,
    head: (f32, f32),
    /// Units to a metre where she is.
    metre: f32,
    /// The middle of the player's body, when he is on the screen.
    him: Option<f32>,
    hearts: bool,
    /// Top of the sentence.
    line_top: f32,
}

const BORDER: f32 = 40.0;
const TOO_CLOSE: f32 = 700.0;
const TOO_CLOSE_AGAIN: f32 = 600.0;

/// How far over her head the hearts are: their bottom.
fn hearts_bottom(v: &View) -> f32 {
    (v.head.1 - (0.24 * v.metre).max(26.0)).clamp(HEART.1 + 20.0 + 34.0, 900.0)
}

/// Top left corner of answers of size `size`, on the side with more room: chest high, beside her, over nothing of hers.
/// It stays on the side it has while it fits. `roomy` asks for more than is needed.
fn place(v: &View, size: (f32, f32), now: Option<Side>, roomy: bool) -> Result<(f32, f32, Side), &'static str> {
    let (border, close) = if roomy { (BORDER + 40.0, TOO_CLOSE_AGAIN) } else { (BORDER, TOO_CLOSE) };
    if v.metre > close {
        return Err("she is too close");
    }
    if !(border..=v.w - border).contains(&v.head.0) || !(0.0..=1_000.0).contains(&v.head.1) {
        return Err("she is off the screen");
    }
    let off = aside(v);
    let mut top = v.head.1 + 0.40 * v.metre - size.1 / 2.0;
    if v.hearts {
        top = top.max(hearts_bottom(v) + 10.0);
    }
    top = top.max(BORDER);
    let floor = v.line_top - 16.0;
    if top + size.1 > floor {
        top = floor - size.1;
        if top < BORDER.max(if v.hearts { hearts_bottom(v) + 10.0 } else { 0.0 }) {
            return Err("no room above the sentence");
        }
    }
    // Free width on each side, up to his body if he is there.
    let room = |side: Side, him: Option<f32>| {
        let near = 0.30 * v.metre;
        match side {
            Side::Right => him.filter(|h| *h > v.head.0).map_or(v.w - border, |h| (h - near).min(v.w - border)) - (v.head.0 + off),
            Side::Left => v.head.0 - off - him.filter(|h| *h <= v.head.0).map_or(border, |h| (h + near).max(border)),
        }
    };
    let pick = |him: Option<f32>| {
        let (l, r) = (room(Side::Left, him), room(Side::Right, him));
        let fits = |s| (if s == Side::Left { l } else { r }) >= size.0;
        now.filter(|&s| fits(s)).or_else(|| {
            let best = if r >= l { Side::Right } else { Side::Left };
            fits(best).then_some(best)
        })
    };
    // Over his back when there is no other way.
    let side = pick(v.him).or_else(|| pick(None)).ok_or("no room beside her")?;
    Ok((beside(v, side, size.0), top, side))
}

/// How far from the middle of her head the answers begin.
fn aside(v: &View) -> f32 {
    (0.36 * v.metre).clamp(70.0, 260.0)
}

/// Left edge of answers `width` wide on `side` of her.
fn beside(v: &View, side: Side, width: f32) -> f32 {
    if side == Side::Right { v.head.0 + aside(v) } else { v.head.0 - aside(v) - width }
}

/// What moves from frame to frame.
#[derive(Clone, Copy, Debug)]
struct Follow {
    ped: usize,
    head: Option<Vec3>,
    at: u64,
    side: Option<Side>,
    /// Going over to the other side since then.
    turning: Option<u64>,
    /// Coming up since then.
    from: u64,
    mode: Option<Mode>,
}

impl Follow {
    const NEW: Self = Self { ped: 0, head: None, at: 0, side: None, turning: None, from: 0, mode: None };

    /// Her head without the small movements of her breath and gestures.
    fn smooth(&mut self, to: Vec3, now: u64) -> Vec3 {
        let dt = now.saturating_sub(self.at) as f32;
        self.at = now;
        let p = match self.head {
            Some(p) if p.dist(to) <= 0.5 && dt < 500.0 => {
                let k = 1.0 - (-dt / 120.0).exp();
                Vec3::new(p.x + (to.x - p.x) * k, p.y + (to.y - p.y) * k, p.z + (to.z - p.z) * k)
            }
            _ => to,
        };
        self.head = Some(p);
        p
    }

    /// Which side to draw on, and how strongly. A change goes out on one side and comes up on the other.
    fn turn(&mut self, want: Side, now: u64) -> (Side, f32) {
        let up = |from: u64| (now.saturating_sub(from) as f32 / FADE_MS as f32).clamp(0.0, 1.0);
        let Some(side) = self.side else {
            self.side = Some(want);
            return (want, up(self.from));
        };
        if side == want {
            self.turning = None;
            return (side, up(self.from));
        }
        let since = *self.turning.get_or_insert(now);
        let out = 1.0 - now.saturating_sub(since) as f32 / TURN_MS as f32;
        if out > 0.0 {
            return (side, out.min(up(self.from)));
        }
        self.side = Some(want);
        self.turning = None;
        self.from = now;
        (want, 0.0)
    }
}

/// A sprite at `(x, y)` in units, of part `p` of a picture, `scale` its own size.
pub(crate) fn sprite_at(w: f32, p: Part, size: (u32, u32), x: f32, y: f32) -> Sprite {
    let (pw, ph) = (p.w / SCALE, p.h / SCALE);
    let (tw, th) = (size.0 as f32, size.1 as f32);
    Sprite {
        at: [(x + pw / 2.0) / w, (y + ph / 2.0) / 1_080.0, pw / w, ph / 1_080.0],
        uv: [p.x / tw, p.y / th, (p.x + p.w) / tw, (p.y + p.h) / th],
    }
}

fn mark(i: usize) -> Part {
    Part { x: i as f32 * MARK * SCALE, y: 0.0, w: MARK * SCALE, h: MARK * SCALE }
}

/// Mark `i` with its middle at `(x, y)`.
fn mark_at(w: f32, i: usize, size: (u32, u32), x: f32, y: f32) -> Sprite {
    sprite_at(w, mark(i), size, x - MARK / 2.0, y - MARK / 2.0)
}

/// The four hearts, their bottom at `bottom` and their middle at `x`.
fn heart_sprites(w: f32, (n, beat): (u8, Beat), size: (u32, u32), tag: Part, x: f32, bottom: f32) -> Vec<Sprite> {
    let n = usize::from(n.min(4));
    let big = |i: usize| beat == Beat::Up && i + 1 == n;
    let extra = if beat == Beat::Up && n > 0 { 16.0 } else { 0.0 };
    let total = HEART.0 * 4.0 + HEART_GAP * 3.0 + extra;
    let mut at = x - total / 2.0;
    let cy = bottom - HEART.1 / 2.0;
    let mut out = Vec::with_capacity(5);
    for i in 0..4 {
        at += if big(i) { 8.0 } else { 0.0 };
        let which = if big(i) {
            BIG_HEART
        } else if i < n {
            FULL_HEART
        } else if beat == Beat::Down && i == n {
            BROKEN_HEART
        } else {
            EMPTY_HEART
        };
        out.push(mark_at(w, which, size, at + HEART.0 / 2.0, cy));
        at += HEART.0 + HEART_GAP + if big(i) { 8.0 } else { 0.0 };
    }
    if n == 4 {
        out.push(sprite_at(w, tag, size, x - tag.w / SCALE / 2.0, bottom - HEART.1 - 12.0 - tag.h / SCALE));
    }
    out
}

/// Size of the answers: icon, gap and the longest text.
fn block_size(at: &Layout) -> (f32, f32) {
    let text = |p: &Part| (p.w / SCALE - EDGE * 2.0, p.h / SCALE - EDGE * 2.0);
    let w = at.rows.iter().map(|p| text(p).0).fold(0.0, f32::max);
    let h: f32 = at.rows.iter().map(|p| text(p).1.max(ICON)).sum();
    (ICON + ICON_GAP + w, h + ROW_GAP * 2.0)
}

/// The answers with their top left corner at `(x, y)`: `(of the marks, sprite)`.
fn answer_sprites(w: f32, at: &Layout, size: (u32, u32), marks: (u32, u32), pad: bool, (x, mut y): (f32, f32), right: bool) -> Vec<(bool, Sprite)> {
    let width = block_size(at).0;
    let mut out = Vec::with_capacity(6);
    for (row, p) in at.rows.iter().enumerate() {
        let (tw, th) = (p.w / SCALE - EDGE * 2.0, p.h / SCALE - EDGE * 2.0);
        let h = th.max(ICON);
        let key = FIRST_KEY + ORDER[row] + if pad { 3 } else { 0 };
        let (icon_x, text_x) = if right { (x + width - ICON / 2.0, x + width - ICON - ICON_GAP - tw) } else { (x + ICON / 2.0, x + ICON + ICON_GAP) };
        out.push((true, mark_at(w, key, marks, icon_x, y + h / 2.0)));
        out.push((false, sprite_at(w, *p, size, text_x - EDGE, y + (h - th) / 2.0 - EDGE)));
        y += h + ROW_GAP;
    }
    out
}

// Drawing -----------------------------------------------------------------------------------------

/// From natives that game scripts run, the other way VISE may take a picture. Free when idle.
#[inline]
pub fn script_tick() {
    if PENDING.load(Ordering::Acquire) {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        upload(crate::now_ms(), &NEXT);
    }
}

/// Our script broke: what is open goes on without it.
pub fn script_broke() {
    let mut t = talk();
    if let Some(o) = t.ask.as_mut() {
        o.seen.broken = Some("our script broke");
    }
    tracing::warn!("intimacy/talk_ui: FALLBACK our script broke");
}

fn upload(now: u64, next: &AtomicU64) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if now < next.load(Ordering::Relaxed) || BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let job = TALK.try_lock().ok().and_then(|mut t| {
        let i = (0..3).find(|&i| {
            let p = t.pic(i);
            p.painted.is_some() && (p.held.is_none() || now >= p.drawn + REUSE_AFTER_MS)
        })?;
        let p = t.pic(i);
        Some((i, p.seq, p.painted.take()?))
    });
    match (job, crate::vise_phone::picture_api()) {
        (None, _) => {
            if TALK.try_lock().is_ok_and(|mut t| (0..3).all(|i| t.pic(i).painted.is_none())) {
                PENDING.store(false, Ordering::Release);
            }
        }
        (Some((i, seq, d)), api) => {
            let mut key = 0;
            // SAFETY: entry checked against the table's size; VISE copies the pixels during the call.
            let status = api.map_or(NOT_FOUND, |(ctx, put)| unsafe { put(ctx as *mut c_void, NAMES[i].0.as_ptr(), d.w, d.h, d.rgba.as_ptr(), d.rgba.len(), &mut key) });
            let mut t = talk();
            let p = t.pic(i);
            match status {
                OK if key != 0 => {
                    p.held = Some((key, (d.w, d.h)));
                    if p.seq == seq {
                        p.at = d.at;
                        p.fresh = true;
                    }
                }
                UNAVAILABLE => {
                    next.store(now + 50, Ordering::Relaxed);
                    if p.seq == seq && p.painted.is_none() {
                        p.painted = Some(d);
                    }
                }
                _ => {
                    tracing::warn!("intimacy/talk_ui: FALLBACK VISE refused {} (status {status})", NAMES[i].1);
                    if p.seq == seq {
                        p.failed = true;
                    }
                }
            }
            if (0..3).any(|i| t.pic(i).painted.is_some()) {
                PENDING.store(true, Ordering::Release);
            }
        }
    }
    BUSY.store(false, Ordering::Release);
}

/// The width of the screen when it is 1080 high.
pub(crate) fn screen_w(hook: &Hook) -> f32 {
    let a = hook.native(N_ASPECT, &[]).map_or(0.0, |v| f32::from_bits(v as u32));
    1_080.0 * if (0.8..=4.0).contains(&a) { a } else { 16.0 / 9.0 }
}

/// Where a point of the world is, as a share of the screen. `None` when the game gives no answer, `Some(None)` when it is
/// not on the screen.
fn on_screen(hook: &Hook, p: Vec3) -> Option<Option<(f32, f32)>> {
    #[repr(C, align(8))]
    struct Out(f32, f32);
    let (mut x, mut y) = (Out(-1.0, 0.0), Out(-1.0, 0.0));
    let xy = u64::from(p.x.to_bits()) | u64::from(p.y.to_bits()) << 32;
    let r = hook.native(N_W2S, &[xy, u64::from(p.z.to_bits()), &raw mut x as u64, &raw mut y as u64])?;
    // SAFETY: both are ours; the game wrote them during the call.
    let (x, y) = unsafe { ((&raw const x.0).read_volatile(), (&raw const y.0).read_volatile()) };
    Some((r & 0xFF != 0 && x.is_finite() && y.is_finite()).then_some((x, y)))
}

/// What the script needs to know, copied out so that no lock is held while the game is called.
struct Scene {
    seq: u32,
    age: u64,
    ped: usize,
    ask: bool,
    mode: Mode,
    pad: bool,
    rows_on: bool,
    float: bool,
    hearts: Option<(u8, Beat)>,
    via: Via,
    vise_at: u64,
    line: String,
    at: Layout,
    key: u64,
    size: (u32, u32),
    name: &'static str,
    /// Its place in `Talk::pics`.
    pic: usize,
    state: PicState,
    marks: Option<(u64, (u32, u32), Part)>,
    follow: Follow,
    min_ms: u64,
    /// Of the sentence and the hearts, while they go away.
    alpha: f32,
}

impl Talk {
    fn scene(&mut self, now: u64) -> Option<Scene> {
        let (seq, age, ped, hearts, via, line, min_ms) = if let Some(o) = &self.ask {
            (o.seq, o.age, o.ask.ped, o.ask.hearts.map(|h| (h, Beat::None)), o.via, o.ask.line.clone(), u64::MAX)
        } else if let Some(s) = &self.say {
            (s.seq, s.age, s.say.ped, s.say.hearts, s.via, s.say.line.clone(), s.say.ms)
        } else if let Some((ped, h, _)) = self.linger.filter(|l| now < l.2) {
            (u32::MAX, 0, ped, Some((h, Beat::None)), Via::None, String::new(), 0)
        } else {
            return None;
        };
        let (mut hearts, mut alpha) = (hearts, 1.0);
        if let Some(s) = self.say.as_ref().filter(|_| self.ask.is_none()) {
            let on = s.from.map_or(0, |f| s.age - f);
            if let Some((most, Beat::Fill)) = hearts {
                hearts = Some(((on / FILL_MS).min(most.into()) as u8, Beat::Up));
            }
            alpha = (s.say.ms.saturating_sub(on) as f32 / LEAVE_MS as f32).min(1.0);
        }
        let pic = self.shown().unwrap_or(seq);
        let i = self.pics.iter().position(|p| p.seq == pic);
        let state = i.map_or(PicState::Failed, |i| self.pics[i].state());
        if let Some(i) = i.filter(|_| state == PicState::Ready) {
            self.front = i;
        }
        let i = i.unwrap_or(self.front);
        let p = &self.pics[i];
        let (key, size) = p.held.unwrap_or((0, (1, 1)));
        let o = self.ask.as_ref();
        Some(Scene {
            seq,
            age,
            ped,
            ask: o.is_some(),
            mode: o.map_or(Mode::Wait, |o| o.mode),
            pad: o.is_some_and(|o| o.pad),
            rows_on: self.rows.on.is_some(),
            float: o.is_some_and(|o| o.ask.float),
            hearts,
            via,
            vise_at: o.map_or(0, |o| o.vise_at),
            line,
            at: p.at,
            key,
            size,
            name: NAMES[i].1,
            pic: i,
            state,
            marks: (self.marks.state() == PicState::Ready).then_some(self.marks.held).flatten().map(|(k, s)| (k, s, self.marks.at.line)),
            follow: self.follow,
            min_ms,
            alpha,
        })
    }
}

/// One turn of our script. Returns how long to wait, in ms; 0 is the next frame.
pub fn script_step(now: u64) -> u32 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let Some(hook) = sprite::hook() else { return 100 };
    if let Some(h) = { talk().clear_vise.take() } {
        hook.native(N_VISE_CLEAR, &[u64::from(h)]);
    }
    if PENDING.load(Ordering::Acquire) {
        upload(now, &NEXT);
    }
    let Some(mut s) = ({
        let mut t = talk();
        // Nor when nobody decides about it any more.
        let stale = now.saturating_sub(STEPPED.load(Ordering::Acquire)) > 500;
        if (stale || hidden(&t, FRONT.load(Ordering::Relaxed)).is_some()) && (t.ask.is_some() || t.say.is_some()) {
            t.frame = None;
            return 0;
        }
        t.scene(now)
    }) else {
        give_back(now);
        return 60;
    };
    check_pictures(&hook);
    if s.state == PicState::Coming {
        // It may have become ready just now.
        if let Some(again) = talk().scene(now) {
            s = again;
        }
    }
    let Some(frame) = hook.native(N_FRAME, &[]).map(|v| v as u32) else {
        broken(&s, "the game's frame number cannot be read");
        return 0;
    };
    let last = { std::mem::replace(&mut talk().frame, Some(frame)) };
    if last == Some(frame) {
        return 0;
    }
    if s.state == PicState::Ready {
        talk().pics[s.pic].drawn = now;
    }
    let begun = Instant::now();
    let ok = draw(&hook, &mut s, now);
    let us = begun.elapsed().as_micros() as u64;
    let mut t = talk();
    t.follow = Follow { ped: t.follow.ped, ..s.follow };
    if ok {
        let st = &mut t.stats;
        st.frames += 1;
        st.missed += last.map_or(0, |l| frame.wrapping_sub(l).saturating_sub(1).min(1_000));
        st.total_us += us;
        st.max_us = st.max_us.max(us);
    }
    0
}

/// Whether the game has the pictures VISE took.
fn check_pictures(hook: &Hook) {
    for i in 0..3 {
        let key = {
            let mut t = talk();
            let p = t.pic(i);
            if !p.fresh || p.ready { None } else { p.held.map(|h| (h.0, p.seq)) }
        };
        if let Some((key, seq)) = key
            && hook.native(N_IN_DICT, &[key, u64::from(joaat32(NAMES[i].1))]).is_some_and(|v| v & 0xFF != 0)
        {
            let mut t = talk();
            let p = t.pic(i);
            p.ready = p.seq == seq;
        }
    }
}

fn broken(s: &Scene, why: &'static str) {
    if let Some(o) = talk().ask.as_mut().filter(|o| o.seq == s.seq && o.seen.broken.is_none()) {
        o.seen.broken = Some(why);
        tracing::warn!("intimacy/talk_ui: FALLBACK #{} {why}", s.seq);
    }
}

/// Looks where she is and draws what goes on the screen in this frame. False when the game refused.
fn draw(hook: &Hook, s: &mut Scene, now: u64) -> bool {
    let w = screen_w(hook);
    let line_h = if s.at.line.h > 0.0 && s.state == PicState::Ready { s.at.line.h / SCALE - EDGE * 2.0 } else { 0.0 };
    let line_top = 1_080.0 - LINE_BOTTOM - line_h.max(LINE_H);
    // Where she is.
    let mut view = None;
    let mut off = "she is off the screen";
    if s.ped != 0 && (s.float || s.hearts.is_some()) {
        let head = is_ped_live(s.ped).then(|| entity_bone_world_pos(s.ped, HEAD_BONE)).flatten();
        match head {
            None => off = "her head is not known",
            Some(h) => {
                let h = s.follow.smooth(h, now);
                match (on_screen(hook, h), on_screen(hook, Vec3::new(h.x, h.y, h.z - 0.5))) {
                    (None, _) | (_, None) => broken(s, "the game does not say where she is on the screen"),
                    (Some(Some(a)), Some(Some(b))) => {
                        let him = local_player_ped().and_then(entity_world_pos).and_then(|p| on_screen(hook, p).flatten()).map(|p| p.0 * w);
                        view = Some(View {
                            w,
                            head: (a.0 * w, a.1 * 1_080.0),
                            metre: ((a.0 - b.0) * w).hypot((a.1 - b.1) * 1_080.0) * 2.0,
                            him,
                            hearts: s.hearts.is_some(),
                            line_top,
                        });
                    }
                    _ => {}
                }
            }
        }
    }
    // A place is only looked for once it is known how big the answers are.
    let ready = s.state == PicState::Ready && s.marks.is_some();
    let size = block_size(&s.at);
    let spot = view.map_or(Err(off), |v| place(&v, size, s.follow.side, false));
    let roomy = view.is_some_and(|v| place(&v, size, s.follow.side, true).is_ok());
    if s.follow.mode != Some(s.mode) && s.ask {
        s.follow.mode = Some(s.mode);
        s.follow.from = now;
        if s.mode != Mode::Float {
            (s.follow.side, s.follow.turning) = (None, None);
        }
    }
    let mut ok = true;
    let (mut float, mut list, mut line) = (false, false, false);
    let marks = s.marks;
    if let (Some(h), Some((key, size, tag))) = (s.hearts, marks) {
        // Also while the next words are painted: the hearts stay from one round to the next.
        let (x, bottom) = view.filter(|v| (0.0..=w).contains(&v.head.0)).map_or((w / 2.0, line_top - 26.0), |v| {
            (v.head.0.clamp(140.0, w - 140.0), hearts_bottom(&v))
        });
        for p in heart_sprites(w, h, size, tag, x, bottom) {
            ok &= hook.draw(key, NAMES[MARKS].1, &p, s.alpha);
        }
    }
    if let Some((mark_key, mark_size, _)) = marks.filter(|_| ready) {
        let up = |from: u64| (now.saturating_sub(from) as f32 / FADE_MS as f32).clamp(0.0, 1.0);
        let answers = match (s.mode, spot) {
            // The game's rows are really gone first.
            (Mode::Float, Ok((x, y, want))) if !s.rows_on => {
                let (side, alpha) = s.follow.turn(want, now);
                float = true;
                // Still on the old side while it goes out.
                Some((view.map_or(x, |v| beside(&v, side, size.0)), y, alpha, false))
            }
            (Mode::Drawn, _) if !s.rows_on => {
                list = true;
                let right = if is_cellphone_active() { 560.0 } else { 54.0 };
                Some((w - right - size.0, 1_080.0 - 236.0 - size.1, up(s.follow.from), true))
            }
            _ => None,
        };
        if let Some((x, y, alpha, right)) = answers {
            for (is_mark, p) in answer_sprites(w, &s.at, s.size, mark_size, s.pad, (x, y), right) {
                let (key, name) = if is_mark { (mark_key, NAMES[MARKS].1) } else { (s.key, s.name) };
                ok &= hook.draw(key, name, &p, alpha);
            }
        }
    }
    // With the answers, not before them. VISE's goes first if it had to be used.
    if s.state == PicState::Ready && s.at.line.h > 0.0 && (!s.ask || s.mode != Mode::Wait) && !matches!(s.via, Via::Vise(_) | Via::Bar) {
        let p = sprite_at(w, s.at.line, s.size, (w - s.at.line.w / SCALE) / 2.0, line_top + line_h.max(LINE_H) - line_h - EDGE);
        line = hook.draw(s.key, s.name, &p, s.alpha);
        ok &= line;
    }
    let vise = subtitle(hook, s, line);
    if !ok {
        broken(s, "the game refused the sprite");
    }
    let mut t = talk();
    if let Some(o) = t.ask.as_mut().filter(|o| o.seq == s.seq) {
        o.seen.ran = Some(s.age);
        if ready || s.state != PicState::Ready {
            o.seen.spot = ready.then_some(spot.map(|_| ()));
            o.seen.roomy = ready && roomy;
        }
        if ok && float {
            o.seen.float = Some(s.age);
        }
        if ok && list {
            o.seen.list = Some(s.age);
        }
        if line {
            if o.seen.line.is_none() {
                tracing::info!("intimacy/talk_ui: SUBTITLE #{} drawn at {} ms", o.seq, s.age);
            }
            o.seen.line = Some(s.age);
            o.via = Via::Drawn;
        }
        if let Some(v) = vise {
            o.via = v;
            o.vise_at = s.age;
        }
    } else if let Some(x) = t.say.as_mut().filter(|x| x.seq == s.seq) {
        x.ran = Some(s.age);
        if line || (ready && s.at.line.h <= 0.0) {
            if x.drawn.is_none() {
                tracing::info!("intimacy/talk_ui: SUBTITLE #{} drawn at {} ms (hearts={:?})", x.seq, s.age, s.hearts);
            }
            x.drawn = Some(s.age);
            x.via = Via::Drawn;
        }
        if let Some(v) = vise {
            x.via = v;
        }
    }
    ok
}

/// The sentence with VISE's own subtitle, when our picture does not come. Also shown with the game's subtitles off.
fn subtitle(hook: &Hook, s: &Scene, drawn: bool) -> Option<Via> {
    if drawn || s.line.is_empty() || s.state == PicState::Ready || s.state == PicState::Coming && s.age < LINE_MS {
        return None;
    }
    let again = matches!(s.via, Via::Vise(_)) && s.age.saturating_sub(s.vise_at) >= VISE_MAX_MS - 1_000;
    if s.via != Via::None && !again {
        return None;
    }
    let ms = s.min_ms.min(VISE_MAX_MS);
    // In the letters of the game, as the bar.
    let shown = CString::new(crate::lang::text(crate::lang::Way::Bar, &s.line).as_ref())
        .ok()
        .filter(|_| hook.knows(N_VISE_SAY))
        .and_then(|t| hook.native(N_VISE_SAY, &[t.as_ptr() as u64, ms]))
        .map_or(0, |h| h as u32);
    if shown != 0 {
        tracing::info!("intimacy/talk_ui: SUBTITLE #{} by VISE (handle {shown})", s.seq);
        return Some(Via::Vise(shown));
    }
    if again || !s.ask {
        return None;
    }
    tracing::warn!("intimacy/talk_ui: SUBTITLE #{} VISE does not take it: the objective bar", s.seq);
    Some(Via::Bar)
}

/// VISE gets its pictures back a while after the talk.
fn give_back(now: u64) {
    let key = {
        let mut t = talk();
        t.frame = None;
        if now < t.idle_from + RELEASE_AFTER_MS {
            return;
        }
        let Some(i) = (0..3).find(|&i| t.pic(i).held.is_some() && t.pic(i).painted.is_none()) else { return };
        let p = t.pic(i);
        let key = p.held.take().map(|h| h.0);
        *p = Pic::NEW;
        key
    };
    // An older VISE keeps it: the next talk puts its own in the same place.
    if let (Some(key), Some((ctx, release))) = (key, crate::vise_phone::picture_release_api()) {
        unsafe { release(ctx as *mut c_void, key) };
    }
}

#[cfg(test)]
pub fn sim_saying() -> Option<Say> {
    talk().say.as_ref().map(|s| s.say.clone())
}
#[cfg(test)]
pub fn sim_asked() -> Option<Ask> {
    talk().ask.as_ref().map(|o| o.ask.clone())
}

#[cfg(test)]
#[path = "talk_ui_tests.rs"]
mod tests;
