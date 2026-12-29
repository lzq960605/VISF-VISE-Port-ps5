//! Fork: a page of our own for Fappages, drawn on the phone itself. It is on unless `mods.ini` has
//! `intimacy.fappages_page = 0`, which is read when the game starts, and it has no row in the menu. Without a VISE that takes
//! pictures there is only the Fappages of always.
//!
//! - The page is painted once by Windows (GDI) on a thread of its own, into one picture that VISE keeps while the phone is
//!   out.
//! - The large photo is of whoever is in the chosen row. Those of a list are together in a second picture, made on a thread of
//!   its own from what these people have in the phone already, so that another row is only another part of it. Without it the
//!   page is the same with an empty card there: never somebody else.
//! - The game lends us a surface (`_ALLOCATE_RENDER_TARGET`), our script puts it on the phone in the hand in the place of
//!   the phone's own, and draws parts of the picture on it with the game's sprite call. In the end the phone is told its own
//!   surface again, always, in several frames, and ours is freed a frame after the last one: a phone whose surface is gone shows its lock screen.
//! - What the game says is on the phone is not what is seen on it: in the real game it says the phone's own surface right
//!   after taking ours. So the page goes on whatever it says, and that answer alone never lets ours be freed.
//! - The Fappages of always stays open below. It gets the keys, the buttons and the mouse as ever, and tells us which row
//!   is chosen (`fappages.rs`): nothing is read or held back here. If anything fails, it is what the phone shows again.
//!   Going back closes it, also when the page is not seen.
//! - The page is only for the list, never over an ad, and it goes when a mission starts.
//! - Accepting a row puts the "OK" on it, and accepting it again books it: `fappages.rs` does that in its next tick, the way
//!   "Text to Book" in an ad does. Accepting another row moves the mark. While the page is on its way accepting does nothing.

use std::ffi::{CStr, c_void};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use crate::blocks::Plane;
use crate::fappages::{self, AD_COUNT};
use crate::math::joaat32;
use crate::sprite::{Canvas, Font, Hook, N_FRAME, N_IN_DICT, NOT_FOUND, OK, Part, Pen, Sprite, UNAVAILABLE};

const KEY: &str = "intimacy.fappages_page";
const PREFIX: &str = "intimacy/fappages:";
const PICTURE: &CStr = c"visf.fappages.page";
const PICTURE_NAME: &str = "visf.fappages.page";

const N_PLAYER: u64 = 0x6471_F11F_F69D_8A77; // PLAYER::PLAYER_PED_ID
const N_PHONE_MODEL: u64 = 0xC9C4_698B_3094_82AE; // MOBILE::_GET_MOBILE_PHONE_MODEL_FOR_PED
const N_RIGHT_HAND: u64 = 0x562E_4C2A_72A2_0A2F; // ENTITY::_GET_ENTITY_ATTACHED_TO_PED_RIGHT_HAND
const N_LEFT_HAND: u64 = 0xECDA_45FE_2912_BC38; // ENTITY::_GET_ENTITY_ATTACHED_TO_PED_LEFT_HAND
const N_MODEL: u64 = 0x6DEF_2C9A_2589_560C; // ENTITY::GET_ENTITY_MODEL
const N_EXISTS: u64 = 0xD1F0_E988_2BD4_2914; // ENTITY::DOES_ENTITY_EXIST
const N_ALLOC: u64 = 0x1C97_BB4B_5767_1734; // GRAPHICS::_ALLOCATE_RENDER_TARGET
const N_FREE: u64 = 0xB349_B422_3936_5CDF; // GRAPHICS::_DEALLOCATE_RENDER_TARGET
const N_PUT: u64 = 0x8322_B519_6D98_C143; // GRAPHICS::_UPDATE_RENDER_TARGET_ON_ENTITY
const N_ON_PHONE: u64 = 0x05DB_53CE_80F9_4EE6; // HUD::_GET_ENTITY_RENDER_TARGET_ID
const N_DRAW_ON: u64 = 0xD72A_98A8_1AAF_321E; // HUD::SET_TEXT_RENDER_ID
const N_SCREEN: u64 = 0x92C9_3F43_E72C_A7D7; // HUD::GET_DEFAULT_SCRIPT_RENDERTARGET_RENDER_ID
const NATIVES: [u64; 12] = [
    N_PLAYER, N_PHONE_MODEL, N_RIGHT_HAND, N_LEFT_HAND, N_MODEL, N_EXISTS, N_ALLOC, N_FREE, N_PUT, N_ON_PHONE, N_DRAW_ON, N_SCREEN,
];

/// The surface of the phone, in pixels, and its kind (DXGI_FORMAT_R8G8B8A8_UNORM).
const W: usize = 690;
const H: usize = 1206;
const FORMAT: u64 = 28;
/// The phone has one screen.
const SLOT: u64 = 0;

/// Whoever had the phone before us gives it back meanwhile.
const ATTACH_AFTER_MS: u64 = 200;
/// Without the page for this long the Fappages of always goes on by itself.
const GIVE_UP_MS: u64 = 3_000;
const RELEASE_AFTER_MS: u64 = 300;
const RETRY_MS: u64 = 50;
/// Only for a press we cannot see: sooner than this after the one before it may be the same one told twice.
const AGAIN_AFTER_MS: u64 = 220;
/// What we read of a controller may come some frames after what the game tells of it.
const LATE_MS: u64 = 100;
/// What accepts: a click, and the keys and buttons that book from an ad (`lib.rs`). B too: on some controllers it accepts.
const ACCEPT_KEYS: [i32; 5] = [0x01, 0x0D, 0x20, 0x45, 0x46];
const ACCEPT_BUTTONS: u32 = crate::gamepad::BTN_A | crate::gamepad::BTN_Y | crate::gamepad::BTN_B;
/// Frames in which the phone may let go of our surface.
const MAX_LEAVE_TURNS: u32 = 20;
/// In so many frames in a row the phone is told its own surface before ours is freed: it may take it later than told, and
/// what the game says about it cannot be trusted.
const TELLS: u32 = 5;
/// The game may say there is another surface on the phone: so many times ours goes on again. After that it is only drawn on.
const MAX_PUTS: u32 = 3;
/// After so many faults it stays off until the game is started again.
const MAX_FAULTS: u32 = 3;

/// The game's number for a thing of the world: two words.
type Handle = [u64; 2];

const IDLE: u8 = 0;
const WAITING: u8 = 1;
const DRAWING: u8 = 2;
/// Not in this visit to Fappages any more.
const GAVE_UP: u8 = 3;

static ON: AtomicBool = AtomicBool::new(false);
static STATE: AtomicU8 = AtomicU8::new(IDLE);
static OPENED: AtomicU64 = AtomicU64::new(0);
/// Last time the page was drawn, or left as it was on purpose.
static LAST_OK: AtomicU64 = AtomicU64::new(0);
/// The row with the mark, -1 for none.
static MARK: AtomicI32 = AtomicI32::new(-1);
/// The row to book, -1 for none.
static BOOK: AtomicI32 = AtomicI32::new(-1);
/// When a row was last accepted.
static LAST_ACCEPT: AtomicU64 = AtomicU64::new(0);
/// What came of the press that put the mark there.
static PRESS: Mutex<Press> = Mutex::new(Press::Unseen { since: 0 });
static FAULTS: AtomicU32 = AtomicU32::new(0);
/// Surfaces the game lent us, and those it has back.
static LENT: AtomicU32 = AtomicU32::new(0);
static FREED: AtomicU32 = AtomicU32::new(0);
/// A painted picture waits for VISE.
static PENDING: AtomicBool = AtomicBool::new(false);
static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);
static LEAVING: Mutex<Option<Leaving>> = Mutex::new(None);
static ART: Mutex<Art> = Mutex::new(Art { painting: None, painted: None, held: None, failed: false, last_used: 0, next_release: 0 });

/// Our surface on the phone.
#[derive(Clone, Copy)]
struct Shown {
    player: Handle,
    phone: Handle,
    ours: i32,
    /// The phone's own.
    own: i32,
    /// The surface of the whole screen.
    screen: i32,
    puts: u32,
    last_frame: Option<u32>,
    frames: u32,
    missed: u32,
    total_us: u64,
    max_us: u64,
}

/// The page is over, and our surface is not back with the game yet.
#[derive(Clone, Copy)]
struct Leaving {
    s: Shown,
    why: &'static str,
    turns: u32,
    /// Frames in a row in which it was told and nothing says it still has ours.
    tells: u32,
    /// The frame in which the phone took its own surface back.
    told: Option<u32>,
    /// The last frame this was tried in.
    tried: Option<u32>,
}

/// Which list the page has: with Lucia or not, hers with the clients or with those she can hire, and the clients with the
/// VIP prices or not.
type List = (bool, bool, bool);
fn list_now() -> List {
    let clients = fappages::is_lucia_client_mode_active();
    (fappages::is_lucia_mode(), clients, clients && fappages::lucia_listing_tier() == fappages::LuciaListingTier::VipHighRoller)
}

/// No page has this one. What VISE has in another language counts as it.
const NO_LIST: List = (false, true, true);
/// `lang::stamp` of what is painted.
static LANG: AtomicU32 = AtomicU32::new(0);

struct Art {
    /// Whose names are being painted.
    painting: Option<List>,
    painted: Option<(List, Painted)>,
    held: Option<Held>,
    failed: bool,
    last_used: u64,
    next_release: u64,
}

#[derive(Clone, Copy)]
struct Held {
    key: u64,
    list: List,
    size: (u32, u32),
    /// The game has found it.
    ready: bool,
}

fn lock<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn init() {
    let on = bbc_mods::switches::saved_value(KEY).unwrap_or(true);
    ON.store(on, Ordering::Release);
    if !on {
        tracing::info!("{PREFIX} {KEY} = 0: the Fappages of always");
    }
}

fn on() -> bool {
    ON.load(Ordering::Acquire) && FAULTS.load(Ordering::Acquire) < MAX_FAULTS
}

/// The page is there or on its way: accepting is ours.
pub fn takes_accept() -> bool {
    on() && STATE.load(Ordering::Acquire) != GAVE_UP
}

/// The press that marked a row. Another one is needed to book it: a key held down, or one press told twice, is not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press {
    /// Still down.
    Down,
    /// Let go of, and when.
    Up { since: u64 },
    /// Let go of, and pressed again.
    Again,
    /// Nothing was down when it was told: a very short press, or a key that is not in our lists.
    Unseen { since: u64 },
}

impl Press {
    fn new(down: bool, now: u64) -> Self {
        if down { Self::Down } else { Self::Unseen { since: now } }
    }
    fn then(self, down: bool, now: u64) -> Self {
        match self {
            Self::Down if !down => Self::Up { since: now },
            Self::Up { .. } if down => Self::Again,
            Self::Unseen { since } if down => if now.saturating_sub(since) < LATE_MS { Self::Down } else { Self::Again },
            same => same,
        }
    }
}

/// Something that accepts is down at this moment, on the keyboard, the mouse or a controller.
fn accept_down() -> bool {
    ACCEPT_KEYS.into_iter().any(key_down) || buttons_down() & ACCEPT_BUTTONS != 0
}
#[cfg(not(test))]
fn key_down(vk: i32) -> bool {
    unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(vk) as u16 & 0x8000 != 0 }
}
#[cfg(not(test))]
fn buttons_down() -> u32 {
    crate::gamepad::down_now()
}
#[cfg(test)]
use tests::{buttons_down, key_down};

/// The player accepted row `i`.
pub fn accept(i: usize) {
    let i = i as i32;
    let now = crate::now_ms();
    let last = LAST_ACCEPT.swap(now, Ordering::AcqRel);
    if STATE.load(Ordering::Acquire) != DRAWING {
        // No mark is seen yet.
        return;
    }
    let down = accept_down();
    let mut press = lock(&PRESS);
    if MARK.swap(i, Ordering::AcqRel) != i {
        *press = Press::new(down, now);
        return;
    }
    *press = press.then(down, now);
    let again = match *press {
        // The same press.
        Press::Down => false,
        // Another key than those we know, a very short press, or a controller read late.
        Press::Up { since } => now.saturating_sub(since) >= AGAIN_AFTER_MS,
        Press::Unseen { .. } => now.saturating_sub(last) >= AGAIN_AFTER_MS,
        Press::Again => true,
    };
    if again {
        MARK.store(-1, Ordering::Release);
        BOOK.store(i, Ordering::Release);
    }
}

/// The row to book, once. `fappages.rs` asks in its tick, the thread that books from an ad too.
pub fn take_book_request() -> Option<usize> {
    usize::try_from(BOOK.swap(-1, Ordering::AcqRel)).ok()
}

/// Fappages closed: nothing of this visit is for the next one.
pub fn visit_over() {
    MARK.store(-1, Ordering::Release);
    BOOK.store(-1, Ordering::Release);
}

fn give_up(why: &str) {
    if STATE.swap(GAVE_UP, Ordering::AcqRel) != GAVE_UP {
        tracing::info!("{PREFIX} the Fappages of always goes on: {why}");
    }
}

fn fail(why: &str) {
    let n = FAULTS.fetch_add(1, Ordering::AcqRel) + 1;
    tracing::warn!("{PREFIX} FAILED: {why}{}", if n >= MAX_FAULTS { "; off until the game is started again" } else { "" });
    give_up("the page failed");
}

/// Our script had an accident; its next turn gives the surface back.
pub fn broke() {
    fail("our script broke");
}

/// Fappages is open and the phone is out.
fn wanted() -> bool {
    fappages::is_open() && fappages::should_expose_fappages() && crate::rva::is_cellphone_active()
}

/// Once per frame from the mod's own tick, after that of `fappages.rs`.
pub fn tick(now: u64) {
    if !on() {
        return;
    }
    let now = now.max(1);
    let vise = crate::vise_phone::picture_api().is_some();
    // Our script sees the state change and gives the surface back.
    let open = wanted() && crate::rva::local_player_ped().is_some_and(|p| !crate::rva::is_ped_dead_or_dying(p));
    if !open {
        OPENED.store(0, Ordering::Release);
        STATE.store(if vise { IDLE } else { GAVE_UP }, Ordering::Release);
    } else if OPENED.load(Ordering::Acquire) == 0 {
        MARK.store(-1, Ordering::Release);
        LAST_OK.store(now, Ordering::Release);
        OPENED.store(now, Ordering::Release);
        STATE.store(if vise { WAITING } else { GAVE_UP }, Ordering::Release);
    }
    if open && MARK.load(Ordering::Acquire) >= 0 {
        let (down, now) = (accept_down(), crate::now_ms());
        let mut press = lock(&PRESS);
        *press = press.then(down, now);
    }
    // Not in this visit any more: what the phone shows then is the Fappages of always.
    if open && crate::rva::mission_flag() == Some(true) {
        give_up("a mission is on");
    } else if open && !fappages::in_list() {
        give_up("an ad is open");
    }
    if !fappages::should_expose_fappages() || !crate::rva::is_cellphone_active() {
        return;
    }
    if !vise {
        // Not a fault, and it may come later: then the page is there from the next visit.
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            tracing::info!("{PREFIX} no VISE that takes pictures: the Fappages of always");
        }
        return;
    }
    if STATE.load(Ordering::Acquire) == GAVE_UP {
        return;
    }
    // From when the phone is out, so that the page is there when Fappages opens.
    if let Err(why) = prepare() {
        fail(&why);
        return;
    }
    prepare_photos();
    if crate::rva::is_game_paused() {
        // Scripts stand still.
        LAST_OK.store(now, Ordering::Release);
    } else if open && now.saturating_sub(LAST_OK.load(Ordering::Acquire)) >= GIVE_UP_MS {
        give_up(if STATE.load(Ordering::Acquire) == DRAWING {
            "our script does not run any more"
        } else if lock(&ART).held.is_none_or(|h| !h.ready) {
            "the picture is not in the game yet"
        } else {
            "there is no phone with a screen in the hand"
        });
    }
}

// The page ---------------------------------------------------------------------------------------

const BACK: [u8; 3] = [0x14, 0x09, 0x0E];
const CARD: [u8; 3] = [0x24, 0x11, 0x1A];
const CHOSEN: [u8; 3] = [0x33, 0x17, 0x24];
const ROSE: [u8; 3] = [0xFF, 0x4F, 0x81];
const GOLD: [u8; 3] = [0xE3, 0xB7, 0x78];
const CREAM: [u8; 3] = [0xF7, 0xEC, 0xE6];
const GREY: [u8; 3] = [0xB3, 0x9A, 0xA4];

// In pixels of the page, all of them even: `Canvas` takes halves.
const LEFT: usize = 29;
const WIDE: usize = 632;
const PHOTO: [usize; 4] = [LEFT, 150, WIDE, 340];
const ROWS: usize = 3;
const ROW_TOP: usize = 514;
const ROW_H: usize = 180;
const ROW_STEP: usize = 196;
const NAME_W: usize = 480;
const NAME_H: usize = 156;
const NAME_X: usize = 32;
const TICK: usize = 64;

/// The picture: the page, then at its right the chosen row, the mark and the names.
const SIDE_X: usize = W + 2;
const PIC_W: usize = SIDE_X + 2 * NAME_W + 2;
const TICK_Y: usize = ROW_H + 2;
const NAMES_Y: usize = TICK_Y + TICK + 2;

struct Painted {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

fn part(x: usize, y: usize, w: usize, h: usize) -> Part {
    Part { x: x as f32, y: y as f32, w: w as f32, h: h as f32 }
}

/// Where the name of row `i` is in the picture: two columns of five.
fn name_part(i: usize) -> Part {
    part(SIDE_X + i / 5 * (NAME_W + 2), NAMES_Y + i % 5 * (NAME_H + 2), NAME_W, NAME_H)
}

/// What a row says. The price is what is paid for them.
struct Card {
    name: &'static str,
    club: &'static str,
    price: Option<String>,
}

fn cards_now() -> [Card; AD_COUNT] {
    let ads = fappages::active_ads();
    std::array::from_fn(|i| Card { name: ads[i].display_name, club: ads[i].club_name, price: fappages::card_price(i) })
}

fn paint(cards: &[Card; AD_COUNT]) -> Result<Painted, String> {
    const TITLE: usize = 0;
    const NAME: usize = 1;
    const SMALL: usize = 2;
    const PRICE: usize = 3;
    let half = |v: usize| v as f32 / 2.0;
    let small = crate::sprite::chinese_now().unwrap_or("Segoe UI");
    let own = |en: &str| crate::lang::text(crate::lang::Way::Painted, en).into_owned();
    let pen = Pen::new(&[Font::new("Segoe UI", 24.0, 700), Font::new("Segoe UI", 18.0, 700), Font::new(small, 14.0, 400), Font::new("Segoe UI", 17.0, 700)])?;
    let mut cv = Canvas::new(half(PIC_W), half(H));
    for y in 0..H {
        for x in 0..W {
            cv.blend(x, y, BACK, 1.0);
        }
    }
    let (fap, pages) = (pen.ink("Fap", TITLE)?, pen.ink("pages", TITLE)?);
    cv.text(&fap, half(LEFT + 8), 47.0, CREAM);
    cv.text(&pages, half(LEFT + 8) + fap.units(), 47.0, ROSE);
    let adult = pen.ink("18+", SMALL)?;
    let x = half(LEFT + WIDE) - 42.0;
    cv.round_box(x, 36.0, 42.0, 24.0, 8.0, GOLD, 1.0);
    cv.round_box(x + 1.0, 37.0, 40.0, 22.0, 7.0, BACK, 1.0);
    cv.text(&adult, x + (42.0 - adult.units()) / 2.0, 48.0, GOLD);

    let [px, py, pw, ph] = PHOTO;
    cv.round_box(half(px), half(py), half(pw), half(ph), 14.0, CARD, 1.0);
    for i in 0..ROWS {
        cv.round_box(half(LEFT), half(ROW_TOP + i * ROW_STEP), half(WIDE), half(ROW_H), 14.0, CARD, 1.0);
    }
    let foot = pen.ink(&own("Press once to choose, again to text"), SMALL)?;
    cv.text(&foot, (half(W) - foot.units()) / 2.0, half(1136), GREY);

    cv.round_box(half(SIDE_X), 0.0, half(WIDE), half(ROW_H), 14.0, ROSE, 1.0);
    cv.round_box(half(SIDE_X) + 1.5, 1.5, half(WIDE) - 3.0, half(ROW_H) - 3.0, 12.5, CHOSEN, 1.0);
    cv.round_box(half(SIDE_X), half(TICK_Y), half(TICK), half(TICK), half(TICK) / 2.0, GOLD, 1.0);
    let tick = pen.ink("OK", SMALL)?;
    cv.text(&tick, half(SIDE_X) + (half(TICK) - tick.units()) / 2.0, half(TICK_Y + TICK / 2), BACK);
    for (i, Card { name, club, price }) in cards.iter().enumerate() {
        let p = name_part(i);
        let (x, y) = (p.x / 2.0, p.y / 2.0);
        // Longer than the room there is would run into the next column.
        let fits = |t: &str, face: usize| {
            let mut ink = pen.ink(t, face)?;
            let w = ink.w.min(NAME_W);
            ink.cover = ink.cover.chunks_exact(ink.w).flat_map(|r| r[..w].iter().copied()).collect();
            ink.w = w;
            Ok::<_, String>(ink)
        };
        // Without a price the two lines are in the middle.
        let y = if price.is_some() { y } else { y + 14.0 };
        cv.text(&fits(name, NAME)?, x, y + 13.0, CREAM);
        cv.text(&fits(&own(&format!("{club}  \u{2022}  {} of {AD_COUNT}", i + 1)), SMALL)?, x, y + 36.0, GREY);
        if let Some(price) = price {
            let ink = fits(price, PRICE)?;
            cv.round_box(x, y + 50.0, ink.units() + 24.0, 27.0, 9.0, GOLD, 1.0);
            cv.text(&ink, x + 12.0, y + 63.0, BACK);
        }
    }
    Ok(Painted { width: cv.w as u32, height: cv.h as u32, rgba: cv.px })
}

/// What is drawn with row `chosen` chosen: parts of the picture and where they go on the page.
fn sprites(chosen: usize, mark: i32, size: (u32, u32)) -> Vec<Sprite> {
    let mut out = Vec::with_capacity(ROWS + 3);
    let mut put = |p: Part, x: usize, y: usize| {
        let (w, h) = (W as f32, H as f32);
        let (tw, th) = (size.0 as f32, size.1 as f32);
        out.push(Sprite {
            at: [(x as f32 + p.w / 2.0) / w, (y as f32 + p.h / 2.0) / h, p.w / w, p.h / h],
            uv: [p.x / tw, p.y / th, (p.x + p.w) / tw, (p.y + p.h) / th],
        });
    };
    put(part(0, 0, W, H), 0, 0);
    let chosen = chosen.min(AD_COUNT - 1);
    // The chosen one in the middle, but for the first and the last.
    let first = chosen.saturating_sub(1).min(AD_COUNT - ROWS);
    for row in 0..ROWS {
        let (i, y) = (first + row, ROW_TOP + row * ROW_STEP);
        if i == chosen {
            put(part(SIDE_X, 0, WIDE, ROW_H), LEFT, y);
        }
        put(name_part(i), LEFT + NAME_X, y + (ROW_H - NAME_H) / 2);
        if i as i32 == mark {
            put(part(SIDE_X, TICK_Y, TICK, TICK), LEFT + WIDE - TICK - 28, y + (ROW_H - TICK) / 2);
        }
    }
    out
}

// Its picture ------------------------------------------------------------------------------------

/// Gets the script and the picture going, and another picture when the other one is played.
fn prepare() -> Result<(), String> {
    let hook = crate::sprite::start()?;
    let list = list_now();
    let mut a = lock(&ART);
    if a.failed {
        a.failed = false;
        return Err("the page could not be painted, or VISE did not take it".into());
    }
    if a.painting.is_none() && LANG.swap(crate::lang::stamp(), Ordering::Relaxed) != crate::lang::stamp() {
        a.painted = None;
        if let Some(h) = &mut a.held {
            h.list = NO_LIST;
        }
    }
    if a.painting.is_some() || a.painted.as_ref().is_some_and(|p| p.0 == list) || a.held.is_some_and(|h| h.list == list) {
        return Ok(());
    }
    if let Some(n) = NATIVES.into_iter().find(|&n| !hook.knows(n)) {
        return Err(format!("ViceHook does not know the game function {n:#018x}"));
    }
    let cards = cards_now();
    if list_now() != list {
        // Changed just now: in the next frame.
        return Ok(());
    }
    a.painting = Some(list);
    drop(a);
    let work = move || {
        let begun = Instant::now();
        let made = std::panic::catch_unwind(|| paint(&cards));
        let mut a = lock(&ART);
        a.painting = None;
        match made.unwrap_or_else(|_| Err("it broke".into())) {
            Ok(p) => {
                tracing::info!("{PREFIX} page painted: {}x{} in {} ms", p.width, p.height, begun.elapsed().as_millis());
                a.painted = Some((list, p));
                PENDING.store(true, Ordering::Release);
            }
            Err(why) => {
                tracing::warn!("{PREFIX} the page cannot be painted: {why}");
                a.failed = true;
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("intimacy-fapscreen".into()).spawn(work) {
        lock(&ART).painting = None;
        return Err(format!("no painting thread ({e})"));
    }
    Ok(())
}

/// From natives that game scripts run, the way the phone's pictures already go. Free when idle.
#[inline]
pub fn script_tick() {
    if PENDING.load(Ordering::Acquire) {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        upload(crate::now_ms(), &NEXT);
    } else if PHOTOS_PENDING.load(Ordering::Acquire) {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        upload_photos(crate::now_ms(), &NEXT);
    }
}

/// Hands the painted picture to VISE. Each caller has its own `next`: VISE may refuse one and take it from the other.
fn upload(now: u64, next: &AtomicU64) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if now < next.load(Ordering::Relaxed) || BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    if let Some((ctx, put)) = crate::vise_phone::picture_api()
        && let Some((list, p)) = ART.try_lock().ok().and_then(|mut a| {
            if a.held.is_some_and(|h| h.list == list_now()) {
                // Back to the list that VISE has.
                a.painted = None;
                PENDING.store(false, Ordering::Release);
            }
            // Same name: not in the frames in which the game may still draw the other one.
            if a.held.is_some() && now < a.last_used + RELEASE_AFTER_MS { None } else { a.painted.take() }
        })
    {
        PENDING.store(false, Ordering::Release);
        let begun = Instant::now();
        let mut key = 0;
        // SAFETY: entry checked against the table's size; VISE copies the pixels during the call.
        let status = unsafe { put(ctx as *mut c_void, PICTURE.as_ptr(), p.width, p.height, p.rgba.as_ptr(), p.rgba.len(), &mut key) };
        let mut a = lock(&ART);
        match status {
            OK if key != 0 => {
                tracing::info!("{PREFIX} VISE took the picture (key {key:#018x}, {} us)", begun.elapsed().as_micros());
                a.held = Some(Held { key, list, size: (p.width, p.height), ready: false });
                a.last_used = now;
            }
            UNAVAILABLE => {
                next.store(now + RETRY_MS, Ordering::Relaxed);
                a.painted.get_or_insert((list, p));
                PENDING.store(true, Ordering::Release);
            }
            _ => {
                tracing::warn!("{PREFIX} VISE did not take the picture (status {status})");
                a.failed = true;
            }
        }
    }
    BUSY.store(false, Ordering::Release);
}

/// With the phone away VISE gets its picture back.
fn give_back(now: u64) {
    let key = {
        let mut a = lock(&ART);
        if a.painting.is_some() {
            return;
        }
        a.painted = None;
        PENDING.store(false, Ordering::Release);
        let Some(h) = a.held else { return };
        if now < a.last_used + RELEASE_AFTER_MS || now < a.next_release {
            return;
        }
        a.next_release = now + 1_000;
        h.key
    };
    // An older VISE keeps it: the next page goes in the same place.
    let Some((ctx, release)) = crate::vise_phone::picture_release_api() else { return };
    let status = unsafe { release(ctx as *mut c_void, key) };
    if status == OK || status == NOT_FOUND {
        lock(&ART).held = None;
        tracing::info!("{PREFIX} picture given back to VISE");
    }
}

/// The picture, once the game has it.
fn picture(hook: &Hook) -> Option<Held> {
    let h = lock(&ART).held.filter(|h| h.list == list_now())?;
    if h.ready {
        return Some(h);
    }
    // Never held across a call into the game.
    if hook.native(N_IN_DICT, &[h.key, u64::from(joaat32(PICTURE_NAME))]).is_none_or(|v| v & 0xFF == 0) {
        return None;
    }
    lock(&ART).held.as_mut().filter(|now| now.key == h.key).map(|now| {
        now.ready = true;
        *now
    })
}

// The photos -------------------------------------------------------------------------------------

/// The pictures the people of a list have in the phone, in the order of the list.
type People = [u64; AD_COUNT];

/// One name for each: Jason's list, the men Lucia hires, and her clients without and with the photos of `men_photos.rs`. So
/// what the game still has under a name is never of another list. VISE has one of them at a time.
const SHEETS: [(&CStr, &str); 4] = [
    (c"visf.fappages.photos.0", "visf.fappages.photos.0"),
    (c"visf.fappages.photos.1", "visf.fappages.photos.1"),
    (c"visf.fappages.photos.2", "visf.fappages.photos.2"),
    (c"visf.fappages.photos.3", "visf.fappages.photos.3"),
];

/// A photo in its picture, nearly as large as on the page. The whole is no larger than the picture of the page.
const CELL_W: usize = 546;
const CELL_H: usize = 294;
const COLUMNS: usize = 3;
const SHEET_W: usize = COLUMNS * (CELL_W + 2) - 2;
const SHEET_H: usize = AD_COUNT.div_ceil(COLUMNS) * (CELL_H + 2) - 2;
const CORNER: f32 = 24.0;
/// The round pictures, across.
const ROUND: usize = 252;

/// The women's cards in the game: 512x1024, and the middle and the radius of the face as in `round_faces.rs`.
const CARDS: [(u64, [usize; 3]); 10] = [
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
/// She hangs from the pole head down: the photo is turned over.
const VANESSA: u64 = 0xF25D_F05B_BA81_00D7;
/// What is shown of a card: all of it across but for its frame, and as high as the page needs.
const CROP_X: usize = 36;
const CROP_W: usize = 440;
const CROP_H: usize = 237;
/// So much of the circle of the face is over the top.
const CROP_UP: usize = 20;

struct Sheet {
    who: People,
    sheet: usize,
    picture: Arc<Painted>,
    /// Everyone has a photo there.
    whole: bool,
}

#[derive(Clone, Copy)]
struct HeldPhotos {
    who: People,
    sheet: usize,
    key: u64,
    ready: bool,
}

struct Photos {
    making: bool,
    made: Option<Sheet>,
    held: Option<HeldPhotos>,
    /// They could not be made, or VISE did not take them: not again while the phone is out.
    refused: Option<People>,
    last_used: u64,
    next_release: u64,
}
static PHOTOS: Mutex<Photos> = Mutex::new(Photos { making: false, made: None, held: None, refused: None, last_used: 0, next_release: 0 });
/// There are photos for VISE.
static PHOTOS_PENDING: AtomicBool = AtomicBool::new(false);

fn people_now() -> (People, usize) {
    let ads = fappages::active_ads();
    let who: People = std::array::from_fn(|i| crate::men_photos::round_of(ads[i].display_name, ads[i].portrait_tex_id));
    let sheet = if !fappages::is_lucia_mode() {
        0
    } else if !fappages::is_lucia_client_mode_active() {
        1
    } else if ads.iter().zip(who).all(|(a, w)| a.portrait_tex_id == w) {
        2
    } else {
        3
    };
    (who, sheet)
}

/// Gets the photos of the list going. Nothing here is a fault of the page: it goes on without them.
fn prepare_photos() {
    let (who, sheet) = people_now();
    let mut p = lock(&PHOTOS);
    let there = p.held.is_some_and(|h| h.who == who);
    let made = p.made.as_ref().is_some_and(|m| m.who == who);
    let refused = p.refused == Some(who);
    PHOTOS_PENDING.store(made && !there && !refused, Ordering::Release);
    if p.making || made || there || refused {
        return;
    }
    p.making = true;
    drop(p);
    let ads = fappages::active_ads();
    let work = move || {
        let begun = Instant::now();
        let made = std::panic::catch_unwind(|| paint_photos(|i| photo_of(ads[i].display_name, ads[i].portrait_tex_id), |i| ads[i].display_name))
            .unwrap_or_else(|_| Err("it broke".into()));
        let mut p = lock(&PHOTOS);
        p.making = false;
        match made {
            // Not if the switch of their photos was turned meanwhile: some may be of before and some of after.
            Ok(_) if fappages::active_ads().as_ptr() == ads.as_ptr() && people_now().0 != who => {}
            Ok((picture, missing)) => {
                tracing::info!("{PREFIX} photos of list {sheet} made in {} ms; without one: {missing:?}", begun.elapsed().as_millis());
                p.made = Some(Sheet { who, sheet, picture: Arc::new(picture), whole: missing.is_empty() });
            }
            Err(why) => {
                tracing::warn!("{PREFIX} the photos cannot be made: {why}");
                p.refused = Some(who);
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("intimacy-fapphotos".into()).spawn(work) {
        tracing::warn!("{PREFIX} no thread for the photos ({e})");
        let mut p = lock(&PHOTOS);
        p.making = false;
        p.refused = Some(who);
    }
}

/// Hands the photos to VISE, as `upload` does with the page. Those of another list go back first.
fn upload_photos(now: u64, next: &AtomicU64) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if now < next.load(Ordering::Relaxed) || BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let who = people_now().0;
    let job = PHOTOS.try_lock().ok().and_then(|p| {
        let m = p.made.as_ref().filter(|m| m.who == who && p.held.is_none_or(|h| h.who != who))?;
        // Not in the frames in which the game may still draw the others.
        (p.held.is_none() || now >= p.last_used + RELEASE_AFTER_MS).then(|| (m.sheet, m.picture.clone(), p.held))
    });
    if let Some((ctx, put)) = crate::vise_phone::picture_api()
        && let Some((sheet, picture, old)) = job
    {
        if let Some(old) = old {
            release_photos(old);
        }
        let begun = Instant::now();
        let mut key = 0;
        // SAFETY: entry checked against the table's size; VISE copies the pixels during the call.
        let status =
            unsafe { put(ctx as *mut c_void, SHEETS[sheet].0.as_ptr(), picture.width, picture.height, picture.rgba.as_ptr(), picture.rgba.len(), &mut key) };
        let mut p = lock(&PHOTOS);
        match status {
            OK if key != 0 => {
                tracing::info!("{PREFIX} VISE took the photos of list {sheet} (key {key:#018x}, {} us)", begun.elapsed().as_micros());
                p.held = Some(HeldPhotos { who, sheet, key, ready: false });
                p.last_used = now;
                PHOTOS_PENDING.store(false, Ordering::Release);
            }
            UNAVAILABLE => next.store(now + RETRY_MS, Ordering::Relaxed),
            _ => {
                tracing::warn!("{PREFIX} VISE did not take the photos (status {status}); the page goes without them");
                p.refused = Some(who);
                PHOTOS_PENDING.store(false, Ordering::Release);
            }
        }
    }
    BUSY.store(false, Ordering::Release);
}

/// An older VISE keeps them.
fn release_photos(h: HeldPhotos) {
    let Some((ctx, release)) = crate::vise_phone::picture_release_api() else { return };
    let status = unsafe { release(ctx as *mut c_void, h.key) };
    if status == OK || status == NOT_FOUND {
        let mut p = lock(&PHOTOS);
        if p.held.is_some_and(|now| now.key == h.key) {
            p.held = None;
        }
        tracing::info!("{PREFIX} photos given back to VISE");
    }
}

/// With the phone away. What was made is kept for the next time, unless somebody has no photo there.
fn give_back_photos(now: u64) {
    let mut p = lock(&PHOTOS);
    PHOTOS_PENDING.store(false, Ordering::Release);
    p.refused = None;
    if p.made.as_ref().is_some_and(|m| !m.whole) {
        p.made = None;
    }
    let Some(h) = p.held else { return };
    if now < p.last_used + RELEASE_AFTER_MS || now < p.next_release {
        return;
    }
    p.next_release = now + 1_000;
    drop(p);
    release_photos(h);
}

/// The photos of the list, once the game has them.
fn photos(hook: &Hook, now: u64) -> Option<HeldPhotos> {
    let who = people_now().0;
    let mut h = lock(&PHOTOS).held.filter(|h| h.who == who)?;
    // Never held across a call into the game.
    if !h.ready && hook.native(N_IN_DICT, &[h.key, u64::from(joaat32(SHEETS[h.sheet].1))]).is_none_or(|v| v & 0xFF == 0) {
        return None;
    }
    h.ready = true;
    let mut p = lock(&PHOTOS);
    p.held.as_mut().filter(|now| now.key == h.key)?.ready = true;
    p.last_used = now;
    Some(h)
}

fn cell(i: usize) -> (usize, usize) {
    (i % COLUMNS * (CELL_W + 2), i / COLUMNS * (CELL_H + 2))
}

/// The photo of row `i` in its place on the page.
fn photo_sprite(i: usize) -> Sprite {
    let (x, y) = cell(i.min(AD_COUNT - 1));
    let [px, py, pw, ph] = PHOTO.map(|v| v as f32);
    let (w, h) = (W as f32, H as f32);
    // Half a pixel less all round: nothing of what is beside it.
    let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
    let (tw, th) = (SHEET_W as f32, SHEET_H as f32);
    Sprite {
        at: [(px + pw / 2.0) / w, (py + ph / 2.0) / h, pw / w, ph / h],
        uv: [x / tw, y / th, (x + CELL_W as f32 - 1.0) / tw, (y + CELL_H as f32 - 1.0) / th],
    }
}

/// What somebody has in the phone.
enum Photo {
    /// `CELL_W` by `CELL_H`.
    Wide(Plane<4>),
    /// A square with nothing outside the circle.
    Round(Plane<4>),
}

/// The women have a card in the game. The men, and Lucia, only the round picture of their chats, by the same way as the notices.
fn photo_of(name: &str, tex: u64) -> Option<Photo> {
    if let Some((_, face)) = CARDS.iter().find(|c| c.0 == tex) {
        match std::panic::catch_unwind(|| crate::men_photos::of_the_game(tex)).unwrap_or_else(|_| Err("it broke".into())) {
            Ok(p) if (p.w, p.h) == (512, 1024) => return Some(Photo::Wide(of_card(&p, *face, tex == VANESSA))),
            Ok(_) => tracing::warn!("{PREFIX} the photo of {name} is not a card"),
            Err(why) => tracing::warn!("{PREFIX} no photo of {name}: {why}"),
        }
        return None;
    }
    let i = crate::round_faces::image(name, tex)?;
    let px = i.rgba.chunks_exact(4).map(|p| std::array::from_fn(|c| f32::from(p[c]))).collect();
    Some(Photo::Round(Plane { w: i.width as usize, h: i.height as usize, px }))
}

fn of_card(p: &Plane<4>, [_, y, r]: [usize; 3], over: bool) -> Plane<4> {
    // Where the face is from the top as it is seen.
    let seen = if over { p.h - y } else { y };
    let top = (seen + CROP_UP).saturating_sub(r).min(p.h - CROP_H);
    let mut part = p.cut(if over { p.w - CROP_X - CROP_W } else { CROP_X }, if over { p.h - top - CROP_H } else { top }, CROP_W, CROP_H);
    if over {
        part.px.reverse();
    }
    part.sized(CELL_W, CELL_H)
}

/// The photos of the ten rows, and who has none: they have their first letter.
fn paint_photos(photo: impl Fn(usize) -> Option<Photo>, name: impl Fn(usize) -> &'static str) -> Result<(Painted, Vec<&'static str>), String> {
    let half = |v: usize| v as f32 / 2.0;
    let pen = Pen::new(&[Font::new("Segoe UI", 44.0, 700)])?;
    let mut cv = Canvas::new(half(SHEET_W), half(SHEET_H));
    let byte = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    let mut missing = Vec::new();
    for i in 0..AD_COUNT {
        let (x0, y0) = cell(i);
        let photo = photo(i);
        let back = match &photo {
            Some(Photo::Wide(p)) => p.clone(),
            // The middle of the circle, dark and blurred.
            Some(Photo::Round(p)) => {
                let (w, h) = (p.w / 2, p.w / 2 * CELL_H / CELL_W);
                let mut back = p.cut((p.w - w) / 2, (p.h - h) / 2, w, h).sized(64, 34).blurred(4).sized(CELL_W, CELL_H);
                back.px.iter_mut().for_each(|c| *c = std::array::from_fn(|k| if k < 3 { c[k] * 0.35 } else { 255.0 }));
                back
            }
            None => Plane { w: CELL_W, h: CELL_H, px: vec![[f32::from(CARD[0]), f32::from(CARD[1]), f32::from(CARD[2]), 255.0]; CELL_W * CELL_H] },
        };
        for (k, c) in back.px.iter().enumerate() {
            let (x, y) = (k % CELL_W, k / CELL_W);
            let out = |v: usize, all: usize| ((v as f32 + 0.5 - half(all)).abs() - (half(all) - CORNER)).max(0.0);
            let inside = (CORNER + 0.5 - out(x, CELL_W).hypot(out(y, CELL_H))).clamp(0.0, 1.0);
            cv.blend(x0 + x, y0 + y, [byte(c[0]), byte(c[1]), byte(c[2])], inside);
        }
        if let Some(Photo::Wide(_)) = photo {
            continue;
        }
        // A ring, and the round picture in it.
        let (mx, my) = (half(2 * x0 + CELL_W) / 2.0, half(2 * y0 + CELL_H) / 2.0);
        let across = half(ROUND);
        let disc = |cv: &mut Canvas, more: f32, c: [u8; 3]| {
            let d = across + more;
            cv.round_box(mx - d / 2.0, my - d / 2.0, d, d, d / 2.0, c, 1.0);
        };
        disc(&mut cv, 6.0, GOLD);
        disc(&mut cv, 0.0, CHOSEN);
        match photo {
            Some(Photo::Round(mut p)) => {
                // Colours by how solid they are, so that nothing shines through from outside the circle.
                p.px.iter_mut().for_each(|p| (0..3).for_each(|c| p[c] *= p[3] / 255.0));
                for (k, c) in p.sized(ROUND, ROUND).px.iter().enumerate() {
                    let solid = c[3].clamp(0.0, 255.0) / 255.0;
                    let rgb = [0, 1, 2].map(|n| byte(c[n] / solid.max(0.01)));
                    cv.blend(x0 + (CELL_W - ROUND) / 2 + k % ROUND, y0 + (CELL_H - ROUND) / 2 + k / ROUND, rgb, solid);
                }
            }
            _ => {
                let name = name(i);
                missing.push(name);
                let letter = pen.ink(&name.chars().take(1).collect::<String>(), 0)?;
                cv.text(&letter, mx - letter.units() / 2.0, my, ROSE);
            }
        }
    }
    Ok((Painted { width: cv.w as u32, height: cv.h as u32, rgba: cv.px }, missing))
}

// On the phone -----------------------------------------------------------------------------------

fn id(v: u64) -> i32 {
    v as u32 as i32
}
fn word(id: i32) -> u64 {
    u64::from(id as u32)
}

fn player(hook: &Hook) -> Option<Handle> {
    hook.native2(N_PLAYER, &[]).filter(|h| *h != [0; 2])
}

/// The phone in one of the hands of `ped`.
fn phone_of(hook: &Hook, ped: Handle) -> Option<Handle> {
    let model = hook.native(N_PHONE_MODEL, &ped)? as u32;
    let is_it = |e: &Handle| *e != [0; 2] && hook.native(N_MODEL, e).map(|m| m as u32) == Some(model);
    if model == 0 {
        return None;
    }
    [N_RIGHT_HAND, N_LEFT_HAND].into_iter().find_map(|hand| hook.native2(hand, &ped).filter(is_it))
}

fn on_phone(hook: &Hook, phone: Handle) -> Option<i32> {
    hook.native(N_ON_PHONE, &[phone[0], phone[1], SLOT]).map(id)
}

/// `None`: the game did not take the order. What its answer means is not known; it goes in the log.
fn put_on_phone(hook: &Hook, phone: Handle, surface: i32) -> Option<i32> {
    hook.native(N_PUT, &[phone[0], phone[1], SLOT, word(surface)]).map(id)
}

fn said(surface: Option<i32>) -> String {
    surface.map_or("nothing".to_owned(), |s| s.to_string())
}

fn frame_number(hook: &Hook) -> Option<u32> {
    hook.native(N_FRAME, &[]).map(|v| v as u32)
}

/// Puts our surface on the phone. `Ok(false)`: not yet.
fn attach(hook: &Hook) -> Result<bool, String> {
    let Some(player) = player(hook) else { return Ok(false) };
    let Some(phone) = phone_of(hook, player) else { return Ok(false) };
    // Without one of its own there would be nothing to give back.
    let Some(own) = on_phone(hook, phone).filter(|&s| s > 0) else { return Ok(false) };
    let screen = hook.native(N_SCREEN, &[]).map(id).filter(|&s| s >= 0).ok_or("the surface of the screen is not known")?;
    let ours = hook.native(N_ALLOC, &[W as u64, H as u64, FORMAT, 0]).map(id).ok_or("the game lends no surface")?;
    // The screen is 0: with that number the page would cover the game.
    if ours <= 0 || ours == own || ours == screen {
        return Err(format!("the game lent surface {ours}, with {own} on the phone and {screen} on the screen"));
    }
    LENT.fetch_add(1, Ordering::Relaxed);
    let new = Shown { player, phone, ours, own, screen, puts: 0, last_frame: None, frames: 0, missed: 0, total_us: 0, max_us: 0 };
    // From here on it is given back, whatever happens.
    *lock(&SHOWN) = Some(new);
    let answer = put_on_phone(hook, phone, ours).ok_or("our surface cannot be put on the phone")?;
    let after = said(on_phone(hook, phone));
    tracing::info!("{PREFIX} surface {ours} put on the phone: the game answers {answer}, and says {own} is on it before and {after} after");
    STATE.compare_exchange(WAITING, DRAWING, Ordering::AcqRel, Ordering::Acquire).ok();
    Ok(true)
}

/// The page is over.
fn detach(hook: &Hook, s: Shown, why: &'static str) {
    *lock(&LEAVING) = Some(Leaving { s, why, turns: 0, tells: 0, told: None, tried: None });
    *lock(&SHOWN) = None;
    leave(hook);
}

/// The phone is told its own surface again, and the game gets ours in a later frame, when the phone does not draw it any
/// more. What the game says is on the phone can only hold that back. If the phone does not take its own, it is tried again
/// in the next frames.
fn leave(hook: &Hook) {
    let Some(mut l) = *lock(&LEAVING) else { return };
    let mut s = l.s;
    let frame = frame_number(hook);
    let exists = hook.native2(N_EXISTS, &s.phone).map(|v| v[0] & 0xFF != 0);
    if exists == Some(false) {
        free(hook, &l, "the phone is gone");
        return;
    }
    // Once per frame: the game may call us more often, or stand still.
    if frame.is_some() && frame == l.tried {
        return;
    }
    l.tried = frame;
    let now = on_phone(hook, s.phone);
    let shows_ours = now.is_none_or(|n| n == s.ours);
    if shows_ours {
        l.tells = 0;
    }
    if exists == Some(true) && l.tells >= TELLS && l.told.is_some() && frame.is_some() && !shows_ours {
        free(hook, &l, &format!("the phone was given its own surface {} in {TELLS} frames, the last one a frame ago", s.own));
        return;
    }
    if l.turns >= MAX_LEAVE_TURNS {
        *lock(&LEAVING) = None;
        // One is lost, and no more.
        FAULTS.store(MAX_FAULTS, Ordering::Release);
        tracing::warn!(
            "{PREFIX} page off ({}): THE PHONE MAY STILL HAVE SURFACE {} after {} frames, so it is NOT GIVEN BACK; {}; surfaces lent {}, given back {}; off until the game is started again",
            l.why,
            s.ours,
            l.turns,
            cost(&s),
            LENT.load(Ordering::Relaxed),
            FREED.load(Ordering::Relaxed)
        );
        return;
    }
    l.turns += 1;
    if exists == Some(true) {
        // The last one it had is what it gets back.
        if let Some(n) = now.filter(|&n| n > 0 && n != s.ours) {
            s.own = n;
            l.s = s;
        }
        l.told = put_on_phone(hook, s.phone, s.own).and(frame);
        l.tells = if l.told.is_some() { l.tells + 1 } else { 0 };
    }
    *lock(&LEAVING) = Some(l);
}

/// The game gets our surface back.
fn free(hook: &Hook, l: &Leaving, phone: &str) {
    // Never twice, whatever happens.
    *lock(&LEAVING) = None;
    let s = &l.s;
    let freed = hook.native(N_FREE, &[word(s.ours)]).is_some();
    if freed {
        FREED.fetch_add(1, Ordering::Relaxed);
    }
    tracing::info!(
        "{PREFIX} page off ({}): {phone}; surface {} {}, after {} tries; {}; surfaces lent {}, given back {}",
        l.why,
        s.ours,
        if freed { "given back" } else { "NOT GIVEN BACK" },
        l.turns,
        cost(s),
        LENT.load(Ordering::Relaxed),
        FREED.load(Ordering::Relaxed)
    );
}

fn cost(s: &Shown) -> String {
    let each = s.total_us / u64::from(s.frames.max(1));
    format!("{} frames, {each} us each (longest {}), {} game frames without it", s.frames, s.max_us, s.missed)
}

/// What is drawn goes to our surface while this lives, and to the screen after it, whatever happens.
struct Aim<'a>(&'a Hook, i32);
impl<'a> Aim<'a> {
    fn at(hook: &'a Hook, s: &Shown) -> Option<Self> {
        let aim = Aim(hook, s.screen);
        hook.native(N_DRAW_ON, &[word(s.ours)]).map(|_| aim)
    }
}
impl Drop for Aim<'_> {
    fn drop(&mut self) {
        self.0.native(N_DRAW_ON, &[word(self.1)]);
    }
}

/// One frame of the page.
fn draw(hook: &Hook, mut s: Shown, now: u64) -> Result<(), String> {
    let begun = Instant::now();
    let frame = frame_number(hook).ok_or("the game's frame number cannot be read")?;
    if s.last_frame == Some(frame) {
        return Ok(());
    }
    let Some(held) = picture(hook) else { return Ok(()) };
    let there = on_phone(hook, s.phone).ok_or("the surface of the phone cannot be read")?;
    if there != s.ours && there > 0 {
        // The last one it had is what it gets back.
        s.own = there;
    }
    // Not in the frame in which it was put on.
    if there != s.ours && s.frames > 0 && s.puts <= MAX_PUTS {
        s.puts += 1;
        if s.puts <= MAX_PUTS {
            let answer = put_on_phone(hook, s.phone, s.ours).ok_or("our surface cannot be put on the phone again")?;
            let after = said(on_phone(hook, s.phone));
            tracing::info!(
                "{PREFIX} the game says surface {there} is on the phone; ours is put on again ({} of {MAX_PUTS}): it answers {answer}, and says {after} after",
                s.puts
            );
        } else {
            tracing::info!("{PREFIX} the game still says surface {there} is on the phone; ours is not put on again, and the page goes on");
        }
    }
    // The same row for both.
    let chosen = fappages::chosen();
    let list = sprites(chosen, MARK.load(Ordering::Acquire), held.size);
    let photos = photos(hook, now);
    {
        let _aim = Aim::at(hook, &s).ok_or("the game does not draw on our surface")?;
        if !list.iter().all(|p| hook.draw(held.key, PICTURE_NAME, p, 1.0)) {
            return Err("the game's sprite call was refused".into());
        }
        // Not a fault of the page: the card stays empty, and the next frame asks again.
        static SAID: AtomicBool = AtomicBool::new(false);
        if let Some(h) = photos
            && !hook.draw(h.key, SHEETS[h.sheet].1, &photo_sprite(chosen), 1.0)
            && !SAID.swap(true, Ordering::Relaxed)
        {
            tracing::warn!("{PREFIX} the game refused to draw the photo; the page goes on without it");
        }
    }
    if let Some(last) = s.last_frame {
        s.missed += frame.wrapping_sub(last).saturating_sub(1).min(1_000);
    }
    s.last_frame = Some(frame);
    let us = begun.elapsed().as_micros() as u64;
    s.frames += 1;
    s.total_us += us;
    s.max_us = s.max_us.max(us);
    *lock(&SHOWN) = Some(s);
    lock(&ART).last_used = now;
    LAST_OK.store(now, Ordering::Release);
    if s.frames == 1 {
        let after = now.saturating_sub(OPENED.load(Ordering::Acquire));
        tracing::info!("{PREFIX} DRAWING on surface {}, in the place of {}, {after} ms after opening", s.ours, s.own);
    }
    Ok(())
}

/// One turn of our script. Returns how long to wait, in ms; 0 is the next frame.
pub fn script_step(now: u64) -> u32 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    static NEXT_PHOTOS: AtomicU64 = AtomicU64::new(0);
    if !ON.load(Ordering::Acquire) {
        return 1_000;
    }
    let Some(hook) = crate::sprite::hook() else { return 250 };
    if PENDING.load(Ordering::Acquire) {
        upload(now, &NEXT);
    } else if PHOTOS_PENDING.load(Ordering::Acquire) {
        upload_photos(now, &NEXT_PHOTOS);
    }
    let open = wanted();
    let state = STATE.load(Ordering::Acquire);
    if lock(&LEAVING).is_some() {
        leave(&hook);
        return 0;
    }
    let shown = *lock(&SHOWN);
    if let Some(s) = shown {
        let gone = player(&hook) != Some(s.player);
        let why = if !open {
            "Fappages closed"
        } else if gone {
            "another player"
        } else if state != DRAWING {
            "not wanted any more"
        } else if !fappages::in_list() {
            "an ad is open"
        } else if phone_of(&hook, s.player) != Some(s.phone) {
            "the phone is not in the hand"
        } else {
            if !crate::rva::is_game_paused() && let Err(why) = draw(&hook, s, now) {
                fail(&why);
                detach(&hook, s, "a fault");
            }
            return 0;
        };
        detach(&hook, s, why);
        // Closed and opened again at once is a new visit.
        if open && state == DRAWING {
            give_up(why);
        }
        return 0;
    }
    if !open {
        if crate::rva::is_cellphone_active() {
            return 50;
        }
        give_back(now);
        give_back_photos(now);
        return 100;
    }
    let settled = now.saturating_sub(OPENED.load(Ordering::Acquire)) >= ATTACH_AFTER_MS;
    if on() && state == WAITING && settled && fappages::in_list() && !crate::rva::is_game_paused() && picture(&hook).is_some() {
        let done = attach(&hook);
        let shown = *lock(&SHOWN);
        // Drawn at once: the phone never shows an empty surface.
        let done = done.and_then(|_| shown.map_or(Ok(()), |s| draw(&hook, s, now)));
        if let Err(why) = done {
            fail(&why);
            if let Some(s) = shown {
                detach(&hook, s, "a fault");
            }
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fappages::sim_player as they;
    use crate::sim::{self, isolated};
    use crate::sprite::{N_DRAW, png, sim_hook};

    const PIC: u64 = 0x5649_0000_0000_0077;
    const OWN: i32 = 41;
    const MODEL: u64 = 0xABCD;
    const PLAYER: Handle = [0x11, 0x22];
    const PHONE: Handle = [0x33, 0x44];

    /// The game's side.
    struct Game {
        call: (u64, Vec<u64>),
        frame: u32,
        player: Handle,
        /// In the right hand and in the left.
        hands: [Handle; 2],
        exists: bool,
        /// What the phone shows.
        slot: i32,
        /// What the game says it shows, when that is not the same.
        says: Option<i32>,
        /// The frame in which the phone was last told a surface.
        told: u32,
        next: i32,
        lent: Vec<i32>,
        /// Where drawing goes; 0 is the screen.
        target: i32,
        drawn: Vec<(i32, Vec<u64>)>,
        /// This one gives no answer.
        refuse: Option<u64>,
        /// Only the photos are not drawn.
        refuse_photos: bool,
        in_dict: bool,
        put: i32,
        pictures: i32,
        /// So many times the phone keeps the surface it has, though it was told another one.
        keeps: u32,
        /// The photos VISE has, by the number of their name, what it answers about them, and those drawn in this frame.
        sheets: Vec<usize>,
        put_photos: i32,
        photos_in_dict: bool,
        photos: Vec<(usize, [u32; 4])>,
        /// So many times they were handed over.
        photos_put: u32,
    }
    const SHEET_KEY: u64 = 0x5649_0000_0000_0100;
    static G: Mutex<Game> = Mutex::new(Game {
        call: (0, Vec::new()),
        frame: 0,
        player: PLAYER,
        hands: [PHONE, [0; 2]],
        exists: true,
        slot: OWN,
        says: None,
        told: 0,
        next: 100,
        lent: Vec::new(),
        target: 0,
        drawn: Vec::new(),
        refuse: None,
        refuse_photos: false,
        in_dict: true,
        put: OK,
        pictures: 0,
        keeps: 0,
        sheets: Vec::new(),
        put_photos: OK,
        photos_in_dict: true,
        photos: Vec::new(),
        photos_put: 0,
    });
    fn g() -> MutexGuard<'static, Game> {
        lock(&G)
    }
    /// More than one thing of it at once: the lock is taken only once.
    fn with<R>(f: impl FnOnce(&mut Game) -> R) -> R {
        f(&mut g())
    }
    fn phone_state() -> (i32, usize) {
        with(|g| (g.slot, g.lent.len()))
    }

    /// The clock given to our script, and when the page's picture was last drawn.
    static CLOCK: AtomicU64 = AtomicU64::new(0);
    static PAGE_DRAWN: AtomicU64 = AtomicU64::new(0);
    fn page_in_use() -> bool {
        let last = PAGE_DRAWN.load(Ordering::Relaxed);
        last != 0 && CLOCK.load(Ordering::Relaxed) < last + 300
    }

    unsafe extern "C" fn put(_: *mut c_void, name: *const i8, w: u32, h: u32, _: *const u8, len: usize, key: *mut u64) -> i32 {
        let name = unsafe { CStr::from_ptr(name.cast()) };
        if let Some(i) = SHEETS.iter().position(|s| s.0 == name) {
            assert_eq!((w as usize, h as usize, len), (SHEET_W, SHEET_H, SHEET_W * SHEET_H * 4));
            let mut g = g();
            if g.put_photos == OK {
                assert!(g.sheets.is_empty(), "one at a time");
                g.sheets.push(i);
                g.photos_put += 1;
                unsafe { *key = SHEET_KEY + i as u64 };
            }
            return g.put_photos;
        }
        assert_eq!(name, PICTURE);
        assert_eq!((w as usize, h as usize, len), (PIC_W, H, PIC_W * H * 4));
        let mut g = g();
        if g.put == OK {
            assert!(g.pictures == 0 || !page_in_use(), "replaced while the game may draw it");
            g.pictures = 1;
            unsafe { *key = PIC };
        }
        g.put
    }
    unsafe extern "C" fn release(_: *mut c_void, key: u64) -> i32 {
        if key != PIC {
            let mut g = g();
            assert_eq!(g.sheets.pop(), Some((key - SHEET_KEY) as usize));
            return OK;
        }
        assert!(!page_in_use(), "given back while the game may draw it");
        g().pictures = 0;
        OK
    }
    unsafe extern "C" fn register(_: *mut c_void, _: unsafe extern "C" fn()) {}
    unsafe extern "C" fn wait(_: u32) {}
    unsafe extern "C" fn init(h: u64) {
        g().call = (h, Vec::new());
    }
    unsafe extern "C" fn push(v: u64) {
        g().call.1.push(v);
    }
    unsafe extern "C" fn exists(_: u64) -> u8 {
        1
    }
    unsafe extern "C" fn call() -> *mut u64 {
        static mut ANSWER: [u64; 4] = [0; 4];
        let mut g = g();
        let (h, a) = g.call.clone();
        if g.refuse == Some(h) || (g.refuse_photos && h == N_DRAW && a[0] != PIC) {
            return std::ptr::null_mut();
        }
        let two = |h: Handle| [h[0], h[1], 0, 0];
        let one = |v: u64| [v, 0, 0, 0];
        let r = match h {
            N_FRAME => one(g.frame.into()),
            N_IN_DICT if a[0] != PIC => {
                let i = (a[0] - SHEET_KEY) as usize;
                assert_eq!(a[1], u64::from(joaat32(SHEETS[i].1)));
                assert!(g.sheets.contains(&i));
                one(g.photos_in_dict.into())
            }
            N_IN_DICT => {
                assert_eq!(a, [PIC, u64::from(joaat32(PICTURE_NAME))]);
                one(g.in_dict.into())
            }
            N_PLAYER => two(g.player),
            N_PHONE_MODEL => {
                assert_eq!(a, g.player);
                one(MODEL)
            }
            N_RIGHT_HAND => two(g.hands[0]),
            N_LEFT_HAND => two(g.hands[1]),
            N_MODEL => one(if a[1] == PHONE[1] { MODEL } else { 7 }),
            N_EXISTS => one(g.exists.into()),
            N_SCREEN => one(0),
            N_ALLOC => {
                assert_eq!(a, [690, 1206, 28, 0]);
                g.next += 1;
                let n = g.next;
                g.lent.push(n);
                one(word(n))
            }
            N_FREE => {
                let n = id(a[0]);
                assert!(g.lent.contains(&n), "{n} is not lent");
                assert!(g.target != n, "still drawing on it");
                assert!(!g.exists || g.slot != n, "the phone still shows it: its lock screen comes");
                assert!(!g.exists || g.frame != g.told, "in the frame in which the phone let go of it");
                g.lent.retain(|&v| v != n);
                one(0)
            }
            N_ON_PHONE => one(word(g.says.unwrap_or(g.slot))),
            N_PUT => {
                assert_eq!(a.len(), 4);
                assert!(g.exists, "on a thing that is gone");
                g.told = g.frame;
                if g.keeps > 0 {
                    g.keeps -= 1;
                } else {
                    g.slot = id(a[3]);
                }
                one(1)
            }
            N_DRAW_ON => {
                g.target = id(a[0]);
                one(0)
            }
            N_DRAW if a[0] != PIC => {
                assert_eq!(a.len(), 15);
                let i = (a[0] - SHEET_KEY) as usize;
                assert_eq!(a[1], u64::from(joaat32(SHEETS[i].1)));
                assert!(g.sheets.contains(&i) && g.photos_in_dict, "drawn, and VISE does not have it");
                assert!(g.lent.contains(&g.target), "drawn somewhere else");
                let uv = std::array::from_fn(|k| a[11 + k] as u32);
                g.photos.push((i, uv));
                one(0)
            }
            N_DRAW => {
                assert_eq!(a.len(), 15);
                assert_eq!(a[..2], [PIC, u64::from(joaat32(PICTURE_NAME))]);
                PAGE_DRAWN.store(CLOCK.load(Ordering::Relaxed), Ordering::Relaxed);
                let t = g.target;
                g.drawn.push((t, a));
                one(0)
            }
            _ => panic!("{h:#x}"),
        };
        unsafe {
            ANSWER = r;
            (&raw mut ANSWER).cast()
        }
    }

    /// The keys and the buttons that are down.
    static KEY: AtomicI32 = AtomicI32::new(0);
    static BUTTONS: AtomicU32 = AtomicU32::new(0);
    pub fn key_down(vk: i32) -> bool {
        KEY.load(Ordering::Relaxed) == vk
    }
    pub fn buttons_down() -> u32 {
        BUTTONS.load(Ordering::Relaxed)
    }
    /// A key or a button, as `accept_down` reads it.
    #[derive(Clone, Copy, Debug)]
    enum With {
        Key(i32),
        Button(u32),
    }
    impl With {
        fn down(self, on: bool) {
            match self {
                Self::Key(vk) => KEY.store(if on { vk } else { 0 }, Ordering::Relaxed),
                Self::Button(b) => BUTTONS.store(if on { b } else { 0 }, Ordering::Relaxed),
            }
        }
    }

    /// Time, the mod's tick and our script.
    struct Phone {
        t: u64,
    }
    impl Phone {
        fn new() -> Self {
            ON.store(true, Ordering::Release);
            Self::as_set()
        }
        /// On or off as it was left.
        fn as_set() -> Self {
            sim_hook(Some(Hook { register, wait, init, push, call, exists }));
            crate::vise_phone::set_picture_api(Some(put));
            crate::vise_phone::set_picture_release(Some(release));
            let mut p = Self { t: crate::now_ms() + 10_000 };
            sim::set_phone(true);
            p.until("a picture", || lock(&ART).held.is_some());
            assert_eq!(with(|g| (g.slot, g.lent.len(), g.drawn.len())), (OWN, 0, 0), "nothing on the phone before it is opened");
            p
        }
        /// One frame. Returns what was drawn.
        fn step(&mut self) -> Vec<Vec<u64>> {
            self.frame(true)
        }
        fn frame(&mut self, script: bool) -> Vec<Vec<u64>> {
            self.t += 20;
            g().frame += 1;
            with(|g| (g.drawn.clear(), g.photos.clear()));
            fappages::tick();
            tick(self.t);
            CLOCK.store(self.t, Ordering::Relaxed);
            if script {
                script_step(self.t);
            }
            let g = g();
            assert_eq!(g.target, 0, "drawing was left on the phone");
            assert!(g.drawn.iter().all(|d| d.0 != 0 && g.lent.contains(&d.0)), "drawn somewhere else");
            assert!(g.lent.len() <= 1);
            g.drawn.iter().map(|d| d.1.clone()).collect()
        }
        fn run(&mut self, ms: u64) {
            for _ in 0..ms / 20 {
                self.step();
            }
        }
        fn until(&mut self, what: &str, done: impl Fn() -> bool) {
            for _ in 0..2_000 {
                self.step();
                if done() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            panic!("never: {what}");
        }
        fn open(&mut self) {
            sim::set_phone(true);
            let painted = || lock(&ART).held.is_some_and(|h| h.list == list_now()) || !on();
            self.until("a picture", painted);
            they::open();
            self.run(300);
        }
        fn shows_page(&mut self) -> bool {
            let n = self.step().len();
            let g = g();
            assert_eq!(n > 0, g.lent.contains(&g.slot));
            n > 0
        }
        /// The phone is told its own, and ours goes back.
        fn leaves(&mut self) {
            (0..=TELLS).for_each(|_| _ = self.step());
        }
        /// As if we had never been there.
        #[track_caller]
        fn clean(&mut self) {
            self.leaves();
            assert!(self.step().is_empty());
            let g = g();
            assert_eq!((g.slot, g.lent.len()), (OWN, 0));
        }
        #[track_caller]
        fn old_app(&mut self, i: usize) {
            self.clean();
            assert!(!takes_accept());
            they::choose(i);
            they::accept(i);
            assert!(they::in_ad(), "accepting opens the ad again");
        }
    }

    /// The list changes with the page on the phone: the picture of the new one waits until the game is done with the old one,
    /// and goes nowhere when the list is the old one again before that. `put` fails when it comes too soon.
    #[test]
    fn a_page_in_use_is_not_replaced() {
        isolated("fappages_screen::tests::a_page_in_use_is_not_replaced", || {
            sim::play_as(crate::rva::LUCIA_MODEL_KEY);
            fappages::set_lucia_fappages_mode_choice(0);
            let mut p = Phone::new();
            p.run(60);
            p.open();
            assert!(p.shows_page());
            let held = || lock(&ART).held.map(|h| h.list);
            for on in [true, false] {
                they::set_vip(on);
                p.until("painted", || lock(&ART).painted.is_some() || held() == Some(list_now()));
                p.until("the new page", || held() == Some(list_now()));
                p.run(200);
            }
            // There and back.
            assert!(p.shows_page());
            let before = held();
            they::set_vip(true);
            p.step();
            for _ in 0..400 {
                if lock(&ART).painting.is_none() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert!(lock(&ART).painted.is_some());
            they::set_vip(false);
            p.run(1_000);
            assert!(p.shows_page() && held() == before);
            assert!(lock(&ART).painted.is_none() && !PENDING.load(Ordering::Relaxed), "nothing waits for ever");
            have_photos(&mut p);
        });
    }

    /// Whose photo is on the page: the list it is of, and the row.
    fn photo_now() -> Option<(usize, usize)> {
        let g = g();
        assert!(g.photos.len() <= 1);
        let &(sheet, uv) = g.photos.first()?;
        let row = (0..AD_COUNT).find(|&i| photo_sprite(i).uv.map(f32::to_bits) == uv).expect("a whole one");
        Some((sheet, row))
    }
    fn have_photos(p: &mut Phone) {
        p.until("the photos", || lock(&PHOTOS).held.is_some_and(|h| h.who == people_now().0));
    }

    /// The photo is of the chosen row, in the same frame, however fast and from wherever it is chosen, and the mark is
    /// another thing.
    #[test]
    fn the_photo_is_of_the_chosen_row() {
        isolated("fappages_screen::tests::the_photo_is_of_the_chosen_row", || {
            let mut p = Phone::new();
            for (list, sheet) in [((false, false), 0), ((true, false), 1), ((true, true), 2)] {
                sim::play_as(if list.0 { crate::rva::LUCIA_MODEL_KEY } else { crate::rva::JASON_MODEL_KEY });
                fappages::set_lucia_fappages_mode_choice(if list.1 { 0 } else { 1 });
                p.run(60);
                have_photos(&mut p);
                p.open();
                assert!(p.shows_page());
                assert_eq!(photo_now(), Some((sheet, 0)));
                // One row at a time to the end and back, then anywhere, several in a frame.
                for i in (1..AD_COUNT).chain((0..AD_COUNT).rev()).chain([9, 0, 7, 2, 5]) {
                    they::choose((i + 3) % AD_COUNT);
                    they::choose(i);
                    p.step();
                    assert_eq!(photo_now(), Some((sheet, i)));
                }
                wait_a_press();
                they::accept(5);
                they::choose(8);
                p.step();
                assert_eq!((photo_now(), MARK.load(Ordering::Relaxed)), (Some((sheet, 8)), 5));
                they::back();
                p.clean();
                assert_eq!(photo_now(), None);
            }
            // It is only made and handed over when the list is another one.
            assert_eq!(g().photos_put, 3);
            // Away: VISE has it back, and it is not made again for the next time.
            sim::set_phone(false);
            p.run(1_500);
            assert!(with(|g| g.sheets.is_empty()) && lock(&PHOTOS).held.is_none());
            assert_eq!(LENT.load(Ordering::Relaxed), FREED.load(Ordering::Relaxed));
            assert_eq!(FAULTS.load(Ordering::Relaxed), 0);
        });
    }

    /// Without the photos the page is there as ever, with nobody on the card, and one still books.
    #[test]
    fn without_photos_the_page_goes_on() {
        isolated("fappages_screen::tests::without_photos_the_page_goes_on", || {
            // VISE has no room, or cannot take them yet, or the game does not have them.
            for case in 0..3 {
                with(|g| (g.put_photos, g.photos_in_dict) = ([5, 7, OK][case], false));
                let mut p = Phone::new();
                p.until("the photos", || {
                    let p = lock(&PHOTOS);
                    if case == 2 { p.held.is_some() } else { p.made.is_some() }
                });
                p.open();
                for i in [3, 4] {
                    they::choose(i);
                    assert!(p.shows_page(), "{case}");
                    assert_eq!(photo_now(), None);
                }
                assert_eq!(lock(&PHOTOS).refused.is_some(), case == 0);
                // Later they can come: at once, or with the phone out again.
                with(|g| (g.put_photos, g.photos_in_dict) = (OK, true));
                if case > 0 {
                    have_photos(&mut p);
                    p.step();
                    assert_eq!(photo_now(), Some((0, 4)), "{case}");
                }
                wait_a_press();
                they::accept(4);
                p.step();
                wait_a_press();
                they::accept(4);
                p.step();
                assert!(!fappages::is_open());
                assert_eq!(crate::phone::chat_spec().unwrap().display_name, fappages::FAPPAGES_ADS[4].display_name);
                p.clean();
                sim::set_phone(false);
                p.run(1_500);
                assert!(g().sheets.is_empty() && lock(&PHOTOS).refused.is_none());
            }
            assert_eq!(LENT.load(Ordering::Relaxed), FREED.load(Ordering::Relaxed));
            assert_eq!(FAULTS.load(Ordering::Relaxed), 0);
        });
    }

    /// The lines of the log that this file writes, from this thread.
    #[derive(Clone, Default)]
    struct Lines(Arc<Mutex<Vec<(tracing::Level, String)>>>);
    impl Lines {
        fn with(&self, what: &str) -> usize {
            self.0.lock().unwrap().iter().filter(|l| l.1.contains(what)).count()
        }
        fn all(&self) -> Vec<(tracing::Level, String)> {
            self.0.lock().unwrap().clone()
        }
    }
    impl tracing::Subscriber for Lines {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, e: &tracing::Event<'_>) {
            struct Text(String);
            impl tracing::field::Visit for Text {
                fn record_debug(&mut self, _: &tracing::field::Field, v: &dyn std::fmt::Debug) {
                    self.0 += &format!("{v:?}");
                }
            }
            let mut text = Text(String::new());
            e.record(&mut text);
            if e.metadata().target().ends_with("::fappages_screen") {
                self.0.lock().unwrap().push((*e.metadata().level(), text.0));
            }
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// The game draws the page and not the photo: the page goes on, and it is said once. The page itself is another thing.
    #[test]
    fn a_refused_photo_is_no_fault_of_the_page() {
        isolated("fappages_screen::tests::a_refused_photo_is_no_fault_of_the_page", || {
            let said = Lines::default();
            tracing::subscriber::with_default(said.clone(), || {
                let mut p = Phone::new();
                have_photos(&mut p);
                g().refuse_photos = true;
                // More visits than faults are allowed, and many frames in each.
                for _ in 0..5 {
                    p.open();
                    for i in 0..AD_COUNT {
                        they::choose(i);
                        assert!(p.shows_page());
                        assert_eq!(photo_now(), None);
                    }
                    they::back();
                    p.clean();
                }
                assert_eq!((FAULTS.load(Ordering::Relaxed), said.with("refused to draw the photo")), (0, 1));
                assert!(on());
                // It comes back by itself, in the same visit, and one can book.
                p.open();
                assert_eq!(photo_now(), None);
                g().refuse_photos = false;
                they::choose(4);
                assert!(p.shows_page());
                assert_eq!(photo_now(), Some((0, 4)));
                g().refuse_photos = true;
                wait_a_press();
                they::accept(4);
                p.step();
                wait_a_press();
                they::accept(4);
                p.step();
                assert_eq!(crate::phone::chat_spec().unwrap().display_name, fappages::FAPPAGES_ADS[4].display_name);
                p.clean();
                assert_eq!((FAULTS.load(Ordering::Relaxed), said.with("refused to draw the photo")), (0, 1));
                // The page refused is a fault, as ever.
                sim::set_phone(false);
                p.run(1_500);
                p.open();
                assert!(p.shows_page());
                g().refuse = Some(N_DRAW);
                p.step();
                g().refuse = None;
                assert_eq!(FAULTS.load(Ordering::Relaxed), 1);
                p.clean();
                assert_eq!(LENT.load(Ordering::Relaxed), FREED.load(Ordering::Relaxed));
            });
        });
    }

    /// To another list with the photos of the first one still there: those are never on the page of the other.
    #[test]
    fn the_photos_of_one_list_are_not_for_another() {
        isolated("fappages_screen::tests::the_photos_of_one_list_are_not_for_another", || {
            let mut p = Phone::new();
            have_photos(&mut p);
            for (lucia, sheet) in [(true, 2), (false, 0), (true, 2)] {
                sim::play_as(if lucia { crate::rva::LUCIA_MODEL_KEY } else { crate::rva::JASON_MODEL_KEY });
                p.run(40);
                they::open();
                let mut seen = 0;
                for i in 0..400 {
                    they::choose(i % AD_COUNT);
                    p.step();
                    if let Some(now) = photo_now() {
                        assert_eq!(now, (sheet, i % AD_COUNT));
                        seen += 1;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                assert!(seen > 0);
                they::back();
                p.clean();
            }
        });
    }

    /// With their own photos the clients are other pictures, under another name.
    #[test]
    fn the_clients_have_the_faces_of_their_chats() {
        crate::men_photos::sim("fappages_screen::tests::the_clients_have_the_faces_of_their_chats", || {
            they::set_list(true, false);
            crate::photos::set_enabled(true);
            crate::men_photos::set_enabled(false);
            let (stock, sheet) = people_now();
            assert_eq!((stock, sheet), (fappages::FAPPAGES_LUCIA_CLIENT_ADS.each_ref().map(|a| a.portrait_tex_id), 2));
            crate::men_photos::set_enabled(true);
            let (who, sheet) = people_now();
            assert_eq!(sheet, 3);
            assert_eq!(who.iter().zip(&stock).filter(|(a, b)| a != b).count(), crate::men_photos::CLIENTS);
            crate::men_photos::use_test_archive();
            // Devon has one in the test's file; Giorgio is not in it: his letter, and nobody else's face.
            let ads = &fappages::FAPPAGES_LUCIA_CLIENT_ADS;
            let of = |name: &str| ads.iter().find(|a| a.display_name == name).map(|a| photo_of(a.display_name, a.portrait_tex_id)).unwrap();
            assert!(matches!(of("Devon"), Some(Photo::Round(p)) if (p.w, p.h) == (256, 256)));
            assert!(of("Giorgio").is_none());
            let (_, missing) = paint_photos(|i| photo_of(ads[i].display_name, ads[i].portrait_tex_id), |i| ads[i].display_name).unwrap();
            assert_eq!(missing, ["My Listing", "Andre", "Giorgio", "Omar", "TipDollaz"]);
        });
    }

    /// Each photo is in its own place and of its own colour, with round corners and nothing between them.
    #[test]
    fn the_photos_are_as_designed() {
        assert!(SHEET_W <= PIC_W && SHEET_H <= H, "VISE takes the page, so it takes this");
        let colour = |i: usize| [20.0 * i as f32 + 10.0, 200.0, 30.0, 255.0];
        let photo = |i: usize| match i % 3 {
            0 => Some(Photo::Wide(Plane { w: CELL_W, h: CELL_H, px: vec![colour(i); CELL_W * CELL_H] })),
            1 => Some(Photo::Round(Plane { w: 256, h: 256, px: vec![colour(i); 256 * 256] })),
            _ => None,
        };
        let (p, missing) = paint_photos(photo, |i| fappages::FAPPAGES_ADS[i].display_name).unwrap();
        assert_eq!((p.width as usize, p.height as usize), (SHEET_W, SHEET_H));
        assert_eq!(missing, [2, 5, 8].map(|i| fappages::FAPPAGES_ADS[i].display_name));
        let at = |x: usize, y: usize| &p.rgba[(y * SHEET_W + x) * 4..][..4];
        for i in 0..AD_COUNT {
            let (x, y) = cell(i);
            let c = colour(i).map(|v| v as u8);
            let near = |a: &[u8]| (0..3).all(|k| a[k].abs_diff(c[k]) < 2) && a[3] == 255;
            assert_eq!(at(x, y)[3], 0, "round corners");
            assert_eq!(at(x + CELL_W / 2, y + 2)[3], 255);
            assert!(near(at(x + CELL_W / 2 + 60, y + CELL_H / 2 + 60)) == (i % 3 < 2), "{i}");
            assert!(near(at(x + 40, y + CELL_H / 2)) == (i % 3 == 0), "{i}");
            // The ring.
            if i % 3 > 0 {
                assert_eq!(at(x + (CELL_W - ROUND) / 2 - 3, y + CELL_H / 2)[..3], GOLD);
            }
            let s = photo_sprite(i);
            assert!((s.uv[0] * SHEET_W as f32 - (x as f32 + 0.5)).abs() < 0.01 && (s.uv[3] * SHEET_H as f32 - (y + CELL_H) as f32 + 0.5).abs() < 0.01);
        }
        // Everyone of Jason's has a card, with the head in what is shown of it, the right way up.
        for a in &fappages::FAPPAGES_ADS {
            let (tex, [x, y, r]) = *CARDS.iter().find(|c| c.0 == a.portrait_tex_id).expect(a.display_name);
            let mut card = Plane { w: 512, h: 1024, px: vec![[0.0, 0.0, 0.0, 255.0]; 512 * 1024] };
            // Red in the face, green where the hair is.
            let over = tex == VANESSA;
            for (k, c) in card.px.iter_mut().enumerate() {
                let (dx, dy) = ((k % 512) as f32 - x as f32, (k / 512) as f32 - y as f32);
                let dy = if over { -dy } else { dy };
                if dx.hypot(dy) < r as f32 * 0.6 {
                    *c = if dy < 0.0 { [0.0, 255.0, 0.0, 255.0] } else { [255.0, 0.0, 0.0, 255.0] };
                }
            }
            let shown = of_card(&card, [x, y, r], over);
            let all = |p: &Plane<4>, c: usize| p.px.iter().filter(|p| p[c] > 128.0).count() as f32;
            let scale = (CELL_W * CELL_H) as f32 / (CROP_W * CROP_H) as f32;
            for c in [0, 1] {
                assert!((all(&shown, c) / (all(&card, c) * scale) - 1.0).abs() < 0.03, "{}: cut off", a.display_name);
            }
            let middle = |c: usize| shown.px.iter().enumerate().filter(|(_, p)| p[c] > 128.0).map(|(k, _)| k / CELL_W).sum::<usize>() as f32 / all(&shown, c);
            assert!(middle(1) < middle(0), "{}: head down", a.display_name);
        }
    }

    #[test]
    fn off_it_does_nothing() {
        isolated("fappages_screen::tests::off_it_does_nothing", || {
            sim_hook(Some(Hook { register, wait, init, push, call, exists }));
            crate::vise_phone::set_picture_api(Some(put));
            sim::set_phone(true);
            assert!(!on_with("intimacy.fappages_page = 0\n"));
            let mut p = Phone { t: 1_000_000 };
            p.run(200);
            they::open();
            p.run(1_000);
            assert_eq!(with(|g| (g.call.0, g.pictures, g.slot)), (0, 0, OWN), "no call into the game");
            assert!(g().sheets.is_empty() && !lock(&PHOTOS).making && lock(&PHOTOS).made.is_none());
            assert!(!takes_accept());
            // The press that opened the app is over by now.
            std::thread::sleep(std::time::Duration::from_millis(300));
            they::choose(4);
            they::accept(4);
            assert!(they::in_ad(), "one press opens the ad, as ever");
            assert_eq!((MARK.load(Ordering::Relaxed), take_book_request()), (-1, None));
            // And only "Text to Book" there books.
            p.run(400);
            assert!(they::in_ad() && fappages::wants_book_prompt() && crate::phone::chat_spec().is_none());
            fappages::on_book_prompt_triggered();
            assert_eq!(crate::phone::chat_spec().unwrap().rate_usd, fappages::FAPPAGES_ADS[4].rate_usd);
        });
    }
    /// Starts with this `mods.ini`; whether the page is on. Only in a process of its own.
    fn on_with(ini: &str) -> bool {
        let file = std::env::temp_dir().join(format!("visf-fappages-{}.ini", std::process::id()));
        std::fs::write(&file, ini).unwrap();
        // SAFETY: the only test of this process, and none of its threads reads the environment now.
        unsafe { std::env::set_var("BBC_MODS_INI", &file) };
        super::init();
        std::fs::remove_file(&file).unwrap();
        ON.load(Ordering::Relaxed)
    }

    /// On without a line, and the line of the test builds says nothing any more.
    #[test]
    fn it_is_on_unless_the_file_says_0() {
        isolated("fappages_screen::tests::it_is_on_unless_the_file_says_0", || {
            let said = Lines::default();
            tracing::subscriber::with_default(said.clone(), || {
                for ini in [
                    "",
                    "intimacy.enabled = 1\n",
                    "intimacy.fappages_page = 1\n",
                    "intimacy.fappages_screen_test = 1\n",
                    "intimacy.fappages_screen_test = 0\n",
                    "intimacy.fappages_screen_test = 0\nintimacy.fappages_page = 1\n",
                ] {
                    assert!(on_with(ini), "{ini:?}");
                }
                assert!(said.all().is_empty(), "nothing to say");
                assert!(!on_with("intimacy.fappages_screen_test = 1\nintimacy.fappages_page = 0\n"));
                assert_eq!(said.all(), [(tracing::Level::INFO, format!("{PREFIX} intimacy.fappages_page = 0: the Fappages of always"))]);
                // As the player has it: the page, and two presses book.
                assert!(on_with("intimacy.enabled = 1\nintimacy.fappages_screen_test = 1\n"));
                let mut p = Phone::as_set();
                p.open();
                assert!(p.shows_page() && takes_accept());
                for _ in 0..2 {
                    wait_a_press();
                    they::accept(4);
                    p.step();
                }
                assert_eq!(crate::phone::chat_spec().unwrap().display_name, fappages::FAPPAGES_ADS[4].display_name);
                p.clean();
                assert_eq!((FAULTS.load(Ordering::Relaxed), said.with("FAILED")), (0, 0));
                assert!(said.all().iter().all(|l| l.0 == tracing::Level::INFO), "{:?}", said.all());
            });
        });
    }

    /// The Fappages of always from the first press, one line in the log and no fault, however long and often. With a VISE
    /// that comes later the page is there from the next visit.
    #[test]
    fn without_vise_it_is_the_fappages_of_always() {
        isolated("fappages_screen::tests::without_vise_it_is_the_fappages_of_always", || {
            let said = Lines::default();
            tracing::subscriber::with_default(said.clone(), || {
                assert!(on_with(""));
                sim_hook(Some(Hook { register, wait, init, push, call, exists }));
                let mut p = Phone { t: 1_000_000 };
                sim::set_phone(false);
                p.run(200);
                assert_eq!(said.all(), [], "nothing before the phone is out");
                for _ in 0..5 {
                    sim::set_phone(true);
                    p.run(200);
                    they::open();
                    assert!(!takes_accept(), "from the first moment");
                    p.run(200);
                    assert!(!takes_accept());
                    wait_a_press();
                    they::choose(4);
                    they::accept(4);
                    assert!(they::in_ad());
                    p.run(4_000);
                    they::back();
                    they::back();
                    sim::set_phone(false);
                    p.run(200);
                }
                let line = (tracing::Level::INFO, format!("{PREFIX} no VISE that takes pictures: the Fappages of always"));
                assert_eq!(said.all(), [line]);
                assert_eq!((FAULTS.load(Ordering::Relaxed), said.with("FAILED")), (0, 0));
                assert_eq!(with(|g| (g.call.0, g.pictures, g.slot)), (0, 0, OWN), "no call into the game");
                // It is found with Fappages open: not in this visit.
                sim::set_phone(true);
                they::open();
                p.run(100);
                crate::vise_phone::set_picture_api(Some(put));
                crate::vise_phone::set_picture_release(Some(release));
                p.run(400);
                assert!(!takes_accept() && !p.shows_page());
                they::back();
                p.run(40);
                p.open();
                assert!(takes_accept() && p.shows_page());
                they::back();
                p.clean();
                assert_eq!(FAULTS.load(Ordering::Relaxed), 0);
            });
        });
    }

    /// The press before is over by now.
    fn wait_a_press() {
        std::thread::sleep(std::time::Duration::from_millis(300));
    }

    #[test]
    fn it_follows_the_list_and_one_press_only_marks() {
        isolated("fappages_screen::tests::it_follows_the_list_and_one_press_only_marks", || {
            let mut p = Phone::new();
            they::open();
            wait_a_press();
            // Before the page is there nothing is marked, however often.
            for _ in 0..2 {
                they::accept(0);
                wait_a_press();
            }
            p.run(100);
            assert_eq!(g().lent.len(), 0, "a moment for whoever had the phone before");
            p.run(200);
            assert!(p.shows_page());
            let size = (PIC_W as u32, H as u32);
            let frame = |chosen, mark| sprites(chosen, mark, size).into_iter().map(|s| s.uv.map(f32::to_bits)).collect::<Vec<_>>();
            let same = |d: Vec<Vec<u64>>| d.into_iter().map(|a| std::array::from_fn(|i| a[11 + i] as u32)).collect::<Vec<[u32; 4]>>();
            assert_eq!(same(p.step()), frame(0, -1));
            for i in [1, 2, 9, 8, 0, 5] {
                they::choose(i);
                assert_eq!(same(p.step()), frame(i, -1), "{i}");
            }
            they::accept(5);
            assert_eq!(same(p.step()), frame(5, 5));
            // The same press told again, or held down: the mark stays, and no more.
            for _ in 0..20 {
                they::accept(5);
                assert_eq!(same(p.step()), frame(5, 5));
            }
            // Another row takes the mark, and the first one has to be marked again.
            for i in [6, 5, 6] {
                wait_a_press();
                they::choose(i);
                they::accept(i);
                assert_eq!(same(p.step()), frame(i, i as i32));
            }
            // Looking at others does not take it away.
            they::choose(7);
            assert_eq!(same(p.step()), frame(7, 6));
            assert!(!they::in_ad() && fappages::is_open() && crate::phone::chat_spec().is_none());
            assert!(!fappages::wants_book_prompt());
            they::back();
            p.clean();
            // Nothing of it is left for the next visit.
            p.open();
            assert_eq!(same(p.step()), frame(0, -1));
        });
    }

    /// The game may tell a key held down again and again, and one press twice. Neither is a second press; a second one is,
    /// however soon.
    fn only_a_new_press_books(all: &[With]) {
        let mut p = Phone::new();
        let booked = || !fappages::is_open() && crate::phone::chat_spec().is_some();
        for &with in all {
            for quick in [false, true] {
                p.open();
                assert!(p.shows_page());
                wait_a_press();
                they::choose(1);
                with.down(true);
                they::accept(1);
                // Held: told again after half a second, as a keyboard does, and then faster.
                if !quick {
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    for _ in 0..8 {
                        p.step();
                        they::accept(1);
                        std::thread::sleep(std::time::Duration::from_millis(40));
                    }
                }
                p.step();
                with.down(false);
                // Told once more when it is let go, and in the next frame.
                they::accept(1);
                p.step();
                they::accept(1);
                p.step();
                assert!(fappages::is_open(), "{with:?}: one press");
                assert_eq!(MARK.load(Ordering::Relaxed), 1);
                // On another row it marks, and holding it there does not book either.
                with.down(true);
                they::choose(2);
                they::accept(2);
                p.step();
                they::accept(2);
                p.step();
                assert!(fappages::is_open());
                assert_eq!(MARK.load(Ordering::Relaxed), 2);
                with.down(false);
                p.step();
                with.down(true);
                they::accept(2);
                p.step();
                assert!(booked(), "{with:?}: a second press");
                assert_eq!(crate::phone::chat_spec().unwrap().display_name, fappages::active_ads()[2].display_name);
                with.down(false);
                p.clean();
            }
        }
        assert_eq!(FAULTS.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_key_held_down_does_not_book() {
        isolated("fappages_screen::tests::a_key_held_down_does_not_book", || {
            only_a_new_press_books(&[With::Key(0x0D), With::Key(0x20), With::Key(0x01)]);
        });
    }

    #[test]
    fn a_button_held_down_does_not_book() {
        isolated("fappages_screen::tests::a_button_held_down_does_not_book", || {
            only_a_new_press_books(&[With::Button(crate::gamepad::BTN_A)]);
        });
    }

    /// Marks row 1 with `with`, and lets go of it `after` ms later.
    fn mark_with(p: &mut Phone, with: With, after: u64) {
        p.open();
        assert!(p.shows_page());
        wait_a_press();
        they::choose(1);
        with.down(true);
        they::accept(1);
        p.step();
        std::thread::sleep(std::time::Duration::from_millis(after));
        with.down(false);
        p.step();
        assert!(fappages::is_open());
        assert_eq!(MARK.load(Ordering::Relaxed), 1);
    }
    #[track_caller]
    fn booked(p: &mut Phone) {
        p.step();
        assert!(!fappages::is_open());
        assert_eq!(crate::phone::chat_spec().unwrap().display_name, fappages::active_ads()[1].display_name);
        p.clean();
    }

    #[test]
    fn a_key_and_then_a_button_book() {
        isolated("fappages_screen::tests::a_key_and_then_a_button_book", || {
            let mut p = Phone::new();
            let (enter, a) = (With::Key(0x0D), With::Button(crate::gamepad::BTN_A));
            for (first, then) in [(enter, a), (a, enter)] {
                mark_with(&mut p, first, 80);
                std::thread::sleep(std::time::Duration::from_secs(1));
                then.down(true);
                they::accept(1);
                then.down(false);
                booked(&mut p);
            }
        });
    }

    /// The second press is over before we look, or is of a key that is not in our lists: it counts, but not right after the
    /// first one was let go.
    #[test]
    fn a_second_press_that_is_not_seen_books() {
        isolated("fappages_screen::tests::a_second_press_that_is_not_seen_books", || {
            let mut p = Phone::new();
            for with in [With::Key(0x0D), With::Button(crate::gamepad::BTN_A)] {
                // Held for longer than the wait: that is counted from letting go.
                mark_with(&mut p, with, 400);
                they::accept(1);
                p.step();
                assert!(fappages::is_open(), "{with:?}: told once more");
                wait_a_press();
                they::accept(1);
                booked(&mut p);
            }
            // Neither one is seen.
            p.open();
            assert!(p.shows_page());
            wait_a_press();
            they::choose(1);
            they::accept(1);
            p.step();
            they::accept(1);
            p.step();
            assert!(fappages::is_open());
            wait_a_press();
            they::accept(1);
            booked(&mut p);
        });
    }

    /// The game tells of every press some frames before we read it, and we read that it is let go as late.
    #[test]
    fn a_controller_that_is_read_late_books_with_the_second_press() {
        isolated("fappages_screen::tests::a_controller_that_is_read_late_books_with_the_second_press", || {
            let mut p = Phone::new();
            let a = With::Button(crate::gamepad::BTN_A);
            let late = || std::thread::sleep(std::time::Duration::from_millis(40));
            for held in [100, 700] {
                p.open();
                assert!(p.shows_page());
                wait_a_press();
                they::choose(1);
                they::accept(1);
                p.step();
                late();
                a.down(true);
                p.step();
                // Held, and told again and again.
                for _ in 0..held / 50 {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    they::accept(1);
                    p.step();
                }
                late();
                a.down(false);
                p.step();
                assert!(fappages::is_open());
                assert_eq!(MARK.load(Ordering::Relaxed), 1);
                wait_a_press();
                // Not read yet.
                they::accept(1);
                booked(&mut p);
            }
        });
    }

    #[test]
    fn a_press_is_followed_until_the_next_one() {
        use Press::*;
        assert_eq!(Press::new(true, 0).then(true, 900), Down);
        assert_eq!(Down.then(false, 1).then(false, 900), Up { since: 1 });
        assert_eq!(Up { since: 1 }.then(true, 2).then(false, 3), Again, "also when the game tells it as it is let go");
        // The controller is read a little later than the game tells of it: that is still the first press.
        assert_eq!(Press::new(false, 1_000).then(true, 1_000 + LATE_MS - 1), Down);
        assert_eq!(Press::new(false, 1_000).then(false, 1_050).then(true, 1_000 + LATE_MS), Again);
        // The arrows and the sticks accept nothing.
        BUTTONS.store(!ACCEPT_BUTTONS, Ordering::Relaxed);
        KEY.store(0x28, Ordering::Relaxed);
        assert!(!accept_down());
        BUTTONS.store(0, Ordering::Relaxed);
        KEY.store(0, Ordering::Relaxed);
    }

    /// In every list: the second press opens the chat of that row, which hires for the price on the card, and the phone has
    /// its own surface again.
    #[test]
    fn the_second_press_books_for_the_price_on_the_card() {
        isolated("fappages_screen::tests::the_second_press_books_for_the_price_on_the_card", || {
            let mut p = Phone::new();
            for list in [(false, false, false), (true, false, false), (true, true, false), (true, true, true)] {
                sim::play_as(if list.0 { crate::rva::LUCIA_MODEL_KEY } else { crate::rva::JASON_MODEL_KEY });
                fappages::set_lucia_fappages_mode_choice(if list.1 { 0 } else { 1 });
                they::set_vip(list.2);
                p.run(60);
                assert_eq!(list_now(), list);
                for i in [0, 4, 9] {
                    if list.1 && i == 0 {
                        continue;
                    }
                    let card = cards_now()[i].price.clone().unwrap();
                    p.open();
                    assert!(p.shows_page(), "{list:?}");
                    // Another one was open before.
                    they::set_active((i + 1) % AD_COUNT);
                    they::choose(i);
                    wait_a_press();
                    they::accept(i);
                    p.step();
                    assert!(fappages::is_open());
                    wait_a_press();
                    they::accept(i);
                    p.step();
                    assert!(!fappages::is_open(), "{list:?} {i}");
                    assert_eq!(they::active(), i);
                    let who = crate::phone::chat_spec().expect("the chat");
                    assert_eq!((who.display_name, who.model_key), (fappages::active_ads()[i].display_name, fappages::active_ads()[i].model_key));
                    assert_eq!(who.rate_usd, fappages::effective_ad_rate(i));
                    assert_eq!(card, format!("{}${}", if list.1 { "+" } else { "" }, who.rate_usd));
                    assert_eq!(who.is_paying_client, list.1);
                    p.clean();
                    assert_eq!(take_book_request(), None);
                    // The old app books the same one.
                    they::open();
                    they::set_active(i);
                    they::put_ad();
                    assert!(fappages::active_ad_book_prompt_label().unwrap().contains(&format!("({card})")));
                    fappages::on_book_prompt_triggered();
                    let old = crate::phone::chat_spec().unwrap();
                    assert_eq!((old.display_name, old.rate_usd), (who.display_name, who.rate_usd));
                    p.run(100);
                }
            }
            assert_eq!(LENT.load(Ordering::Relaxed), FREED.load(Ordering::Relaxed));
            assert_eq!(FAULTS.load(Ordering::Relaxed), 0);
        });
    }

    /// Lucia's own listing is nobody to hire: no price, and the question of always.
    #[test]
    fn her_own_listing_asks_and_has_no_price() {
        isolated("fappages_screen::tests::her_own_listing_asks_and_has_no_price", || {
            sim::play_as(crate::rva::LUCIA_MODEL_KEY);
            let mut p = Phone::new();
            for vip in [false, true] {
                they::set_vip(vip);
                assert_eq!(cards_now()[0].price, None);
                assert!(cards_now()[1..].iter().all(|c| c.price.is_some()));
            }
            they::set_vip(false);
            p.open();
            assert!(p.shows_page());
            wait_a_press();
            they::accept(0);
            p.step();
            assert!(!crate::native_ui::is_modal_open());
            wait_a_press();
            they::accept(0);
            p.step();
            assert!(crate::native_ui::is_modal_open() && !fappages::is_open());
            assert!(crate::phone::chat_spec().is_none());
            p.clean();
        });
    }

    /// Between the second press and the tick that books something came in the way: not now, and not later.
    #[test]
    fn what_cannot_be_booked_now_is_not_booked_later() {
        isolated("fappages_screen::tests::what_cannot_be_booked_now_is_not_booked_later", || {
            let mut p = Phone::new();
            sim::set_mission(Some(false));
            for case in 0..6 {
                p.open();
                assert!(p.shows_page(), "{case}");
                wait_a_press();
                they::accept(3);
                p.step();
                wait_a_press();
                they::accept(3);
                match case {
                    0 => sim::set_phone(false),
                    1 => they::back(),
                    2 => they::put_ad(),
                    3 => sim::set_paused(true),
                    4 => {
                        they::back();
                        they::open();
                    }
                    _ => crate::SCENE_ACTIVE.store(true, Ordering::Release),
                }
                p.step();
                sim::set_phone(true);
                sim::set_paused(false);
                crate::SCENE_ACTIVE.store(false, Ordering::Release);
                p.run(200);
                assert!(crate::phone::chat_spec().is_none(), "{case}");
                sim::set_phone(false);
                p.run(100);
            }
            assert_eq!(FAULTS.load(Ordering::Relaxed), 0);
        });
    }

    /// The VIP prices are other ones: the picture with the old ones is not shown.
    #[test]
    fn other_prices_are_another_picture() {
        isolated("fappages_screen::tests::other_prices_are_another_picture", || {
            sim::play_as(crate::rva::LUCIA_MODEL_KEY);
            let mut p = Phone::new();
            p.until("the clients", || lock(&ART).held.is_some_and(|h| h.list == (true, true, false)));
            let hook = crate::sprite::hook().unwrap();
            assert!(picture(&hook).is_some());
            let before = cards_now().map(|c| c.price);
            they::set_vip(true);
            assert!(cards_now().iter().zip(&before).skip(1).all(|(c, b)| c.price != *b));
            assert!(picture(&hook).is_none(), "the old prices");
            p.until("the new prices", || lock(&ART).held.is_some_and(|h| h.list == (true, true, true)));
            assert!(picture(&hook).is_some());
        });
    }

    #[test]
    fn every_way_out_leaves_the_phone_as_it_was() {
        isolated("fappages_screen::tests::every_way_out_leaves_the_phone_as_it_was", || {
            let mut p = Phone::new();
            for n in 0..12 {
                p.open();
                assert!(p.shows_page(), "{n}");
                they::back();
                p.clean();
            }
            assert_eq!((LENT.load(Ordering::Relaxed), FREED.load(Ordering::Relaxed)), (12, 12));

            // Closed and opened again within a frame.
            p.open();
            they::back();
            they::open();
            p.run(400);
            assert!(p.shows_page());

            // Put away: VISE gets its picture back too.
            sim::set_phone(false);
            p.clean();
            p.run(1_500);
            assert_eq!(g().pictures, 0);
            assert!(!fappages::is_open());
            sim::set_phone(true);
            p.until("the picture again", || lock(&ART).held.is_some());

            // Into a car: the phone in the hand is gone.
            p.open();
            assert!(p.shows_page());
            with(|g| (g.hands, g.exists) = ([[0; 2]; 2], false));
            p.step();
            assert!(g().lent.is_empty());
            with(|g| (g.hands, g.exists, g.slot) = ([PHONE, [0; 2]], true, OWN));
            p.run(200);
            std::thread::sleep(std::time::Duration::from_millis(300));
            p.old_app(3);
            sim::set_phone(false);
            p.run(100);

            // From one hand to the other is the same phone.
            sim::set_phone(true);
            p.open();
            assert!(p.shows_page());
            g().hands = [[0; 2], PHONE];
            assert!(p.shows_page());

            // Pause: scripts may stand still or not, and it goes on after it.
            sim::set_paused(true);
            for i in 0..400 {
                p.frame(i > 200);
            }
            sim::set_paused(false);
            assert!(p.shows_page());

            // Dead, and later another save: other things in the world.
            sim::set_dead(0, true);
            p.clean();
            sim::set_dead(0, false);
            they::back();
            p.run(100);
            p.open();
            assert!(p.shows_page());
            with(|g| (g.player, g.hands, g.exists) = ([0x55, 0x66], [[0; 2]; 2], false));
            p.step();
            assert!(g().lent.is_empty());
            with(|g| (g.hands, g.exists, g.slot) = ([PHONE, [0; 2]], true, OWN));
            they::back();
            p.run(100);

            // To Lucia: other names.
            p.open();
            assert!(p.shows_page());
            sim::play_as(crate::rva::LUCIA_MODEL_KEY);
            p.clean();
            assert!(!fappages::is_open());
            p.until("her names", || lock(&ART).held.is_some_and(|h| h.list.0));
            p.open();
            assert!(p.shows_page());
            they::back();
            p.clean();
            assert_eq!(LENT.load(Ordering::Relaxed), FREED.load(Ordering::Relaxed));
            assert_eq!(FAULTS.load(Ordering::Relaxed), 0);
        });
    }

    /// The real game (2026-12-23): it says the phone's own surface even right after taking ours.
    #[test]
    fn the_page_stays_when_the_game_always_says_its_own() {
        isolated("fappages_screen::tests::the_page_stays_when_the_game_always_says_its_own", || {
            let mut p = Phone::new();
            g().says = Some(OWN);
            p.open();
            for i in 0..600 {
                assert!(p.shows_page(), "frame {i}");
            }
            assert!(takes_accept());
            std::thread::sleep(std::time::Duration::from_millis(300));
            they::choose(6);
            they::accept(6);
            assert_eq!(MARK.load(Ordering::Relaxed), 6);
            assert!(!they::in_ad() && !fappages::wants_book_prompt());
            assert_eq!(FAULTS.load(Ordering::Relaxed), 0);
        });
    }

    /// The same, and what was seen then: the phone's lock screen, as ours was freed with the phone still on it.
    #[test]
    fn the_phone_gets_its_own_back_whatever_the_game_says() {
        isolated("fappages_screen::tests::the_phone_gets_its_own_back_whatever_the_game_says", || {
            let mut p = Phone::new();
            g().says = Some(OWN);
            for n in 0..5 {
                p.open();
                // Whether the page is still there or not.
                they::back();
                p.run(200);
                assert_eq!(phone_state(), (OWN, 0), "{n}");
                assert!(!fappages::is_open());
            }
            assert_eq!((LENT.load(Ordering::Relaxed), FREED.load(Ordering::Relaxed)), (5, 5));
            assert_eq!(FAULTS.load(Ordering::Relaxed), 0);
        });
    }

    #[test]
    fn every_way_out_when_the_game_always_says_its_own() {
        isolated("fappages_screen::tests::every_way_out_when_the_game_always_says_its_own", || {
            let mut p = Phone::new();
            sim::set_mission(Some(false));
            g().says = Some(OWN);
            // A mission starts, an ad comes, a fault, and the phone is put away: ours is freed some frames later.
            for case in 0..4 {
                p.open();
                assert!(p.shows_page(), "{case}");
                let ours = g().slot;
                match case {
                    0 => sim::set_mission(Some(true)),
                    1 => they::put_ad(),
                    2 => g().refuse = Some(N_DRAW),
                    _ => sim::set_phone(false),
                }
                p.step();
                assert_eq!(phone_state(), (OWN, 1), "{case}: told, and not freed yet");
                // The same frame once more, and the game standing still.
                for _ in 0..50 {
                    script_step(p.t);
                }
                assert_eq!(with(|g| g.lent.clone()), [ours], "{case}");
                g().refuse = None;
                for _ in 1..TELLS {
                    p.step();
                    assert_eq!(phone_state(), (OWN, 1), "{case}: told again");
                }
                p.step();
                assert_eq!(phone_state(), (OWN, 0), "{case}");
                assert!(!takes_accept() || case == 3);
                if case == 0 || case == 2 {
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    p.old_app(4);
                }
                sim::set_mission(Some(false));
                sim::set_phone(false);
                p.run(100);
            }
            // It does not take its own back: ours is not freed under it, whatever is said.
            p.open();
            assert!(p.shows_page());
            let ours = g().slot;
            they::back();
            g().refuse = Some(N_PUT);
            p.run(100);
            assert_eq!(phone_state(), (ours, 1));
            g().refuse = None;
            p.leaves();
            assert_eq!(phone_state(), (OWN, 0));
            assert_eq!(FAULTS.load(Ordering::Relaxed), 1, "the one on purpose");
            assert_eq!(LENT.load(Ordering::Relaxed), FREED.load(Ordering::Relaxed));
        });
    }

    /// It says its own while it still shows ours, and takes some frames to do what it is told.
    #[test]
    fn ours_is_not_freed_while_the_phone_is_slow_and_the_game_says_otherwise() {
        isolated("fappages_screen::tests::ours_is_not_freed_while_the_phone_is_slow_and_the_game_says_otherwise", || {
            let mut p = Phone::new();
            for slow in 1..TELLS {
                g().says = None;
                p.open();
                assert!(p.shows_page());
                let ours = g().slot;
                with(|g| (g.says, g.keeps) = (Some(OWN), slow));
                they::back();
                for frame in 1..=TELLS {
                    p.step();
                    // `N_FREE` of the test's game stops the test if the phone still shows it.
                    assert_eq!(phone_state(), (if frame <= slow { ours } else { OWN }, 1), "{slow}, {frame}");
                }
                p.step();
                assert_eq!(phone_state(), (OWN, 0), "{slow}");
                p.run(100);
            }
            assert_eq!(FAULTS.load(Ordering::Relaxed), 0);
        });
    }

    /// Lucia's clients and those she can hire are other people: the picture of one list is not for the other.
    #[test]
    fn each_list_of_lucias_has_its_own_picture() {
        isolated("fappages_screen::tests::each_list_of_lucias_has_its_own_picture", || {
            sim::play_as(crate::rva::LUCIA_MODEL_KEY);
            fappages::set_lucia_fappages_mode_choice(0);
            let mut p = Phone::new();
            p.until("the clients", || lock(&ART).held.is_some_and(|h| h.list == (true, true, false)));
            p.open();
            assert!(p.shows_page());
            fappages::set_lucia_fappages_mode_choice(1);
            let hook = crate::sprite::hook().unwrap();
            assert!(picture(&hook).is_none(), "the names of the others");
            p.until("the men", || lock(&ART).held.is_some_and(|h| h.list == (true, false, false)));
            assert!(picture(&hook).is_some());
            p.run(300);
            assert_eq!(LENT.load(Ordering::Relaxed), FREED.load(Ordering::Relaxed));
        });
    }

    #[test]
    fn the_game_and_others_may_take_the_phone() {
        isolated("fappages_screen::tests::the_game_and_others_may_take_the_phone", || {
            let mut p = Phone::new();
            p.open();
            for i in 1..=MAX_PUTS as i32 {
                g().slot = OWN + i;
                assert!(p.shows_page());
            }
            // More often than that it is theirs. The page goes on, seen or not, and going back is the way out.
            g().slot = 77;
            for _ in 0..200 {
                assert!(!p.step().is_empty());
            }
            assert_eq!(phone_state(), (77, 1));
            assert!(takes_accept());
            they::back();
            assert!(!fappages::is_open());
            p.leaves();
            assert_eq!(phone_state(), (77, 0));
            assert_eq!(FAULTS.load(Ordering::Relaxed), 0);
            // What it had last is what it gets back.
            g().slot = OWN;
            p.open();
            g().slot = 55;
            assert!(p.shows_page());
            they::back();
            p.leaves();
            assert_eq!(phone_state(), (55, 0));
        });
    }

    #[test]
    fn a_fault_brings_the_old_app_back() {
        isolated("fappages_screen::tests::a_fault_brings_the_old_app_back", || {
            let mut p = Phone::new();
            let on_the_way = [N_SCREEN, N_ALLOC, N_PUT, N_DRAW_ON, N_DRAW, N_FRAME];
            for n in on_the_way {
                FAULTS.store(0, Ordering::Relaxed);
                g().refuse = Some(n);
                p.open();
                assert_eq!(FAULTS.load(Ordering::Relaxed), 1, "{n:#x}");
                g().refuse = None;
                std::thread::sleep(std::time::Duration::from_millis(300));
                p.old_app(2);
                sim::set_phone(false);
                p.run(100);
                sim::set_phone(true);
                p.run(100);
            }
            for n in [N_DRAW, N_DRAW_ON, N_ON_PHONE, N_FRAME] {
                FAULTS.store(0, Ordering::Relaxed);
                p.until("the picture", || lock(&ART).held.is_some());
                p.open();
                assert!(p.shows_page(), "{n:#x}");
                g().refuse = Some(n);
                p.step();
                assert_eq!(FAULTS.load(Ordering::Relaxed), 1, "{n:#x}");
                g().refuse = None;
                p.leaves();
                assert_eq!(phone_state(), (OWN, 0));
                std::thread::sleep(std::time::Duration::from_millis(300));
                p.old_app(1);
                sim::set_phone(false);
                p.run(100);
                sim::set_phone(true);
                p.run(100);
            }
            // The third one is the last.
            FAULTS.store(MAX_FAULTS - 1, Ordering::Relaxed);
            p.until("the picture", || lock(&ART).held.is_some());
            p.open();
            g().refuse = Some(N_DRAW);
            p.step();
            g().refuse = None;
            they::back();
            p.open();
            assert!(!takes_accept() && !p.shows_page());
        });
    }

    #[test]
    fn a_mission_ends_the_page() {
        isolated("fappages_screen::tests::a_mission_ends_the_page", || {
            let mut p = Phone::new();
            sim::set_mission(Some(false));
            p.open();
            assert!(p.shows_page());
            sim::set_mission(Some(true));
            p.step();
            assert_eq!(phone_state(), (OWN, 1));
            p.leaves();
            assert_eq!(phone_state(), (OWN, 0));
            assert!(fappages::is_open());
            std::thread::sleep(std::time::Duration::from_millis(300));
            p.old_app(2);
            they::back();
            they::back();
            p.run(100);
            // Opened during it: never there.
            they::open();
            p.run(600);
            assert_eq!((phone_state(), LENT.load(Ordering::Relaxed)), ((OWN, 0), 1));
            assert!(!takes_accept());
            // Over: not in this visit, but in the next one.
            sim::set_mission(Some(false));
            p.run(600);
            assert!(!p.shows_page());
            they::back();
            p.run(100);
            p.open();
            assert!(p.shows_page());
            // Not known is not a mission.
            sim::set_mission(None);
            assert!(p.shows_page());
            they::back();
            p.clean();
            assert_eq!(FAULTS.load(Ordering::Relaxed), 0);
        });
    }

    #[test]
    fn never_over_an_ad() {
        isolated("fappages_screen::tests::never_over_an_ad", || {
            let mut p = Phone::new();
            // An ad is there when the visit begins.
            they::open();
            they::put_ad();
            p.run(1_000);
            assert_eq!((phone_state(), LENT.load(Ordering::Relaxed)), ((OWN, 0), 0));
            assert!(they::in_ad() && !takes_accept());
            // Back in the list the Fappages of always goes on, and the next visit has the page.
            they::back();
            p.run(400);
            assert!(fappages::is_open() && !p.shows_page());
            std::thread::sleep(std::time::Duration::from_millis(300));
            they::back();
            p.run(100);
            p.open();
            assert!(p.shows_page());
            // An ad comes while the page is there, also when our script sees it before the mod's tick.
            they::put_ad();
            p.t += 20;
            g().frame += 1;
            g().drawn.clear();
            script_step(p.t);
            assert!(g().drawn.is_empty());
            assert_eq!(phone_state(), (OWN, 1));
            p.run(600);
            assert_eq!(phone_state(), (OWN, 0));
            assert!(they::in_ad() && !takes_accept() && !p.shows_page());
            // And between the wait and the page.
            they::back();
            std::thread::sleep(std::time::Duration::from_millis(300));
            they::back();
            p.run(100);
            they::open();
            p.run(100);
            they::put_ad();
            p.t += 1_000;
            script_step(p.t);
            assert_eq!(phone_state(), (OWN, 0));
            assert_eq!((LENT.load(Ordering::Relaxed), FAULTS.load(Ordering::Relaxed)), (1, 0));
        });
    }

    #[test]
    fn what_the_phone_shows_is_not_freed() {
        isolated("fappages_screen::tests::what_the_phone_shows_is_not_freed", || {
            let mut p = Phone::new();
            // The phone lets go some turns later: ours waits for it, and no other one is lent meanwhile.
            p.open();
            assert!(p.shows_page());
            let ours = g().slot;
            g().keeps = 4;
            they::back();
            for turn in 0..4 {
                p.step();
                assert_eq!(phone_state(), (ours, 1), "{turn}");
                they::open();
            }
            p.leaves();
            assert_eq!(phone_state(), (OWN, 0));
            assert_eq!(LENT.load(Ordering::Relaxed), 1);
            they::back();
            p.run(100);

            // What is on it cannot be read, or whether it is there: the same.
            for n in [N_ON_PHONE, N_EXISTS] {
                p.open();
                assert!(p.shows_page());
                they::back();
                g().refuse = Some(n);
                p.run(100);
                assert_eq!(g().lent.len(), 1, "{n:#x}");
                g().refuse = None;
                p.leaves();
                assert_eq!(phone_state(), (OWN, 0), "{n:#x}");
                p.run(100);
            }

            // Another save is loaded in the middle: the phone is gone, and ours goes back at once.
            p.open();
            assert!(p.shows_page());
            g().keeps = 100;
            they::back();
            p.step();
            assert_eq!(g().lent.len(), 1);
            with(|g| (g.player, g.hands, g.exists) = ([0x55, 0x66], [[0; 2]; 2], false));
            p.step();
            assert!(g().lent.is_empty());
            with(|g| (g.hands, g.exists, g.slot, g.keeps) = ([PHONE, [0; 2]], true, OWN, 0));
            p.run(100);
            assert_eq!(FAULTS.load(Ordering::Relaxed), 0);

            // It never lets go: that one stays with the game, once, and the page is off from then on.
            p.open();
            assert!(p.shows_page());
            let ours = g().slot;
            g().keeps = u32::MAX;
            they::back();
            p.run(1_000);
            assert_eq!(phone_state(), (ours, 1));
            assert_eq!(LENT.load(Ordering::Relaxed), FREED.load(Ordering::Relaxed) + 1);
            assert!(!on() && lock(&LEAVING).is_none());
            let lent = LENT.load(Ordering::Relaxed);
            they::open();
            p.run(1_000);
            assert!(!takes_accept());
            assert_eq!((LENT.load(Ordering::Relaxed), phone_state()), (lent, (ours, 1)));
            std::thread::sleep(std::time::Duration::from_millis(300));
            they::choose(1);
            they::accept(1);
            assert!(they::in_ad());
        });
    }

    #[test]
    fn it_does_not_wait_for_ever() {
        isolated("fappages_screen::tests::it_does_not_wait_for_ever", || {
            let mut p = Phone::new();
            // No phone in the hand, no surface on it, no picture in the game.
            for case in 0..3 {
                match case {
                    0 => g().hands = [[9, 9], [0; 2]],
                    1 => g().slot = 0,
                    _ => {
                        lock(&ART).held.as_mut().unwrap().ready = false;
                        g().in_dict = false;
                    }
                }
                p.open();
                assert!(takes_accept() && g().lent.is_empty());
                p.run(3_200);
                assert!(!takes_accept(), "{case}");
                with(|g| (g.hands, g.slot, g.in_dict) = ([PHONE, [0; 2]], OWN, true));
                assert!(!p.shows_page(), "not in this visit");
                they::back();
                p.run(100);
            }
            // The script stops: accepting works again, and the surface goes back once it runs.
            p.open();
            assert!(p.shows_page());
            for _ in 0..200 {
                p.frame(false);
            }
            assert!(!takes_accept() && g().lent.len() == 1);
            p.clean();
            assert_eq!(FAULTS.load(Ordering::Relaxed), 0);
        });
    }

    #[test]
    fn an_accident_is_cleaned_up() {
        isolated("fappages_screen::tests::an_accident_is_cleaned_up", || {
            let mut p = Phone::new();
            p.open();
            assert!(p.shows_page());
            let hook = crate::sprite::hook().unwrap();
            let s = lock(&SHOWN).unwrap();
            let broken = std::panic::catch_unwind(|| {
                let _aim = Aim::at(&hook, &s);
                assert_ne!(g().target, 0);
                panic!("on purpose");
            });
            assert!(broken.is_err() && g().target == 0);
            broke();
            p.clean();
            assert!(fappages::is_open() && !takes_accept());
        });
    }

    #[test]
    fn without_room_in_vise_nothing_changes() {
        isolated("fappages_screen::tests::without_room_in_vise_nothing_changes", || {
            sim_hook(Some(Hook { register, wait, init, push, call, exists }));
            ON.store(true, Ordering::Release);
            sim::set_phone(true);
            let mut p = Phone { t: 1_000_000 };
            // VISE is full.
            crate::vise_phone::set_picture_api(Some(put));
            g().put = 5;
            p.until("three faults", || FAULTS.load(Ordering::Relaxed) >= 1);
            they::open();
            p.run(100);
            p.until("the old app", || !takes_accept());
            assert_eq!(phone_state(), (OWN, 0));
        });
    }

    #[test]
    fn the_page_is_as_designed() {
        let cards = cards_now();
        let p = paint(&cards).unwrap();
        assert_eq!((p.width as usize, p.height as usize, p.rgba.len()), (PIC_W, H, PIC_W * H * 4));
        assert!(p.rgba.chunks_exact(PIC_W * 4).all(|r| r[..W * 4].chunks_exact(4).all(|p| p[3] == 255)), "the page is solid");
        let size = (p.width, p.height);
        for (chosen, mark, n) in [(0, -1, 5), (4, 4, 6), (9, 0, 5), (99, 9, 6)] {
            let s = sprites(chosen, mark, size);
            assert_eq!(s.len(), n);
            for s in &s {
                assert!((0..2).all(|i| s.at[i] - s.at[i + 2] / 2.0 > -1e-5 && s.at[i] + s.at[i + 2] / 2.0 < 1.0 + 1e-5));
                assert!(s.uv.iter().all(|v| (0.0..=1.0).contains(v)));
            }
        }
        // Every name has its own room, with something in it.
        for i in 0..AD_COUNT {
            let r = name_part(i);
            assert!(r.x + r.w <= PIC_W as f32 && r.y + r.h <= H as f32);
            let ink = |x0: usize, w: usize| (0..NAME_H).any(|y| (x0..x0 + w).any(|x| p.rgba[((r.y as usize + y) * PIC_W + x) * 4 + 3] > 200));
            assert!(ink(r.x as usize, 60), "{i}");
            // The price is under the two lines, in a box of its own that ends before the "OK".
            let at = |x: usize, y: usize| &p.rgba[((r.y as usize + y) * PIC_W + r.x as usize + x) * 4..][..4];
            assert_eq!(at(8, 126), [GOLD[0], GOLD[1], GOLD[2], 255], "{i}");
            assert_eq!(at(0, 100)[3], 0, "round corners");
            assert!((250..NAME_W).all(|x| at(x, 126)[3] == 0), "{i}");
        }
        // Without one there is no box.
        let mut cards = cards;
        cards[0].price = None;
        let p = paint(&cards).unwrap();
        let r = name_part(0);
        assert_eq!(p.rgba[((r.y as usize + 126) * PIC_W + r.x as usize + 8) * 4 + 3], 0);
    }

    /// What the phone shows of the picture.
    fn seen(page: &Painted, photos: &Painted, chosen: usize, mark: i32) -> Vec<u8> {
        let mut out = vec![0f32; W * H * 3];
        let list = sprites(chosen, mark, (page.width, page.height)).into_iter().map(|s| (page, s));
        for (p, s) in list.chain([(photos, photo_sprite(chosen))]) {
            let (w, h) = ((s.at[2] * W as f32).round() as usize, (s.at[3] * H as f32).round() as usize);
            let (x, y) = ((s.at[0] * W as f32).round() as usize - w / 2, (s.at[1] * H as f32).round() as usize - h / 2);
            let (tw, th) = (p.width as f32, p.height as f32);
            let along = |from: f32, to: f32, all: f32, i: usize, n: usize| ((from + (to - from) * (i as f32 + 0.5) / n as f32) * all) as usize;
            for (j, i) in (0..h).flat_map(|j| (0..w).map(move |i| (j, i))) {
                let (u, v) = (along(s.uv[0], s.uv[2], tw, i, w), along(s.uv[1], s.uv[3], th, j, h));
                let c = &p.rgba[(v * p.width as usize + u) * 4..][..4];
                let a = f32::from(c[3]) / 255.0;
                for k in 0..3 {
                    let o = &mut out[((y + j) * W + x + i) * 3 + k];
                    *o = *o * (1.0 - a) + f32::from(c[k]) * a;
                }
            }
        }
        out.into_iter().map(|v| v.round() as u8).collect()
    }

    /// In the place of the photos of the game: a figure on a colour, another one for each row.
    fn made_up(i: usize, wide: bool) -> Option<Photo> {
        let (w, h) = if wide { (512, 1024) } else { (256, 256) };
        let face = if wide { CARDS.iter().find(|c| c.0 == fappages::FAPPAGES_ADS[i].portrait_tex_id).unwrap().1 } else { [128, 110, 60] };
        let over = wide && fappages::FAPPAGES_ADS[i].portrait_tex_id == VANESSA;
        let [x, y, r] = face.map(|v| v as f32);
        let hue = i as f32 * 0.63;
        let back = [0.0, 2.1, 4.2].map(|k| 120.0 + 70.0 * (hue + k).sin());
        let px = (0..w * h).map(|k| {
            let (dx, dy) = ((k % w) as f32 - x, (k / w) as f32 - y);
            let dy = if over { -dy } else { dy };
            let body = (dx / (r * 1.3)).powi(2) + ((dy - r * 2.0) / (r * 1.3)).powi(2) < 1.0;
            let c = if dx.hypot(dy) < r * 0.7 || body { [235.0, 225.0, 220.0] } else { back };
            let out = !wide && ((k % w) as f32 + 0.5 - 128.0).hypot((k / w) as f32 + 0.5 - 128.0) > 128.0;
            [c[0], c[1], c[2], if out { 0.0 } else { 255.0 }]
        });
        let p = Plane { w, h, px: px.collect() };
        Some(if wide { Photo::Wide(of_card(&p, face, over)) } else { Photo::Round(p) })
    }

    /// How long the work of one list takes, without reading the file.
    #[test]
    #[ignore = "a measure"]
    fn how_long_the_photos_take() {
        let begun = Instant::now();
        let data = vec![0x55u8; 512 * 1024 / 2];
        let (_, _) = paint_photos(|i| Some(Photo::Wide(of_card(&crate::men_photos::tall(&data), CARDS[i].1, false))), |_| "").unwrap();
        println!("cards: {} ms", begun.elapsed().as_millis());
        let begun = Instant::now();
        let (_, _) = paint_photos(|i| made_up(i, false), |_| "").unwrap();
        println!("round ones: {} ms", begun.elapsed().as_millis());
        let begun = Instant::now();
        paint(&cards_now()).unwrap();
        println!("page: {} ms", begun.elapsed().as_millis());
    }

    /// The same without the game, so with made-up photos: the page, a row, and all the rows one under the other. `VISF_TEST_OUT`:
    /// where they go.
    #[test]
    #[ignore = "writes pictures"]
    fn look_at_the_rows() {
        let out = std::path::PathBuf::from(std::env::var_os("VISF_TEST_OUT").unwrap());
        let save = |name: &str, w: usize, px: &[u8]| std::fs::write(out.join(name), png(w, px.len() / w / 3, px)).unwrap();
        for (who, lucia, vip) in [("jason", false, false), ("lucia-clients", true, false), ("lucia-clients-vip", true, true)] {
            they::set_list(lucia, vip);
            let p = paint(&cards_now()).unwrap();
            let ads = fappages::active_ads();
            let photos = paint_photos(|i| made_up(i, !lucia), |i| ads[i].display_name).unwrap().0;
            save(&format!("{who}-page.png"), W, &seen(&p, &photos, 1, 1));
            save(&format!("{who}-page-9.png"), W, &seen(&p, &photos, 8, 1));
            save(&format!("{who}-page-no-photo.png"), W, &seen(&p, &paint_photos(|_| None, |i| ads[i].display_name).unwrap().0, 2, 1));
            let row = |i: usize, mark: i32| {
                let at = i - i.saturating_sub(1).min(AD_COUNT - ROWS);
                let y = ROW_TOP + at * ROW_STEP;
                seen(&p, &photos, i, mark)[(y - 8) * W * 3..(y + ROW_STEP - 8) * W * 3].to_vec()
            };
            save(&format!("{who}-card.png"), W, &row(1, 1));
            // Each one as it is when it is chosen.
            save(&format!("{who}-all-rows.png"), W, &(0..AD_COUNT).flat_map(|i| row(i, 1)).collect::<Vec<_>>());
        }
        they::set_list(false, false);
    }

    /// The page as the phone will have it, from the real game. `VISF_TEST_RUNNER`: vodka.exe. `VISF_TEST_UI`: the game's
    /// ttdb_ui.ttpf. `VISF_TEST_OUT`: where it goes. None of it belongs in the repository.
    #[test]
    #[ignore = "needs the game"]
    fn look_at_the_page() {
        crate::men_photos::use_archive(std::env::var_os("VISF_TEST_UI").unwrap().into());
        let cards = cards_now();
        let ads = fappages::active_ads();
        let begun = Instant::now();
        let (photos, missing) = paint_photos(|i| photo_of(ads[i].display_name, ads[i].portrait_tex_id), |i| ads[i].display_name).unwrap();
        println!("{} ms, without one: {missing:?}", begun.elapsed().as_millis());
        let out = seen(&paint(&cards).unwrap(), &photos, 4, 5);
        std::fs::write(std::path::PathBuf::from(std::env::var_os("VISF_TEST_OUT").unwrap()).join("page.png"), png(W, H, &out)).unwrap();
    }
}
