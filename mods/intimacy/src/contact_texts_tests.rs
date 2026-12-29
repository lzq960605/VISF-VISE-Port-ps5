use super::*;

const DAY: u64 = 24 * HOUR;

fn someone(kind: Kind, name: &'static str) -> Person {
    Person { kind, name, portrait: 1 }
}
fn everybody() -> Vec<Person> {
    let mut v = vec![someone(Kind::Mandy, "Mandy")];
    v.extend(["Molly", "Rosie"].map(|n| someone(Kind::Stranger, n)));
    v.extend(["Ana", "Bea", "Cleo"].map(|n| someone(Kind::Pester, n)));
    v
}

#[test]
fn one_each_one_or_two_days_and_nobody_waits_longer_than_half_a_day() {
    let mut b = Book::default();
    let (mut asked_at, mut times) = (None, Vec::new());
    for t in (1_000_000..1_000_000 + 200 * DAY).step_by(10) {
        match b.step(t, false, true, t, everybody) {
            News::Writes(p, a) => {
                assert_eq!(asked_at, None, "one at a time");
                assert_eq!((p.name, a.at), (a.name.as_str(), t));
                asked_at = Some(t);
                times.push(t);
            }
            News::Over(_) => assert_eq!(t - asked_at.take().unwrap(), WAITS),
            News::Nothing => {}
        }
    }
    assert!(times[0] >= 1_000_000 + DAY, "not as soon as it is installed");
    for w in times.windows(2) {
        assert!((DAY..=2 * DAY + 10).contains(&(w[1] - w[0])), "{w:?}");
    }
    assert!((100..=200).contains(&times.len()));
}

#[test]
fn who_writes_changes() {
    let mut b = Book::default();
    let mut said: Vec<Person> = Vec::new();
    for seed in 0..400u64 {
        said.push(b.choose(false, everybody(), &mut mix(seed)).unwrap());
        let p = said.last().unwrap();
        let k = key(p.kind, false, p.name);
        if p.kind == Kind::Pester {
            b.pester.push(k.clone());
        }
        b.last.push(k);
        let old = b.last.len().saturating_sub(2);
        b.last.drain(..old);
    }
    for w in said.windows(3) {
        assert!(w[2] != w[0] && w[2] != w[1], "{w:?}");
    }
    for p in everybody() {
        assert!(said.contains(&p), "{p:?}");
    }
    let pester: Vec<_> = said.iter().filter(|p| p.kind == Kind::Pester).map(|p| p.name).collect();
    for round in pester.chunks_exact(3) {
        let mut r = round.to_vec();
        r.sort_unstable();
        assert_eq!(r, ["Ana", "Bea", "Cleo"], "each one before anybody twice");
    }
    // One alone writes again, and nobody is nobody.
    let one = || vec![someone(Kind::Mandy, "Mandy")];
    b.last = vec![key(Kind::Mandy, false, "Mandy")];
    assert_eq!(b.choose(false, one(), &mut 1), Some(one()[0]));
    assert_eq!(b.choose(false, Vec::new(), &mut 1), None);
}

#[test]
fn waits_for_a_quiet_moment() {
    let mut b = Book::default();
    b.step(0, false, true, 1, everybody);
    let due = b.next.unwrap();
    for t in [due, due + DAY] {
        assert_eq!(b.step(t, false, false, 1, || panic!("nobody is looked for")), News::Nothing);
    }
    assert_eq!(b.step(due + DAY, false, true, 1, Vec::new), News::Nothing);
    assert!(matches!(b.step(due + DAY + 1, false, true, 1, everybody), News::Writes(..)));
}

#[test]
fn an_earlier_save() {
    let mut b = Book::default();
    b.step(100 * DAY, false, true, 1, everybody);
    let t = b.next.unwrap();
    assert!(matches!(b.step(t, false, true, 1, everybody), News::Writes(..)));
    // Before it was written.
    assert!(matches!(b.step(t - 1, false, true, 1, everybody), News::Over(_)));
    assert_eq!(b.asked, None);
    // Of long before: not weeks without anybody.
    b.step(10 * DAY, false, true, 1, everybody);
    assert!((11 * DAY..=12 * DAY).contains(&b.next.unwrap()));
}

#[test]
fn the_file() {
    let mut b = Book::default();
    assert_eq!(Book::from_text(&b.to_text()), Some(b.clone()));
    for t in (0..40 * DAY).step_by(60) {
        b.step(t, t % (2 * DAY) < DAY, true, t, everybody);
        assert_eq!(Book::from_text(&b.to_text()), Some(b.clone()));
    }
    assert!(!b.pester.is_empty() && b.last.len() == 2);
    for bad in ["", "visf texts 2\n", "visf texts 1\nnext|x\n", "visf texts 1\nnext|99999999999999\n", "visf texts 1\nasked|s0Molly|9|5\n", "visf texts 1\nasked|z0Molly|0|5\n", "visf texts 1\nlast|s0\n", "visf texts 1\nwhat\n"] {
        assert_eq!(Book::from_text(bad), None, "{bad:?}");
    }
    // Lucia wrote to Jason once. The rest is as it was.
    let old = "visf texts 1\nnext|77\nasked|l0Lucia|2|50\nlast|s0Molly\nlast|l0Lucia\npester|p0Ana\npester|p1Leo\n";
    let kept = Book { next: Some(77), asked: None, last: vec!["s0Molly".into()], pester: vec!["p0Ana".into(), "p1Leo".into()] };
    assert_eq!(Book::from_text(old), Some(kept.clone()));
    assert_eq!(kept.to_text(), "visf texts 1\nnext|77\nlast|s0Molly\npester|p0Ana\npester|p1Leo\n");
    // And Jason to Lucia. Her other contacts go on.
    let old = "visf texts 1\nnext|77\nasked|c1Jason|0|50\nlast|c1Jason\nlast|s0Molly\npester|p1Leo\n";
    let kept = Book { next: Some(77), asked: None, last: vec!["s0Molly".into()], pester: vec!["p1Leo".into()] };
    assert_eq!(Book::from_text(old), Some(kept));
    let dir = std::env::temp_dir().join(format!("visf-texts-{}", std::process::id()));
    let f = dir.join("strangers").join("texts.txt");
    assert_eq!(load(&f).unwrap(), Book::default());
    save(&f, &b).unwrap();
    save(&f, &b).unwrap();
    assert_eq!(load(&f).unwrap(), b);
    // Another program has it.
    let held = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 0).open(&f).unwrap();
    assert!(load(&f).is_err());
    drop(held);
    assert_eq!(load(&f).unwrap(), b);
    std::fs::write(&f, [0xFF, 0xFE, 0]).unwrap();
    assert_eq!(load(&f).unwrap(), Book::default());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_words_fit_in_a_notice() {
    for (kind, _) in LETTERS {
        assert!(words(kind).len() >= 3);
        assert!(words(kind).iter().all(|w| w.is_ascii() && w.len() <= 60));
    }
}

/// The function that was asked for, and what it was given.
static ASKED: Mutex<(u64, Vec<u64>)> = Mutex::new((0, Vec::new()));
static STARS: AtomicU64 = AtomicU64::new(0);
static KNOWN: AtomicBool = AtomicBool::new(true);
/// The stars in the game's memory, or something else that is there.
static KEPT: AtomicU64 = AtomicU64::new(0);
extern "win64" fn wanted_place(id: u32) -> usize {
    static AT: AtomicU64 = AtomicU64::new(0);
    assert_ne!(id, 0);
    if AT.load(Ordering::Relaxed) == 0 {
        AT.store(crate::sim::mem(0x7000) as u64, Ordering::Relaxed);
    }
    let at = AT.load(Ordering::Relaxed) as usize;
    unsafe { crate::sim::put(at + 0x5F2C, KEPT.load(Ordering::Relaxed) as u32) };
    at
}
/// The code of the game round the stars, as it is in the file.
fn plant_wanted() {
    let code = rva::base() + rva::RVA_GET_WANTED_COMP;
    unsafe {
        crate::sim::put(code, <[u8; 10]>::try_from(rva::ENTRY_GET_WANTED_COMP).unwrap());
        crate::sim::put(rva::base() + rva::RVA_WANTED_READ, rva::WANTED_READ);
        // `mov eax, ecx; and eax, ..; cmp eax, ..`, and to ours with `ecx` as it came.
        crate::sim::put(code + 10, [0u8, 0, 0x48, 0xB8]);
        crate::sim::put(code + 14, wanted_place as *const () as usize);
        crate::sim::put(code + 22, [0xFFu8, 0xE0]);
    }
}

unsafe extern "C" fn register(_: *mut std::ffi::c_void, _: unsafe extern "C" fn()) {}
unsafe extern "C" fn wait(_: u32) {}
unsafe extern "C" fn init(hash: u64) {
    *ASKED.lock().unwrap() = (hash, Vec::new());
}
unsafe extern "C" fn push(v: u64) {
    ASKED.lock().unwrap().1.push(v);
}
unsafe extern "C" fn exists(_: u64) -> u8 {
    u8::from(KNOWN.load(Ordering::Relaxed))
}
unsafe extern "C" fn call() -> *mut u64 {
    static ANSWER: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
    let asked = ASKED.lock().unwrap();
    // A person is two words, and not the number of a player.
    let v = match (asked.0, &asked.1[..]) {
        (N_PLAYER_PED, []) => [0x1234_5678_9ABC, 0x77],
        (N_WANTED, [0x1234_5678_9ABC, 0x77]) => [STARS.load(Ordering::Relaxed), 0],
        other => panic!("{other:x?}"),
    };
    ANSWER.iter().zip(v).for_each(|(a, v)| a.store(v, Ordering::Relaxed));
    ANSWER[0].as_ptr()
}

#[test]
fn the_stars_are_read_by_our_script() {
    crate::sim::isolated("contact_texts::tests::the_stars_are_read_by_our_script", || {
        let hook = Hook { register, wait, init, push, call, exists };
        crate::sim::set_mission(Some(false));
        let chase = |now| busy(now).filter(|w| w.contains("chase") || w.contains("stars"));
        let t = 1_000_000;
        assert_eq!(chase(t), Some("the stars are not known"));
        script_step(&hook, t);
        assert_eq!(busy(t), None);
        STARS.store(2, Ordering::Relaxed);
        script_step(&hook, t + 500);
        assert_eq!(busy(t + 500), None, "once a second");
        script_step(&hook, t + 1_000);
        assert_eq!(chase(t + 1_000), Some("a chase"));
        STARS.store(0, Ordering::Relaxed);
        script_step(&hook, t + 2_000);
        assert_eq!(busy(t + 2_000), None);
        // The script stands still.
        assert_eq!(chase(t + 13_000), Some("the stars are not known"));
        // Nonsense, and a game without that function.
        STARS.store(77, Ordering::Relaxed);
        script_step(&hook, t + 14_000);
        assert_eq!(chase(t + 14_000), Some("the stars are not known"));
        STARS.store(0, Ordering::Relaxed);
        KNOWN.store(false, Ordering::Relaxed);
        script_step(&hook, t + 15_000);
        assert_eq!(chase(t + 15_000), Some("the stars are not known"));

        // From the game's memory, with that function or without it.
        plant_wanted();
        let mut t = t + 20_000;
        for (known, says, kept, is) in [
            (false, 0, 0, None),
            (false, 0, 3, Some("a chase")),
            (false, 0, 0xFFFF_FFFF, Some("the stars are not known")),
            (true, 0, 0xFFFF_FFFF, None),
            (true, 0, 0, None),
            (true, 0, 1, Some("a chase")),
            (true, 2, 0, Some("a chase")),
            (true, 77, 0, None),
            (true, 77, 5, Some("a chase")),
        ] {
            KNOWN.store(known, Ordering::Relaxed);
            STARS.store(says, Ordering::Relaxed);
            KEPT.store(kept, Ordering::Relaxed);
            script_step(&hook, t);
            assert_eq!(busy(t), is, "{known} {says} {kept}");
            t += 1_000;
        }
        // Gone, as while a game loads: nothing of his is read.
        KEPT.store(4, Ordering::Relaxed);
        assert_eq!(rva::wanted_level(crate::sim::ped(0)), Ok(4));
        crate::sim::set_present(0, false);
        assert_eq!(rva::wanted_level(crate::sim::ped(0)), Err("the player is not there".into()));
        crate::sim::set_present(0, true);
        // Another version of the game: only its function.
        unsafe { crate::sim::put(rva::base() + rva::RVA_WANTED_READ, 0x90u8) };
        KEPT.store(4, Ordering::Relaxed);
        STARS.store(0, Ordering::Relaxed);
        script_step(&hook, t);
        assert_eq!(busy(t), None);
        assert_eq!(rva::wanted_level(crate::sim::ped(0)), Err("the game's code is not the known one".into()));
    });
}
