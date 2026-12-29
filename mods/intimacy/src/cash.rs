//! Fork: what Lucia earns and what the player pays, asked of the game again when it could not be asked the first time.
//!
//! - `rva::add_player_cash_locked` and `rva::remove_player_cash_locked` answer None only before the game is called (no
//!   inventory, no wallet, no item list): then no money moved, and it is tried again for a while.
//! - Once the game was called it is never asked again, also when it is not known whether the money moved. The log says so.
//! - Each amount belongs to whoever was being played then. With somebody else, or another save, it is let go. While it
//!   cannot be read who is played, nobody is given anything: it waits, within the same limits.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::rva::{self, ActiveProtagonist, CashAddResult, CashDeductResult};

const AGAIN_MS: u64 = 1_000;
const MOST_TRIES: u32 = 15;
const LONGEST_MS: u64 = 30_000;

/// The one who is being played, until another save is loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Who {
    is: ActiveProtagonist,
    ped: usize,
    handle: u32,
}
impl Who {
    pub fn now() -> Option<Self> {
        let ped = rva::local_player_ped().filter(|&p| rva::is_ped_live(p))?;
        Some(Self { is: rva::active_protagonist()?, ped, handle: rva::entity_handle(ped)? })
    }
}

type Line = Box<dyn Fn(i64) -> String + Send>;

/// Money for Lucia. `line` gets the cash she has then.
pub struct Earned {
    pub usd: u32,
    /// Who earned it. None: it could not be read then.
    pub who: Option<Who>,
    pub from: &'static str,
    pub tip: bool,
    pub line: Line,
}
/// Money of the player's for somebody hired. `line` gets what was paid.
pub struct Due {
    pub usd: u32,
    pub name: &'static str,
    /// The one who was hired.
    pub handle: u32,
    pub line: Line,
}

/// What came of asking the player for money.
pub enum Charge {
    Paid(CashDeductResult),
    /// There is no cash at all: nothing is paid, as always.
    Broke,
    /// The game was asked, and it is not known what it did.
    Doubtful,
    /// The game was not asked: it is tried again.
    Later,
}

enum What {
    In(Earned),
    Out(Due),
}
struct Owed {
    what: What,
    who: Who,
    first: u64,
    next: u64,
    tries: u32,
}

static OWED: Mutex<Vec<Owed>> = Mutex::new(Vec::new());
static WORK: AtomicBool = AtomicBool::new(false);
/// When the counter at the top of the screen is refreshed after a late payment. 0: not.
static REFRESH_AT: AtomicU64 = AtomicU64::new(0);

#[inline]
pub fn has_work() -> bool {
    WORK.load(Ordering::Acquire)
}

fn taken(op: u32) -> bool {
    op != 0 && op != u32::MAX
}

/// Gives Lucia what she earned, with the tone and the notice. None: not now, and perhaps later. Script thread, under
/// the natives lock.
pub fn earn(e: Earned, now: u64) -> Option<CashAddResult> {
    let is = Who::now();
    let let_go = |why: &str| {
        tracing::warn!("intimacy[cash]: +${} from {} let go: {why}", e.usd, e.from);
        None
    };
    let who = match (e.who, is) {
        (Some(who), Some(is)) if who != is => return let_go("she is not the one being played any more"),
        (Some(who), Some(_)) => who,
        (Some(who), None) => {
            owe(What::In(e), who, now);
            return None;
        }
        (None, Some(is)) if is.is == ActiveProtagonist::Lucia => is,
        (None, Some(_)) => return let_go("it is not known who earned it, and Lucia is not being played"),
        // Whoever is read later could be of another save.
        (None, None) => return let_go("it is not known who earned it, nor who is being played"),
    };
    let done = give(&e);
    if done.is_none() {
        owe(What::In(e), who, now);
    }
    done
}

fn give(e: &Earned) -> Option<CashAddResult> {
    let r = unsafe { rva::add_player_cash_locked(e.usd) }?;
    rva::play_text_alert_sound();
    let (seen, had) = if r.before.is_sp_inv { (r.after_immediate.sp_96f2, r.before.sp_96f2) } else { (r.after_immediate.total, r.before.total) };
    if !taken(r.op_id) && seen <= had {
        tracing::warn!("intimacy[cash]: +${} from {}: it is NOT KNOWN whether the game took it (op_id=0x{:08X}); not asked again", e.usd, e.from, r.op_id);
    }
    let text = (e.line)(seen.max(had + i64::from(e.usd)));
    if e.tip { crate::notices::tip(text) } else { crate::notices::payment(text) }
    Some(r)
}

/// Takes from the player what somebody hired costs, with the notice. Script thread, under the natives lock.
pub fn charge(d: Due, now: u64) -> Charge {
    // Nobody to charge it to later: whoever is read then may be somebody else. It is up to who asks.
    let Some(who) = Who::now() else { return Charge::Later };
    // Asked for twice, or still owed: one is enough.
    if OWED.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|o| o.who == who && matches!(&o.what, What::Out(x) if x.handle == d.handle)) {
        return Charge::Later;
    }
    let done = take(&d);
    if matches!(done, Charge::Later) {
        owe(What::Out(d), who, now);
    }
    done
}

fn take(d: &Due) -> Charge {
    let Some(r) = (unsafe { rva::remove_player_cash_locked(d.usd) }) else { return Charge::Later };
    if r.deducted_usd <= 0 {
        return Charge::Broke;
    }
    if !taken(r.op_id) && r.after_immediate.sp_96f2 >= r.before.sp_96f2 {
        tracing::warn!(
            "intimacy[cash]: -${} for '{}': it is NOT KNOWN whether the game took it (op_id=0x{:08X}); not asked again",
            r.deducted_usd,
            d.name,
            r.op_id
        );
        return Charge::Doubtful;
    }
    crate::notices::payment((d.line)(r.deducted_usd));
    Charge::Paid(r)
}

/// Nothing more is asked of the player for `handle`. What Lucia earned stays.
pub fn forget_charge(handle: u32) {
    OWED.lock().unwrap_or_else(|e| e.into_inner()).retain(|o| {
        let goes = matches!(&o.what, What::Out(d) if d.handle == handle);
        if goes {
            tracing::info!("intimacy[cash]: {} is not asked for any more", o.said());
        }
        !goes
    });
}

fn owe(what: What, who: Who, now: u64) {
    let o = Owed { what, who, first: now, next: now + AGAIN_MS, tries: 1 };
    tracing::warn!("intimacy[cash]: {} could not be asked of the game yet, or it is not known who is played: no money moved, it is tried again", o.said());
    OWED.lock().unwrap_or_else(|e| e.into_inner()).push(o);
    WORK.store(true, Ordering::Release);
}

impl Owed {
    fn said(&self) -> String {
        match &self.what {
            What::In(e) => format!("+${} from {}", e.usd, e.from),
            What::Out(d) => format!("-${} for '{}'", d.usd, d.name),
        }
    }
    /// Whether it is over.
    fn again(&self) -> bool {
        match &self.what {
            What::In(e) => give(e).is_some(),
            What::Out(d) => {
                let done = take(d);
                if matches!(done, Charge::Later) {
                    return false;
                }
                crate::bootycall::settled(d.handle);
                true
            }
        }
    }
}

/// Script thread, under the natives lock.
pub fn pump_locked(now: u64) {
    let at = REFRESH_AT.load(Ordering::Relaxed);
    if at != 0 && now >= at {
        REFRESH_AT.store(0, Ordering::Relaxed);
        unsafe { rva::refresh_native_hud_cash_locked() };
    }
    let Ok(mut list) = OWED.try_lock() else { return };
    let is = Who::now();
    let on = crate::is_enabled();
    list.retain_mut(|o| {
        let over = |why: &str| {
            tracing::warn!("intimacy[cash]: {} let go after {} tries: {why}", o.said(), o.tries);
            false
        };
        if !on {
            return over("the mod is off");
        }
        if is.is_some_and(|w| w != o.who) {
            return over("somebody else is being played, or another save was loaded");
        }
        if now < o.next {
            return true;
        }
        // Dead, or not known who is played: this try is spent without asking the game.
        if is.is_none() {
            o.tries += 1;
        } else if !rva::is_ped_dead_or_dying(o.who.ped) {
            if o.again() {
                tracing::info!("intimacy[cash]: {} done at try {}", o.said(), o.tries + 1);
                REFRESH_AT.store(now + 450, Ordering::Relaxed);
                return false;
            }
            o.tries += 1;
        }
        if o.tries >= MOST_TRIES || now.saturating_sub(o.first) >= LONGEST_MS {
            tracing::warn!("intimacy[cash]: {} let go after {} tries: the game could not be asked", o.said(), o.tries);
            return false;
        }
        o.next = now + AGAIN_MS;
        true
    });
    WORK.store(!list.is_empty() || REFRESH_AT.load(Ordering::Relaxed) != 0, Ordering::Release);
}

#[cfg(test)]
pub fn owed() -> usize {
    OWED.lock().unwrap().len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rva::{JASON_MODEL_KEY, LUCIA_MODEL_KEY};
    use crate::sim::{self, wallet};

    fn earned(usd: u32) -> Earned {
        Earned { usd, who: Who::now(), from: "a test", tip: false, line: Box::new(move |cash| format!("+${usd} (cash ${cash})")) }
    }
    fn lucia() {
        wallet::plant(1_000);
        sim::play_as(LUCIA_MODEL_KEY);
    }

    #[test]
    fn what_was_not_asked_is_asked_again_and_once() {
        sim::isolated("cash::tests::what_was_not_asked_is_asked_again_and_once", || {
            lucia();
            for broken in [wallet::NO_INVENTORY, wallet::NO_ITEMS] {
                let had = wallet::cash();
                wallet::set(broken);
                assert!(earn(earned(100), 1_000).is_none() && has_work());
                pump_locked(1_500);
                pump_locked(2_000);
                assert_eq!((wallet::cash(), wallet::asked(), owed()), (had, 0, 1));
                wallet::set(wallet::FINE);
                pump_locked(2_500);
                assert_eq!(wallet::asked(), 0, "not before its time");
                pump_locked(3_000);
                assert_eq!((wallet::cash(), wallet::asked(), owed()), (had + 100, 1, 0));
                (4_000..60_000).step_by(500).for_each(pump_locked);
                assert_eq!((wallet::cash(), wallet::asked(), has_work()), (had + 100, 1, false));
                wallet::forget_asked();
            }
        });
    }

    #[test]
    fn a_doubtful_answer_is_not_asked_again() {
        sim::isolated("cash::tests::a_doubtful_answer_is_not_asked_again", || {
            lucia();
            wallet::set(wallet::SAYS_NOTHING);
            assert!(earn(earned(100), 1_000).is_some());
            let due = || Due { usd: 50, name: "Her", handle: 7, line: Box::new(|n| format!("paid {n}")) };
            assert!(matches!(charge(due(), 1_000), Charge::Doubtful));
            (1_000..60_000).step_by(500).for_each(pump_locked);
            assert_eq!((wallet::asked(), owed()), (2, 0));
            // And also at the second try.
            wallet::set(wallet::NO_ITEMS);
            assert!(earn(earned(100), 70_000).is_none());
            assert!(matches!(charge(due(), 70_000), Charge::Later));
            assert!(matches!(charge(due(), 70_000), Charge::Later));
            assert_eq!(owed(), 2, "asked for twice, owed once");
            wallet::set(wallet::SAYS_NOTHING);
            (70_000..130_000).step_by(500).for_each(pump_locked);
            assert_eq!((wallet::asked(), owed(), wallet::cash()), (4, 0, 1_000));
        });
    }

    #[test]
    fn it_is_not_tried_for_ever() {
        sim::isolated("cash::tests::it_is_not_tried_for_ever", || {
            lucia();
            wallet::set(wallet::NO_ITEMS);
            earn(earned(100), 0);
            let mut t = 0;
            while owed() == 1 {
                t += 500;
                pump_locked(t);
            }
            assert_eq!(t, 1_000 * u64::from(MOST_TRIES - 1));
            // Dead, it waits, and not for ever.
            earn(earned(100), 100_000);
            wallet::set(wallet::FINE);
            sim::set_dead(0, true);
            (100_000..125_000).step_by(500).for_each(pump_locked);
            assert_eq!((wallet::asked(), owed()), (0, 1));
            sim::set_dead(0, false);
            pump_locked(126_000);
            assert_eq!((wallet::asked(), owed()), (1, 0));
            wallet::set(wallet::NO_ITEMS);
            earn(earned(100), 200_000);
            sim::set_dead(0, true);
            (200_000..240_000).step_by(500).for_each(pump_locked);
            assert_eq!((wallet::asked(), owed()), (1, 0));
        });
    }

    #[test]
    fn it_never_reaches_somebody_else_or_another_save() {
        sim::isolated("cash::tests::it_never_reaches_somebody_else_or_another_save", || {
            for case in 0..3 {
                lucia();
                wallet::set(wallet::NO_ITEMS);
                let late = earned(70);
                assert!(earn(earned(100), 1_000).is_none());
                assert!(matches!(charge(Due { usd: 50, name: "Her", handle: 7, line: Box::new(|n| format!("paid {n}")) }, 1_000), Charge::Later));
                assert_eq!(owed(), 2);
                wallet::set(wallet::FINE);
                match case {
                    0 => sim::play_as(JASON_MODEL_KEY),
                    1 => sim::reuse_slot(0),
                    _ => crate::ENABLED.store(false, Ordering::Release),
                }
                pump_locked(3_000);
                assert_eq!((wallet::cash(), wallet::asked(), owed()), (1_000, 0, 0), "{case}");
                if case < 2 {
                    // Nor what waited for its first try.
                    assert!(earn(late, 3_000).is_none());
                    assert_eq!((wallet::asked(), owed()), (0, 0));
                }
                crate::ENABLED.store(true, Ordering::Release);
                sim::play_as(LUCIA_MODEL_KEY);
                (3_000..60_000).step_by(500).for_each(pump_locked);
                assert_eq!(wallet::asked(), 0, "nor when she is back: {case}");
            }
        });
    }

    /// Who is played cannot be read for a moment.
    #[test]
    fn it_waits_until_it_is_known_who_is_played() {
        sim::isolated("cash::tests::it_waits_until_it_is_known_who_is_played", || {
            let due = || Due { usd: 50, name: "Her", handle: 7, line: Box::new(|n| format!("paid {n}")) };
            lucia();
            // At the first try, and with the wallet in order.
            let hers = earned(100);
            sim::set_present(0, false);
            assert_eq!(Who::now(), None);
            assert!(earn(hers, 1_000).is_none());
            assert_eq!((wallet::asked(), owed()), (0, 1));
            (1_000..5_000).step_by(500).for_each(pump_locked);
            assert_eq!((wallet::asked(), owed()), (0, 1));
            sim::set_present(0, true);
            (5_000..60_000).step_by(500).for_each(pump_locked);
            assert_eq!((wallet::cash(), wallet::asked(), owed(), has_work()), (1_100, 1, 0, false), "once");

            // While both wait.
            wallet::forget_asked();
            wallet::set(wallet::NO_ITEMS);
            assert!(earn(earned(100), 100_000).is_none());
            assert!(matches!(charge(due(), 100_000), Charge::Later));
            wallet::set(wallet::FINE);
            sim::set_present(0, false);
            (100_000..105_000).step_by(500).for_each(pump_locked);
            assert!(matches!(charge(due(), 105_000), Charge::Later));
            assert_eq!((wallet::asked(), owed()), (0, 2), "and it is not owed twice");
            sim::set_present(0, true);
            (105_000..160_000).step_by(500).for_each(pump_locked);
            assert_eq!((wallet::cash(), wallet::asked(), owed()), (1_150, 2, 0));

            // Then it is somebody else, or another save.
            wallet::forget_asked();
            for case in 0..2 {
                sim::play_as(LUCIA_MODEL_KEY);
                let hers = earned(100);
                sim::set_present(0, false);
                assert!(earn(hers, 200_000).is_none());
                pump_locked(201_000);
                assert_eq!(owed(), 1);
                sim::set_present(0, true);
                if case == 0 { sim::play_as(JASON_MODEL_KEY) } else { sim::reuse_slot(0) }
                (201_500..260_000).step_by(500).for_each(pump_locked);
                assert_eq!((wallet::asked(), owed()), (0, 0), "{case}");
            }

            // Not for ever, nor with the mod off.
            sim::play_as(LUCIA_MODEL_KEY);
            let (one, two) = (earned(100), earned(100));
            sim::set_present(0, false);
            assert!(earn(one, 300_000).is_none());
            let mut t = 300_000;
            while owed() == 1 {
                t += 500;
                pump_locked(t);
            }
            assert_eq!(t, 300_000 + 1_000 * u64::from(MOST_TRIES - 1));
            assert!(earn(two, 400_000).is_none());
            crate::ENABLED.store(false, Ordering::Release);
            pump_locked(400_500);
            assert_eq!(owed(), 0);
            crate::ENABLED.store(true, Ordering::Release);

            // Nobody knows who earned it: only Lucia, if it can be read now.
            let nobodys = || Earned { who: None, ..earned(100) };
            assert!(earn(nobodys(), 500_000).is_none());
            assert_eq!(owed(), 0);
            sim::set_present(0, true);
            (500_000..540_000).step_by(500).for_each(pump_locked);
            sim::play_as(JASON_MODEL_KEY);
            assert!(earn(nobodys(), 540_000).is_none());
            assert_eq!((wallet::asked(), owed()), (0, 0));
            sim::play_as(LUCIA_MODEL_KEY);
            assert!(earn(nobodys(), 541_000).is_some());
            assert_eq!((wallet::cash(), wallet::asked(), owed()), (1_250, 1, 0));
        });
    }
}
