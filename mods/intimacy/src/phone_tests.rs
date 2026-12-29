//! `phone.rs` against a pretended game: which chat opens, and the way there.

use super::*;
use crate::sim::{self, isolated};
use crate::notice_chat;

static ASKED: Mutex<Vec<u32>> = Mutex::new(Vec::new());
/// What the phone answers.
static GOES: AtomicBool = AtomicBool::new(true);
static PIPEWORK: AtomicBool = AtomicBool::new(true);

extern "win64" fn request(app: u32, to: u32) -> u8 {
    assert_eq!(app, CHANNEL_CELLPHONE_CI);
    ASKED.lock().unwrap().push(to);
    u8::from(GOES.load(Ordering::Relaxed))
}
extern "win64" fn unlocked(_: usize, _: u32) -> u8 {
    u8::from(PIPEWORK.load(Ordering::Relaxed))
}

fn asked() -> Vec<u32> {
    std::mem::take(&mut *ASKED.lock().unwrap())
}

fn frame() {
    LAST_UNLOCK_POLL_MS.store(0, Ordering::Relaxed);
    tick();
    crate::fappages::tick();
    crate::pester::tick();
}
fn frames(ms: u64) {
    let end = crate::now_ms() + ms;
    while crate::now_ms() < end {
        frame();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Jason with Mandy's number and these two in Strangers.
fn start() {
    sim::plant(crate::rva::RVA_REQUEST_UIAPP_TRANSITION, request as *const () as usize);
    sim::plant(crate::rva::RVA_MISSION_UNLOCK_EVAL, unlocked as *const () as usize);
    static PROGRESS: AtomicU64 = AtomicU64::new(0);
    extern "win64" fn progress() -> usize {
        PROGRESS.load(Ordering::Relaxed) as usize
    }
    PROGRESS.store(sim::mem(0x1000) as u64, Ordering::Relaxed);
    unsafe { sim::put(base() + crate::rva::RVA_PROGRESSION_ROOT_PTR, progress()) };
    sim::plant(crate::rva::RVA_GET_PROGRESSION_MGR, progress as *const () as usize);
    sim::set_mission(Some(false));
    sim::set_phone(false);
    crate::strangers_textures::sim_ready();
    crate::strangers::sim_people(&[(3, "Molly"), (0, "Rosie")]);
    crate::strangers::set_enabled(true);
    set_enabled(true);
    // It looks who is played twice a second.
    frames(600);
}

/// `name` writes, and the phone comes out.
fn from_notice(name: &'static str, portrait: u64) {
    sim::set_phone(false);
    frame();
    asked();
    notice_chat::told(name, portrait, "I'm outside.", crate::now_ms(), 8_000);
    sim::set_phone(true);
    frame();
}
/// The chat that is open, and whether her words are in it.
fn open() -> Option<(i32, bool)> {
    let idx = ACTIVE_ESCORT_IDX.load(Ordering::Acquire);
    MANDY_CHAT_OPEN.load(Ordering::Acquire).then(|| (idx, wrote_in(idx) == Some(c"I'm outside.")))
}

// The lists of the phone ---------------------------------------------------------------------------

/// The list's node, its widget and its items at once. The items by their field or, the game's own, by number.
static PATH: Mutex<Vec<u32>> = Mutex::new(Vec::new());
static ITEMS: Mutex<Vec<u32>> = Mutex::new(Vec::new());
/// How many the game has in this list.
static GAMES: AtomicU32 = AtomicU32::new(0);
static UI: AtomicU64 = AtomicU64::new(0);

fn ui() -> usize {
    UI.load(Ordering::Relaxed) as usize
}
fn counted() {
    unsafe { sim::put(ui() + 0x200 + 0x16C, ITEMS.lock().unwrap().len() as u32) };
}
extern "win64" fn path_of(_: usize, out: *mut UiDataModelPathBuf) {
    let p = PATH.lock().unwrap();
    unsafe {
        (&mut (*out).hashes)[..p.len()].copy_from_slice(&p);
        (*out).count = p.len() as i32;
    }
}
extern "win64" fn container_of(_: usize, _: *const u32) -> usize {
    ui() + 0x200
}
unsafe extern "win64" fn create(_: usize, _: usize, desc: *const UiItemDesc, at: u32) {
    let field = unsafe { (&(*((*desc).data_context as *const PathDataContext)).path.hashes)[1] };
    ITEMS.lock().unwrap().insert(at as usize, field);
    counted();
}
extern "win64" fn clear(_: usize, _: usize) {
    ITEMS.lock().unwrap().clear();
    counted();
}
extern "win64" fn the_games_own(_: usize, _: usize, _: usize) -> u32 {
    *ITEMS.lock().unwrap() = (1..=GAMES.load(Ordering::Relaxed)).collect();
    counted();
    1
}
extern "win64" fn the_games_change(_: usize, _: usize, _: usize, _: usize) -> u32 {
    the_games_own(0, 0, 0)
}
fn plant_ui() {
    let m = sim::mem(0x1000);
    UI.store(m as u64, Ordering::Relaxed);
    unsafe {
        sim::put(m, m + 0x100);
        sim::put(m + 0x108, container_of as *const () as usize);
        sim::put(m + 0x180, path_of as *const () as usize);
    }
    for (rva, f) in [(RVA_UI_ITEM_CREATOR_CREATE_ITEM, create as *const () as usize), (RVA_UI_ITEM_CREATOR_CLEAR_ITEMS, clear as *const () as usize)] {
        sim::plant(rva, f);
    }
    ORIG_UI_ITEM_CREATOR_FULL_REFRESH.store(the_games_own as *const () as usize, Ordering::Release);
    ORIG_UI_ITEM_CREATOR_COLL_CHANGED.store(the_games_change as *const () as usize, Ordering::Release);
    REGISTERED.store(true, Ordering::Release);
}
/// The game fills the list at `path`, in which it has `own`. Returns what is in it.
fn fill(path: &[u32], own: u32) -> Vec<u32> {
    *PATH.lock().unwrap() = path.to_vec();
    GAMES.store(own, Ordering::Relaxed);
    unsafe { hook_ui_item_creator_full_refresh(ui(), ui(), ui()) };
    ITEMS.lock().unwrap().clone()
}
fn change(path: &[u32], own: u32) {
    *PATH.lock().unwrap() = path.to_vec();
    GAMES.store(own, Ordering::Relaxed);
    unsafe { hook_ui_item_creator_coll_changed(ui(), ui(), ui(), 0) };
}
/// The words of a bubble or a reply.
fn body(i: usize) -> &'static CStr {
    unsafe { CStr::from_ptr((&(*ROOT_DATA.get()).bodies)[i].primary_raw_text) }
}
const CHAT: [u32; 2] = [HASH_UI_TEXT_MESSENGER_APP, HASH_CONVERSATION_VIEW_DATA_LIST];
const HOME: [u32; 2] = [crate::fappages::HASH_UI_HOMESCREEN_APP, crate::fappages::HASH_HOMESCREEN_DYNAMIC_APP_LIST];
const NOTICES: [u32; 2] = [0x82EA_56E5, 0x2106_5664];

#[test]
fn her_message_is_in_the_chat() {
    isolated("phone::phone_tests::her_message_is_in_the_chat", || {
        start();
        plant_ui();
        // Hers is the second in the list, and then the first goes.
        sim::set_phone(false);
        frame();
        notice_chat::told("Molly", 0, "I'm outside.", crate::now_ms(), 8_000);
        change(&NOTICES, 2);
        change(&NOTICES, 1);
        sim::set_phone(true);
        frame();
        fill(&HOME, 14);
        frames(150);
        assert!(asked().is_empty());
        frames(400);
        assert_eq!(asked(), WAY);
        assert_eq!(fill(&CHAT, 3), [HASH_FIELD_MSGS[3], HASH_FIELD_MSGS[0], HASH_FIELD_RESP0]);
        assert_eq!(body(0), c"I'm outside.");
        // Back, and in again from the list: her first message, as ever.
        let mut e = UiScriptEvent { event_hash: EV_TYPE_HOTKEY, int_param: 0, hash_param: EV_EXIT_CI, _pad0: 0, data_context_handle: 0, _pad1: 0 };
        unsafe { hook_ui_script_event_push(0, CHANNEL_CELLPHONE_CI, &raw mut e as usize) };
        assert_eq!(open(), None);
        open_profile_chat(&crate::strangers::chat_card(3).unwrap(), 3, From::App);
        fill(&CHAT, 3);
        assert!(body(0).to_str().unwrap().starts_with("Hey you! Wasn't sure you'd ever text me."));
        // A message of the game's after hers, however it tells of it.
        for full in [false, true] {
            sim::set_phone(false);
            frame();
            notice_chat::told("Molly", 0, "Hi.", crate::now_ms(), 8_000);
            change(&NOTICES, 1);
            if full { _ = fill(&NOTICES, 2) } else { change(&NOTICES, 2) }
            sim::set_phone(true);
            frame();
            assert_eq!(open(), None);
        }
    });
}

const WAY: [u32; 2] = [TRANS_TO_APP_TEXT_MESSENGER, TRANS_TO_TEXT_MESSENGER_CHATROOM];

#[test]
fn the_phone_opens_on_who_has_written() {
    isolated("phone::phone_tests::the_phone_opens_on_who_has_written", || {
        start();
        assert!(should_expose_mandy() && jason_is_free());
        let ad = &crate::fappages::active_ads()[2];
        let p = crate::pester::standard_profiles()[4];
        let stranger = crate::strangers::SLOT_TEX[3];
        let jason = [
            ("Mandy", mandy_avatar(), -1),
            (ad.display_name, ad.portrait_tex_id, 2),
            (p.display_name, p.portrait_tex_id, PESTER_CHAT_OFFSET + 4),
            // With and without her picture.
            ("Molly", stranger, STRANGERS_CHAT_OFFSET + 3),
            ("Molly", 0, STRANGERS_CHAT_OFFSET + 3),
        ];
        for (name, tex, idx) in jason {
            from_notice(name, tex);
            assert_eq!(open(), Some((idx, true)), "{name}");
            assert!(asked().is_empty(), "not before the home screen is there");
            home_is_there();
            frames(150);
            assert!(asked().is_empty());
            frames(400);
            assert_eq!(asked(), WAY, "{name}");
            assert_eq!(open(), Some((idx, true)), "{name}");
        }
        // Lucia has no chat of ours with him: as ever, and nothing is left open.
        from_notice("Lucia", TEX_CONTACT_LUCIA_AVATAR);
        assert_eq!((open(), wrote_in(3_000)), (None, None));
        home_is_there();
        frames(1_300);
        assert_eq!((open(), asked()), (None, vec![]));
        assert!(!chat_allowed(3_000) && active_partner_info(3_000).is_none());
        // The next time it comes out by itself: as ever.
        sim::set_phone(false);
        frame();
        assert_eq!((open(), wrote_in(STRANGERS_CHAT_OFFSET + 3)), (None, None));
        sim::set_phone(true);
        frames(1_300);
        assert_eq!((open(), asked()), (None, vec![]));
        // The home screen is not seen: a little later.
        from_notice("Mandy", 0);
        frames(900);
        assert!(asked().is_empty());
        frames(400);
        assert_eq!(asked(), WAY);

        // Lucia: her clients, and the men she knows.
        crate::sim::play_as(crate::rva::LUCIA_MODEL_KEY);
        frame();
        frame();
        let ad = &crate::fappages::active_ads()[3];
        let man = &STORY_MALE_CONTACTS[1];
        for (name, tex, idx) in [(ad.display_name, ad.portrait_tex_id, 3), (man.display_name, man.avatar_tex_id, STORY_MALE_CHAT_OFFSET + 1)] {
            from_notice(name, tex);
            assert_eq!(open(), Some((idx, true)), "{name}");
        }
        for name in ["Mandy", "Lucia", "Molly"] {
            from_notice(name, 0);
            assert_eq!(open(), None, "{name}");
        }
        // Her notices with Jason: the phone as ever.
        from_notice("Jason", TEX_CONTACT_JASON_AVATAR);
        assert_eq!(open(), None);
    });
}

#[test]
fn the_phone_opens_as_ever_for_anything_else() {
    isolated("phone::phone_tests::the_phone_opens_as_ever_for_anything_else", || {
        start();
        let none = |why: &str| {
            frames(1_200);
            assert_eq!((open(), asked()), (None, vec![]), "{why}");
        };
        from_notice("Aaliyah", 0);
        none("nobody we know");
        from_notice("Molly", 0x1234);
        none("another one with her name");
        sim::set_mission(Some(true));
        from_notice("Molly", 0);
        none("a mission");
        sim::set_mission(Some(false));
        PIPEWORK.store(false, Ordering::Relaxed);
        frame();
        from_notice("Mandy", 0);
        none("before her mission");
        PIPEWORK.store(true, Ordering::Relaxed);
        frame();
        crate::strangers::set_enabled(false);
        from_notice("Molly", 0);
        none("the switch is off");
        crate::strangers::set_enabled(true);
        // Another notice came after hers.
        sim::set_phone(false);
        frame();
        notice_chat::told("Molly", 0, "Hi.", crate::now_ms(), 8_000);
        notice_chat::seen(1, crate::now_ms());
        notice_chat::seen(2, crate::now_ms());
        sim::set_phone(true);
        none("not the last one");
        // Hers has gone.
        sim::set_phone(false);
        frame();
        notice_chat::told("Molly", 0, "Hi.", crate::now_ms() - 9_000, 8_000);
        sim::set_phone(true);
        none("too late");
        // Someone is still being answered.
        CHAT_STATE.store(ChatState::MandyTyping as u8, Ordering::Release);
        from_notice("Molly", 0);
        assert_eq!(open(), None);
        CHAT_STATE.store(ChatState::ReadyToInvite as u8, Ordering::Release);
        // Put away on the way there, and a phone that does not go there.
        from_notice("Molly", 0);
        sim::set_phone(false);
        none("put away");
        GOES.store(false, Ordering::Relaxed);
        from_notice("Molly", 0);
        frames(3_600);
        assert!(!asked().contains(&TRANS_TO_TEXT_MESSENGER_CHATROOM));
        assert_eq!((open(), PENDING_TRANSITION_HASH.load(Ordering::Acquire)), (None, 0));
    });
}

// Strangers in Contacts ---------------------------------------------------------------------------

static TOLD: Mutex<Vec<Vec<u32>>> = Mutex::new(Vec::new());
/// What the game's own script hears.
static HEARD: AtomicU32 = AtomicU32::new(0);

unsafe extern "win64" fn build_path(_: *mut [u32; 2], path: *const u32, n: usize) {
    TOLD.lock().unwrap().push(unsafe { std::slice::from_raw_parts(path, n) }.to_vec());
}
extern "win64" fn notify(_: usize, _: usize) {}
extern "win64" fn hears(_: usize, _: u32, _: usize) {
    HEARD.fetch_add(1, Ordering::Relaxed);
}
const CONTACTS: [u32; 2] = [HASH_UI_CONTACTS_APP, HASH_CONTACTS_DATA_LIST];
const ALL: u32 = HASH_FIELD_STRANGERS[stranger_list::ALL];

fn plant_contacts() {
    plant_ui();
    let m = sim::mem(0x8_3000);
    unsafe {
        sim::put(m + 0x82B10, 1u8);
        sim::put(base() + RVA_UI_DATAMODEL_MGR_PTR, m);
    }
    sim::plant(RVA_UI_DATAMODEL_BUILD_PATH, build_path as *const () as usize);
    sim::plant(RVA_UI_DATAMODEL_NOTIFY_PROP, notify as *const () as usize);
    ORIG_UI_SCRIPT_EVENT_PUSH.store(hears as *const () as usize, Ordering::Release);
}
/// Whether the game was told, since the last time, that its list of contacts changed.
fn told() -> bool {
    std::mem::take(&mut *TOLD.lock().unwrap()).iter().any(|p| p[..] == CONTACTS)
}
/// A button on the phone. Whether the game's script heard of it.
fn press(event_hash: u32, hash_param: u32) -> bool {
    press_at(event_hash, 0, hash_param)
}
fn press_at(event_hash: u32, int_param: i32, hash_param: u32) -> bool {
    let mut e = UiScriptEvent { event_hash, int_param, hash_param, _pad0: 0, data_context_handle: 0, _pad1: 0 };
    let had = HEARD.load(Ordering::Relaxed);
    unsafe { hook_ui_script_event_push(0, CHANNEL_CELLPHONE_CI, &raw mut e as usize) };
    HEARD.load(Ordering::Relaxed) != had
}
fn id(row: usize) -> u32 {
    stranger_list::OBJ_ID + row as u32
}
/// As the game does it: it says the place in the list and nothing else.
fn focus(row: usize) {
    let at = ITEMS.lock().unwrap().iter().position(|&f| f == HASH_FIELD_STRANGERS[row]).unwrap();
    on_place(at);
}
fn on_place(at: usize) {
    assert!(press_at(EV_TYPE_ITEM_FOCUSED, at as i32, 0));
}
/// Contacts opens with four people of the game's.
fn contacts() -> Vec<u32> {
    let all = fill(&CONTACTS, 4);
    assert_eq!(all[..4], [1, 2, 3, 4]);
    all[4..].to_vec()
}
fn rows(of: &[usize]) -> Vec<u32> {
    of.iter().map(|&r| HASH_FIELD_STRANGERS[r]).collect()
}
fn row(r: usize) -> MandyContactData {
    unsafe { (*ROOT_DATA.get()).strangers[r] }
}
/// Five of them, the last one met is in slot 7.
fn five() {
    start();
    crate::strangers::sim_people(&[(3, "Molly"), (0, "Rosie"), (12, "Maya"), (30, "Kayla"), (7, "Joanna")]);
    plant_contacts();
    sim::set_phone(true);
    frame();
    told();
}

#[test]
fn strangers_are_in_contacts() {
    isolated("phone::phone_tests::strangers_are_in_contacts", || {
        five();
        let first = [&[HASH_FIELD_CONTACT, ALL][..], &rows(&[7, 30, 12])].concat();
        assert_eq!(contacts(), first);
        // The chats of WhatUp!: only Mandy, after those of the game.
        assert_eq!(fill(&[HASH_UI_TEXT_MESSENGER_APP, HASH_CONVERSATIONS_DATA_LIST], 4), [1, 2, 3, 4, HASH_FIELD_CONV]);
        for r in [stranger_list::ALL, 7, 30, 12] {
            let d = row(r);
            assert_eq!((d.object_id, d.new_contact_visible), (id(r), 0), "no red dot for the sake of it");
            assert_ne!(d.contact_icon_tex_id, 0);
        }
        assert_eq!((row(stranger_list::ALL).contact_name_label, row(7).contact_name_label), (TXT_STRANGERS, crate::strangers::chat_card(7).unwrap().name_label_hash(0)));
        // Whoever has written is there too, with the red dot, which is on "Strangers" as well.
        crate::strangers::writes(0, c"Hey, are you free tonight?");
        frame();
        assert_eq!(row(stranger_list::ALL).new_contact_visible, 1, "at once");
        assert_eq!(contacts(), [&first[..], &rows(&[0])].concat());
        assert_eq!([stranger_list::ALL, 7, 30, 12, 0].map(|r| row(r).new_contact_visible), [1, 0, 0, 0, 1]);
        crate::strangers::answered(0);

        // Everybody, the last one first, instead of the game's people.
        told();
        focus(stranger_list::ALL);
        assert!(!press(EV_TYPE_ITEM_SELECTED, id(stranger_list::ALL)), "the game does not hear of it");
        assert!(!press(EV_TYPE_HOTKEY, EV_ACCEPT_CI), "nor of a second one meanwhile");
        frame();
        assert!(told());
        let everybody = rows(&[7, 30, 12, 0, 3]);
        assert_eq!(fill(&CONTACTS, 4), everybody);
        change(&CONTACTS, 5);
        assert_eq!(*ITEMS.lock().unwrap(), everybody, "a change of the game's does not get in");
        assert!(open().is_none() && asked().is_empty());
        // On nobody known, the game would take one of its own.
        assert!(!press(EV_TYPE_HOTKEY, EV_ACCEPT_CI));

        // One of them: her chat, and back to the same list.
        focus(12);
        assert!(!press(EV_TYPE_ITEM_SELECTED, id(12)));
        assert_eq!(open(), Some((STRANGERS_CHAT_OFFSET + 12, false)));
        frames(300);
        assert_eq!(asked(), WAY);
        assert_eq!(fill(&CHAT, 3), [HASH_FIELD_MSGS[3], HASH_FIELD_MSGS[0], HASH_FIELD_RESP0]);
        assert_eq!(body(3).to_str().unwrap(), crate::strangers::details(12).unwrap());
        assert!(body(3).to_str().unwrap().starts_with("Met near ") && body(3).to_str().unwrap().ends_with(" on 17 Dec 2026"), "{:?}", body(3));
        unsafe { assert_eq!(CStr::from_ptr((*ROOT_DATA.get()).resp0.response_raw_text), c"Meet up with Maya?") };
        assert!(!press(EV_TYPE_HOTKEY, EV_EXIT_CI));
        assert_eq!((open(), asked()), (None, vec![TRANS_TO_APP_CONTACTS]));
        assert_eq!(from_list(), From::Contacts);
        assert_eq!(fill(&CONTACTS, 4), everybody);

        // Back to the first list, and out from there as ever.
        told();
        assert!(!press(EV_TYPE_ITEM_SELECTED, EV_EXIT_CI));
        frame();
        assert!(told());
        assert_eq!(contacts(), first);
        assert!(press(EV_TYPE_ITEM_SELECTED, EV_EXIT_CI));

        // Put away with everybody there: the next time it starts with the first list.
        press(EV_TYPE_ITEM_SELECTED, id(stranger_list::ALL));
        fill(&CONTACTS, 4);
        sim::set_phone(false);
        frame();
        sim::set_phone(true);
        frame();
        assert!(told());
        assert_eq!(contacts(), first);
        // And from one of the game's own rows.
        press(EV_TYPE_ITEM_SELECTED, id(stranger_list::ALL));
        fill(&CONTACTS, 4);
        assert!(press(EV_TYPE_ITEM_SELECTED, 0x7454_CBFF));
        assert!(!stranger_list::page());
        assert_eq!(contacts(), first);
        // The same with the button, and to the home screen.
        for (over, event) in [(true, EV_ACCEPT_CI), (false, EV_TEMP_EXIT_CI)] {
            press(EV_TYPE_ITEM_SELECTED, id(stranger_list::ALL));
            fill(&CONTACTS, 4);
            if over {
                press(EV_TYPE_ITEM_FOCUSED, 0x7454_CBFF);
            }
            assert!(press(EV_TYPE_HOTKEY, event));
            assert!(!stranger_list::page());
            assert_eq!(contacts(), first);
        }
        // They have no number.
        assert!(press(EV_TYPE_ITEM_FOCUSED, id(7)));
        assert!(!press(EV_TYPE_HOTKEY, EV_CALL_CI));
        assert_eq!(open(), None);
        // Nobody can be removed from any other place of the phone.
        assert_eq!(stranger_list::person(), Some(7));
        press(EV_TYPE_HOTKEY, EV_EXIT_CI);
        assert_eq!(stranger_list::person(), None);
    });
}

/// The events are those of the game's log: a place, and an id only when it is chosen.
#[test]
fn the_person_is_known_by_the_place() {
    // It removes somebody, and that is saved.
    crate::strangers_photo::in_own_folder("phone::phone_tests::the_person_is_known_by_the_place", || {
        use stranger_list::person;
        const UNFOCUS: u32 = EV_TYPE_ITEM_UNFOCUSED;
        five();
        // Before Contacts is there, on the home screen.
        on_place(6);
        assert_eq!(person(), None);
        // The game's four, Mandy, "Strangers", and the last three.
        assert_eq!(contacts().len(), 5);
        for (place, who) in [(0, None), (2, None), (4, None), (5, None), (6, Some(7)), (7, Some(30)), (8, Some(12)), (9, None), (7, Some(30))] {
            on_place(place);
            assert_eq!(person(), who, "{place}");
        }
        press_at(UNFOCUS, 6, 0);
        assert_eq!(person(), Some(30), "that was the one before");
        press_at(UNFOCUS, 7, 0);
        assert_eq!(person(), None);

        // One of the game's people, and his box of buttons.
        press_at(EV_TYPE_ITEM_SELECTED, 3, 0x7283_5A4A);
        on_place(7);
        assert_eq!(person(), None, "not known yet");
        press_at(EV_TYPE_ITEM_FOCUSED, 0, EV_CALL_CI);
        assert_eq!(person(), None);
        // It was closed, without a word.
        on_place(7);
        assert_eq!(person(), Some(30));
        // "All contacts" has places too.
        press_at(EV_TYPE_ITEM_SELECTED, 0, 0x7454_CBFF);
        for place in [1, 6, 7, 8] {
            on_place(place);
            assert_eq!(person(), None, "{place}");
        }
        press_at(EV_TYPE_ITEM_SELECTED, 7, 0x7283_5A4A);
        press_at(EV_TYPE_ITEM_FOCUSED, 0, EV_CALL_CI);
        press_at(EV_TYPE_ITEM_SELECTED, 2, EV_EXIT_CI);
        on_place(7);
        assert_eq!(person(), None, "only the box was closed");
        press_at(EV_TYPE_ITEM_SELECTED, 2, EV_EXIT_CI);
        on_place(7);
        assert_eq!(person(), Some(30));
        // If it was not seen to open, the letters give it away.
        press_at(EV_TYPE_ITEM_FOCUSED, 1, 0x0289_47F0);
        on_place(8);
        assert_eq!(person(), None);
        press_at(EV_TYPE_ITEM_SELECTED, 2, EV_EXIT_CI);

        // The game's list grows on its own: the places are not known, until it is filled again.
        change(&CONTACTS, 5);
        on_place(7);
        assert_eq!(person(), None);
        contacts();
        on_place(7);
        assert_eq!(person(), Some(30));

        // WhatUp! by the box, and back.
        press_at(EV_TYPE_ITEM_SELECTED, 3, 0x7283_5A4A);
        press_at(EV_TYPE_ITEM_SELECTED, 1, EV_OPEN_WHATUP_CI);
        fill(&[HASH_UI_TEXT_MESSENGER_APP, HASH_CONVERSATIONS_DATA_LIST], 4);
        on_place(7);
        assert_eq!(person(), None, "a list of another app");
        contacts();
        on_place(7);
        assert_eq!(person(), Some(30));

        // The page with everybody starts at the top.
        press_at(EV_TYPE_ITEM_SELECTED, 5, id(stranger_list::ALL));
        frame();
        on_place(1);
        assert_eq!(person(), None, "it is being filled");
        assert_eq!(fill(&CONTACTS, 4), rows(&[7, 30, 12, 0, 3]));
        assert_eq!(person(), None, "that was before");
        for (place, who) in [(0, Some(7)), (4, Some(3)), (5, None), (3, Some(0))] {
            on_place(place);
            assert_eq!(person(), who, "{place}");
        }
        // Her chat has rows of its own.
        press_at(EV_TYPE_ITEM_SELECTED, 3, id(0));
        frame();
        on_place(1);
        assert_eq!(person(), None);
        frames(300);
        press(EV_TYPE_HOTKEY, EV_EXIT_CI);
        fill(&CONTACTS, 4);
        on_place(1);
        assert_eq!(person(), Some(30));
        // Twice, and it is her who goes.
        let now = crate::now_ms();
        stranger_list::on_remove_pressed(now);
        stranger_list::on_remove_pressed(now + 600);
        assert!(!crate::strangers::saved(30) && [0, 3, 7, 12].into_iter().all(crate::strangers::saved));
        frame();
        assert_eq!(fill(&CONTACTS, 4), rows(&[7, 12, 0, 3]));
        on_place(1);
        assert_eq!(person(), Some(12));

        // Home, and another app.
        press_at(EV_TYPE_ITEM_SELECTED, 1, EV_TEMP_EXIT_CI);
        fill(&HOME, 6);
        on_place(1);
        press_at(EV_TYPE_ITEM_SELECTED, 2, 0x4C41_5005);
        on_place(1);
        assert_eq!(person(), None);
    });
}

#[test]
fn strangers_are_only_there_for_jason() {
    isolated("phone::phone_tests::strangers_are_only_there_for_jason", || {
        five();
        let mine = |all: Vec<u32>| all.iter().filter(|f| HASH_FIELD_STRANGERS.contains(f)).count();
        assert_eq!(mine(contacts()), 4);
        // Pester has nothing to do with it.
        crate::pester::set_enabled(false);
        frame();
        assert_eq!(mine(contacts()), 4);
        assert!(chat_allowed(STRANGERS_CHAT_OFFSET + 7));
        crate::strangers::set_enabled(false);
        assert_eq!(mine(contacts()), 0);
        assert!(!chat_allowed(STRANGERS_CHAT_OFFSET + 7));
        assert_eq!(crate::strangers::roster().len(), 5, "kept");
        crate::strangers::set_enabled(true);
        // Before Mandy's mission.
        PIPEWORK.store(false, Ordering::Relaxed);
        frame();
        assert_eq!(contacts(), [&[ALL][..], &rows(&[7, 30, 12])].concat());
        press(EV_TYPE_ITEM_SELECTED, id(stranger_list::ALL));
        crate::sim::play_as(crate::rva::LUCIA_MODEL_KEY);
        frame();
        // Lucia's five, and nothing in the place of a second Jason.
        assert_eq!(contacts(), HASH_FIELD_STORY_CONTACTS[..5]);
        assert_eq!(fill(&[HASH_UI_TEXT_MESSENGER_APP, HASH_CONVERSATIONS_DATA_LIST], 4)[4..], HASH_FIELD_STORY_CONVS[..5]);
        assert!(!chat_allowed(STORY_MALE_CHAT_OFFSET + 5) && active_partner_info(STORY_MALE_CHAT_OFFSET + 5).is_none());
        assert!(chat_allowed(STORY_MALE_CHAT_OFFSET + 4));
        assert!(press(EV_TYPE_ITEM_SELECTED, STORY_MALE_OBJ_ID_BASE + 5) && open().is_none(), "the game hears of it, and no chat opens");
        assert!(press(EV_TYPE_HOTKEY, EV_EXIT_CI));
        crate::sim::play_as(JASON_MODEL_KEY);
        frame();
        // One alone, and nobody.
        stranger_list::left();
        crate::strangers::sim_people(&[(3, "Molly")]);
        assert_eq!(contacts(), [&[ALL][..], &rows(&[3])].concat());
        crate::strangers::sim_people(&[]);
        assert!(contacts().is_empty());
        assert_eq!(fill(&[HASH_UI_TEXT_MESSENGER_APP, HASH_CONVERSATIONS_DATA_LIST], 4), [1, 2, 3, 4]);
        // As many as there can be.
        const N: [&str; 31] = ["Aaliyah"; 31];
        crate::strangers::sim_people(&std::array::from_fn::<_, 31, _>(|i| (i, N[i])));
        press(EV_TYPE_ITEM_SELECTED, id(stranger_list::ALL));
        assert_eq!(fill(&CONTACTS, 4).len(), 31);
    });
}

/// A game that does not fill its list when it is told: everybody in the first one from then on.
#[test]
fn without_the_page_everybody_is_in_the_first_list() {
    isolated("phone::phone_tests::without_the_page_everybody_is_in_the_first_list", || {
        five();
        contacts();
        focus(stranger_list::ALL);
        press(EV_TYPE_ITEM_SELECTED, id(stranger_list::ALL));
        frames(1_200);
        assert!(!stranger_list::page() && !stranger_list::turning());
        assert_eq!(contacts()[1..], rows(&[7, 30, 12, 0, 3]));
        focus(3);
        press(EV_TYPE_ITEM_SELECTED, id(3));
        assert_eq!(open(), Some((STRANGERS_CHAT_OFFSET + 3, false)));
    });
}

#[test]
fn an_answer_to_her_question() {
    isolated("phone::phone_tests::an_answer_to_her_question", || {
        five();
        let three = [HASH_FIELD_MSGS[3], HASH_FIELD_MSGS[0], HASH_FIELD_RESP0, HASH_FIELD_ANSWERS[0], HASH_FIELD_ANSWERS[1]];
        for answer in 0..3 {
            crate::strangers::writes(7, c"Hey, are you free tonight?");
            contacts();
            focus(7);
            press(EV_TYPE_ITEM_SELECTED, id(7));
            assert!(!crate::strangers::unread(7), "read");
            frames(300);
            assert_eq!(fill(&CHAT, 3), three);
            assert_eq!(body(0), c"Hey, are you free tonight?");
            assert_eq!(row(7).new_contact_visible, 0);
            press(EV_TYPE_ITEM_FOCUSED, MANDY_RESP_INVITE_UID + answer);
            assert!(!press(EV_TYPE_HOTKEY, EV_ACCEPT_CI));
            assert_eq!(crate::strangers::wrote(7), None, "answered");
            let said = ANSWERS[answer as usize];
            assert_eq!(sent_in(STRANGERS_CHAT_OFFSET + 7, false).unwrap().text, said.to_str().unwrap(), "the balloon");
            fill(&CHAT, 3);
            assert_eq!((body(0), body(1)), (c"Hey, are you free tonight?", said));
            frames(1_600);
            let comes = take_companion_invite_accepted().map(|c| c.display_name);
            assert_eq!(comes, (answer == 0).then_some("Joanna"), "only for a yes");
            let left = fill(&CHAT, 3);
            assert_eq!(left.last(), Some(&HASH_FIELD_RESP0), "she can be asked later");
            assert_eq!(left.len(), if answer == 0 { 5 } else { 4 });
            press(EV_TYPE_HOTKEY, EV_EXIT_CI);
        }
        // The next chat starts over.
        contacts();
        press(EV_TYPE_ITEM_SELECTED, id(7));
        frames(300);
        assert_eq!(fill(&CHAT, 3).len(), 3);
        assert_eq!(sent_in(STRANGERS_CHAT_OFFSET + 7, false).unwrap().text, "Hey, good meeting you! Want to hang out again?");
        press(EV_TYPE_HOTKEY, EV_ACCEPT_CI);
        frames(1_600);
        assert_eq!(take_companion_invite_accepted().map(|c| c.display_name), Some("Joanna"));
    });
}

/// What the player sees in the chat that is open, answering with `answer`. Who comes.
fn answers(idx: i32, text: &CStr, answer: u32) -> Option<&'static str> {
    frames(300);
    assert_eq!(open().map(|o| o.0), Some(idx));
    let shown = fill(&CHAT, 3);
    assert!(shown.ends_with(&[HASH_FIELD_MSGS[0], HASH_FIELD_RESP0, HASH_FIELD_ANSWERS[0], HASH_FIELD_ANSWERS[1]]), "{shown:x?}");
    assert_eq!(body(0), text);
    press(EV_TYPE_ITEM_FOCUSED, MANDY_RESP_INVITE_UID + answer);
    assert!(!press(EV_TYPE_HOTKEY, EV_ACCEPT_CI));
    assert_eq!(question_in(idx), None, "answered");
    assert_eq!(sent_in(idx, false).unwrap().text, ANSWERS[answer as usize].to_str().unwrap());
    fill(&CHAT, 3);
    assert_eq!((body(0), body(1)), (text, ANSWERS[answer as usize]));
    frames(1_600);
    let left = fill(&CHAT, 3);
    assert_eq!(left.last(), Some(&HASH_FIELD_RESP0));
    let comes = take_companion_invite_accepted().map(|c| c.display_name);
    press(EV_TYPE_HOTKEY, EV_EXIT_CI);
    comes
}
/// The two dots of Mandy or somebody of Lucia's.
fn dots(idx: i32) -> (u8, u8) {
    let root = unsafe { &*ROOT_DATA.get() };
    match idx {
        -1 => (root.contact.new_contact_visible, root.conv.has_unread),
        _ => {
            let i = (idx - STORY_MALE_CHAT_OFFSET) as usize;
            ((&root.story_contacts)[i].new_contact_visible, (&root.story_convs)[i].has_unread)
        }
    }
}

#[test]
fn mandy_writes_first() {
    isolated("phone::phone_tests::mandy_writes_first", || {
        five();
        // Lucia does not, whatever asks for it.
        asks("Lucia", TEX_CONTACT_LUCIA_AVATAR, "Are you free tonight?");
        assert!(ask().is_none());
        asks_no_more("Lucia");
        {
            let (name, portrait, idx, obj) = ("Mandy", mandy_avatar(), -1, MANDY_OBJ_ID);
            // A yes in between: she writes again after having come.
            for answer in [1, 0, 2, 0] {
                asks(name, portrait, "Are you free tonight?");
                assert_eq!(dots(idx), (1, 1), "{name}");
                contacts();
                press(EV_TYPE_ITEM_FOCUSED, obj);
                press(EV_TYPE_ITEM_SELECTED, obj);
                assert_eq!(dots(idx), (0, 0), "{name}: read");
                assert_eq!(answers(idx, c"Are you free tonight?", answer), (answer == 0).then_some(name), "{name} {answer}");
            }
            // And with a no before, the invitation of always.
            asks(name, portrait, "Are you free tonight?");
            contacts();
            press(EV_TYPE_ITEM_SELECTED, obj);
            assert_eq!(answers(idx, c"Are you free tonight?", 2), None);
            contacts();
            press(EV_TYPE_ITEM_SELECTED, obj);
            frames(300);
            assert_eq!(fill(&CHAT, 3), [HASH_FIELD_MSGS[0], HASH_FIELD_RESP0], "{name}");
            assert_ne!(body(0), c"Are you free tonight?");
            press(EV_TYPE_HOTKEY, EV_ACCEPT_CI);
            frames(1_600);
            assert_eq!(take_companion_invite_accepted().map(|c| c.display_name), Some(name));
            press(EV_TYPE_HOTKEY, EV_EXIT_CI);
        }
    });
}

#[test]
fn pester_and_lucias_contacts_write_first() {
    isolated("phone::phone_tests::pester_and_lucias_contacts_write_first", || {
        five();
        crate::pester::set_enabled(true);
        frames(600);
        let p = crate::pester::standard_profiles()[1];
        for answer in 0..3 {
            asks(p.display_name, p.portrait_tex_id, "Want to meet up?");
            // Her notice opens her chat.
            from_notice(p.display_name, p.portrait_tex_id);
            // No button counts until the chat has come.
            frames(1_500);
            assert_eq!(answers(PESTER_CHAT_OFFSET + 1, c"Want to meet up?", answer), (answer == 0).then_some(p.display_name));
        }
        // Lucia's Pester has the same numbers.
        asks(p.display_name, p.portrait_tex_id, "Want to meet up?");
        crate::sim::play_as(crate::rva::LUCIA_MODEL_KEY);
        frames(600);
        assert_ne!(crate::pester::standard_profiles()[1].display_name, p.display_name);
        assert_eq!(question_in(PESTER_CHAT_OFFSET + 1), None);
        asks_no_more(p.display_name);
        let c = &STORY_MALE_CONTACTS[2];
        for answer in 0..3 {
            asks(c.display_name, c.avatar_tex_id, "Hey Lucia.");
            assert_eq!(dots(STORY_MALE_CHAT_OFFSET + 2), (1, 1));
            contacts();
            press(EV_TYPE_ITEM_SELECTED, STORY_MALE_OBJ_ID_BASE + 2);
            assert_eq!(dots(STORY_MALE_CHAT_OFFSET + 2), (0, 0));
            assert_eq!(answers(STORY_MALE_CHAT_OFFSET + 2, c"Hey Lucia.", answer), (answer == 0).then_some(c.display_name));
        }
    });
}

/// She stops waiting while the three answers are on the screen.
#[test]
fn a_no_that_is_late_invites_nobody() {
    isolated("phone::phone_tests::a_no_that_is_late_invites_nobody", || {
        five();
        for (name, portrait, obj) in [("Joanna", 0, id(7)), ("Mandy", mandy_avatar(), MANDY_OBJ_ID)] {
            asks(name, portrait, "Are you free tonight?");
            contacts();
            press(EV_TYPE_ITEM_FOCUSED, obj);
            press(EV_TYPE_ITEM_SELECTED, obj);
            frames(300);
            assert_eq!(fill(&CHAT, 3).last(), Some(&HASH_FIELD_ANSWERS[1]), "{name}");
            asks_no_more(name);
            press(EV_TYPE_ITEM_FOCUSED, MANDY_RESP_INVITE_UID + 2);
            press(EV_TYPE_HOTKEY, EV_ACCEPT_CI);
            frames(1_700);
            assert!(take_companion_invite_accepted().is_none(), "{name}");
            assert_eq!(fill(&CHAT, 3).last(), Some(&HASH_FIELD_RESP0), "{name}");
            press(EV_TYPE_HOTKEY, EV_EXIT_CI);
        }
    });
}

#[test]
fn nobody_is_invited_in_a_mission() {
    isolated("phone::phone_tests::nobody_is_invited_in_a_mission", || {
        five();
        crate::fappages::set_enabled(true);
        frames(600);
        let yes = || {
            press(EV_TYPE_ITEM_FOCUSED, MANDY_RESP_INVITE_UID);
            crate::notices::sim_take();
            press(EV_TYPE_HOTKEY, EV_ACCEPT_CI);
            let told = crate::notices::sim_take().iter().any(|t| t == "Not during a mission.");
            frames(1_700);
            (told, take_companion_invite_accepted().map(|c| c.display_name))
        };
        // A question, and the invitation of always.
        for (name, portrait, obj) in [("Joanna", 0, id(7)), ("Mandy", mandy_avatar(), MANDY_OBJ_ID)] {
            for asked in [true, false] {
                if asked {
                    asks(name, portrait, "Are you free tonight?");
                }
                contacts();
                press(EV_TYPE_ITEM_FOCUSED, obj);
                press(EV_TYPE_ITEM_SELECTED, obj);
                frames(300);
                let before = fill(&CHAT, 3);
                sim::set_mission(Some(true));
                assert_eq!(yes(), (true, None), "{name}");
                assert_eq!(yes(), (true, None), "{name}");
                assert_eq!(fill(&CHAT, 3), before, "{name}: as it was");
                let idx = ACTIVE_ESCORT_IDX.load(Ordering::Acquire);
                assert_eq!(question_in(idx).is_some(), asked, "{name}: still open");
                // After the mission.
                sim::set_mission(Some(false));
                assert_eq!(yes(), (false, Some(name)), "{name}");
                assert_eq!(question_in(idx), None);
                press(EV_TYPE_HOTKEY, EV_EXIT_CI);
            }
        }
        // It cannot be read: as without it.
        contacts();
        press(EV_TYPE_ITEM_SELECTED, MANDY_OBJ_ID);
        frames(300);
        sim::set_mission(None);
        assert_eq!(yes(), (false, Some("Mandy")));
        press(EV_TYPE_HOTKEY, EV_EXIT_CI);
        // A no is still a no.
        sim::set_mission(Some(false));
        frames(600);
        asks("Mandy", mandy_avatar(), "Are you free tonight?");
        contacts();
        press(EV_TYPE_ITEM_SELECTED, MANDY_OBJ_ID);
        sim::set_mission(Some(true));
        assert_eq!(answers(-1, c"Are you free tonight?", 1), None);
        // Somebody of Fappages, and a mission that begins while the answer is on its way.
        sim::set_mission(Some(false));
        escort_chat(0, From::App);
        frames(600);
        press(EV_TYPE_ITEM_FOCUSED, MANDY_RESP_INVITE_UID);
        press(EV_TYPE_HOTKEY, EV_ACCEPT_CI);
        crate::notices::sim_take();
        sim::set_mission(Some(true));
        frames(1_700);
        assert!(take_companion_invite_accepted().is_none());
        assert_eq!(crate::notices::sim_take().iter().filter(|t| *t == "Not during a mission.").count(), 1);
        assert_eq!(fill(&CHAT, 3).last(), Some(&HASH_FIELD_RESP0), "it can be asked later");
        assert_eq!(yes(), (true, None));
        sim::set_mission(Some(false));
        assert!(yes().1.is_some());
    });
}

#[test]
fn nobody_of_fappages_writes() {
    isolated("phone::phone_tests::nobody_of_fappages_writes", || {
        five();
        crate::fappages::set_enabled(true);
        frames(600);
        let a = &crate::fappages::active_ads()[0];
        assert_eq!(chat_of(a.display_name, a.portrait_tex_id), Some(0));
        assert_eq!(text_chat(a.display_name, a.portrait_tex_id), None);
        asks(a.display_name, a.portrait_tex_id, "Hey");
        assert_eq!(question_in(0), None);
    });
}

/// `contact_texts.rs` from one frame to the next, with its file.
#[test]
fn contacts_write_when_nothing_happens() {
    use crate::contact_texts::{self as texts, Kind};
    crate::strangers_photo::in_own_folder("phone::phone_tests::contacts_write_when_nothing_happens", || {
        five();
        crate::pester::set_enabled(true);
        sim::set_phone(false);
        frames(600);
        let file = std::env::current_exe().unwrap().with_file_name("strangers").join("texts.txt");
        let mut now = crate::now_ms();
        // Half a minute of nothing at minute `t`.
        let mut turn = |t: u32, stars: Option<u32>| {
            for _ in 0..3 {
                now += 15_000;
                let (days, min) = (t / 1_440, t % 1_440);
                crate::client_notice::sim_clock(now, 20_260_000 + days / 28 * 100 + days % 28 + 1, min);
                texts::sim_stars(now, stars);
                texts::tick(now);
            }
            texts::sim_asked()
        };
        const DAY: u32 = 1_440;
        assert_eq!(turn(0, Some(0)), None);
        crate::notices::sim_take();
        let mut t = 2 * DAY;
        // One after the other, everything that keeps them quiet.
        let quiet: [(&str, fn(bool)); 6] = [
            ("a mission", |on| sim::set_mission(Some(on))),
            ("no mission mark", |on| sim::set_mission((!on).then_some(false))),
            ("the phone", sim::set_phone),
            ("a pause", sim::set_paused),
            ("dead", |on| sim::set_dead(0, on)),
            ("off", |on| texts::set_enabled(!on)),
        ];
        for (what, set) in quiet {
            set(true);
            assert_eq!(turn(t, Some(0)), None, "{what}");
            set(false);
        }
        assert_eq!(turn(t, Some(2)), None, "a chase");
        assert_eq!(turn(t, None), None, "the stars are not known");
        assert!(crate::notices::sim_take().is_empty());

        let mut kinds = Vec::new();
        for _ in 0..60 {
            let (kind, name, text) = turn(t, Some(0)).expect("somebody writes");
            kinds.push(kind);
            let told = crate::notices::sim_take();
            assert_eq!(told, [format!("{name}: {text}")], "once");
            let portrait = if kind == Kind::Pester { crate::pester::standard_profiles().iter().find(|p| p.display_name == name).unwrap().portrait_tex_id } else { 0 };
            let idx = text_chat(&name, portrait).unwrap();
            assert_eq!(question_in(idx).unwrap().1.to_str().unwrap(), text);
            match kinds.len() % 4 {
                // The game is started again: she still waits, and there is no second notice.
                0 => {
                    asks_no_more(&name);
                    texts::sim_restart();
                    assert_eq!(turn(t + 60, Some(0)), Some((kind, name.clone(), text)));
                    assert!(question_in(idx).is_some() && crate::notices::sim_take().is_empty());
                }
                // Off and on again.
                1 => {
                    texts::set_enabled(false);
                    turn(t + 60, Some(0));
                    assert_eq!(question_in(idx), None);
                    texts::set_enabled(true);
                    turn(t + 60, Some(0));
                    assert!(question_in(idx).is_some());
                }
                // Answered.
                2 => {
                    asks_no_more(&name);
                    texts::answered(&name);
                    assert!(!std::fs::read_to_string(&file).unwrap().contains("asked|"));
                }
                _ => {}
            }
            assert_eq!(turn(t + 12 * 60, Some(0)), None, "half a day later");
            assert_eq!(question_in(idx), None);
            t += 2 * DAY + 1;
        }
        for k in [Kind::Stranger, Kind::Mandy, Kind::Pester] {
            assert!(kinds.contains(&k), "{k:?}");
        }
        assert!(!kinds.contains(&Kind::Story));
        // The game is started while another program has the file: nobody writes, and it stays as it is.
        let kept = std::fs::read(&file).unwrap();
        texts::sim_restart();
        let held = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 0).open(&file).unwrap();
        for _ in 0..3 {
            assert_eq!(turn(t, Some(0)), None);
        }
        drop(held);
        assert_eq!(std::fs::read(&file).unwrap(), kept);
        assert!(crate::notices::sim_take().is_empty());
        assert!(turn(t, Some(0)).is_some(), "as soon as it can be read, with the dates that were in it");
        // A file of before, with a question of Lucia's: she does not wait, and the dates stay.
        asks_no_more(&texts::sim_asked().unwrap().1);
        crate::notices::sim_take();
        texts::sim_restart();
        std::fs::write(&file, format!("visf texts 1\nnext|{}\nasked|l0Lucia|1|5\nlast|m0Mandy\nlast|l0Lucia\n", 999_999_999_999u64)).unwrap();
        assert_eq!(turn(t, Some(0)), None);
        assert!(crate::notices::sim_take().is_empty() && ask().is_none());
        texts::sim_restart();
        std::fs::write(&file, &kept).unwrap();
        assert!(turn(t, Some(0)).is_some());
        assert_eq!(turn(t + 12 * 60, Some(0)), None);
        t += 2 * DAY + 1;
        // Somebody removed from Strangers does not wait.
        crate::strangers::set_enabled(false);
        crate::pester::set_enabled(false);
        for _ in 0..12 {
            let (kind, ..) = turn(t, Some(0)).unwrap();
            assert_eq!(kind, Kind::Mandy);
            t += 2 * DAY + 1;
        }
    });
}

#[test]
fn rows_have_names_of_their_own() {
    let mut fields: Vec<u32> = HASH_FIELD_STRANGERS.into_iter().chain(HASH_FIELD_ANSWERS).chain(HASH_FIELD_MSGS).chain(HASH_FIELD_BODIES).collect();
    fields.extend(HASH_FIELD_STORY_CONTACTS.into_iter().chain(HASH_FIELD_STORY_CONVS));
    fields.extend([HASH_FIELD_CONTACT, HASH_FIELD_CONV, HASH_FIELD_CHAT, HASH_FIELD_RESP0, HASH_FIELD_JASON_LUCIA_CONTACT, HASH_FIELD_JASON_LUCIA_CONV]);
    assert_eq!(fields.len(), ROOT_MEMBERS);
    fields.sort_unstable();
    fields.dedup();
    assert_eq!(fields.len(), ROOT_MEMBERS);
    assert_eq!(HASH_FIELD_STRANGERS[31], joaat_cs_const("_stranger31"));
    let blob = MandyRootBlob::new();
    let (rel, count) = (blob.rel_offsets, blob.member_count);
    assert_eq!(count as usize, ROOT_MEMBERS);
    let at = &raw const blob as usize;
    // Every place in the table is a member that has its name, and its data where the table says.
    let name = |i: usize| unsafe { ((at + rel[i] as usize + 0x18) as *const u32).read_unaligned() };
    let data = unsafe { (*ROOT_STATIC.get()).member_offsets };
    for r in 0..stranger_list::ROWS {
        assert_eq!(name(26 + r), HASH_FIELD_STRANGERS[r]);
        assert_eq!(data[26 + r] as usize, core::mem::offset_of!(MandyRootData, strangers) + r * size_of::<MandyContactData>());
    }
    assert_eq!([name(24), name(25)], [HASH_FIELD_JASON_LUCIA_CONTACT, HASH_FIELD_JASON_LUCIA_CONV]);
    assert_eq!([name(ROOT_MEMBERS - 2), name(ROOT_MEMBERS - 1)], HASH_FIELD_ANSWERS);
    assert_eq!(data[ROOT_MEMBERS - 1] as usize, core::mem::offset_of!(MandyRootData, answers) + size_of::<MandyRespData>());
    for id in [MANDY_OBJ_ID, STORY_MALE_OBJ_ID_BASE, MANDY_RESP_INVITE_UID, MANDY_MSG_UID_BASE] {
        assert!(stranger_list::row_of(id).is_none());
    }
}

/// The language changes with a chat open: what the phone is given next is in the new one, and what is compared and sent
/// stays as it was.
#[test]
fn the_phone_follows_the_language() {
    use crate::lang::{Lang, sim};
    isolated("phone::phone_tests::the_phone_follows_the_language", || {
        bbc_mods::pause_entries::set_label_translator(crate::lang::phone_c);
        let again = || {
            bbc_mods::pause_entries::translate_labels_again();
            translate_again();
        };
        let label = |hash| bbc_mods::pause_entries::label(hash).unwrap();
        register_labels();
        five();
        let previews = || unsafe { (&(*ROOT_DATA.get()).story_convs).iter().map(|c| CStr::from_ptr(c.body_raw_text).to_owned()).collect::<Vec<_>>() };
        let before = previews();
        crate::strangers::writes(7, c"Hey, are you free tonight?");
        contacts();
        focus(7);
        press(EV_TYPE_ITEM_SELECTED, id(7));
        frames(300);
        fill(&CHAT, 3);
        assert_eq!(body(0), c"Hey, are you free tonight?");
        let english = [body(0).to_owned(), label(TXT_ANSWERS).to_owned(), label(TXT_PROMPT_SEND).to_owned()];
        for l in [Lang::Es, Lang::Ru, Lang::ZhHans, Lang::It, Lang::PtBr] {
            sim::set(Some(l));
            again();
            for (text, en) in [body(0), label(TXT_ANSWERS), label(TXT_PROMPT_SEND)].into_iter().zip(&english) {
                assert!(text != en.as_c_str() && !text.is_empty(), "{l:?} {text:?}");
            }
            assert!(previews().iter().zip(&before).all(|(a, b)| a != b), "{l:?}");
            assert_eq!(crate::strangers::wrote(7), Some(c"Hey, are you free tonight?"));
        }
        // An answer in Portuguese does what it does in English.
        press(EV_TYPE_ITEM_FOCUSED, MANDY_RESP_INVITE_UID);
        assert!(!press(EV_TYPE_HOTKEY, EV_ACCEPT_CI));
        assert_eq!(sent_in(STRANGERS_CHAT_OFFSET + 7, false).unwrap().text, ANSWERS[0].to_str().unwrap());
        frames(1_600);
        assert_eq!(take_companion_invite_accepted().map(|c| c.display_name), Some("Joanna"));
        press(EV_TYPE_HOTKEY, EV_EXIT_CI);
        sim::set(Some(Lang::En));
        again();
        assert_eq!(previews(), before);
        assert_eq!(label(TXT_PROMPT_SEND), c"Send");
    });
}
