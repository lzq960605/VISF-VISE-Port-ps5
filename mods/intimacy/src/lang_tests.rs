use super::*;
use crate::fork_switch_tests::{choice as row, file, pick, shown, with_files};
use bbc_mods::switches::Text;

const OTHERS: [Lang; 5] = [Lang::Es, Lang::It, Lang::PtBr, Lang::Ru, Lang::ZhHans];
const WAYS: [Way; 5] = [Way::Menu, Way::Prompt, Way::Bar, Way::Phone, Way::Painted];

fn lines(l: Lang) -> Vec<(&'static str, &'static str, &'static str)> {
    l.file()
        .lines()
        .map(|line| {
            let f: Vec<&str> = line.split('\t').collect();
            assert_eq!(f.len(), 3, "{l:?}: {line}");
            (f[0], f[1], f[2])
        })
        .collect()
}
fn english_only() -> Vec<String> {
    include_str!("lang/english_only.txt").lines().map(unescaped).collect()
}
/// A name of an animation, a place or somebody: it is the same in every language.
fn stays(en: &str) -> bool {
    en.is_empty() || !en.chars().any(char::is_lowercase) && en.len() <= 4 || en == "Fappages" || stays_english(en)
}
/// Or its translation is the same word.
fn same(l: Lang, en: &str) -> bool {
    stays(en) || lines(l).iter().any(|(_, e, t)| unescaped(e) == en && e == t)
}
/// Everything between `a` and `b`, sorted.
fn between(s: &str, a: char, b: char) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = s;
    while let Some((_, t)) = rest.split_once(a) {
        let Some((x, after)) = t.split_once(b) else { break };
        out.push(x.to_owned());
        rest = after;
    }
    out.sort();
    out
}

#[test]
fn every_language_has_the_same_texts() {
    let first = lines(Lang::Es);
    assert!(first.len() > 1_000);
    let keys: Vec<_> = first.iter().map(|l| (l.0, l.1)).collect();
    let mut once = keys.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), keys.len(), "a text twice");
    for l in OTHERS {
        let own = lines(l);
        assert_eq!(own.iter().map(|l| (l.0, l.1)).collect::<Vec<_>>(), keys, "{l:?}");
        for (_, en, t) in own {
            assert!(!t.trim().is_empty(), "{l:?}: {en}");
            // What the mod or the game puts in: the parts, colours, keys and prices.
            let names = |s: &str| between(s, '{', '}').into_iter().map(|h| h.split('!').next().unwrap().to_owned()).collect::<Vec<_>>();
            assert_eq!(names(en), names(t), "{l:?}: {en}\n{t}");
            assert_eq!(between(en, '~', '~'), between(t, '~', '~'), "{l:?}: {en}\n{t}");
            assert_eq!(between(en, '[', ']').iter().filter(|k| k.contains('/')).collect::<Vec<_>>(), between(t, '[', ']').iter().filter(|k| k.contains('/')).collect::<Vec<_>>(), "{l:?}: {en}\n{t}");
            let money = |s: &str| {
                let mut v: Vec<String> = s.split('$').skip(1).map(|p| p.chars().take_while(|c| c.is_ascii_digit()).collect()).collect();
                v.sort();
                v
            };
            assert_eq!(money(en), money(t), "{l:?}: {en}\n{t}");
            assert_eq!(en.matches("\\n").count() == 0, t.matches("\\n").count() == 0, "{l:?}: {en}\n{t}");
        }
    }
}

/// The room there is for a text: 512 bytes in the menu and in the bar, 256 in the menu's rows that change by themselves.
#[test]
fn every_text_has_room() {
    for l in OTHERS {
        for (_, en, t) in lines(l) {
            let t = unescaped(t);
            assert!(t.len() < 512, "{l:?}: {} bytes: {en}", t.len());
            if en.contains('{') {
                assert!(t.len() <= 400, "{l:?}: {} bytes and its parts: {en}", t.len());
            }
        }
    }
}

#[test]
fn english_is_as_it_was() {
    for l in OTHERS {
        for (_, en, _) in lines(l) {
            let en = unescaped(en);
            for w in WAYS {
                assert!(matches!(text(w, &en), Cow::Borrowed(t) if t == en));
            }
            assert!(matches!(phone(&en), Cow::Borrowed(t) if t == en));
            assert_eq!(menu("intimacy.enabled", Text::Label, &en), None);
        }
    }
    let c = c"Hell yes. Come pick me up ;)";
    assert_eq!(phone_c(c).as_ptr(), c.as_ptr());
}

/// The ads of Fappages and the names of packs and positions stay in English, on purpose.
#[test]
fn what_stays_in_english_stays() {
    let list = english_only();
    assert!(list.len() > 400);
    for l in OTHERS {
        sim::with(l, || {
            for en in &list {
                for w in WAYS {
                    assert_eq!(text(w, en), en.as_str(), "{l:?}");
                }
                assert_eq!(phone(en), en.as_str(), "{l:?}");
            }
        });
    }
}

/// What the code really says, with its names and prices in it.
#[test]
fn everything_said_is_translated() {
    let mut said: Vec<(&str, Way, String)> = Vec::new();
    let mut add = |what, way, t: &str| said.push((what, way, t.to_owned()));
    for t in crate::bootycall::sim_lines().iter().chain(&crate::strip_club::sim_lines()) {
        add("a line", Way::Painted, t);
    }
    let of_c = |c: &'static CStr| c.to_str().unwrap();
    for p in crate::pester::PESTER_PROFILES.iter().chain(&crate::pester::PESTER_MALE_PROFILES) {
        for c in [p.occupation_cstr, p.bio_cstr, p.matched_cstr, p.chat_opening_cstr, p.chat_resp_cstr, p.chat_reply_crib_cstr, p.chat_reply_spot_cstr] {
            add("Pester", Way::Phone, of_c(c));
        }
    }
    for t in crate::bootycall::sim_phone_lines() {
        add("a message", Way::Phone, &t);
    }
    for t in [
        "3 followers dismissed",
        "Maya added to your contacts",
        "Maya removed",
        "All contacts deleted",
        "1 contact was removed. 2 contacts kept: the photo could not be deleted.",
        "4 contacts were removed. The list could not be saved.",
        "Deal: $200, outfit on. Follow him to his car",
        "Deal: $200, naked. Follow him to his car",
        "Listing online, VIP: $400-$750",
        "Client paid you $350 (cash $99999999)",
        "Hold RB + sticks to move",
        "Speed: 1.5x",
        "Camera: Mandy POV",
        "Moving: Whole Scene (Both)",
        "Show options",
        "Car options hidden. Num . shows them again.",
        "Car options hidden. L1/LB+DpadDown shows them again.",
        "Car options shown. Num . hides them.",
        "Car options shown. L1/LB+DpadDown hides them.",
    ] {
        add("composed", Way::Painted, t);
    }
    for t in ["Page Down: Next Animation  |  U: Fluid", "Met near South Beach on 14 Feb 2027"] {
        add("composed", Way::Phone, t);
    }
    for t in ["Position saved", "Heading home. Another time.", "Have Sex (Nude) - Couch", "Have Sex (Nude) - Front Seat", "Have Sex (Keep Outfits) - Bed", "Use Backseat (hold)", "Back", "Send", "Hide", crate::pole_row::TEXT, "Dance on Pole for Client"] {
        add("some", Way::Prompt, t);
    }
    let mut bad = Vec::new();
    for l in OTHERS {
        sim::with(l, || {
            for (what, way, t) in &said {
                if text(*way, t) == t.as_str() && !same(l, t) {
                    bad.push(format!("{l:?} {what}: {t}"));
                }
            }
        });
    }
    bad.dedup();
    assert!(bad.is_empty(), "{}:\n{}", bad.len(), bad.join("\n"));
}

/// Every row of the menu, its help and its values, and every tab and section. A new one without its texts fails here.
#[test]
fn every_row_of_the_menu_is_translated() {
    const NAME: &str = "lang::tests::every_row_of_the_menu_is_translated";
    if std::env::var("VISF_INI_CASE").as_deref() != Ok(NAME) {
        return with_files(NAME, "", "");
    }
    crate::keybinds::init();
    start();
    crate::register_switches();
    let tabs = bbc_mods::switches::tabs();
    let (group, list, choices) = &tabs[0];
    let mut texts: Vec<(&str, Text, String)> = Vec::new();
    for s in list {
        texts.push((s.key, Text::Label, s.label.into()));
        texts.push((s.key, Text::Help, s.help.into()));
    }
    for c in choices {
        texts.push((c.key, Text::Label, c.label.into()));
        texts.push((c.key, Text::Help, c.help.into()));
        texts.extend(c.values().into_iter().map(|v| (c.key, Text::Value, v)));
    }
    for (tab, sections) in crate::menu_layout::LAYOUT.tabs {
        texts.push(("", Text::Title, (*tab).into()));
        texts.extend(sections.iter().map(|s| ("", Text::Title, s.0.into())));
    }
    for kbm in [true, false] {
        crate::ACTIVE_INPUT_KBM.store(kbm, Ordering::Relaxed);
        for (key, _, _) in &texts {
            if let Some(h) = (crate::menu_layout::LAYOUT.help)(key) {
                assert!(menu(key, Text::Help, &h).is_none());
                sim::with(Lang::Ru, || assert!(menu(key, Text::Help, &h).is_some_and(|t| t.len() < 512), "{h}"));
            }
        }
    }
    let ids = |t: &[(&str, Text, String)]| t.iter().map(|t| t.0.to_owned()).collect::<Vec<_>>();
    let before = ids(&texts);
    let mut bad = Vec::new();
    for l in OTHERS {
        sim::with(l, || {
            for (key, what, en) in &texts {
                let key_name = *what == Text::Value && (key.starts_with("intimacy.key_") || key.starts_with("intimacy.pad_") || *key == KEY || *key == "intimacy.pack");
                let own = bbc_mods::switches::shown(group, key, *what, en);
                assert!(own.len() < 512, "{l:?} {key}: {} bytes", own.len());
                if own == en.as_str() && !key_name && !same(l, en) {
                    bad.push(format!("{l:?} {key}: {en}"));
                }
            }
            assert_eq!(bbc_mods::switches::shown("Another mod", "x.enabled", Text::Label, "Back"), "Back");
        });
    }
    // Neither the keys of the rows nor what is in the files change with the language.
    assert_eq!(ids(&texts), before);
    assert!(bad.is_empty(), "{}:\n{}", bad.len(), bad.join("\n"));
}

/// The parts of a line go where each language has them.
#[test]
fn parts_are_put_in_place() {
    let own = |l, en: &str| sim::with(l, || text(Way::Painted, en).into_owned());
    assert_eq!(own(Lang::Es, "Camera: Mandy POV"), "Cámara: POV de Mandy");
    assert_eq!(own(Lang::Es, "Have Sex (Nude) - Couch"), "Sexo (desnudos) - Sofá");
    let met = "Met near South Beach on 14 Feb 2027";
    for l in OTHERS {
        let t = own(l, met);
        assert!(["South Beach", "14", "2027"].iter().all(|p| t.contains(p)) && !t.contains("Feb") && !t.contains("near"), "{t}");
    }
    // A name can be a word that has a translation: only somebody without a name is translated.
    let t = own(Lang::Es, "You paid Bed $50. She's heading home");
    assert!(t.contains("Bed") && t.contains("$50"), "{t}");
    // Nothing is taken for a line that it is not.
    for odd in ["", " ", "Something else: 5", "Moving", "$", "{name}"] {
        assert_eq!(own(Lang::Ru, odd), odd);
    }
}

#[test]
fn windows_says_which_one_first() {
    // Any Portuguese and any Chinese, and English for the rest.
    let of = [
        (0x0409, Lang::En), (0x0809, Lang::En), (0x040A, Lang::Es), (0x0C0A, Lang::Es), (0x080A, Lang::Es), (0x2C0A, Lang::Es), (0x0410, Lang::It),
        (0x0810, Lang::It), (0x0416, Lang::PtBr), (0x0816, Lang::PtBr), (0x0419, Lang::Ru), (0x0819, Lang::Ru), (0x0804, Lang::ZhHans),
        (0x0404, Lang::ZhHans), (0x0C04, Lang::ZhHans), (0x1004, Lang::ZhHans), (0x1404, Lang::ZhHans), (0x0407, Lang::En), (0x040C, Lang::En),
        (0x0411, Lang::En), (0x0422, Lang::En), (0x0403, Lang::En), (0x0456, Lang::En), (0, Lang::En),
    ];
    for (id, l) in of {
        sim::set_system(id);
        assert_eq!(system(), l, "{id:#x}");
    }
    sim::set_system(0x0409);
}

/// As the player does it: from the row to the file, at once, and read again at the next start.
#[test]
fn the_choice_is_kept_and_counts_at_once() {
    const NAME: &str = "lang::tests::the_choice_is_kept_and_counts_at_once";
    const LINE: &str = "; notes\r\nof.another = x\r\n";
    if std::env::var("VISF_INI_CASE").as_deref() != Ok(NAME) {
        with_files(NAME, "preset = default\r\n", LINE);
        for id in IDS.iter().chain(&["PT-br", "klingon", "", "7", "-1"]) {
            with_files(NAME, "preset = default\r\n", &format!("{LINE}{KEY} = {id}\r\n"));
        }
        return;
    }
    let first = file("BBC_MODS_INI");
    sim::set_system(0x080A);
    start();
    crate::register_switches();
    started();
    let saved = first.lines().find_map(|l| l.strip_prefix(KEY)?.strip_prefix(" = ")).unwrap_or("");
    let at = IDS.iter().position(|id| id.eq_ignore_ascii_case(saved)).unwrap_or(0);
    assert_eq!((choice(), row(KEY).get()), (at, at), "{saved}");
    assert_eq!(current(), if at == 0 { Lang::Es } else { Lang::from_u8(at as u8 - 1) });
    std::thread::sleep(std::time::Duration::from_millis(900));
    assert_eq!(file("BBC_MODS_INI"), first, "nothing is written until something is changed");
    if at != 0 {
        return;
    }
    let mut before = Vec::new();
    for (i, name) in names().iter().enumerate().skip(1).chain([(0, &"System".to_owned())]) {
        pick(KEY, name);
        assert_eq!((shown(KEY), choice()), (name.clone(), i));
        // The name of the row has the English one for whoever cannot read the rest, and so have the values.
        let label = bbc_mods::switches::shown("Intimacy", KEY, Text::Label, "Language").into_owned();
        assert!(label.contains("Language"), "{label}");
        assert!(bbc_mods::switches::shown("Intimacy", KEY, Text::Value, "System").contains("System"));
        assert_eq!(bbc_mods::switches::shown("Intimacy", KEY, Text::Value, name).contains(name.as_str()), true);
        let help = bbc_mods::switches::shown("Intimacy", KEY, Text::Help, row(KEY).help).into_owned();
        if i != 0 {
            assert!(!before.contains(&help), "{help}");
            before.push(help);
        }
        follow();
        std::thread::sleep(std::time::Duration::from_millis(900));
        let now = file("BBC_MODS_INI");
        assert!(now.starts_with(LINE) && now.lines().filter(|l| l.starts_with(KEY)).map(str::trim_end).eq([format!("{KEY} = {}", IDS[i])]), "{now}");
    }
}

/// The options and the objective already on the screen change without being asked for again, and what is taken away is
/// known in any language.
#[test]
fn the_objective_follows_the_language() {
    crate::sim::isolated("lang::tests::the_objective_follows_the_language", || {
        use crate::rva::{drop_objective_text, objective_is_old, set_native_objective_text};
        crate::sim::bar::plant();
        let en = "Start in the car, or step out with him";
        let set = |t: &str| {
            assert!(set_native_objective_text(t, 90_000));
            crate::sim::bar::now().unwrap()
        };
        assert_eq!(set(en), en);
        assert!(!objective_is_old(en));
        let mut seen = vec![en.to_owned()];
        for l in OTHERS {
            sim::set(Some(l));
            assert!(objective_is_old(en), "{l:?}");
            let own = set(en);
            assert!(!seen.contains(&own) && !objective_is_old(en), "{own}");
            seen.push(own);
        }
        // Taken away after another change, before it was given again.
        sim::set(Some(Lang::En));
        assert!(objective_is_old(en) && drop_objective_text(en));
        assert_eq!(crate::sim::bar::now(), None);
        assert_eq!(set("~y~A line of another mod~s~"), "~y~A line of another mod~s~");
    });
}

/// A question gives the bar back what was there, and the language may be another by then: it is still ours. What is of the
/// game or of another mod stays, also when it is nearly the same.
#[test]
fn an_objective_in_any_language_is_taken_away() {
    crate::sim::isolated("lang::tests::an_objective_in_any_language_is_taken_away", || {
        use crate::rva::{drop_objective_text, objective_now, put_back_objective, set_native_objective_text};
        use crate::sim::bar;
        bar::plant();
        let en = "Start in the car, or step out with him";
        for first in Lang::ALL {
            for later in Lang::ALL {
                sim::set(Some(first));
                assert!(set_native_objective_text(en, 90_000));
                let before = objective_now().unwrap();
                assert!(set_native_objective_text("Somebody asks something", 90_000));
                sim::set(Some(later));
                // The job asks for its line in the new language, and then the question ends.
                assert!(set_native_objective_text(en, 90_000));
                put_back_objective(&before);
                assert_eq!(bar::now().as_ref(), Some(&before.shown));
                assert!(drop_objective_text(en), "{first:?} {later:?}");
                assert_eq!((bar::now(), bar::saved().as_str()), (None, ""), "{first:?} {later:?}");
            }
        }
        for l in Lang::ALL {
            sim::set(Some(l));
            let own = text(Way::Bar, en).into_owned();
            let back = text(Way::Bar, "Back").into_owned();
            for other in ["Go to the ~y~docks~s~.", &format!("{own} "), &format!("~y~{own}~s~"), &own[..own.len() - own.chars().last().unwrap().len_utf8()], &back] {
                bar::game_sets(other);
                assert!(drop_objective_text(en));
                assert_eq!((bar::now().as_deref(), bar::saved().as_str()), (Some(other), other), "{l:?}");
            }
        }
    });
}

/// `intimacy.language_game_font = 0`: Russian and Chinese only where the mod paints.
#[test]
fn without_the_letters_of_the_game() {
    const NAME: &str = "lang::tests::without_the_letters_of_the_game";
    if std::env::var("VISF_INI_CASE").as_deref() != Ok(NAME) {
        for v in ["0", "1"] {
            with_files(NAME, "", &format!("{FONT_KEY} = {v}\r\n"));
        }
        return with_files(NAME, "", "");
    }
    let on = !file("BBC_MODS_INI").contains("= 0");
    start();
    for l in OTHERS {
        sim::with(l, || {
            for w in WAYS {
                let own = on || w == Way::Painted || !l.other_letters();
                assert_eq!(text(w, "Back") != "Back", own, "{l:?} {w:?}");
            }
            assert_eq!(phone_c(c"Send") != c"Send", on || !l.other_letters());
            assert_eq!(menu("", Text::Label, "Back").is_some(), on || !l.other_letters());
        });
    }
}

#[test]
fn chinese_is_cut_between_signs() {
    let cut = |t: &'static str| words(t).into_iter().map(|w| w.1).collect::<Vec<_>>();
    assert_eq!(words("She smiles.  Twice."), [(false, "She"), (true, "smiles."), (true, "Twice.")]);
    assert_eq!(words("Она улыбается."), [(false, "Она"), (true, "улыбается.")]);
    assert_eq!(cut("她笑了，真的。"), ["她", "笑", "了，", "真", "的。"]);
    assert_eq!(cut("支付 $200（现金）"), ["支", "付", "$200", "（现", "金）"]);
    assert!(words("").is_empty());
    // Every text comes back whole, and no line can begin with a mark that closes.
    for (_, _, t) in lines(Lang::ZhHans) {
        let t = unescaped(t);
        let w = words(&t);
        assert_eq!(w.iter().map(|w| w.1).collect::<String>(), t.split_whitespace().collect::<String>());
        for (space, w) in w {
            assert!(space || !w.starts_with(not_first), "{t}: {w}");
        }
    }
}
