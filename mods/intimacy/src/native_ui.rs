//! The questions of the mod: what each one says and what was answered.
//!
//! Fork: they were the game's own box with a title (`FeedsRoot.ModalDialogFeed`). Now `talk_ui.rs` shows them: the
//! sentence at the bottom of the screen and the answers beside the person, or as the game's rows. The words, the order of
//! the answers and what each one does are the same.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use crate::adult::Person;
use crate::talk_ui::{self, Answer, Ask};

const CHOICE_NONE: u8 = 0;
const CHOICE_BIKINI: u8 = 1;
const CHOICE_NUDE: u8 = 2;
const CHOICE_DECLINE: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KitchenChoice {
    Bikini,
    Nude,
    Decline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlirtApproach {
    Smooth,
    Bold,
    WalkAway,
}

const MODAL_KIND_CRIB: u8 = 0;
const MODAL_KIND_MANDY: u8 = 1;
const MODAL_KIND_STREET: u8 = 2;
const MODAL_KIND_FLIRT: u8 = 3;
const MODAL_KIND_CLUB_CLOCKIN: u8 = 4;
const MODAL_KIND_CLUB_OFFER: u8 = 5;
const MODAL_KIND_CLUB_UPSELL: u8 = 6;
const MODAL_KIND_LUCIA_LISTING: u8 = 7;
const MODAL_KIND_INCALL_COUCH: u8 = 8;
const MODAL_KIND_INCALL_STANDING: u8 = 9;
const MODAL_KIND_FOCUS: u8 = 10;
/// For the log, by kind.
const KINDS: [&str; 11] =
    ["crib", "mandy", "street", "flirt", "club_clockin", "club_offer", "club_upsell", "lucia_listing", "incall_couch", "incall_standing", "focus"];

static MODAL_KIND: AtomicU8 = AtomicU8::new(MODAL_KIND_CRIB);
static PENDING_CHOICE: AtomicU8 = AtomicU8::new(CHOICE_NONE);
/// Fork: the flirt question could not be shown at all.
static FLIRT_NOT_SHOWN: AtomicBool = AtomicBool::new(false);
/// Fork: who the open Crib or Mandy question is about. Chosen when it opens and never looked for again.
static PARTNER: std::sync::Mutex<Option<Person>> = std::sync::Mutex::new(None);

/// F5 (trio): the second person of a question or answer about two. Every question and answer about one person, or
/// about nobody, empties it: a couple never inherits the third person of a trio before it.
static OTHER: std::sync::Mutex<Option<Person>> = std::sync::Mutex::new(None);

fn set_partner(p: Option<Person>) {
    set_people(p, None);
}

fn set_people(p: Option<Person>, other: Option<Person>) {
    *OTHER.lock().unwrap_or_else(|e| e.into_inner()) = other;
    *PARTNER.lock().unwrap_or_else(|e| e.into_inner()) = p;
}

/// The person the question was opened for, if she is still the same one and still allowed.
pub fn take_partner() -> Option<usize> {
    let p = PARTNER.lock().unwrap_or_else(|e| e.into_inner()).take();
    p.and_then(|p| p.still("dialog choice")).filter(|&ped| crate::focus::may_answer(ped))
}

/// Read before consuming the answer. Losing a guest cannot turn a trio into a pair.
pub(crate) fn expects_other() -> bool {
    OTHER.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// F5 (trio): the second person of the question or answer, checked the same way as `take_partner` does. `None` when it was
/// about one person, or when the second one is gone, is somebody else now or is no longer allowed.
#[cfg_attr(not(test), allow(dead_code))] // F5: L2 is what calls it.
pub fn take_other() -> Option<Person> {
    let p = OTHER.lock().unwrap_or_else(|e| e.into_inner()).take();
    p.filter(|p| p.still("dialog choice").is_some() && crate::focus::may_answer(p.ped))
}

static MODAL_NAMES: AtomicBool = AtomicBool::new(false);

/// Fork: the partner question says who it is about, and only calls Mandy Mandy.
pub fn modal_names() -> bool {
    MODAL_NAMES.load(Ordering::Relaxed)
}

pub fn set_modal_names(on: bool) {
    MODAL_NAMES.store(on, Ordering::Relaxed);
}

/// Opens a question of `kind` about `ped`, 0 for nobody. `options`: accept, option, leave.
fn ask(kind: u8, ped: usize, line: impl Into<String>, options: [&str; 3]) {
    ask_as(kind, ped, None, None, line, options);
}

fn ask_as(kind: u8, ped: usize, name: Option<&str>, hearts: Option<u8>, line: impl Into<String>, options: [&str; 3]) {
    // Also for the questions that keep no partner.
    *OTHER.lock().unwrap_or_else(|e| e.into_inner()) = None;
    show(kind, ped, name, hearts, line, options);
}

fn show(kind: u8, ped: usize, name: Option<&str>, hearts: Option<u8>, line: impl Into<String>, options: [&str; 3]) {
    PENDING_CHOICE.store(CHOICE_NONE, Ordering::Release);
    MODAL_KIND.store(kind, Ordering::Release);
    talk_ui::open(Ask {
        kind: KINDS[kind as usize],
        ped,
        name: name.map(str::to_owned),
        line: line.into(),
        options: options.map(str::to_owned),
        // At the club's counter, on his lap in the booth and on the phone nobody stands in front of the camera.
        float: ped != 0 && !matches!(kind, MODAL_KIND_CLUB_CLOCKIN | MODAL_KIND_CLUB_UPSELL | MODAL_KIND_LUCIA_LISTING),
        hearts,
    });
}

/// From `talk_ui.rs`: the open question is over. It is already closed.
pub fn answered(answer: Answer) {
    let kind = MODAL_KIND.load(Ordering::Acquire);
    let code = match answer {
        Answer::Accept => CHOICE_BIKINI,
        Answer::Option => CHOICE_NUDE,
        Answer::Leave => CHOICE_DECLINE,
        Answer::NotShown if kind == MODAL_KIND_FLIRT => {
            FLIRT_NOT_SHOWN.store(true, Ordering::Release);
            CHOICE_NONE
        }
        // Its third answer takes her listing off line: that is only done when it is chosen.
        Answer::NotShown if kind == MODAL_KIND_LUCIA_LISTING => CHOICE_NONE,
        Answer::NotShown => CHOICE_DECLINE,
    };
    PENDING_CHOICE.store(code, Ordering::Release);
    tracing::info!("intimacy: question answered -> {answer:?} (kind={})", KINDS[kind as usize]);
}

/// Whether the flirt question could not be shown. Says so once.
pub fn take_flirt_not_shown() -> bool {
    FLIRT_NOT_SHOWN.swap(false, Ordering::AcqRel)
}

const OUTFIT: &str = "Have Sex (Her Outfit)";
const OUTFITS_MALE: &str = "Have Sex (Keep Outfits)";
const BIKINI: &str = "Have Sex (Her Bikini)";
const NUDE: &str = "Have Sex (Completely Nude)";
const NOT_NOW: &str = "Not Now";

/// Fork: opens the partner question with `name`, or without any when it is not known.
pub fn open_partner_modal(partner: Person, name: Option<&str>, is_male: bool) {
    if is_modal_open() {
        return;
    }
    set_partner(Some(partner));
    ask_as(
        MODAL_KIND_CRIB,
        partner.ped,
        name,
        None,
        "How do you want to spend time together?",
        [if is_male { OUTFITS_MALE } else { OUTFIT }, NUDE, NOT_NOW],
    );
}

/// Fork: leaves the partner question's answer for `take_choice` and `take_partner`, without asking. `at_home`: she is
/// Mandy, in her own house.
pub fn answer_partner(partner: Person, nude: bool, at_home: bool) {
    if is_modal_open() {
        return;
    }
    set_partner(Some(partner));
    MODAL_KIND.store(if at_home { MODAL_KIND_MANDY } else { MODAL_KIND_CRIB }, Ordering::Release);
    PENDING_CHOICE.store(if nude { CHOICE_NUDE } else { CHOICE_BIKINI }, Ordering::Release);
}

/// The same words as the rows of the focus have; the other answer is `OUTFITS_MALE`.
const TRIO_NUDE: &str = "Have Sex (Nude)";

/// F5 (trio): the partner question about two people, `partner` being the one the player turned to. Answered like the
/// one about one person; `take_other` has the second. False if it was not opened.
#[cfg_attr(not(test), allow(dead_code))] // F5: B3 is what calls it.
pub fn open_threesome_modal(partner: Person, name: Option<&str>, other: Person, other_name: Option<&str>) -> bool {
    if is_modal_open() || !two_people(partner, other) {
        return false;
    }
    set_people(Some(partner), Some(other));
    let line = match (name, other_name) {
        (Some(a), Some(b)) => format!("How do you want to spend time with {a} and {b}?"),
        _ => "How do you want to spend time with both of them?".to_owned(),
    };
    show(MODAL_KIND_CRIB, partner.ped, None, None, line, [OUTFITS_MALE, TRIO_NUDE, NOT_NOW]);
    true
}

/// F5 (trio): `answer_partner` for two people. Never as Mandy's own kitchen: a trio has no `at_home`. False if it was not taken.
#[cfg_attr(not(test), allow(dead_code))] // F5: B3 and O1 are what call it.
pub fn answer_threesome(partner: Person, other: Person, nude: bool) -> bool {
    if is_modal_open() || !two_people(partner, other) {
        return false;
    }
    set_people(Some(partner), Some(other));
    MODAL_KIND.store(MODAL_KIND_CRIB, Ordering::Release);
    PENDING_CHOICE.store(if nude { CHOICE_NUDE } else { CHOICE_BIKINI }, Ordering::Release);
    true
}

fn two_people(a: Person, b: Person) -> bool {
    if a.ped == b.ped {
        tracing::warn!("intimacy: a question for two about the same person twice (ped={:#x}): not opened", a.ped);
    }
    a.ped != b.ped
}

/// Fork: opens the options on the companion the player focuses.
pub fn open_focus_modal(partner: Person, name: &str) {
    if is_modal_open() {
        return;
    }
    set_partner(Some(partner));
    ask(MODAL_KIND_FOCUS, partner.ped, format!("What do you want to do with {name}?"), ["Spend Time", "Send Home", NOT_NOW]);
}

/// Bikini is "Spend Time", Nude is "Send Home".
pub fn take_focus_choice() -> Option<KitchenChoice> {
    take_choice_for_kind(MODAL_KIND_FOCUS)
}

/// Returns true if one of the questions is open.
pub fn is_modal_open() -> bool {
    talk_ui::is_open()
}

/// Fork: opens the question about Mandy after her mission. `at_home`: in her own house.
pub fn open_kitchen_choice_modal(partner: Person, at_home: bool) {
    if is_modal_open() {
        return;
    }
    set_partner(Some(partner));
    ask_as(
        if at_home { MODAL_KIND_MANDY } else { MODAL_KIND_CRIB },
        partner.ped,
        Some("Mandy"),
        None,
        "How do you want to spend time together?",
        [BIKINI, NUDE, NOT_NOW],
    );
}

/// Opens the question for any companion at a safehouse.
pub fn open_companion_crib_choice_modal(partner: Person, display_name: &str, is_mandy: bool, is_male_partner: bool) {
    if is_modal_open() {
        return;
    }
    set_partner(Some(partner));
    if is_mandy {
        ask(
            MODAL_KIND_CRIB,
            partner.ped,
            "Mandy leans in close at your place. How do you want to spend time with her?",
            [BIKINI, NUDE, NOT_NOW],
        );
        return;
    }
    let pronoun = if is_male_partner { "him" } else { "her" };
    ask(
        MODAL_KIND_CRIB,
        partner.ped,
        format!("{display_name} leans in close at your place. How do you want to spend time with {pronoun}?"),
        [if is_male_partner { OUTFITS_MALE } else { OUTFIT }, NUDE, NOT_NOW],
    );
}

/// Opens the Street Escort negotiation with the client `ped`.
pub fn open_street_escort_modal(ped: usize, keep_outfit_usd: u32, naked_usd: u32) {
    if is_modal_open() {
        return;
    }
    ask(
        MODAL_KIND_STREET,
        ped,
        "The driver rolls down his window and asks what you're offering. Set your rate:",
        [&format!("Car Session (Keep Outfit) - ${keep_outfit_usd}"), &format!("Car Session (Naked) - ${naked_usd}"), "Wave Him Off"],
    );
}

/// Opens Jason's Club or Street Flirt with `ped`.
pub fn open_flirt_choice_modal(ped: usize, is_club: bool) {
    if is_modal_open() {
        return;
    }
    FLIRT_NOT_SHOWN.store(false, Ordering::Release);
    let (line, smooth, bold) = if is_club {
        (
            "She catches your eye across the club floor. How do you make your move?",
            "Smooth Line \u{2014} Offer a Drink & Invite Her Out",
            "Bold Move \u{2014} Ask to Take Her Straight Home",
        )
    } else {
        (
            "You catch her eye on the street. Shoot your shot:",
            "Smooth Compliment \u{2014} Spit Game & Invite Her",
            "Bold Move \u{2014} Invite Her Straight Back to Yours",
        )
    };
    ask(MODAL_KIND_FLIRT, ped, line, [smooth, bold, "Walk Away"]);
}

/// Opens one round of the "work for it" chat after she turned Jason down: her line and two replies, with her interest.
pub fn open_flirt_chat_modal(ped: usize, interest: u8, her_line: &str, accept: &str, option: &str) {
    if is_modal_open() {
        return;
    }
    FLIRT_NOT_SHOWN.store(false, Ordering::Release);
    ask_as(MODAL_KIND_FLIRT, ped, None, Some(interest), her_line, [accept, option, "Walk Away"]);
}

/// Opens the question for clocking in at a strip club.
pub fn open_club_clockin_modal(club_name: &str) {
    if is_modal_open() {
        return;
    }
    tracing::info!("intimacy[club]: clock-in question for '{club_name}'");
    ask(
        MODAL_KIND_CLUB_CLOCKIN,
        0,
        "Ready to clock in for your stripper shift? Choose your stage outfit:",
        ["Clock In (Stage Lingerie)", "Clock In (Keep Current Outfit)", NOT_NOW],
    );
}

/// Opens the offer to the club patron `ped`.
pub fn open_club_offer_modal(ped: usize, lap_usd: u32, vip_usd: u32) {
    if is_modal_open() {
        return;
    }
    ask(
        MODAL_KIND_CLUB_OFFER,
        ped,
        "Invite this patron to a VIP booth? Set your offer:",
        [&format!("Standard Lap Dance - ${lap_usd}"), &format!("VIP Happy Ending - ${vip_usd}"), "Never Mind"],
    );
}

/// Opens the mid-dance VIP Happy Ending upsell or strip.
pub fn open_club_upsell_modal(bonus_usd: u32, strip_label: &str) {
    if is_modal_open() {
        return;
    }
    ask(
        MODAL_KIND_CLUB_UPSELL,
        0,
        "He's hooked on your dance. Take it further right here in the VIP booth?",
        [&format!("Offer Happy Ending (+${bonus_usd})"), strip_label, "Keep Dancing"],
    );
}

/// Opens the question to manage Lucia's own Fappages escort listing tier.
pub fn open_lucia_listing_modal(status_summary: &str) {
    if is_modal_open() {
        return;
    }
    ask(
        MODAL_KIND_LUCIA_LISTING,
        0,
        format!("Current status: {status_summary}. Choose your Fappages incall rates or pause incoming requests:"),
        ["Go Online \u{2014} Standard Rates ($250-$450)", "Go Online \u{2014} VIP Rates ($400-$750)", "Pause My Listing (Offline)"],
    );
}

fn vip_text(rate_usd: u32, already_paid_base: bool, upsell_usd: u32) -> String {
    if already_paid_base {
        format!("Full VIP Session \u{2014} VISF (+${upsell_usd} Upsell)")
    } else {
        format!("Full VIP Session \u{2014} VISF (+${rate_usd})")
    }
}

/// Opens the question when Lucia uses an apartment Couch/Chair with the paying incall client `ped`
/// (Private Lap Dance vs Full VIP Session).
pub fn open_incall_couch_modal(ped: usize, client_name: &str, rate_usd: u32, already_paid_base: bool, upsell_usd: u32) {
    if is_modal_open() {
        return;
    }
    let lap = if already_paid_base { "Give Private Lap Dance (Bonus Show)".to_owned() } else { format!("Give Private Lap Dance (+${rate_usd})") };
    ask(
        MODAL_KIND_INCALL_COUCH,
        ped,
        format!("{client_name} is ready on your couch. Give him a private lap dance or jump straight into a full VIP session:"),
        [&lap, &vip_text(rate_usd, already_paid_base, upsell_usd), NOT_NOW],
    );
}

/// Opens the question when Lucia is on foot with the paying incall client `ped` in any apartment/house
/// (Private Twerk & Strip Show vs Full VIP Session: works with or without a stripper pole).
pub fn open_incall_standing_modal(ped: usize, client_name: &str, rate_usd: u32, already_paid_base: bool, upsell_usd: u32) {
    if is_modal_open() {
        return;
    }
    let show = if already_paid_base { "Private Twerk & Strip Show (+3D Tips)".to_owned() } else { format!("Private Twerk & Strip Show (+${rate_usd} + Tips)") };
    ask(
        MODAL_KIND_INCALL_STANDING,
        ped,
        format!("{client_name} is ready for a private show at your place. Twerk & strip for cash tips, or start a full VIP session:"),
        [&show, &vip_text(rate_usd, already_paid_base, upsell_usd), NOT_NOW],
    );
}

/// Fork: nothing of the mod opens the old box any more. `undress.rs` still tells of one; it would be closed at once.
pub(crate) fn on_modal_posted(handle: u32) {
    crate::undress::request_dismiss_modal(handle);
}

/// Ends an open question as if it could not be shown, and whatever is being said.
pub fn drop_question(why: &str) {
    if talk_ui::close(why) {
        answered(Answer::NotShown);
    }
}

/// Closes the open question without an answer.
pub fn dismiss_kitchen_choice_modal() {
    talk_ui::close("dismissed");
}

/// Takes any completed player choice from the open question: `(choice, at_home)`.
/// Only consumes Mandy/Crib choices (leaves StreetEscort, Flirt & StripClub choices for their own consumers).
pub fn take_choice() -> Option<(KitchenChoice, bool)> {
    let kind = MODAL_KIND.load(Ordering::Acquire);
    if kind != MODAL_KIND_CRIB && kind != MODAL_KIND_MANDY {
        return None;
    }
    let raw = PENDING_CHOICE.swap(CHOICE_NONE, Ordering::AcqRel);
    let choice = match raw {
        CHOICE_BIKINI => KitchenChoice::Bikini,
        CHOICE_NUDE => KitchenChoice::Nude,
        CHOICE_DECLINE => KitchenChoice::Decline,
        _ => return None,
    };
    Some((choice, kind == MODAL_KIND_MANDY))
}

/// Takes any completed player choice from the Club / Street Flirt question.
pub fn take_flirt_choice() -> Option<FlirtApproach> {
    if MODAL_KIND.load(Ordering::Acquire) != MODAL_KIND_FLIRT {
        return None;
    }
    let raw = PENDING_CHOICE.swap(CHOICE_NONE, Ordering::AcqRel);
    match raw {
        CHOICE_BIKINI => Some(FlirtApproach::Smooth),
        CHOICE_NUDE => Some(FlirtApproach::Bold),
        CHOICE_DECLINE => Some(FlirtApproach::WalkAway),
        _ => None,
    }
}

fn take_choice_for_kind(expected_kind: u8) -> Option<KitchenChoice> {
    if MODAL_KIND.load(Ordering::Acquire) != expected_kind {
        return None;
    }
    let raw = PENDING_CHOICE.swap(CHOICE_NONE, Ordering::AcqRel);
    match raw {
        CHOICE_BIKINI => Some(KitchenChoice::Bikini),
        CHOICE_NUDE => Some(KitchenChoice::Nude),
        CHOICE_DECLINE => Some(KitchenChoice::Decline),
        _ => None,
    }
}

/// Takes any completed player choice from the Street Escort negotiation.
pub fn take_street_escort_choice() -> Option<KitchenChoice> {
    take_choice_for_kind(MODAL_KIND_STREET)
}

/// Takes any completed player choice from the Strip Club clock-in.
pub fn take_club_clockin_choice() -> Option<KitchenChoice> {
    take_choice_for_kind(MODAL_KIND_CLUB_CLOCKIN)
}

/// Takes any completed player choice from the Strip Club private-dance offer.
pub fn take_club_offer_choice() -> Option<KitchenChoice> {
    take_choice_for_kind(MODAL_KIND_CLUB_OFFER)
}

/// Takes any completed player choice from the Strip Club mid-dance VIP upsell.
pub fn take_club_upsell_choice() -> Option<KitchenChoice> {
    take_choice_for_kind(MODAL_KIND_CLUB_UPSELL)
}

/// Takes any completed player choice from Lucia's Fappages listing tier.
pub fn take_lucia_listing_choice() -> Option<KitchenChoice> {
    take_choice_for_kind(MODAL_KIND_LUCIA_LISTING)
}

/// Takes any completed player choice from Lucia's apartment couch/chair paying-client.
pub fn take_incall_couch_choice() -> Option<KitchenChoice> {
    take_choice_for_kind(MODAL_KIND_INCALL_COUCH)
}

/// Takes any completed player choice from Lucia's apartment standing paying-client.
pub fn take_incall_standing_choice() -> Option<KitchenChoice> {
    take_choice_for_kind(MODAL_KIND_INCALL_STANDING)
}

/// Fork, tests only: what the open question says, and an answer to it.
#[cfg(test)]
pub(crate) mod sim_modal {
    use super::*;

    pub fn kind_is_focus() -> bool {
        is_modal_open() && MODAL_KIND.load(Ordering::Relaxed) == MODAL_KIND_FOCUS
    }
    pub fn kind_is_flirt() -> bool {
        is_modal_open() && MODAL_KIND.load(Ordering::Relaxed) == MODAL_KIND_FLIRT
    }
    pub fn kind_is_partner() -> bool {
        is_modal_open() && matches!(MODAL_KIND.load(Ordering::Relaxed), MODAL_KIND_CRIB | MODAL_KIND_MANDY)
    }
    pub fn answer(c: KitchenChoice) {
        dismiss_kitchen_choice_modal();
        answered(match c {
            KitchenChoice::Bikini => Answer::Accept,
            KitchenChoice::Nude => Answer::Option,
            KitchenChoice::Decline => Answer::Leave,
        });
    }
}

#[cfg(test)]
mod trio_tests {
    use super::*;
    use crate::adult::pin;
    use crate::sim::{self, isolated};

    fn person(i: usize) -> Person {
        pin(sim::ped(i), "t").unwrap()
    }
    fn two_there() {
        sim::set_present(2, true);
    }
    fn close() {
        dismiss_kitchen_choice_modal();
        PENDING_CHOICE.store(CHOICE_NONE, Ordering::Release);
    }

    #[test]
    fn a_question_for_two_keeps_both_and_answers_like_the_one_for_one() {
        isolated("native_ui::trio_tests::a_question_for_two_keeps_both_and_answers_like_the_one_for_one", || {
            two_there();
            for (c, want) in [(KitchenChoice::Bikini, KitchenChoice::Bikini), (KitchenChoice::Nude, KitchenChoice::Nude), (KitchenChoice::Decline, KitchenChoice::Decline)] {
                assert!(open_threesome_modal(person(1), Some("Ana"), person(2), Some("Eva")));
                assert!(sim_modal::kind_is_partner());
                let asked = talk_ui::sim_asked().unwrap();
                assert_eq!(asked.options, ["Have Sex (Keep Outfits)", "Have Sex (Nude)", "Not Now"]);
                assert_eq!((asked.line.as_str(), asked.ped), ("How do you want to spend time with Ana and Eva?", sim::ped(1)));
                assert!(!open_threesome_modal(person(2), None, person(1), None), "one is open");
                sim_modal::answer(c);
                assert_eq!(take_choice(), Some((want, false)));
                assert_eq!(take_partner(), Some(sim::ped(1)));
                assert_eq!(take_other(), Some(person(2)));
                assert_eq!((take_partner(), take_other()), (None, None), "used once");
            }
            for nude in [false, true] {
                assert!(answer_threesome(person(2), person(1), nude));
                assert!(!is_modal_open(), "nothing is asked");
                assert_eq!(take_choice(), Some((if nude { KitchenChoice::Nude } else { KitchenChoice::Bikini }, false)));
                assert_eq!((take_partner(), take_other()), (Some(sim::ped(2)), Some(person(1))));
            }
            // The same person twice is no trio, and leaves nothing behind.
            assert!(!open_threesome_modal(person(1), None, person(1), None) && !answer_threesome(person(1), person(1), true));
            assert!(!is_modal_open() && take_choice().is_none() && take_partner().is_none() && take_other().is_none());
        });
    }

    #[test]
    fn whatever_is_asked_of_one_forgets_the_second() {
        isolated("native_ui::trio_tests::whatever_is_asked_of_one_forgets_the_second", || {
            two_there();
            let her = person(1);
            let ways: [(&str, fn(Person)); 15] = [
                ("partner", |p| open_partner_modal(p, None, false)),
                ("answer", |p| answer_partner(p, true, false)),
                ("answer at home", |p| answer_partner(p, false, true)),
                ("focus", |p| open_focus_modal(p, "Ana")),
                ("mandy", |p| open_kitchen_choice_modal(p, true)),
                ("crib", |p| open_companion_crib_choice_modal(p, "Ana", false, false)),
                ("crib mandy", |p| open_companion_crib_choice_modal(p, "Mandy", true, false)),
                ("street", |p| open_street_escort_modal(p.ped, 1, 2)),
                ("flirt", |p| open_flirt_choice_modal(p.ped, false)),
                ("flirt chat", |p| open_flirt_chat_modal(p.ped, 1, "a", "b", "c")),
                ("clockin", |_| open_club_clockin_modal("x")),
                ("offer", |p| open_club_offer_modal(p.ped, 1, 2)),
                ("upsell", |_| open_club_upsell_modal(1, "x")),
                ("listing", |_| open_lucia_listing_modal("x")),
                ("incall", |p| {
                    open_incall_couch_modal(p.ped, "x", 1, false, 2);
                }),
            ];
            for (what, open) in ways {
                assert!(answer_threesome(her, person(2), true));
                open(her);
                assert_eq!(take_other(), None, "{what}");
                close();
                // Also after a question for two that was closed without an answer.
                assert!(open_threesome_modal(her, None, person(2), None));
                close();
                open(her);
                assert_eq!(take_other(), None, "{what}");
                close();
            }
            assert!(answer_threesome(her, person(2), true));
            open_incall_standing_modal(her.ped, "x", 1, false, 2);
            assert_eq!(take_other(), None);
            close();
            // A question for one that does not open, because the one for two is up, takes nobody away.
            assert!(open_threesome_modal(her, None, person(2), None));
            open_partner_modal(her, None, false);
            answer_partner(her, true, false);
            sim_modal::answer(KitchenChoice::Nude);
            assert_eq!((take_partner(), take_other()), (Some(her.ped), Some(person(2))));
        });
    }

    #[test]
    fn the_second_person_is_checked_again_when_it_is_answered() {
        isolated("native_ui::trio_tests::the_second_person_is_checked_again_when_it_is_answered", || {
            two_there();
            let ask = || {
                sim::set_data(1, sim::Data::Adult);
                sim::set_data(2, sim::Data::Adult);
                two_there();
                assert!(answer_threesome(person(1), person(2), true));
            };
            for data in sim::REFUSED {
                ask();
                sim::set_data(2, data);
                assert_eq!((take_partner(), take_other()), (Some(sim::ped(1)), None), "{data:?}");
                ask();
                sim::set_data(1, data);
                assert_eq!(take_partner(), None, "{data:?}");
                assert_eq!(take_other().map(|p| p.ped), Some(sim::ped(2)), "the one who is left");
            }
            ask();
            sim::set_present(2, false);
            assert_eq!((take_partner(), take_other()), (Some(sim::ped(1)), None), "gone");
            ask();
            sim::reuse_slot(2);
            assert_eq!((take_partner(), take_other()), (Some(sim::ped(1)), None), "somebody else in her place");
        });
    }
}
