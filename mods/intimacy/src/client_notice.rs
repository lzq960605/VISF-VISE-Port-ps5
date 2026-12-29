//! Fork: when a client on Fappages is interested in Lucia, and that he is told of in one small line (`notices.rs`). The
//! tone is played by `notices.rs`, or by VISE.
//!
//! `due` says when: twice in a day of the game, at two times drawn each day between 17:00 and midnight. One that comes
//! at a bad moment waits, until midnight at most; one whose time went by unseen is lost. Nothing of this is saved.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use crate::sprite::{self, Hook};

/// Who wants what.
#[derive(Clone, Copy, Debug)]
pub struct Client {
    pub name: &'static str,
    /// His picture in the phone, and what he asks for.
    pub portrait: u64,
    pub kind: &'static str,
}

/// Says that `client` is interested.
pub fn show(client: Client) {
    tracing::info!("intimacy/client: {client:?}");
    crate::notices::message(crate::notices::Message {
        name: client.name,
        portrait: client.portrait,
        phone: "Hey, are you free tonight?".into(),
        small: format!("Fappages: {} is interested", client.name),
        tone: true,
    });
}

// When -------------------------------------------------------------------------------------------

/// In minutes of the game's day: from 17:00 to midnight, two hours apart, and never two within an hour.
const EVENING: u32 = 17 * 60;
const MIDNIGHT: u32 = 24 * 60;
const APART: u32 = 120;
const REST: u32 = 60;
/// More than this from one look to the next is not time passing: she slept, or a save was loaded.
const JUMP: u32 = 10;

const N_MINUTES: u64 = 0x47DC_2440_B1E9_DDCE; // CLOCK::GET_CLOCK_MINUTES
const N_HOURS: u64 = 0x3D4E_6E66_37D3_0DF7; // CLOCK::GET_CLOCK_HOURS
const N_DAY: u64 = 0x3ABB_7F5A_20D0_2869; // CLOCK::GET_CLOCK_DAY_OF_MONTH
const N_MONTH: u64 = 0x8615_4E53_D2BB_1703; // CLOCK::GET_CLOCK_MONTH
const N_YEAR: u64 = 0x73B5_B745_1EC9_235D; // CLOCK::GET_CLOCK_YEAR
const CLOCK_EVERY_MS: u64 = 1_000;
const CLOCK_OLD_MS: u64 = 10_000;

/// The game's date, only to be compared, and the minute of its day.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Clock {
    date: u32,
    min: u32,
}

/// As read by our script: the date and, in the low 16 bits, the minute. 0 when it cannot be read. And when that was.
static CLOCK: AtomicU64 = AtomicU64::new(0);
static CLOCK_AT: AtomicU64 = AtomicU64::new(0);
static CLOCK_WANTED: AtomicBool = AtomicBool::new(false);

struct Pace {
    /// The day the two times are for.
    date: Option<u32>,
    /// `None`: told, or lost.
    at: [Option<u32>; 2],
    told: Option<u32>,
    seen: u32,
    lucia: bool,
}

static PACE: Mutex<Pace> = Mutex::new(Pace::new());

/// Two times in the evening, far enough from each other.
fn draw_times(seed: u64) -> [u32; 2] {
    let mut x = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ x >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ x >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    let room = u64::from(MIDNIGHT - EVENING - APART);
    let (a, b) = ((x % room) as u32, (x / room % room) as u32);
    [EVENING + a.min(b), EVENING + a.max(b) + APART]
}

fn hhmm(min: u32) -> String {
    format!("{:02}:{:02}", min / 60, min % 60)
}

impl Pace {
    const fn new() -> Self {
        Self { date: None, at: [None; 2], told: None, seen: 0, lucia: false }
    }

    /// `lucia`: she is played and takes clients. `free`: one can be told now.
    fn due(&mut self, clock: Clock, lucia: bool, free: bool, seed: u64) -> bool {
        let Clock { date, min } = clock;
        let started = lucia && !self.lucia;
        let jumped = min > self.seen + JUMP;
        let new_day = self.date != Some(date);
        if new_day {
            let at = draw_times(seed);
            tracing::info!("intimacy/client: a new day in the game ({date}), clients at {} and {}", hhmm(at[0]), hhmm(at[1]));
            (self.date, self.at, self.told) = (Some(date), at.map(Some), None);
        }
        (self.seen, self.lucia) = (min, lucia);
        // An earlier save of the same day: the last one counts as just told.
        self.told = self.told.map(|t| t.min(min));
        if new_day || jumped || started {
            for at in &mut self.at {
                if let Some(t) = at.take_if(|t| *t <= min) {
                    tracing::info!("intimacy/client: it is {}, the client of {} is lost", hhmm(min), hhmm(t));
                }
            }
        }
        if !lucia || !free || self.told.is_some_and(|t| min < t + REST) {
            return false;
        }
        let Some(t) = self.at.iter_mut().find_map(|at| at.take_if(|t| *t <= min)) else { return false };
        tracing::info!("intimacy/client: the client of {} at {}", hhmm(t), hhmm(min));
        self.told = Some(min);
        true
    }
}

/// The time in the game, for a log. `None` while it is not known. It is read from the first time somebody asks.
pub fn game_time(now: u64) -> Option<String> {
    want_clock(now);
    clock(now).map(|c| hhmm(c.min))
}

/// The minutes of the game's calendar, to tell how long ago something was. `None` while the time is not known.
pub fn minutes(now: u64) -> Option<u64> {
    want_clock(now);
    clock(now).map(|c| absolute(c.date, c.min))
}

/// The month counts from 0, as the game's script function tells it (`GET_CLOCK_MONTH`).
fn absolute(date: u32, min: u32) -> u64 {
    let (y, m, d) = (u64::from(date / 10_000), u64::from(date / 100 % 100) + 1, u64::from(date % 100));
    // The year begins in March, so that the 29th of February is its last day.
    let (y, m) = if m > 2 { (y, m - 3) } else { (y.saturating_sub(1), m + 9) };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d;
    days * 24 * 60 + u64::from(min)
}

fn want_clock(now: u64) {
    static TRY_AT: AtomicU64 = AtomicU64::new(0);
    CLOCK_WANTED.store(true, Ordering::Release);
    if sprite::hook().is_none() && now >= TRY_AT.load(Ordering::Relaxed) {
        TRY_AT.store(now + 30_000, Ordering::Relaxed);
        let _ = sprite::start();
    }
}

/// Every tick: whether a client is to be told now. Without the time of the game there are none.
pub fn due(now: u64, lucia: bool, free: bool) -> bool {
    static NONE_SINCE: AtomicU64 = AtomicU64::new(0);
    static SAID: AtomicBool = AtomicBool::new(false);
    if lucia {
        want_clock(now);
    }
    let Some(clock) = clock(now) else {
        if lucia {
            let since = match NONE_SINCE.load(Ordering::Relaxed) {
                0 => {
                    NONE_SINCE.store(now, Ordering::Relaxed);
                    now
                }
                t => t,
            };
            if now.saturating_sub(since) >= CLOCK_OLD_MS && !SAID.swap(true, Ordering::Relaxed) {
                tracing::warn!("intimacy/client: the time of the game cannot be read: no clients are told of");
            }
        }
        return false;
    };
    NONE_SINCE.store(0, Ordering::Relaxed);
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    PACE.lock().unwrap_or_else(|e| e.into_inner()).due(clock, lucia, free, seed)
}

fn clock(now: u64) -> Option<Clock> {
    let c = CLOCK.load(Ordering::Acquire);
    // Our script stands still while the game is paused, and so does the time.
    let fresh = now.saturating_sub(CLOCK_AT.load(Ordering::Acquire)) < CLOCK_OLD_MS || crate::rva::is_game_paused();
    (c != 0 && fresh).then_some(Clock { date: (c >> 16) as u32, min: (c & 0xFFFF) as u32 })
}

fn read_clock(hook: &Hook, now: u64) {
    if !CLOCK_WANTED.load(Ordering::Acquire) || now.saturating_sub(CLOCK_AT.load(Ordering::Acquire)) < CLOCK_EVERY_MS {
        return;
    }
    let get = |n: u64, ok: std::ops::RangeInclusive<u32>| {
        if !hook.knows(n) {
            return None;
        }
        hook.native(n, &[]).map(|v| v as u32).filter(|v| ok.contains(v))
    };
    let read = || {
        let date = get(N_YEAR, 1..=9_999)? * 10_000 + get(N_MONTH, 0..=12)? * 100 + get(N_DAY, 1..=31)?;
        Some(u64::from(date) << 16 | u64::from(get(N_HOURS, 0..=23)? * 60 + get(N_MINUTES, 0..=59)?))
    };
    CLOCK.store(read().unwrap_or(0), Ordering::Release);
    CLOCK_AT.store(now, Ordering::Release);
}

#[cfg(test)]
pub fn sim_clock(now: u64, date: u32, min: u32) {
    CLOCK.store(u64::from(date) << 16 | u64::from(min), Ordering::Release);
    CLOCK_AT.store(now, Ordering::Release);
}

/// One turn of our script. Returns how long to wait, in ms.
pub fn script_step(now: u64) -> u32 {
    if let Some(hook) = sprite::hook() {
        read_clock(&hook, now);
    }
    250
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim;
    use std::ffi::c_void;
    use std::sync::atomic::AtomicU32;

    /// Goes from `from` to `to`, a minute at a time. Returns when one was told.
    fn go(p: &mut Pace, date: u32, from: u32, to: u32, lucia: bool, free: bool) -> Vec<u32> {
        (from..to).filter(|&min| p.due(Clock { date, min }, lucia, free, u64::from(date))).collect()
    }
    /// In the middle of the first day, with these two times.
    fn at(a: u32, b: u32) -> Pace {
        Pace { date: Some(1), at: [Some(a), Some(b)], told: None, seen: 17 * 60, lucia: true }
    }
    const H: u32 = 60;

    #[test]
    fn the_calendar_goes_day_by_day() {
        let days = |y: u32, m: u32| match m {
            1 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
            1 => 28,
            3 | 5 | 8 | 10 => 30,
            _ => 31,
        };
        let mut last = None;
        for y in 1999..2101 {
            for m in 0..12 {
                for d in 1..=days(y, m) {
                    let t = absolute(y * 10_000 + m * 100 + d, 0);
                    assert!(last.is_none_or(|l| t == l + 24 * 60), "{y} {m} {d}");
                    last = Some(t);
                }
            }
        }
        assert_eq!(absolute(20_260_101, 90) - absolute(20_260_101, 0), 90);
    }

    #[test]
    fn two_times_in_the_evening_far_apart() {
        let (mut lo, mut hi) = (u32::MAX, 0);
        for seed in 0..200_000 {
            let [a, b] = draw_times(seed);
            assert!(a >= EVENING && b < MIDNIGHT && b - a >= APART, "{a} {b}");
            (lo, hi) = (lo.min(a), hi.max(b));
        }
        assert_eq!((lo, hi), (EVENING, MIDNIGHT - 1));
    }

    #[test]
    fn two_a_day_and_new_ones_each_day() {
        let mut p = Pace::new();
        let days: Vec<Vec<u32>> = (1..=30).map(|d| go(&mut p, d, 0, MIDNIGHT, true, true)).collect();
        for (d, day) in (1u64..).zip(&days) {
            assert_eq!(day[..], draw_times(d), "on the minute");
        }
        assert!(days.windows(2).all(|w| w[0] != w[1]));
        // The same day again, from an earlier save: no more.
        assert!(go(&mut p, 30, 0, MIDNIGHT, true, true).is_empty());
    }

    #[test]
    fn a_time_that_was_jumped_over_is_lost() {
        // She sleeps past the first.
        let mut p = at(18 * H, 21 * H);
        go(&mut p, 1, 17 * H, 17 * H + 30, true, true);
        assert_eq!(go(&mut p, 1, 20 * H, MIDNIGHT, true, true), [21 * H]);
        // Past both, or into the evening of the next day.
        let mut p = at(18 * H, 21 * H);
        assert!(go(&mut p, 1, 23 * H, MIDNIGHT, true, true).is_empty());
        let mut p = at(18 * H, 21 * H);
        go(&mut p, 1, 17 * H, 17 * H + 30, true, true);
        assert!(go(&mut p, 2, MIDNIGHT - 1, MIDNIGHT, true, true).is_empty());
        // One that was waiting is lost as well when she sleeps.
        let mut p = at(18 * H, 22 * H);
        go(&mut p, 1, 17 * H, 19 * H, true, false);
        assert_eq!(go(&mut p, 1, 21 * H, MIDNIGHT, true, true), [22 * H]);
        // The game is loaded late in the day.
        let mut p = Pace::new();
        assert!(go(&mut p, 1, MIDNIGHT - 1, MIDNIGHT, true, true).is_empty());
        // An earlier save after a late one: an hour of rest all the same.
        let mut p = at(18 * H, 20 * H + 10);
        go(&mut p, 1, 17 * H, 20 * H, true, false);
        assert_eq!(go(&mut p, 1, 20 * H, 20 * H + 1, true, true), [20 * H]);
        assert_eq!(go(&mut p, 1, 19 * H + 50, MIDNIGHT, true, true), [20 * H + 50]);
    }

    #[test]
    fn a_change_of_character_draws_nothing_and_brings_nothing() {
        let mut p = at(18 * H, 21 * H);
        assert!(go(&mut p, 1, 17 * H, 19 * H, false, false).is_empty());
        assert_eq!(p.at, [Some(18 * H), Some(21 * H)], "the same day, the same times");
        assert_eq!(go(&mut p, 1, 19 * H, MIDNIGHT, true, true), [21 * H], "not at once on the switch");
        // After one was told, to Jason and back: only the other.
        let mut p = at(18 * H, 21 * H);
        assert_eq!(go(&mut p, 1, 17 * H, 19 * H, true, true), [18 * H]);
        go(&mut p, 1, 19 * H, 20 * H, false, false);
        assert_eq!(go(&mut p, 1, 20 * H, MIDNIGHT, true, true), [21 * H]);
    }

    #[test]
    fn one_that_waits_is_told_once_and_before_midnight() {
        let mut p = at(18 * H, 21 * H);
        assert!(go(&mut p, 1, 17 * H, 20 * H + 30, true, false).is_empty());
        assert_eq!(go(&mut p, 1, 20 * H + 30, MIDNIGHT, true, true), [20 * H + 30, 21 * H + 30], "an hour between them");
        // Both waiting: one, and the other an hour later.
        let mut p = at(18 * H, 21 * H);
        go(&mut p, 1, 17 * H, 22 * H, true, false);
        assert_eq!(go(&mut p, 1, 22 * H, MIDNIGHT, true, true), [22 * H, 23 * H]);
        // No hour left for the other, and at midnight what was waiting is lost.
        let mut p = at(18 * H, 21 * H);
        go(&mut p, 1, 17 * H, 23 * H + 20, true, false);
        assert_eq!(go(&mut p, 1, 23 * H + 20, MIDNIGHT, true, true), [23 * H + 20]);
        assert!(go(&mut p, 2, 0, EVENING, true, true).is_empty());
        let mut p = at(18 * H, 21 * H);
        go(&mut p, 1, 17 * H, MIDNIGHT, true, false);
        assert!(go(&mut p, 2, 0, EVENING, true, true).is_empty());
    }

    static HOUR: AtomicU32 = AtomicU32::new(18);
    static ASKED: AtomicU64 = AtomicU64::new(0);
    unsafe extern "C" fn register(_: *mut c_void, _: unsafe extern "C" fn()) {}
    unsafe extern "C" fn wait(_: u32) {}
    unsafe extern "C" fn push(_: u64) {}
    unsafe extern "C" fn init(h: u64) {
        ASKED.store(h, Ordering::Relaxed);
    }
    unsafe extern "C" fn call() -> *mut u64 {
        static ANSWER: AtomicU64 = AtomicU64::new(0);
        let v = match ASKED.load(Ordering::Relaxed) {
            N_YEAR => 2_026,
            N_MONTH => 0,
            N_DAY => 31,
            N_HOURS => u64::from(HOUR.load(Ordering::Relaxed)),
            N_MINUTES => 5,
            h => panic!("unknown call {h:#x}"),
        };
        // The upper half is not part of the answer.
        ANSWER.store(0xDEAD << 32 | v, Ordering::Relaxed);
        ANSWER.as_ptr()
    }
    unsafe extern "C" fn exists(_: u64) -> u8 {
        1
    }

    #[test]
    fn the_time_is_read_by_our_script() {
        sim::isolated("client_notice::tests::the_time_is_read_by_our_script", || {
            sprite::sim_hook(Some(Hook { register, wait, init, push, call, exists }));
            let t = 1_000_000;
            script_step(t);
            assert_eq!(clock(t), None, "not asked for before Lucia is played");
            assert!(!due(t, true, true));
            script_step(t);
            let six = Clock { date: 20_260_031, min: 18 * H + 5 };
            assert_eq!(clock(t), Some(six));
            HOUR.store(19, Ordering::Relaxed);
            script_step(t + 500);
            assert_eq!(clock(t + 500), Some(six), "once a second");
            script_step(t + 1_000);
            assert_eq!(clock(t + 1_000).unwrap().min, 19 * H + 5);
            // The script stands still: too old, unless the game is paused.
            assert_eq!(clock(t + 20_000), None);
            sim::set_paused(true);
            assert!(clock(t + 20_000).is_some());
            sim::set_paused(false);
            // Nonsense is no time, and then there are no clients however long it takes.
            HOUR.store(77, Ordering::Relaxed);
            for i in 0..20_000u64 {
                let now = t + 30_000 + i * 1_000;
                script_step(now);
                assert_eq!(clock(now), None);
                assert!(!due(now, true, true));
            }
        });
    }
}
