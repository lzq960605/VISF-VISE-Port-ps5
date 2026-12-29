//! Fork: the client of the street on his feet: how he is kept at her side while he waits for her answer, and how it is told
//! that he runs away instead of coming.
//!
//! `TASK_TURN_PED_TO_FACE_ENTITY` is over as soon as it is given, and with nothing to do he goes back to his car. So after
//! the turn he is told to stand still, with the checks `street_follow.rs` makes for those who follow her.

use crate::math::Vec3;

/// He looks at her when he is off by less than this.
const LOOK_RAD: f32 = 0.9;
/// Turned to her in vain so often, he stands as he is until she has walked this far round him.
const LOOK_TRIES: u8 = 2;
const REFACE_RAD: f32 = 1.6;
const REFACE_MIN_MS: u64 = 2_500;
/// Never two orders closer than this.
const RETRY_MS: u64 = 300;
/// As long as he is seen to turn, up to this, nothing else is ordered.
const TURN_MAX_MS: u64 = 1_500;
/// Room for his last steps; after that he walks off when he is farther than this from where he was told to stay.
const SETTLE_MS: u64 = 1_000;
const DRIFT_M: f32 = 0.5;
const STRAY_GAP_MS: u64 = 500;
/// Told to stand still this often in a row without staying so, it does not work on him.
const STILL_TRIES: u8 = 3;
/// Without it: the turn alone, this often, as it was before.
const TURN_GAP_MS: u64 = 1_500;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Order {
    Keep,
    Turn,
    /// `stray`: his walk has to be taken away first.
    Stand { stray: bool },
}

#[derive(Clone, Copy, Debug)]
pub struct View {
    pub at: Vec3,
    /// Angle between where he looks and her.
    pub off: f32,
    pub turning: bool,
    pub still: bool,
    pub walking: bool,
    pub can_stand: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Hold {
    /// The last order, and when.
    last: Order,
    at_ms: u64,
    first_ms: u64,
    turn_ms: u64,
    /// Where he was told to stay.
    spot: Vec3,
    was_off: f32,
    stand_off: f32,
    looks: u8,
    tries: u8,
    /// Standing still does not last with him.
    pub gave_up: bool,
}

impl Hold {
    pub const NEW: Self = Self {
        last: Order::Keep,
        at_ms: 0,
        first_ms: 0,
        turn_ms: 0,
        spot: Vec3::ZERO,
        was_off: 0.0,
        stand_off: 0.0,
        looks: 0,
        tries: 0,
        gave_up: false,
    };

    pub fn decide(&mut self, now: u64, v: &View) -> Order {
        let order = self.next(now, v);
        if order != Order::Keep {
            if self.last == Order::Keep {
                self.first_ms = now;
            }
            if order == Order::Turn {
                (self.turn_ms, self.was_off) = (now, v.off);
            } else {
                self.stand_off = v.off;
            }
            (self.last, self.at_ms, self.spot) = (order, now, v.at);
        }
        order
    }

    fn next(&mut self, now: u64, v: &View) -> Order {
        let age = now.saturating_sub(self.at_ms);
        if self.last == Order::Keep {
            return Order::Turn;
        }
        if !v.can_stand || self.gave_up {
            return if !v.turning && age >= TURN_GAP_MS { Order::Turn } else { Order::Keep };
        }
        if v.off < LOOK_RAD {
            self.looks = 0;
        }
        let settled = now.saturating_sub(self.first_ms) >= SETTLE_MS;
        let stray = settled && v.walking && v.at.dist_2d(self.spot) > DRIFT_M;
        if self.last == Order::Turn {
            let coming = v.off < std::mem::replace(&mut self.was_off, v.off) - 0.005 && age < TURN_MAX_MS;
            if stray && !v.turning {
                return Order::Stand { stray };
            }
            // The game says that the turn is over a tenth of a second after the order, looking at her or not.
            let wait = v.turning && age < TURN_MAX_MS || v.off >= LOOK_RAD && (age < RETRY_MS || coming);
            return if wait { Order::Keep } else { Order::Stand { stray: settled && v.walking } };
        }
        if stray && age >= STRAY_GAP_MS {
            return Order::Stand { stray };
        }
        if !v.still {
            if age < RETRY_MS {
                return Order::Keep;
            }
            // Cut off by something else after a while: that is no failure.
            self.tries = if age < REFACE_MIN_MS { self.tries + 1 } else { 0 };
            if self.tries >= STILL_TRIES {
                self.gave_up = true;
                return Order::Turn;
            }
            return Order::Stand { stray: false };
        }
        if v.off >= LOOK_RAD && now.saturating_sub(self.turn_ms) >= REFACE_MIN_MS {
            if v.off - self.stand_off >= REFACE_RAD {
                self.looks = 0;
            }
            if self.looks < LOOK_TRIES {
                self.looks += 1;
                return Order::Turn;
            }
        }
        Order::Keep
    }
}

/// Whether the one who was to come to her goes away from her, by what he walks himself: where she goes does not count.
#[derive(Clone, Copy, Debug)]
pub struct Away {
    at: Vec3,
    ms: u64,
    pub m: f32,
    looks: u8,
}

const AWAY_LOOK_MS: u64 = 500;
/// So far away from where he was nearest, in so many looks: no way round a car or a wall is that long.
const AWAY_M: f32 = 15.0;
const AWAY_LOOKS: u8 = 8;
/// Farther than this between two looks he did not walk or drive: he was put there.
const AWAY_JUMP_M: f32 = 20.0;

impl Away {
    pub const NEW: Self = Self { at: Vec3::ZERO, ms: 0, m: 0.0, looks: 0 };

    /// True when he runs away.
    pub fn runs(&mut self, now: u64, him: Vec3, her: Vec3) -> bool {
        if self.ms == 0 {
            (self.at, self.ms) = (him, now);
            return false;
        }
        if now.saturating_sub(self.ms) < AWAY_LOOK_MS {
            return false;
        }
        let was = std::mem::replace(&mut self.at, him);
        self.ms = now;
        if him.dist_2d(was) > AWAY_JUMP_M {
            return false;
        }
        // Both measured to where she is now.
        let more = him.dist_2d(her) - was.dist_2d(her);
        self.m = (self.m + more).max(0.0);
        if self.m == 0.0 {
            self.looks = 0;
        } else if more > 0.2 {
            self.looks = self.looks.saturating_add(1);
        }
        self.m >= AWAY_M && self.looks >= AWAY_LOOKS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const V: View = View { at: Vec3::ZERO, off: 0.2, turning: false, still: false, walking: false, can_stand: true };
    const STAND: Order = Order::Stand { stray: false };
    const STRAY: Order = Order::Stand { stray: true };

    /// Told to turn at 1 000 and to stand at 1 300.
    fn stands() -> Hold {
        let mut h = Hold::NEW;
        assert_eq!(h.decide(1_000, &V), Order::Turn);
        assert_eq!(h.decide(1_300, &V), STAND);
        h
    }

    #[test]
    fn he_turns_and_then_stands_and_nothing_more() {
        let mut h = Hold::NEW;
        assert_eq!(h.decide(1_000, &View { off: 2.0, ..V }), Order::Turn);
        assert_eq!(h.decide(1_100, &View { off: 1.8, turning: true, ..V }), Order::Keep);
        // Over for the game, and still seen to turn.
        assert_eq!(h.decide(1_400, &View { off: 1.2, ..V }), Order::Keep);
        assert_eq!(h.decide(1_450, &View { off: 0.8, ..V }), STAND);
        for t in (1_460..60_000).step_by(20) {
            assert_eq!(h.decide(t, &View { off: 0.3, still: true, ..V }), Order::Keep, "{t}");
        }
        // Something takes it away: again, soon, and it is no failure.
        for t in [70_000, 80_000, 90_000, 99_000] {
            assert_eq!(h.decide(t, &V), STAND);
            assert_eq!(h.decide(t + 200, &V), Order::Keep, "not at once");
            assert_eq!(h.decide(t + 400, &View { still: true, ..V }), Order::Keep);
        }
        assert!(!h.gave_up);
    }

    #[test]
    fn a_turn_in_vain_is_not_given_for_ever() {
        let mut h = Hold::NEW;
        let (mut turns, mut stands) = (0, 0);
        for t in (1_000..60_000).step_by(20) {
            match h.decide(t, &View { off: 2.0, still: stands > 0, ..V }) {
                Order::Turn => turns += 1,
                Order::Keep => {}
                _ => stands += 1,
            }
        }
        assert_eq!((turns, stands), (3, 3));
        // She walks round him.
        assert_eq!(h.decide(61_000, &View { off: 0.3, still: true, ..V }), Order::Keep);
        assert_eq!(h.decide(62_000, &View { off: 1.0, still: true, ..V }), Order::Turn);
    }

    #[test]
    fn walking_off_he_is_stopped() {
        let away = View { at: Vec3::new(0.8, 0.0, 0.0), walking: true, ..V };
        let mut h = stands();
        assert_eq!(h.decide(1_700, &View { still: true, ..away }), Order::Keep, "his last steps");
        assert_eq!(h.decide(3_000, &View { still: true, ..away }), STRAY);
        assert_eq!(h.decide(3_400, &View { still: true, at: Vec3::new(2.0, 0.0, 0.0), ..away }), Order::Keep, "not at once");
        assert_eq!(h.decide(4_600, &View { still: true, at: Vec3::new(2.0, 0.0, 0.0), ..away }), STRAY);
        // Pushed: he does not walk.
        assert_eq!(h.decide(9_000, &View { still: true, walking: false, at: Vec3::new(4.0, 0.0, 0.0), ..V }), Order::Keep);
        // Already while he should turn.
        let mut h = stands();
        assert_eq!(h.decide(9_000, &View { off: 1.0, still: true, ..V }), Order::Turn);
        assert_eq!(h.decide(9_100, &away), STRAY);
    }

    #[test]
    fn if_it_does_not_last_only_the_turn_is_left() {
        let mut h = stands();
        assert_eq!(h.decide(1_700, &V), STAND);
        assert_eq!(h.decide(2_100, &V), STAND);
        assert_eq!(h.decide(2_500, &V), Order::Turn);
        assert!(h.gave_up);
        for (t, want) in [(2_900, Order::Keep), (4_000, Order::Turn), (5_000, Order::Keep), (5_500, Order::Turn)] {
            assert_eq!(h.decide(t, &V), want, "{t}");
        }
        // The function is not the one that is known: as before from the start.
        let mut h = Hold::NEW;
        let no = View { can_stand: false, ..V };
        for (t, want) in [(1_000, Order::Turn), (2_400, Order::Keep), (2_500, Order::Turn)] {
            assert_eq!(h.decide(t, &no), want, "{t}");
        }
        assert_eq!(h.decide(9_000, &View { turning: true, ..no }), Order::Keep);
    }

    /// Looks each half second at him and her, by second. When he is told to be running away, and how far off he is then.
    fn runs(him: impl Fn(f32) -> Vec3, her: impl Fn(f32) -> Vec3) -> Option<f32> {
        let mut a = Away::NEW;
        (0..600).map(|i| i as f32 / 20.0).find(|&s| a.runs(1_000 + (s * 1_000.0) as u64, him(s), her(s)))
    }

    #[test]
    fn only_who_runs_away_himself_does() {
        let v = |x: f32, y: f32| Vec3::new(x, y, 0.0);
        let here = |_: f32| Vec3::ZERO;
        // 3.4 m/s, as in the log of 28 December.
        let t = runs(|s| v(27.0 + 3.4 * s, 0.0), here).expect("he runs");
        assert!((4.0..7.0).contains(&t), "{t}");
        // At a walk too.
        assert!(runs(|s| v(20.0 + 1.5 * s, 0.0), here).is_some_and(|t| t < 12.0));
        // He comes, and then he runs.
        assert!(runs(|s| v(if s < 5.0 { 20.0 - 2.0 * s } else { 10.0 + 3.4 * (s - 5.0) }, 0.0), here).is_some_and(|t| t < 12.0));
        // She walks or runs away, and he comes after her or stands.
        assert_eq!(runs(|s| v(20.0 - 1.5 * s, 0.0), |s| v(-6.0 * s, 0.0)), None);
        assert_eq!(runs(|_| v(20.0, 0.0), |s| v(-6.0 * s, 0.0)), None);
        // Round a wall: 10 m the wrong way, and then to her.
        assert_eq!(runs(|s| v(if s < 6.0 { 15.0 + 1.6 * s } else { 24.6 - 1.6 * (s - 6.0) }, 0.0), here), None);
        // Put somewhere else.
        assert_eq!(runs(|s| v(if s < 3.0 { 20.0 } else { 60.0 }, 0.0), here), None);
        // A pause in between is no way.
        let mut a = Away::NEW;
        assert!(!a.runs(1_000, v(20.0, 0.0), Vec3::ZERO) && !a.runs(900_000, v(20.0, 0.0), Vec3::ZERO));
    }
}
