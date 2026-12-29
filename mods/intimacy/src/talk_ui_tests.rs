//! `talk_ui.rs` against a pretended game, VISE and ViceHook.

use super::*;
use crate::native_ui::{self, FlirtApproach, KitchenChoice};
use crate::prompt::sim_prompts;
use crate::sim::{self, isolated};
use std::sync::atomic::AtomicI32;

// Where things go ---------------------------------------------------------------------------------

fn view(w: f32, x: f32, metre: f32) -> View {
    View { w, head: (x, 420.0), metre, him: None, hearts: true, line_top: 960.0 }
}
const WIDE: [f32; 3] = [1_920.0, 2_520.0, 3_840.0];

fn block(rows: [usize; 3], width: f32) -> (f32, f32) {
    let mut at = Layout::default();
    for (p, lines) in at.rows.iter_mut().zip(rows) {
        *p = Part { x: 0.0, y: 0.0, w: (width + EDGE * 2.0) * SCALE, h: (lines as f32 * TEXT_H + EDGE * 2.0) * SCALE };
    }
    block_size(&at)
}

#[test]
fn goes_to_the_side_with_more_room() {
    let size = block([1, 1, 1], 300.0);
    for w in WIDE {
        assert_eq!(place(&view(w, w * 0.3, 260.0), size, None, false).unwrap().2, Side::Right, "{w}");
        assert_eq!(place(&view(w, w * 0.7, 260.0), size, None, false).unwrap().2, Side::Left, "{w}");
        // His back is on the right: over there she would be behind him.
        let mut v = view(w, w * 0.5, 260.0);
        v.him = Some(w * 0.6);
        assert_eq!(place(&v, size, None, false).unwrap().2, Side::Left, "{w}");
        v.him = Some(w * 0.4);
        assert_eq!(place(&v, size, None, false).unwrap().2, Side::Right, "{w}");
    }
}

#[test]
fn never_off_the_screen_nor_over_her_face_hearts_or_sentence() {
    let mut placed = 0;
    for w in WIDE {
        for size in [block([1, 1, 1], 200.0), block([2, 2, 1], TEXT_W), block([2, 2, 2], TEXT_W)] {
            for xi in 0..=60 {
                for y in [40.0, 200.0, 420.0, 640.0, 900.0] {
                    for metre in [60.0, 150.0, 300.0, 500.0, 690.0] {
                        for him in [None, Some(w * 0.35), Some(w * 0.65)] {
                            let v = View { w, head: (w * xi as f32 / 60.0, y), metre, him, hearts: true, line_top: 960.0 };
                            let Ok((x, top, side)) = place(&v, size, None, false) else { continue };
                            placed += 1;
                            assert!(x >= BORDER - 0.01 && x + size.0 <= w - BORDER + 0.01, "{v:?} {x}");
                            assert!(top >= BORDER && top + size.1 <= v.line_top - 15.9, "{v:?} {top}");
                            assert!(top >= hearts_bottom(&v), "over the hearts: {v:?}");
                            // Her face is some 12 cm to each side of the middle.
                            let face = 0.12 * metre;
                            assert!(if side == Side::Right { x >= v.head.0 + face } else { x + size.0 <= v.head.0 - face }, "{v:?}");
                        }
                    }
                }
            }
        }
    }
    assert!(placed > 5_000, "{placed}");
}

#[test]
fn says_why_there_is_no_place() {
    let size = block([1, 1, 1], 300.0);
    let w = 1_920.0;
    assert_eq!(place(&view(w, 960.0, 760.0), size, None, false), Err("she is too close"));
    assert_eq!(place(&view(w, 20.0, 200.0), size, None, false), Err("she is off the screen"));
    assert_eq!(place(&view(w, 1_900.0, 200.0), size, None, false), Err("she is off the screen"));
    // Coming back asks for more than staying.
    assert!(place(&view(w, 960.0, 650.0), size, None, false).is_ok());
    assert!(place(&view(w, 960.0, 650.0), size, None, true).is_err());
}

#[test]
fn stays_on_its_side_and_moves_softly() {
    let size = block([1, 1, 1], 300.0);
    let mut f = Follow::NEW;
    let mut sides = Vec::new();
    // She sways round the middle: it would go over and back every time.
    for i in 0..400u64 {
        let x = 960.0 + 60.0 * (i as f32 / 20.0).sin();
        let (_, _, want) = place(&view(1_920.0, x, 260.0), size, f.side, false).unwrap();
        sides.push(f.turn(want, 1_000 + i * 16).0);
    }
    assert!(sides.windows(2).all(|w| w[0] == w[1]));
    // A real change goes out on one side before it comes up on the other.
    let mut f = Follow { side: Some(Side::Left), ..Follow::NEW };
    let mut last = 1.0;
    let mut went = false;
    for i in 0..60 {
        let (side, a) = f.turn(Side::Right, 5_000 + i * 16);
        if side == Side::Right && !went {
            assert!(last < 0.2, "{last}");
            went = true;
        }
        assert!((a - last).abs() < 0.2, "{last} -> {a}");
        last = a;
    }
    assert!(went && last == 1.0);
    // Her small movements are followed, not copied.
    let mut f = Follow::NEW;
    f.smooth(Vec3::new(0.0, 0.0, 1.0), 1_000);
    let p = f.smooth(Vec3::new(0.1, 0.0, 1.0), 1_016);
    assert!(p.x > 0.005 && p.x < 0.03, "{}", p.x);
    // Taken somewhere else at once, it goes with her.
    assert_eq!(f.smooth(Vec3::new(5.0, 0.0, 1.0), 1_032).x, 5.0);
}

#[test]
fn nothing_is_stretched_on_any_screen() {
    let p = Part { x: 0.0, y: 0.0, w: 200.0, h: 100.0 };
    for w in WIDE {
        let s = sprite_at(w, p, (400, 400), 100.0, 50.0);
        // 1080 high and `w` wide: twice as wide as high there too.
        assert!((s.at[2] * w / (s.at[3] * 1_080.0) - 2.0).abs() < 1e-4);
        assert!((s.at[0] * w - 150.0).abs() < 1e-2);
    }
}

// The words ---------------------------------------------------------------------------------------

/// As long as a sentence gets.
const CIGARS: &str = "Mandy opens the cigar box in the kitchen and leans in close. How do you want to spend time with her?";

/// Every line and reply of the chat, and every other question, is measured with the real letters.
#[test]
fn the_long_sentences_fit() {
    let long = "\"I practiced this in the mirror. It went better there.\"";
    let mut texts = crate::flirt::sim_chat_words();
    assert!(texts.iter().any(|t| t.1.iter().any(|o| o == long)), "the longest reply is in the test");
    texts.push((CIGARS.into(), ["a".into(), "b".into(), "c".into()]));
    texts.push((
        "Somebody With A Long Name is ready for a private show at your place. Twerk & strip for cash tips, or start a full VIP session:".into(),
        ["Give Private Lap Dance (Bonus Show)".into(), "Full VIP Session \u{2014} VISF (+$12500 Upsell)".into(), "Not Now".into()],
    ));
    for f in [narrow(), plain_letters()] {
        println!("MEASURE font: {}", f.name());
        assert!(Pen::new(&[f]).unwrap().is(0, f.name()), "upright, and the one asked for");
    }
    let (mut two, mut longest) = (0, (0.0f32, String::new()));
    for (line, options) in &texts {
        let words = Words { line: line.clone(), accent: false, name: None, options: Some(options.clone().map(|o| plain(&o))), size: 2, side: None, lang: 0 };
        let p = paint(&words).unwrap();
        assert!(p.w <= 4_096 && p.h <= 4_096, "VISE takes no more: {}x{}", p.w, p.h);
        assert_eq!(p.rgba.len(), (p.w * p.h * 4) as usize);
        assert!(p.at.line.w / SCALE <= LINE_W + EDGE * 2.0 + 1.0);
        for (r, o) in p.at.rows.iter().zip(options) {
            let (w, h) = (r.w / SCALE - EDGE * 2.0, r.h / SCALE - EDGE * 2.0);
            assert!(w <= TEXT_W + 1.0, "{o}: {w}");
            let lines = (h / TEXT_H).round() as usize;
            assert!((1..=2).contains(&lines), "{o}: {lines} lines");
            two += usize::from(lines == 2);
            if o == long {
                println!("MEASURE the long reply: {lines} lines, {w:.0} wide, {h:.0} high");
                assert_eq!(lines, 2);
            }
            if w > longest.0 {
                longest = (w, o.clone());
            }
            assert!(r.y + r.h <= p.h as f32 + 1.0 && r.w <= p.w as f32 + 1.0);
        }
        // They fit beside her at the distance of a talk, on every screen.
        let size = block_size(&p.at);
        for w in WIDE {
            assert!(place(&view(w, w / 2.0, 260.0), size, None, true).is_ok(), "{line} on {w}: {size:?}");
        }
    }
    println!("MEASURE {two} answers take two lines; widest {:.0}: {}", longest.0, longest.1);
    assert!(two > 0);
    let m = paint_marks().unwrap();
    assert!(m.w <= 4_096 && m.h <= 4_096, "{}x{}", m.w, m.h);
}

/// Every sentence there is, in the four sizes of "Text Size" and on the three screens: one or two lines, never under
/// the answers, and the answers are the same in all of them.
#[test]
fn every_text_size_fits_on_every_screen() {
    assert_eq!((SIZES[1], text_size()), (0.8, 1), "a fifth smaller, as it comes");
    let mut texts = crate::flirt::sim_chat_words();
    texts.push((CIGARS.into(), ["a".into(), "b".into(), "c".into()]));
    texts.push((
        "Somebody With A Long Name is ready for a private show at your place. Twerk & strip for cash tips, or start a full VIP session:".into(),
        ["Give Private Lap Dance (Bonus Show)".into(), "Full VIP Session \u{2014} VISF (+$12500 Upsell)".into(), "Not Now".into()],
    ));
    let none = ["Yes".to_owned(), "No".to_owned(), "Not Now".to_owned()];
    texts.extend(crate::flirt::sim_said().into_iter().map(|t| (t.to_owned(), none.clone())));
    let mut heights = Vec::new();
    for size in 0..SIZES.len() {
        let (mut most, mut widest, mut tallest) = (0, 0.0f32, 0.0f32);
        for (line, options) in &texts {
            let words = |size| Words { line: line.clone(), accent: false, name: None, options: Some(options.clone().map(|o| plain(&o))), size, side: None, lang: 0 };
            let p = paint(&words(size as u8)).unwrap();
            let as_before = paint(&words(2)).unwrap();
            for (a, b) in p.at.rows.iter().zip(as_before.at.rows) {
                assert_eq!((a.w, a.h), (b.w, b.h), "the answers do not change");
            }
            assert!(p.w <= 4_096 && p.h <= 4_096);
            let (w, h) = (p.at.line.w / SCALE - EDGE * 2.0, p.at.line.h / SCALE - EDGE * 2.0);
            let lines = (h / (LINE_H * SIZES[size])).round() as usize;
            assert!((1..=2).contains(&lines) && w <= LINE_W + 1.0, "{size}: {lines} lines, {w} wide: {line}");
            (most, widest, tallest) = (most.max(lines), widest.max(w), tallest.max(h));
            // As `draw` has them.
            let top = 1_080.0 - LINE_BOTTOM - h.max(LINE_H);
            let block = block_size(&p.at);
            assert!(1_080.0 - 236.0 < top, "the list at the bottom right ends over the sentence: {line}");
            for screen in WIDE {
                for metre in [120.0, 260.0, 420.0] {
                    for x in [0.3, 0.5, 0.7] {
                        let v = View { line_top: top, ..view(screen, screen * x, metre) };
                        let (_, y, _) = place(&v, block, None, false).unwrap_or_else(|why| panic!("{size} on {screen}: {why}: {line}"));
                        assert!(y + block.1 <= top - 15.9);
                    }
                }
            }
        }
        println!("MEASURE size {size}: at most {most} lines, {widest:.0} wide, {tallest:.0} high");
        heights.push(tallest);
    }
    assert!(heights.windows(2).all(|w| w[0] < w[1]), "{heights:?}");
}

/// Changed with a question on the screen: the sentence changes at once and nothing else does.
#[test]
fn the_text_size_changes_at_once() {
    isolated("talk_ui::tests::the_text_size_changes_at_once", || {
        let mut w = World::new();
        let line_h = || {
            let mut t = talk();
            let now = t.shown().unwrap();
            let p = t.picture_of(now).unwrap();
            assert!(p.ready);
            (p.at.line.h, p.at.rows.map(|r| (r.w, r.h)))
        };
        native_ui::open_flirt_chat_modal(sim::ped(1), 2, "\"Well?\"", "Sure", "Never");
        assert_eq!(w.ready().icons.len(), 3);
        let first = line_h();
        for (size, k) in [(3, 1.2), (0, 0.6), (2, 1.0), (99, 0.8)] {
            set_text_size(size);
            // The old one stays until the new one is there: never a frame without.
            for _ in 0..200 {
                let s = w.frame();
                assert!(s.line && s.icons.len() == 3 && s.texts == 3 && s.hearts == 4, "{s:?}");
                if talk().ask.as_ref().unwrap().pic.next.is_none() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            let now = line_h();
            assert!((now.0 / SCALE - EDGE * 2.0 - LINE_H * k).abs() < 0.6, "{size}: {}", now.0);
            assert_eq!(now.1, first.1);
        }
        assert_eq!(text_size(), 1);
        // Twice before the first one is painted.
        set_text_size(3);
        w.frame();
        set_text_size(0);
        w.frame();
        w.painted();
        // The place it goes to was on the screen until a moment ago.
        w.run(400);
        assert!((line_h().0 / SCALE - EDGE * 2.0 - LINE_H * 0.6).abs() < 0.6);
        w.press(0);
        assert_eq!(flirt_answer(), Some(Answer::Accept));
        // And something said, changed before its first picture is there.
        say(Say { ped: 0, line: "She smiles.".into(), accent: false, ms: 2_500, hearts: None, must_tell: true });
        set_text_size(3);
        w.frame();
        w.painted();
        assert!(w.run(200).line);
        assert!((line_h().0 / SCALE - EDGE * 2.0 - LINE_H * 1.2).abs() < 0.6);
        assert!(!w.run(3_000).line && talk().say.is_none() && crate::notices::sim_take().is_empty());
    });
}

/// How many hearts are full, whether the words over them are there, and how strongly hearts and sentence are drawn.
fn hearts_now() -> (usize, bool, Vec<u64>, Option<u64>) {
    let marks = key_of(NAMES[MARKS].1);
    let marks_w = talk().marks.held.map_or(1, |h| h.1.0) as f32;
    let (mut full, mut tag, mut strong, mut line) = (0, false, Vec::new(), None);
    for d in DRAWN.lock().unwrap().iter() {
        if d[0] == marks {
            let tile = (f32::from_bits(d[11] as u32) * marks_w / (MARK * SCALE)).round() as usize;
            full += usize::from(tile == FULL_HEART || tile == BIG_HEART);
            tag |= tile >= TAG_AT;
            strong.push(d[10]);
        } else {
            line = Some(d[10]);
        }
    }
    (full, tag, strong, line)
}

/// A yes at the first try: the four hearts fill one by one, and hearts and sentence go away as one.
#[test]
fn hearts_fill_and_go_away_with_the_sentence() {
    isolated("talk_ui::tests::hearts_fill_and_go_away_with_the_sentence", || {
        let mut w = World::new();
        say(Say { ped: sim::ped(1), line: String::new(), accent: false, ms: 2_600, hearts: Some((4, Beat::Fill)), must_tell: false });
        w.painted();
        let mut at = Vec::new();
        let mut last = usize::MAX;
        for i in 0..100u64 {
            w.frame();
            let (full, tag, strong, _) = hearts_now();
            if strong.is_empty() {
                continue;
            }
            assert_eq!(tag, full == 4);
            if full != last {
                assert_eq!(full, last.wrapping_add(1), "one by one");
                at.push(i * 20);
                last = full;
            }
        }
        println!("MEASURE hearts at {at:?} ms");
        assert_eq!(at.len(), 5);
        assert!(at.windows(2).all(|w| (150..=200).contains(&(w[1] - w[0]))), "{at:?}");
        // The photo for Strangers: nothing of ours is there.
        crate::strangers_photo::sim_busy(true);
        w.run(400);
        assert_eq!(hearts_now(), (0, false, vec![], None));
        crate::strangers_photo::sim_busy(false);
        // What is said next takes its place, full already.
        say(Say { ped: sim::ped(1), line: "She's coming with you.".into(), accent: false, ms: 1_000, hearts: Some((4, Beat::Up)), must_tell: true });
        w.painted();
        w.run(200);
        let (full, tag, ..) = hearts_now();
        assert!(full == 4 && tag);
        let mut fading = 0;
        for _ in 0..100 {
            w.frame();
            let (_, _, strong, line) = hearts_now();
            assert_eq!(strong.is_empty(), line.is_none(), "both or neither");
            if let Some(a) = line {
                assert!(strong.iter().all(|s| *s == a), "{strong:?} {a}");
                fading += u32::from(a < 255);
            }
        }
        assert!((8..=16).contains(&fading), "{fading}");
        assert!(talk().say.is_none());
    });
}

/// The small lines of `notices.rs`, with a clock of their own.
struct Lines {
    t: u64,
}

impl Lines {
    /// The words on the screen in each frame of these, or nothing.
    fn run(&mut self, ms: u64) -> Vec<Option<String>> {
        use crate::notices as n;
        (0..ms / 20)
            .map(|_| {
                for _ in 0..2_000 {
                    if n::sim_painted() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                self.t += 20;
                FRAME.fetch_add(1, Ordering::Relaxed);
                DRAWN.lock().unwrap().clear();
                CLOCK.store(self.t, Ordering::Relaxed);
                n::script_step(self.t);
                let d = DRAWN.lock().unwrap();
                assert!(d.len() <= 1, "two at once");
                d.first().map(|d| {
                    let [x, y, w, h] = [2, 3, 4, 5].map(|i| f32::from_bits(d[i] as u32));
                    let px = 1_080.0 * getf(&ASPECT);
                    let side = if crate::rva::is_cellphone_active() { (40.0..=60.0).contains(&((x - w / 2.0) * px)) } else { (px - 60.0..=px - 40.0).contains(&((x + w / 2.0) * px)) };
                    assert!(side && (0.28..0.36).contains(&y) && h * 1_080.0 < 64.0, "{x} {y} {w} {h}");
                    n::sim_now().unwrap()
                })
            })
            .collect()
    }
    /// Each line with how long it was there, in order.
    fn told(&mut self, ms: u64) -> Vec<(String, u64)> {
        let mut out: Vec<(String, u64)> = Vec::new();
        let mut was = false;
        for l in self.run(ms) {
            match (&l, out.last_mut()) {
                (Some(l), Some(o)) if was && o.0 == *l => o.1 += 20,
                (Some(l), _) => out.push((l.clone(), 20)),
                _ => {}
            }
            was = l.is_some();
        }
        out
    }
}
fn names(v: &[(String, u64)]) -> Vec<&str> {
    v.iter().map(|l| l.0.as_str()).collect()
}

#[test]
fn small_lines_come_one_after_the_other() {
    isolated("talk_ui::tests::small_lines_come_one_after_the_other", || {
        use crate::notices as n;
        let _w = World::new();
        n::set_phone(false);
        let mut l = Lines { t: 50_000 };
        let near = |a: u64, b: u64| a.abs_diff(b) <= 80;
        for screen in [16.0 / 9.0, 21.0 / 9.0, 32.0 / 9.0] {
            setf(&ASPECT, screen);
            crate::client_notice::show(crate::client_notice::Client { name: "Devon", portrait: 7, kind: "Full VIP Incall" });
            let t = l.told(8_000);
            assert!(names(&t) == ["Fappages: Devon is interested"] && near(t[0].1, 4_500), "{t:?}");
        }
        setf(&ASPECT, 16.0 / 9.0);
        // Payments first, each on its own, though two are the same; of what goes on, only the last.
        n::message(n::Message { name: "Devon", portrait: 0, phone: "p".into(), small: "m".into(), tone: false });
        n::payment("Devon paid you $350 (cash $1200)".into());
        n::tip("Devon tipped $41 (cash $1241)".into());
        n::tip("Devon tipped $41 (cash $1241)".into());
        let t = l.told(20_000);
        assert_eq!(names(&t), ["Devon paid you $350 (cash $1200)", "Devon tipped $41 (cash $1241)", "Devon tipped $41 (cash $1241)", "m"]);
        for (l, ms) in t.iter().zip([4_000, 3_000, 3_000, 4_500]) {
            assert!(near(l.1, ms), "{l:?}");
        }
        n::status("a");
        n::change("Top off");
        let t = l.told(5_000);
        assert!(names(&t) == ["Top off"] && near(t[0].1, 2_000), "{t:?}");
        // Tips as they come from the stage: none is late or lost.
        for i in 0..12 {
            n::tip(format!("Tip +$1{i}"));
            assert_eq!(names(&l.told(5_500)), [format!("Tip +$1{i}")]);
        }
        // Many payments at once: all, in order.
        (0..20).for_each(|i| n::payment(format!("pay {i}")));
        assert_eq!(names(&l.told(100_000)), (0..20).map(|i| format!("pay {i}")).collect::<Vec<_>>());
        // Of the others three wait, and the oldest goes.
        for i in 0..5 {
            n::message(n::Message { name: "Devon", portrait: 0, phone: String::new(), small: format!("m{i}"), tone: false });
        }
        assert_eq!(names(&l.told(30_000)), ["m2", "m3", "m4"]);
        // What goes on is too old after ten seconds.
        (0..3).for_each(|i| n::payment(format!("p{i}")));
        n::status("old");
        assert_eq!(names(&l.told(30_000)), ["p0", "p1", "p2"]);
        assert!(!crate::undress::has_work());
        assert_eq!(TAKEN.load(Ordering::Relaxed), GIVEN_BACK.load(Ordering::Relaxed));
    });
}

#[test]
fn small_lines_wait_for_the_screen() {
    isolated("talk_ui::tests::small_lines_wait_for_the_screen", || {
        use crate::notices as n;
        let _w = World::new();
        n::set_phone(false);
        let mut l = Lines { t: 50_000 };
        let blocks: [fn(bool); 5] = [
            |on| crate::SCENE_ACTIVE.store(on, Ordering::Release),
            sim::set_phone,
            sim::set_paused,
            |on| sim::set_mission(Some(on)),
            crate::strangers_photo::sim_busy,
        ];
        for (i, block) in blocks.into_iter().enumerate() {
            block(true);
            n::payment("Client paid you $350 (cash $900)".into());
            n::message(n::Message { name: "Devon", portrait: 0, phone: String::new(), small: "m".into(), tone: false });
            n::status("s");
            // Longer than any of them would wait.
            assert!(l.told(120_000).is_empty(), "{i}");
            block(false);
            // What was going on before a scene is over.
            let want: &[&str] = if i == 0 { &["Client paid you $350 (cash $900)", "m"] } else { &["Client paid you $350 (cash $900)", "m", "s"] };
            assert_eq!(names(&l.told(16_000)), want, "{i}");
            // One that is on the screen is there for the rest of its time.
            n::payment("again".into());
            let a = l.told(2_000);
            block(true);
            assert!(l.told(9_000).is_empty());
            block(false);
            let b = l.told(8_000);
            assert!(names(&a) == ["again"] && names(&b) == ["again"] && (3_800..=4_100).contains(&(a[0].1 + b[0].1)), "{a:?} {b:?}");
        }
        // It cannot be told whether a mission is on: they come as always.
        sim::set_mission(None);
        n::payment("unknown".into());
        assert_eq!(names(&l.told(6_000)), ["unknown"]);
        assert!(!crate::undress::has_work());
    });
}

#[test]
fn a_payment_is_tried_again_and_messages_go_to_the_phone() {
    isolated("talk_ui::tests::a_payment_is_tried_again_and_messages_go_to_the_phone", || {
        use crate::notices as n;
        let _w = World::new();
        n::set_phone(false);
        let mut l = Lines { t: 50_000 };
        let msg = |small: &str| n::message(n::Message { name: "Devon", portrait: 9, phone: "I'm here.".into(), small: small.into(), tone: false });
        for fault in 0..3 {
            let set = |bad: bool| match fault {
                0 => STATUS.store(if bad { sprite::FULL } else { OK }, Ordering::Relaxed),
                1 => REFUSE_DRAW.store(bad, Ordering::Relaxed),
                _ => IN_DICT.store(!bad, Ordering::Relaxed),
            };
            set(true);
            n::payment("You paid Lexi $300".into());
            msg("lost");
            assert!(l.told(40_000).is_empty());
            assert_eq!(n::sim_waiting() + usize::from(n::sim_now().is_some()), 1);
            set(false);
            assert_eq!(names(&l.told(15_000)), ["You paid Lexi $300"], "{fault}");
        }
        // With the switch off, what is only for the phone is not told. Any call to it would be in `NOTIFIED`.
        msg("");
        msg("small");
        assert_eq!(names(&l.told(12_000)), ["small"]);
        assert!(NOTIFIED.lock().unwrap().is_empty());
        // Then it goes there and there is no line, unless it is not taken. There is no picture 9: the phone's own.
        n::set_phone(true);
        let said = || std::mem::take(&mut *NOTIFIED.lock().unwrap());
        let one = ("Devon".to_owned(), "I'm here.".to_owned(), 0);
        msg("small");
        assert!(l.told(6_000).is_empty());
        assert_eq!(said(), [one.clone()]);
        // Two never together, and a payment does not wait for the phone.
        l.run(9_000);
        msg("small");
        msg("");
        n::payment("pay".into());
        assert_eq!(names(&l.told(7_000)), ["pay"]);
        assert_eq!(said().len(), 1);
        l.run(9_000);
        assert_eq!(said(), [one.clone()]);
        // It waits for a mission, the player's own phone, a scene and a pause.
        l.run(9_000);
        for block in [sim::set_phone, sim::set_paused, |on| sim::set_mission(Some(on)), |on| crate::SCENE_ACTIVE.store(on, Ordering::Release)] as [fn(bool); 4] {
            block(true);
            msg("small");
            assert!(l.told(90_000).is_empty() && said().is_empty());
            block(false);
            assert!(l.told(10_000).is_empty());
            assert_eq!(said(), [one.clone()]);
        }
        PHONE_TAKES.store(false, Ordering::Relaxed);
        msg("small");
        n::payment("pay".into());
        assert_eq!(names(&l.told(12_000)), ["pay", "small"]);
        msg("");
        assert!(l.told(12_000).is_empty() && n::sim_waiting() == 0);
        PHONE_TAKES.store(true, Ordering::Relaxed);
        // Nothing can be drawn at all.
        crate::vise_phone::set_picture_api(None);
        n::payment("log".into());
        assert!(l.told(3_000).is_empty() && !crate::undress::has_work());
        msg("small");
        l.run(500);
        assert_eq!(said(), [one]);
    });
}

/// Everybody who writes has a round face with clear corners, or the phone's own picture.
#[test]
fn the_phone_shows_a_round_face() {
    crate::photos::sim("talk_ui::tests::the_phone_shows_a_round_face", || {
        use crate::notices as n;
        let _w = World::new();
        crate::photos::start();
        crate::vise_phone::set_picture_api(Some(put));
        let mut l = Lines { t: 50_000 };
        let p = &crate::pester::PESTER_PROFILES[0];
        n::message(n::Message { name: p.display_name, portrait: p.portrait_tex_id, phone: "I'm outside.".into(), small: "m".into(), tone: false });
        for _ in 0..600 {
            assert!(l.run(20)[0].is_none());
            if !NOTIFIED.lock().unwrap().is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            // The clock of the lines stands while the face is made, so that a slow PC does not fail the test.
            l.t -= 20;
        }
        assert_eq!(*NOTIFIED.lock().unwrap(), [(p.display_name.to_owned(), "I'm outside.".to_owned(), key_of("visf.face.0"))]);
        assert!(FACE_IS_ROUND.load(Ordering::Relaxed));
        // VISE takes no pictures now: the notice comes all the same.
        STATUS.store(crate::sprite::UNAVAILABLE, Ordering::Relaxed);
        let q = &crate::pester::PESTER_PROFILES[1];
        n::message(n::Message { name: q.display_name, portrait: q.portrait_tex_id, phone: "Hi.".into(), small: "m".into(), tone: false });
        assert!(l.told(12_000).is_empty());
        assert_eq!(NOTIFIED.lock().unwrap()[1..], [(q.display_name.to_owned(), "Hi.".to_owned(), 0)]);
    });
}

/// What the player sends, and what is answered.
struct Sending {
    l: Lines,
}

impl Sending {
    /// What is there in each frame: 0 nothing, or how many parts of the balloon, and each notice of the phone as 100.
    fn run(&mut self, ms: u64) -> Vec<usize> {
        (0..ms / 20)
            .map(|_| {
                for _ in 0..2_000 {
                    if crate::notices::sim_painted() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                self.l.t += 20;
                FRAME.fetch_add(1, Ordering::Relaxed);
                DRAWN.lock().unwrap().clear();
                let told = NOTIFIED.lock().unwrap().len();
                CLOCK.store(self.l.t, Ordering::Relaxed);
                crate::notices::script_step(self.l.t);
                let d = DRAWN.lock().unwrap();
                for d in d.iter() {
                    let [x, y, w, h] = [2, 3, 4, 5].map(|i| f32::from_bits(d[i] as u32));
                    assert!(x - w / 2.0 > 0.6 && y - h / 2.0 > 0.7 && x + w / 2.0 < 1.0 && y + h / 2.0 < 1.0, "in its corner");
                }
                let new = NOTIFIED.lock().unwrap().len() - told;
                assert!(new == 0 || d.is_empty(), "both at once");
                if new > 0 { 100 } else { d.len() }
            })
            .collect()
    }
    /// Runs of the same, without the pauses.
    fn told(&mut self, ms: u64) -> Vec<&'static str> {
        let mut v: Vec<_> = self.run(ms).into_iter().filter(|n| *n > 0).map(|n| if n == 100 { "answer" } else { "balloon" }).collect();
        v.dedup();
        v
    }
}

fn answer() {
    crate::notices::message(crate::notices::Message { name: "Mandy", portrait: 0, phone: "I'm outside.".into(), small: "m".into(), tone: false });
}

#[test]
fn what_is_sent_comes_first_and_then_the_answer() {
    isolated("talk_ui::tests::what_is_sent_comes_first_and_then_the_answer", || {
        let _w = World::new();
        let mut l = Sending { l: Lines { t: 50_000 } };
        let send = || crate::phone::sim_send(-1);
        // In the chat, with the phone out: nothing. Once it is away, one after the other and never together.
        sim::set_phone(true);
        send();
        l.run(1_500);
        answer();
        assert!(l.told(4_000).is_empty());
        sim::set_phone(false);
        let v = l.run(12_000);
        let last = v.iter().rposition(|n| (1..100).contains(n)).unwrap();
        let first = v.iter().position(|n| (1..100).contains(n)).unwrap();
        let said = v.iter().position(|n| *n == 100).unwrap();
        // The dark or light notice comes as soon as the balloon has gone.
        assert!(last < said && said - last <= 30, "{last} {said}");
        // Typed: more and more of it, then the ticks. "Want to come over to my place?" is 30 letters.
        assert_eq!((v[first], v[last]), (2, 4));
        let shown = (last - first + 1) as u64 * 20;
        assert!(shown.abs_diff(30 * 45 + 3_000) <= 80, "{shown}");
        assert_eq!(v.iter().filter(|n| **n == 100).count(), 1);
        // While the phone shows something, the next one waits for its end.
        send();
        assert!(l.told(1_000).is_empty());
        assert_eq!(l.told(12_000), ["balloon"]);
        // Twice the same before it was seen is one.
        l.run(9_000);
        sim::set_phone(true);
        send();
        send();
        sim::set_phone(false);
        assert_eq!(l.told(20_000), ["balloon"]);
        assert!(!crate::undress::has_work() && crate::notices::sim_waiting() == 0);
        assert_eq!(TAKEN.load(Ordering::Relaxed), GIVEN_BACK.load(Ordering::Relaxed));
    });
}

#[test]
fn what_is_sent_waits_for_the_screen() {
    isolated("talk_ui::tests::what_is_sent_waits_for_the_screen", || {
        let _w = World::new();
        let mut l = Sending { l: Lines { t: 50_000 } };
        let send = || crate::phone::sim_send(-1);
        let blocks: [fn(bool); 5] = [
            |on| crate::SCENE_ACTIVE.store(on, Ordering::Release),
            sim::set_phone,
            sim::set_paused,
            |on| sim::set_mission(Some(on)),
            crate::strangers_photo::sim_busy,
        ];
        for (i, block) in blocks.into_iter().enumerate() {
            block(true);
            send();
            assert!(l.told(20_000).is_empty(), "{i}");
            block(false);
            // In the middle of it: gone at once, and the rest after it.
            assert_eq!(l.told(1_500), ["balloon"], "{i}");
            block(true);
            assert!(l.told(5_000).is_empty(), "{i}");
            block(false);
            assert_eq!(l.told(9_000), ["balloon"], "{i}");
            // After a minute it is too late, and the answer does not wait for it any more.
            block(true);
            send();
            answer();
            assert!(l.told(61_000).is_empty(), "{i}");
            block(false);
            assert_eq!(l.told(12_000), ["answer"], "{i}");
        }
        // The switch: nothing with it off, and none that waits when it goes off.
        crate::notices::set_phone(false);
        send();
        assert!(l.told(6_000).is_empty() && crate::notices::sim_waiting() == 0);
        crate::notices::set_phone(true);
        sim::set_phone(true);
        send();
        l.run(500);
        crate::notices::set_phone(false);
        sim::set_phone(false);
        assert!(l.told(6_000).is_empty() && crate::notices::sim_waiting() == 0);
        crate::notices::set_phone(true);
        // On the screen when the switch goes off: away at once, and VISE has its picture back.
        send();
        assert_eq!(l.told(1_500), ["balloon"]);
        crate::notices::set_phone(false);
        assert!(l.told(6_000).is_empty() && crate::notices::sim_waiting() == 0);
        assert_eq!(TAKEN.load(Ordering::Relaxed), GIVEN_BACK.load(Ordering::Relaxed));
        crate::notices::set_phone(true);
        // Hidden in the middle, for more than a minute: the rest does not come.
        send();
        assert_eq!(l.told(1_500), ["balloon"]);
        sim::set_phone(true);
        assert!(l.told(61_000).is_empty());
        sim::set_phone(false);
        assert!(l.told(9_000).is_empty() && crate::notices::sim_waiting() == 0);
        assert_eq!(TAKEN.load(Ordering::Relaxed), GIVEN_BACK.load(Ordering::Relaxed));
        // It cannot be drawn: the answer still comes.
        for fault in 0..2 {
            let set = |bad: bool| if fault == 0 { STATUS.store(if bad { sprite::FULL } else { OK }, Ordering::Relaxed) } else { REFUSE_DRAW.store(bad, Ordering::Relaxed) };
            set(true);
            send();
            answer();
            l.run(9_000);
            set(false);
            assert_eq!(NOTIFIED.lock().unwrap().len(), 6 + fault);
            assert_eq!(crate::notices::sim_waiting(), 0);
        }
        // Without VISE nothing is kept.
        crate::vise_phone::set_picture_api(None);
        send();
        assert_eq!(crate::notices::sim_waiting(), 0);
    });
}

/// One tone for each client, ours or VISE's.
#[test]
fn a_client_has_one_tone() {
    isolated("talk_ui::tests::a_client_has_one_tone", || {
        use crate::notices as n;
        let _w = World::new();
        let mut l = Lines { t: 50_000 };
        let tones = || crate::rva::TONES.swap(0, Ordering::Relaxed);
        let show = || crate::client_notice::show(crate::client_notice::Client { name: "Devon", portrait: 0, kind: "x" });
        // VISE 0.9.8 has its own.
        show();
        l.run(9_000);
        assert_eq!((tones(), NOTIFIED.lock().unwrap().len()), (0, 1));
        // For the phone to open on his chat, while the notice is there.
        let asked_at = l.t - 9_000;
        assert_eq!(crate::notice_chat::take(asked_at + 7_000).map(|t| (t.name, t.text)), Some(("Devon", c"Hey, are you free tonight?")));
        // It does not take it: the small line, with ours.
        PHONE_TAKES.store(false, Ordering::Relaxed);
        show();
        assert_eq!(names(&l.told(9_000)), ["Fappages: Devon is interested"]);
        assert_eq!(tones(), 1);
        assert!(!crate::notice_chat::watching(), "only a notice of the phone");
        PHONE_TAKES.store(true, Ordering::Relaxed);
        // Before 0.9.8, and as a small line: at once, as ever.
        IS_098.store(false, Ordering::Relaxed);
        show();
        assert_eq!(tones(), 1);
        l.run(9_000);
        assert_eq!((tones(), NOTIFIED.lock().unwrap().len()), (0, 2));
        IS_098.store(true, Ordering::Relaxed);
        n::set_phone(false);
        show();
        assert_eq!(tones(), 1);
        l.run(9_000);
        assert_eq!(tones(), 0);
        // What Jason's dates say had none, and has none of ours.
        n::set_phone(true);
        answer();
        l.run(9_000);
        assert_eq!(tones(), 0);
    });
}

/// The answer in the chat and the message after it.
#[test]
fn an_answer_and_its_message_have_one_tone() {
    isolated("talk_ui::tests::an_answer_and_its_message_have_one_tone", || {
        use crate::notices as n;
        let _w = World::new();
        let mut l = Lines { t: 50_000 };
        let tones = || crate::rva::TONES.swap(0, Ordering::Relaxed);
        let ticks = |from: u64, ms: u64| (from..from + ms).step_by(50).for_each(n::tick);
        // The message comes later, and soon, or a moment before: only VISE's.
        n::reply_tone(l.t);
        ticks(l.t, 3_000);
        answer();
        ticks(l.t + 3_000, 3_000);
        l.run(9_000);
        ticks(l.t, 6_000);
        assert_eq!((tones(), NOTIFIED.lock().unwrap().len()), (0, 1));
        l.t += 6_000;
        answer();
        l.run(500);
        n::reply_tone(l.t);
        ticks(l.t, 6_000);
        assert_eq!((tones(), NOTIFIED.lock().unwrap().len()), (0, 2));
        l.t += 20_000;
        // None comes: ours, once.
        n::reply_tone(l.t);
        ticks(l.t, 3_900);
        assert_eq!(tones(), 0);
        ticks(l.t + 3_900, 10_000);
        assert_eq!(tones(), 1);
        l.t += 20_000;
        // The phone does not take it: ours, once.
        PHONE_TAKES.store(false, Ordering::Relaxed);
        n::reply_tone(l.t);
        answer();
        l.run(9_000);
        ticks(l.t, 6_000);
        assert_eq!(tones(), 1);
        l.t += 20_000;
        PHONE_TAKES.store(true, Ordering::Relaxed);
        // Without a tone of VISE's: at once, as ever.
        for (new, on) in [(false, true), (true, false)] {
            IS_098.store(new, Ordering::Relaxed);
            n::set_phone(on);
            n::reply_tone(l.t);
            assert_eq!(tones(), 1);
            answer();
            l.run(9_000);
            ticks(l.t, 6_000);
            assert_eq!(tones(), 0);
            l.t += 20_000;
        }
    });
}

/// Somebody met in the street writes with her own photo as soon as it is there: right after the contact is saved, when it
/// ends after the message, and when she comes by the phone. Without a photo, removed, or with Strangers off: nobody's.
#[test]
fn a_new_contact_writes_with_her_photo() {
    crate::strangers_photo::in_own_folder("talk_ui::tests::a_new_contact_writes_with_her_photo", || {
        use crate::strangers_frame::sim::{CAPTURE, WINDOW};
        let _w = World::new();
        crate::strangers_textures::sim_ready();
        crate::strangers::set_enabled(true);
        crate::pester::set_enabled(true);
        WINDOW.store(1, Ordering::SeqCst);
        let clothes = |extra: u32| [[11, 0, 0, 0xB717_4333], [12, 0, 0, 0xA0E3_AB7F], [13, 0, 0, 0x4492_5BFD], [extra, 0, 0, 0x4492_5BFE]];
        sim::set_worn(0, &clothes(1));
        let mut l = Lines { t: 50_000 };
        let mut pump = 1_000;
        let mut meet = |extra: u32| {
            sim::set_pos(1, 2.0);
            sim::set_worn(1, &clothes(extra));
            CAPTURE.store(0, Ordering::SeqCst);
            crate::bootycall::request_adopt_live_companion(sim::ped(1), "Vice City Date", false);
            for _ in 0..2 {
                pump += 200;
                unsafe { crate::bootycall::pump_script_thread_locked(pump) };
            }
            assert_eq!(crate::bootycall::active_companion_ped(), Some(sim::ped(1)));
        };
        let photo_ends = || {
            for _ in 0..1_500 {
                if crate::strangers_photo::camera(false).is_none() || CAPTURE.load(Ordering::SeqCst) == 1 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            assert_eq!(CAPTURE.load(Ordering::SeqCst), 1);
            CAPTURE.store(2, Ordering::SeqCst);
        };
        // The faces of the next `n` messages.
        let faces = |l: &mut Lines, n: usize| -> Vec<u64> {
            NOTIFIED.lock().unwrap().clear();
            for _ in 0..20_000 {
                // The clock stands while a face is made, so that a slow PC does not fail the test.
                let t = l.t;
                l.run(20);
                if NOTIFIED.lock().unwrap().len() >= n {
                    break;
                }
                if crate::round_faces::sim_busy() || crate::strangers_photo::sim_coming() {
                    l.t = t;
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
            NOTIFIED.lock().unwrap().iter().map(|m| m.2).collect()
        };

        // As it was in the log: the contact, half a second later the photo, and 8 seconds later the message.
        meet(21);
        photo_ends();
        for _ in 0..1_000 {
            if crate::strangers_textures::has_photo(0) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        l.run(8_000);
        let all = crate::bootycall::sim_tell_all();
        let got = faces(&mut l, 1);
        assert_eq!(got, [key_of("visf.face.0")], "her photo");
        assert!(FACE_IS_ROUND.load(Ordering::Relaxed));
        // The rest of what she may say, as far as they do not push each other out.
        assert!(all == 7 && faces(&mut l, 2).iter().all(|&f| f == key_of("visf.face.0")));
        l.run(30_000);

        // Called over by the phone later on.
        let card = crate::strangers::roster()[0];
        let spec = card.to_companion_spec(0);
        crate::bootycall::sim_tell(&spec);
        assert_eq!(faces(&mut l, 1), [key_of("visf.face.0")]);
        l.run(30_000);

        // The blue balloon with what he writes to her has it too, once it is hers to show.
        assert!(crate::round_faces::image(card.display_name, card.portrait_tex_id).is_some());

        // Another one, who writes before her photo is there.
        meet(22);
        crate::bootycall::sim_tell_all();
        photo_ends();
        assert_eq!(faces(&mut l, 1), [key_of("visf.face.1")], "it ended after the message");
        l.run(60_000);

        // A photo that is given up: nobody's, and it is not waited for.
        meet(23);
        WINDOW.store(2, Ordering::SeqCst);
        assert!(crate::strangers_photo::camera(false).is_none());
        WINDOW.store(1, Ordering::SeqCst);
        crate::bootycall::sim_tell_all();
        assert_eq!(faces(&mut l, 1), [0]);
        l.run(60_000);

        // The first one is removed: the message she had on its way is without it too.
        crate::bootycall::sim_tell(&spec);
        crate::strangers::forget(card.portrait_tex_id);
        assert_eq!(faces(&mut l, 1), [0]);
        assert!(crate::round_faces::image(card.display_name, card.portrait_tex_id).is_none());
        l.run(60_000);

        // Strangers off: as always.
        crate::strangers::set_enabled(false);
        meet(24);
        crate::bootycall::sim_tell_all();
        assert_eq!(faces(&mut l, 1), [0]);
    });
}

/// The keys are named only when the game does not draw their rows.
#[test]
fn keys_are_told_only_without_their_rows() {
    isolated("talk_ui::tests::keys_are_told_only_without_their_rows", || {
        use crate::notices as n;
        let _w = World::new();
        crate::keybinds::sim_vodka_icons();
        let mut l = Lines { t: 50_000 };
        let t = std::cell::Cell::new(50_000);
        let ticks = |ms: u64| {
            for _ in 0..ms / 20 {
                t.set(t.get() + 20);
                n::tick(t.get());
            }
        };
        assert!(crate::prompt::set_escort_prompts(Some("Negotiate with Client"), Some("Wave Client Off"), None));
        n::sim_take();
        // Drawn, though not at once.
        sim_prompts::decide_escort(3);
        n::keys(n::Keys::Client);
        ticks(1_000);
        sim_prompts::decide_escort(0);
        ticks(5_000);
        assert!(n::sim_take().is_empty());
        // Not drawn: once, with the real keys. While the phone is out nothing is decided.
        sim_prompts::decide_escort(3);
        n::keys(n::Keys::Client);
        sim::set_phone(true);
        ticks(9_000);
        assert!(n::sim_take().is_empty());
        sim::set_phone(false);
        ticks(9_000);
        assert_eq!(n::sim_take(), ["F: negotiate, Space: wave him off"]);
        assert_eq!(names(&l.told(8_000)), ["F: negotiate, Space: wave him off"]);
        assert!(!crate::undress::has_work());
        // Over before that: nothing.
        n::keys(n::Keys::Pole);
        ticks(5_000);
        assert!(n::sim_take().is_empty());
        // With nothing to draw with it is only in the log.
        crate::vise_phone::set_picture_api(None);
        n::keys(n::Keys::Client);
        ticks(3_000);
        assert_eq!(n::sim_take(), ["F: negotiate, Space: wave him off"]);
        assert!(!crate::undress::has_work() && n::sim_waiting() == 0);
    });
}

#[test]
fn what_is_for_this_moment_comes_at_once() {
    isolated("talk_ui::tests::what_is_for_this_moment_comes_at_once", || {
        use crate::notices as n;
        let _w = World::new();
        n::set_phone(false);
        let mut l = Lines { t: 50_000 };
        let near = |a: u64, b: u64| a.abs_diff(b) <= 80;
        // In a scene, and the last one takes the place of the one before.
        crate::SCENE_ACTIVE.store(true, Ordering::Release);
        n::now("Speed: 1.1x", 2_000);
        assert_eq!(names(&l.told(500)), ["Speed: 1.1x"]);
        n::now("Speed: 1.2x", 2_000);
        n::now("Speed: 1.3x", 2_000);
        let t = l.told(4_000);
        assert!(t.last().unwrap().0 == "Speed: 1.3x" && near(t.last().unwrap().1, 2_000) && !names(&t).contains(&"Speed: 1.2x"), "{t:?}");
        // The others wait for the end of the scene all the same, for as long as before.
        n::payment("pay".into());
        n::message(n::Message { name: "Devon", portrait: 0, phone: String::new(), small: "m".into(), tone: false });
        for _ in 0..40 {
            n::now("Pose", 2_000);
            assert_eq!(names(&l.told(3_000)), ["Pose"]);
        }
        n::now("Scene ended", 3_000);
        crate::SCENE_ACTIVE.store(false, Ordering::Release);
        assert_eq!(names(&l.told(20_000)), ["pay", "Scene ended", "m"]);
        // With the phone open, at the other side. What was there comes back when it had not been read.
        n::payment("again".into());
        assert_eq!(names(&l.told(1_000)), ["again"]);
        sim::set_phone(true);
        n::now("Press again to remove Tessa", 3_500);
        let t = l.told(8_000);
        assert!(names(&t) == ["Press again to remove Tessa"] && near(t[0].1, 3_500), "{t:?}");
        sim::set_phone(false);
        assert_eq!(names(&l.told(8_000)), ["again"]);
        // Never in a pause, a photo or a question, and too late it is not told.
        for block in [sim::set_paused, crate::strangers_photo::sim_busy] as [fn(bool); 2] {
            block(true);
            n::now("x", 2_000);
            assert!(l.told(3_000).is_empty());
            block(false);
            assert_eq!(names(&l.told(4_000)), ["x"]);
        }
        (0..3).for_each(|i| n::payment(format!("p{i}")));
        assert_eq!(names(&l.told(1_000)), ["p0"]);
        n::now("late", 2_000);
        assert_eq!(names(&l.told(20_000)), ["p0", "p1", "p2"]);
        assert!(!crate::undress::has_work() && n::sim_waiting() == 0);
        assert_eq!(TAKEN.load(Ordering::Relaxed), GIVEN_BACK.load(Ordering::Relaxed));
    });
}

#[test]
fn an_error_is_not_lost() {
    isolated("talk_ui::tests::an_error_is_not_lost", || {
        use crate::notices as n;
        let _w = World::new();
        n::set_phone(false);
        let mut l = Lines { t: 50_000 };
        // Neither by what comes after it, nor twice.
        n::error("Could not save the contact");
        n::error("Could not save the contact");
        for i in 0..6 {
            n::status(format!("s{i}"));
            n::message(n::Message { name: "Devon", portrait: 0, phone: String::new(), small: format!("m{i}"), tone: false });
        }
        let t = l.told(30_000);
        assert!(t[0].0 == "Could not save the contact" && t[0].1.abs_diff(4_500) <= 80 && names(&t).iter().filter(|t| t.starts_with("Could")).count() == 1, "{t:?}");
        // Nor by a scene, or while the phone is open for long.
        n::error("e");
        crate::SCENE_ACTIVE.store(true, Ordering::Release);
        assert!(l.told(300_000).is_empty());
        crate::SCENE_ACTIVE.store(false, Ordering::Release);
        assert_eq!(names(&l.told(8_000)), ["e"]);
        // It waits for VISE.
        crate::vise_phone::set_picture_api(None);
        n::error("early");
        assert!(l.told(20_000).is_empty());
        crate::vise_phone::set_picture_api(Some(put));
        assert_eq!(names(&l.told(8_000)), ["early"]);
    });
}

// The pictures of the small lines and the game ------------------------------------------------------
// The pretended VISE itself fails the test when a picture is replaced or given back within 300 ms of its last sprite, when
// it is given back twice, and when one that it does not have is drawn.

const NOTICE: &str = "visf.notice";

/// The last sprite of each line, and when it came: `(first, last)`.
fn shown(l: &mut Lines, ms: u64) -> Vec<(String, u64, u64)> {
    let from = l.t;
    let mut out: Vec<(String, u64, u64)> = Vec::new();
    let mut was = false;
    for (i, w) in l.run(ms).into_iter().enumerate() {
        let t = from + (i as u64 + 1) * 20;
        match (&w, out.last_mut()) {
            (Some(w), Some(o)) if was && o.0 == *w => o.2 = t,
            (Some(w), _) => out.push((w.clone(), t, t)),
            _ => {}
        }
        was = w.is_some();
    }
    out
}
fn back() -> Vec<(u64, u64, i32)> {
    std::mem::take(&mut *BACK.lock().unwrap())
}
fn puts() -> Vec<u64> {
    std::mem::take(&mut *PUTS.lock().unwrap()).into_iter().filter(|p| p.0 == NOTICE).map(|p| p.1).collect()
}
/// Given back once, soon after the 300 ms.
fn once_after(last: u64) {
    let b = back();
    assert!(b.len() == 1 && b[0].0 == key_of(NOTICE) && b[0].2 == OK && (300..=400).contains(&(b[0].1 - last)), "{last} {b:?}");
    assert_eq!(crate::notices::sim_leaving().0, 0);
}

#[test]
fn a_line_that_ends_gives_its_picture_back_later() {
    isolated("talk_ui::tests::a_line_that_ends_gives_its_picture_back_later", || {
        use crate::notices as n;
        let _w = World::new();
        n::set_phone(false);
        let mut l = Lines { t: 50_000 };
        // By its time, with nothing after it: the script goes on until VISE has it back, and then stops.
        n::payment("You paid Pricilla Pace $300. She's heading home".into());
        let s = shown(&mut l, 4_200);
        assert_eq!((s.len(), back().len()), (1, 0));
        assert_eq!(n::sim_leaving(), (key_of(NOTICE), true), "the script is still wanted");
        l.run(400);
        once_after(s[0].2);
        l.run(500);
        assert_eq!(n::sim_leaving(), (0, false));
        assert!(back().is_empty());
        // Dropped: a scene begins with what was going on on the screen, and nothing else waits.
        n::status("Top off");
        let s = shown(&mut l, 500);
        crate::SCENE_ACTIVE.store(true, Ordering::Release);
        assert!(l.told(200).is_empty() && back().is_empty());
        assert_eq!(n::sim_leaving(), (key_of(NOTICE), true));
        l.run(1_000);
        once_after(s[0].2);
        // Replaced during the scene: the next one comes about 300 ms later, no more.
        puts();
        n::now("Speed: 1.1x", 2_000);
        let a = shown(&mut l, 500);
        n::now("Speed: 1.2x", 2_000);
        let b = shown(&mut l, 3_000);
        assert_eq!((a.len(), b.len(), b[0].0.as_str()), (1, 1, "Speed: 1.2x"));
        assert!((300..=420).contains(&(b[0].1 - a[0].2)), "{a:?} {b:?}");
        let (p, r) = (puts(), back());
        assert!(p.len() == 2 && r.len() == 2 && p[1] >= r[0].1 && r[0].1 >= a[0].2 + 300, "{p:?} {r:?}");
        // One after the other without a stop, each by the one after it.
        for i in 0..20 {
            n::now(format!("Speed: {i}"), 2_000);
            l.run(100 + i * 40);
        }
        l.run(4_000);
        crate::SCENE_ACTIVE.store(false, Ordering::Release);
        l.run(1_000);
        assert_eq!(puts().len(), back().len());
        // Pushed away while the phone is out, and there again after it.
        n::payment("again".into());
        l.run(600);
        sim::set_phone(true);
        n::now("Press again to remove Tessa", 1_000);
        assert_eq!(names(&l.told(3_000)), ["Press again to remove Tessa"]);
        sim::set_phone(false);
        assert_eq!(names(&l.told(8_000)), ["again"]);
        assert_eq!((puts().len(), back().len()), (3, 3));
        assert_eq!(TAKEN.load(Ordering::Relaxed), GIVEN_BACK.load(Ordering::Relaxed));
        assert_eq!(n::sim_leaving(), (0, false));
    });
}

/// What was sent, taken away in the middle by the switch.
#[test]
fn a_balloon_taken_away_gives_its_picture_back_later() {
    isolated("talk_ui::tests::a_balloon_taken_away_gives_its_picture_back_later", || {
        let _w = World::new();
        let mut l = Sending { l: Lines { t: 50_000 } };
        crate::phone::sim_send(-1);
        assert_eq!(l.told(1_500), ["balloon"]);
        let last = l.l.t;
        crate::notices::set_phone(false);
        assert!(l.told(1_000).is_empty());
        once_after(last);
    });
}

#[test]
fn lines_of_several_people_never_share_a_picture_in_use() {
    isolated("talk_ui::tests::lines_of_several_people_never_share_a_picture_in_use", || {
        use crate::notices as n;
        let _w = World::new();
        n::set_phone(false);
        let mut l = Lines { t: 50_000 };
        for who in ["Mandy", "Pricilla Pace", "Lexi"] {
            n::payment(format!("You paid {who} $300"));
            n::message(n::Message { name: "Mandy", portrait: 0, phone: String::new(), small: format!("{who} is heading home"), tone: false });
        }
        let s = shown(&mut l, 40_000);
        let want = ["You paid Mandy $300", "You paid Pricilla Pace $300", "You paid Lexi $300", "Mandy is heading home", "Pricilla Pace is heading home", "Lexi is heading home"];
        assert_eq!(s.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), want);
        let (p, r) = (puts(), back());
        assert_eq!((p.len(), r.len()), (6, 6));
        for i in 0..6 {
            assert!(r[i].1 >= s[i].2 + 300 && p.get(i + 1).is_none_or(|p| *p >= r[i].1), "{i}: {s:?} {p:?} {r:?}");
            // The pause between two is what it was.
            assert!(i == 0 || (300..=420).contains(&(s[i].1 - s[i - 1].2)), "{i}: {s:?}");
        }
    });
}

#[test]
fn vise_does_not_take_a_picture_back() {
    isolated("talk_ui::tests::vise_does_not_take_a_picture_back", || {
        use crate::notices as n;
        let _w = World::new();
        n::set_phone(false);
        let mut l = Lines { t: 50_000 };
        for status in [sprite::UNAVAILABLE, 1] {
            BACK_STATUS.store(status, Ordering::Relaxed);
            n::payment("first".into());
            n::payment("second".into());
            assert_eq!(names(&l.told(9_500)), ["first"], "the other one waits");
            assert_eq!(n::sim_leaving(), (key_of(NOTICE), true));
            let r = back();
            assert!(r.len() >= 5 && r.iter().all(|r| r.0 == key_of(NOTICE)), "{r:?}");
            assert!(r.windows(2).all(|w| (1_000..=1_060).contains(&(w[1].1 - w[0].1))), "{r:?}");
            assert_eq!(puts().len(), 1);
            BACK_STATUS.store(OK, Ordering::Relaxed);
            // Nothing was lost.
            assert_eq!(names(&l.told(8_000)), ["second"]);
            assert_eq!((puts().len(), back().len()), (1, 2));
            assert_eq!(n::sim_leaving(), (0, false));
        }
        // It says that it does not have it: over too.
        BACK_STATUS.store(sprite::NOT_FOUND, Ordering::Relaxed);
        n::payment("gone".into());
        l.run(6_000);
        assert_eq!((back().len(), n::sim_leaving()), (1, (0, false)));
    });
}

#[test]
fn an_older_vise_keeps_the_picture() {
    isolated("talk_ui::tests::an_older_vise_keeps_the_picture", || {
        use crate::notices as n;
        let _w = World::new();
        crate::vise_phone::set_picture_release(None);
        n::set_phone(false);
        let mut l = Lines { t: 50_000 };
        crate::SCENE_ACTIVE.store(true, Ordering::Release);
        n::now("a", 2_000);
        let a = shown(&mut l, 500);
        n::now("b", 2_000);
        let b = shown(&mut l, 3_000);
        assert!((300..=420).contains(&(b[0].1 - a[0].2)), "{a:?} {b:?}");
        crate::SCENE_ACTIVE.store(false, Ordering::Release);
        (0..3).for_each(|i| n::payment(format!("p{i}")));
        assert_eq!(names(&l.told(16_000)), ["p0", "p1", "p2"]);
        assert_eq!((puts().len(), back().len()), (5, 0));
        assert_eq!(n::sim_leaving(), (0, false));
    });
}

/// The face of the notice on the phone keeps its place, however many others are asked for.
#[test]
fn the_face_on_the_phone_is_not_replaced() {
    crate::photos::sim("talk_ui::tests::the_face_on_the_phone_is_not_replaced", || {
        use crate::notices as n;
        let _w = World::new();
        crate::photos::start();
        crate::vise_phone::set_picture_api(Some(put));
        let mut l = Lines { t: 50_000 };
        let write = |i: usize| {
            let p = &crate::pester::PESTER_PROFILES[i];
            n::message(n::Message { name: p.display_name, portrait: p.portrait_tex_id, phone: "Hi.".into(), small: String::new(), tone: false });
        };
        let faces = || PUTS.lock().unwrap().iter().filter(|p| p.0.starts_with("visf.face.")).count();
        // The clock of the lines stands while the faces are made.
        let until = |l: &mut Lines, n: usize| {
            for _ in 0..600 {
                l.run(20);
                if faces() >= n && !crate::round_faces::sim_busy() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
                l.t -= 20;
            }
        };
        write(0);
        until(&mut l, 1);
        l.run(100);
        assert_eq!(NOTIFIED.lock().unwrap().len(), 1);
        let face = NOTIFIED.lock().unwrap()[0].2;
        for i in 1..7 {
            write(i);
            until(&mut l, 1 + i);
        }
        assert!(faces() == 7 && !game_is_done_with(face), "{}", faces());
        l.run(60_000);
        assert!(NOTIFIED.lock().unwrap().iter().all(|n| n.2 != 0));
    });
}

/// Three questions in less than the game needs to be done with the first one's picture.
#[test]
fn a_talk_picture_is_not_replaced_at_once() {
    isolated("talk_ui::tests::a_talk_picture_is_not_replaced_at_once", || {
        let mut w = World::new();
        let line = |t: &str| say(Say { ped: 0, line: t.into(), accent: false, ms: 5_000, hearts: None, must_tell: false });
        line("One.");
        w.painted();
        assert!(w.run(400).line);
        for t in ["Two.", "Three.", "Four.", "Five."] {
            line(t);
            w.painted();
            let from = w.t;
            // `put` fails when it comes too soon.
            while !w.frame().line {
                assert!(w.t - from <= 420, "{t}");
            }
        }
    });
}

/// The colours: a name in pink, an error in amber, and nothing too wide for the side of the screen.
#[test]
fn names_and_errors_stand_out() {
    let has = |p: &Painted, c: [u8; 3]| p.rgba.chunks(4).filter(|q| q[3] == 255 && q[..3] == c).count();
    let name = paint_line("Mary Ann removed", Tint::Name("Mary Ann".len())).unwrap();
    let plain = paint_line("Mary Ann removed", Tint::None).unwrap();
    assert!(has(&name, PINK) > 50 && has(&name, WHITE) > 50 && has(&plain, PINK) == 0);
    let only = paint_line("Mary Ann", Tint::Name("Mary Ann".len())).unwrap();
    assert!(has(&only, WHITE) == 0, "all of the name");
    assert_eq!(has(&only, PINK), has(&name, PINK), "and nothing more");
    for e in [
        "Could not read contacts. Your original file was left alone.",
        "2 contacts were removed. 1 contact kept: the photo could not be deleted. The list could not be saved.",
        "Her clothes did not come back. She is going home.",
        "The talk can't be shown right now.",
        "No animations found. Copy mods\\intimacy\\packs again.",
    ] {
        let p = paint_line(e, Tint::Error).unwrap();
        assert!(has(&p, AMBER) > 100 && has(&p, WHITE) == 0 && p.at.line.w / SCALE - 2.0 * EDGE <= SIDE_W && p.at.line.h / SCALE - 2.0 * EDGE <= LINE_H * 2.0 + 0.1, "{e}");
    }
}

/// Nobody can ask for the big message of the game any more: there is no way to it left in the code.
#[test]
fn nothing_shows_the_big_message() {
    fn look(dir: &std::path::Path, seen: &mut usize) {
        for f in std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()) {
            if f.is_dir() {
                if f.file_name().is_none_or(|n| n != "target") {
                    look(&f, seen);
                }
            } else if f.extension().is_some_and(|e| e == "rs") {
                *seen += 1;
                let text = std::fs::read_to_string(&f).unwrap().to_ascii_lowercase().replace('_', "");
                for old in [["request", "toast"], ["post", "feedtoast"], ["feedpost", "type1"], ["225", "c6f0"]] {
                    assert!(!text.contains(&old.concat()), "{}: {}", f.display(), old.concat());
                }
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut seen = 0;
    ["src", "mods", "payload"].iter().for_each(|d| look(&root.join(d), &mut seen));
    assert!(seen > 40, "{seen}");
}

/// How wide a small line is, and how many lines it has.
fn side_size(text: &str) -> (f32, usize) {
    let p = paint_line(text, Tint::None).unwrap().at.line;
    (p.w / SCALE - 2.0 * EDGE, ((p.h / SCALE - 2.0 * EDGE) / (LINE_H * SIZES[usize::from(NORMAL)])).round() as usize)
}

/// All that a scene can say, with the packs that come with the mod: never wider than its place at the side.
#[test]
fn scene_lines_fit() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let packs: Vec<_> = std::fs::read_dir(dir.join("../../release/intimacy/packs")).unwrap().map(|d| crate::pack::load_pack_dir(&d.unwrap().path()).unwrap()).collect();
    assert_eq!(packs.len(), 25);
    assert_eq!(packs.iter().map(|p| p.stages.len()).sum::<usize>(), 196);
    for anchor in ["trio_mff", "trio_mmf", "trio_fff"] {
        assert!(packs.iter().any(|p| p.anchor_type == anchor && !p.stages.is_empty()), "{anchor}");
    }
    let mut widest = (0.0, String::new());
    let mut check = |text: String, lines: usize| {
        let (w, n) = side_size(&text);
        assert!(w <= SIDE_W && n == lines, "{w} {n}: {text:?}");
        for l in crate::lang::Lang::ALL {
            let (w, n) = crate::lang::sim::with(l, || side_size(&text));
            assert!(w <= SIDE_W && n <= lines + 1, "{l:?} {w} {n}: {text:?}");
        }
        if w > widest.0 {
            widest = (w, text);
        }
    };
    for p in &packs {
        let n = p.stages.len();
        for (i, s) in p.stages.iter().enumerate() {
            check(crate::stage_line(&s.label, i + 1, n, None), 1);
            check(crate::stage_line(&s.label, i + 1, n, Some((&p.name, packs.len(), packs.len()))), 2);
        }
    }
    for m in [0u8, 1, 2, 3].into_iter().flat_map(|m| [(m, false), (m, true)]) {
        check(format!("Moving: {}", crate::nudge_name(m.0, m.1)), 1);
    }
    // In a scene for three, what is said instead of mode 2, and the POV of the second partner.
    check("Moving: Whole Scene (All Three)".into(), 1);
    check("Camera: Second Partner POV".into(), 1);
    check(crate::NO_ROOM_FOR_THREE.into(), 1);
    for c in ["Game Camera", "Scene Free Orbit", "Jason POV", "Lucia POV", "Partner POV", "Mandy POV", "Cinematic Close-Up"] {
        check(format!("Camera: {c}"), 1);
    }
    check("Speed: 10.0x".into(), 1);
    // The rest is in the code as it is said. The six that are not are those above and the outfits.
    let code = std::fs::read_to_string(dir.join("src/lib.rs")).unwrap();
    let mut made = 0;
    for call in ["scene_note(", "notices::status(", "notices::error("] {
        for rest in code.split(call).skip(1) {
            match rest.strip_prefix('"') {
                Some(r) => check(r.split('"').next().unwrap().replace("\\\\", "\\"), 1),
                None if call == "scene_note(" && !rest.starts_with("text: impl") => made += 1,
                None => {}
            }
        }
    }
    assert_eq!(made, 6, "a new line of the scenes is not measured here");
    // The outfit names of a scene for three come first, then the six of a scene for two.
    let outfits = code.split("let label = if let Some(p) = third {").nth(1).unwrap().split("scene_note(").next().unwrap();
    let (trio, pair) = outfits.split_once("} else if bikini_mode {").unwrap();
    let names = |part: &str| part.split('"').skip(1).step_by(2).map(str::to_owned).collect::<Vec<String>>();
    let (trio, pair) = (names(trio), names(pair));
    assert_eq!(trio, ["Keep Outfits", "Original Outfits", "Top Off", "Completely Nude"]);
    assert_eq!(pair.len(), 6, "{pair:?}");
    let outfits: Vec<_> = trio.into_iter().chain(pair).collect();
    outfits.into_iter().for_each(|o| check(o.into(), 1));
    println!("MEASURE scenes: widest {:.0} of {SIDE_W}: {:?}", widest.0, widest.1);

    // Packs of others: a long name of the stage goes on below, and a long name of the pack is left out.
    let long = "A name that somebody gave to a stage and that does not end for a very long time, really";
    let (w, n) = side_size(&crate::stage_line(long, 1, 9, None));
    assert!(w <= SIDE_W && n == 2, "{w} {n}");
    assert_eq!(side_size(&crate::stage_line("Short", 1, 9, Some((long, 1, 2)))).1, 1);
    assert_eq!(crate::stage_line("Slow", 1, 9, Some(("Lucia Wall Pleasure (6 Positions)", 2, 15))), "Slow 1/9\nLucia Wall Pleasure (pack 2/15)");
    assert_eq!(crate::stage_line("Slow", 1, 9, Some(("(odd", 2, 15))), "Slow 1/9\n(odd (pack 2/15)");
}

/// The longest there can be are on one line and leave the middle of the screen free.
#[test]
fn small_lines_fit() {
    let mut all = crate::bootycall::sim_lines();
    all.extend(crate::strip_club::sim_lines());
    all.extend(["Listing online, VIP: $400-$750", "Deal: $200, outfit on. Follow him to his car", "Start in the car, or step out with him", "Client paid you $350 (cash $99999999)"].map(String::from));
    all.sort();
    all.dedup();
    let mut widest = (0.0, String::new());
    for l in &all {
        let p = paint_line(l, Tint::None).unwrap().at.line;
        let (w, h) = (p.w / SCALE - 2.0 * EDGE, p.h / SCALE - 2.0 * EDGE);
        assert!(h <= LINE_H + 0.1, "two lines: {l}");
        if w > widest.0 {
            widest = (w, l.clone());
        }
        for lang in crate::lang::Lang::ALL {
            let (w, n) = crate::lang::sim::with(lang, || side_size(l));
            assert!(w <= SIDE_W && n <= 2, "{lang:?} {w} {n}: {l}");
        }
    }
    println!("MEASURE {} lines, widest {:.0} of 1920: {}", all.len(), widest.0, widest.1);
    assert!(widest.0 <= SIDE_W, "{widest:?}");
}

#[test]
fn quotes_colours_and_lines() {
    assert_eq!(plain("\"Hi there.\""), "Hi there.");
    assert_eq!(plain("\"A\" or \"B\""), "\"A\" or \"B\"");
    let c = colours("She smiles. That landed.", true);
    assert_eq!(c.iter().map(|c| c.colour).collect::<Vec<_>>(), [WHITE, WHITE, PINK, PINK]);
    let c = colours("\"Well, make me laugh.\" She waits.", false);
    assert_eq!((c[0].text.as_str(), c[0].colour), ("\u{201C}Well,", SPEECH));
    assert_eq!((c[3].text.as_str(), c[3].colour), ("laugh.\u{201D}", SPEECH));
    assert_eq!(c[4].colour, WHITE);
    assert_eq!(wrap(&[10.0, 10.0, 10.0], &[2.0; 3], 22.0), [0..2, 2..3]);
    assert_eq!(wrap(&[90.0], &[2.0; 1], 22.0), [0..1]);
    assert!(wrap(&[], &[2.0; 0], 22.0).is_empty());
    // Not one word alone below.
    assert_eq!(wrap(&[100.0; 5], &[10.0; 5], 440.0), [0..4, 4..5]);
    assert_eq!(even(&[100.0; 5], &[10.0; 5], 440.0), [0..3, 3..5]);
    assert_eq!(even(&[100.0; 4], &[10.0; 4], 440.0), [0..4]);
}

#[test]
fn hearts_say_how_it_goes() {
    let size = (4_000, 232);
    let tiles = |n, beat| {
        heart_sprites(1_920.0, (n, beat), size, Part { x: 2_320.0, y: 0.0, w: 400.0, h: 90.0 }, 960.0, 300.0)
            .iter()
            .map(|s| (s.uv[0] * size.0 as f32 / (MARK * SCALE)).round() as usize)
            .collect::<Vec<_>>()
    };
    assert_eq!(tiles(2, Beat::None), [FULL_HEART, FULL_HEART, EMPTY_HEART, EMPTY_HEART]);
    assert_eq!(tiles(3, Beat::Up), [FULL_HEART, FULL_HEART, BIG_HEART, EMPTY_HEART]);
    assert_eq!(tiles(1, Beat::Down), [FULL_HEART, BROKEN_HEART, EMPTY_HEART, EMPTY_HEART]);
    assert_eq!(tiles(0, Beat::Down), [BROKEN_HEART, EMPTY_HEART, EMPTY_HEART, EMPTY_HEART]);
    assert_eq!(tiles(4, Beat::Up), [FULL_HEART, FULL_HEART, FULL_HEART, BIG_HEART, TAG_AT]);
}

// The pretended game ------------------------------------------------------------------------------

static STATUS: AtomicI32 = AtomicI32::new(OK);
static IN_DICT: AtomicBool = AtomicBool::new(true);
static REFUSE_DRAW: AtomicBool = AtomicBool::new(false);
static KNOWS_VISE: AtomicBool = AtomicBool::new(true);
/// VISE 0.9.8 or later.
static IS_098: AtomicBool = AtomicBool::new(true);
static ASPECT: AtomicU32 = AtomicU32::new(0);
/// Units to a metre, and where the middle of the camera looks along x.
static METRE: AtomicU32 = AtomicU32::new(0);
static LOOK_X: AtomicU32 = AtomicU32::new(0);
static HEADS: AtomicBool = AtomicBool::new(true);
static FRAME: AtomicU32 = AtomicU32::new(1);
static TAKEN: AtomicU32 = AtomicU32::new(0);
static GIVEN_BACK: AtomicU32 = AtomicU32::new(0);
static CALL: Mutex<(u64, Vec<u64>)> = Mutex::new((0, Vec::new()));
static DRAWN: Mutex<Vec<Vec<u64>>> = Mutex::new(Vec::new());
static SAID: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());
static NOTIFIED: Mutex<Vec<(String, String, u64)>> = Mutex::new(Vec::new());
static FACE_IS_ROUND: AtomicBool = AtomicBool::new(false);
static PHONE_TAKES: AtomicBool = AtomicBool::new(true);
static CLEARED: AtomicU32 = AtomicU32::new(0);
/// What the game does with rows asked for: 0 is drawn, `None` nothing.
static GAME_ROWS: Mutex<Option<u8>> = Mutex::new(Some(0));

/// The clock given to our scripts, and what VISE has: until when the game may be drawing each picture.
static CLOCK: AtomicU64 = AtomicU64::new(0);
static IN_VISE: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
/// The name and the time of each picture taken; the key, the time and the answer of each one asked to be given back.
static PUTS: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());
static BACK: Mutex<Vec<(u64, u64, i32)>> = Mutex::new(Vec::new());
static BACK_STATUS: AtomicI32 = AtomicI32::new(OK);

/// The game is done with this picture, or VISE does not have it.
fn game_is_done_with(key: u64) -> bool {
    let now = CLOCK.load(Ordering::Relaxed);
    IN_VISE.lock().unwrap().iter().all(|p| p.0 != key || now >= p.1)
}
fn in_use(key: u64, ms: u64) {
    let until = CLOCK.load(Ordering::Relaxed) + ms;
    IN_VISE.lock().unwrap().iter_mut().filter(|p| p.0 == key).for_each(|p| p.1 = until);
}

fn setf(a: &AtomicU32, v: f32) {
    a.store(v.to_bits(), Ordering::Relaxed);
}
fn getf(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}

unsafe extern "C" fn put(_: *mut c_void, name: *const i8, w: u32, h: u32, px: *const u8, len: usize, key: *mut u64) -> i32 {
    assert_eq!(len, (w * h * 4) as usize);
    if unsafe { CStr::from_ptr(name) }.to_bytes().starts_with(b"visf.face.") {
        FACE_IS_ROUND.store(crate::round_faces::alpha_is_a_circle(unsafe { std::slice::from_raw_parts(px, len) }), Ordering::Relaxed);
    }
    assert!(w <= 4_096 && h <= 4_096);
    let s = STATUS.load(Ordering::Relaxed);
    if s == OK {
        TAKEN.fetch_add(1, Ordering::Relaxed);
        let name = unsafe { CStr::from_ptr(name) }.to_str().unwrap();
        let k = key_of(name);
        assert!(game_is_done_with(k), "{name} is replaced while the game may draw it");
        let mut v = IN_VISE.lock().unwrap();
        v.retain(|p| p.0 != k);
        v.push((k, 0));
        PUTS.lock().unwrap().push((name.to_owned(), CLOCK.load(Ordering::Relaxed)));
        unsafe { *key = k };
    }
    s
}
unsafe extern "C" fn release(_: *mut c_void, key: u64) -> i32 {
    assert!(IN_VISE.lock().unwrap().iter().any(|p| p.0 == key), "{key:#x} is not in VISE: given back twice");
    assert!(game_is_done_with(key), "{key:#x} is given back while the game may draw it");
    let s = BACK_STATUS.load(Ordering::Relaxed);
    BACK.lock().unwrap().push((key, CLOCK.load(Ordering::Relaxed), s));
    if s == OK {
        IN_VISE.lock().unwrap().retain(|p| p.0 != key);
        GIVEN_BACK.fetch_add(1, Ordering::Relaxed);
    }
    s
}
fn key_of(name: &str) -> u64 {
    0x1000_0000 + u64::from(joaat32(name))
}
unsafe extern "C" fn register(_: *mut c_void, _: unsafe extern "C" fn()) {}
unsafe extern "C" fn wait(_: u32) {}
unsafe extern "C" fn init(h: u64) {
    assert!(TALK.try_lock().is_ok(), "the game is called with the lock held");
    *CALL.lock().unwrap() = (h, Vec::new());
}
unsafe extern "C" fn push(v: u64) {
    CALL.lock().unwrap().1.push(v);
}
unsafe extern "C" fn call() -> *mut u64 {
    static ANSWER: AtomicU64 = AtomicU64::new(0);
    let (h, args) = CALL.lock().unwrap().clone();
    let v = match h {
        N_FRAME => u64::from(FRAME.load(Ordering::Relaxed)),
        N_ASPECT => u64::from(ASPECT.load(Ordering::Relaxed)),
        N_IN_DICT => u64::from(IN_DICT.load(Ordering::Relaxed)),
        N_W2S => {
            let (x, y) = (f32::from_bits(args[0] as u32), f32::from_bits((args[0] >> 32) as u32));
            let z = f32::from_bits(args[1] as u32);
            let _ = y;
            let sx = 0.5 + (x - getf(&LOOK_X)) * getf(&METRE) / (1_080.0 * getf(&ASPECT));
            let sy = 0.4 - (z - 6.7) * getf(&METRE) / 1_080.0;
            assert!(args[2] % 8 == 0 && args[3] % 8 == 0);
            unsafe {
                (args[2] as *mut f32).write(sx);
                (args[3] as *mut f32).write(sy);
            }
            u64::from((0.0..=1.0).contains(&sx))
        }
        N_DRAW if REFUSE_DRAW.load(Ordering::Relaxed) => return std::ptr::null_mut(),
        N_DRAW => {
            assert_eq!(args.len(), 15);
            assert!(IN_VISE.lock().unwrap().iter().any(|p| p.0 == args[0]), "drawn, and VISE does not have it");
            in_use(args[0], 300);
            DRAWN.lock().unwrap().push(args);
            0
        }
        N_VISE_SAY => {
            let t = unsafe { CStr::from_ptr(args[0] as *const i8) }.to_str().unwrap().to_owned();
            assert!(t.len() < 512 && args[1] <= VISE_MAX_MS);
            SAID.lock().unwrap().push((t, args[1]));
            77
        }
        N_VISE_CLEAR => {
            assert_eq!(args, [77]);
            u64::from(CLEARED.fetch_add(1, Ordering::Relaxed))
        }
        // VISE::_PHONE_NOTIFY
        0x5649_5345_5048_4E31 => {
            let t = |i: usize| unsafe { CStr::from_ptr(args[i] as *const i8) }.to_str().unwrap().to_owned();
            assert!(args.len() == 7 && args[0] == u64::from(joaat32(&t(1))) && args[4] == 1);
            let takes = PHONE_TAKES.load(Ordering::Relaxed);
            if takes {
                in_use(args[5], args[6]);
                NOTIFIED.lock().unwrap().push((t(1), t(3), args[5]));
            }
            u64::from(takes)
        }
        _ => panic!("unknown call {h:#x}"),
    };
    ANSWER.store(v, Ordering::Relaxed);
    ANSWER.as_ptr()
}
unsafe extern "C" fn exists(h: u64) -> u8 {
    if h == 0x5649_5345_4750_5332 {
        return u8::from(IS_098.load(Ordering::Relaxed));
    }
    u8::from(!matches!(h, N_VISE_SAY | N_VISE_CLEAR) || KNOWS_VISE.load(Ordering::Relaxed))
}
extern "C" fn head(ped: usize, tag: u32, out: *mut [f32; 4]) -> u8 {
    assert_eq!(tag, HEAD_BONE);
    let p = entity_world_pos(ped).unwrap();
    unsafe { *out = [p.x, p.y, p.z + 1.7, 0.0] };
    u8::from(HEADS.load(Ordering::Relaxed))
}

/// What is on the screen.
#[derive(Debug, Default, PartialEq, Clone)]
struct Screen {
    hearts: usize,
    icons: Vec<usize>,
    texts: usize,
    line: bool,
    rows: Vec<String>,
    /// Left edge of the first icon, as a share of the screen.
    x: f32,
}

struct World {
    t: u64,
    input: Input,
}

impl World {
    fn new() -> Self {
        sim_prompts::install();
        sim::set_pos(1, 2.0);
        sim::plant(RVA_GET_ENTITY_BONE_POS, head as *const () as usize);
        crate::vise_phone::set_picture_api(Some(put));
        crate::vise_phone::set_picture_release(Some(release));
        sprite::sim_hook(Some(Hook { register, wait, init, push, call, exists }));
        setf(&ASPECT, 16.0 / 9.0);
        setf(&METRE, 260.0);
        setf(&LOOK_X, 2.0);
        // Never back: the clock of the game does not either.
        let mut w = Self { t: 100_000 + STEPPED.load(Ordering::Relaxed), input: Input { front: true, ..Input::default() } };
        w.device(false);
        w
    }
    fn device(&mut self, pad: bool) {
        self.input.kbm = !pad;
        crate::ACTIVE_INPUT_KBM.store(!pad, Ordering::Relaxed);
    }
    /// The pictures are painted on a thread of their own.
    fn painted(&self) {
        for _ in 0..2_000 {
            {
                let mut t = talk();
                if (0..3).all(|i| t.pic(i).seq == 0 || t.pic(i).failed || t.pic(i).painted.is_some() || t.pic(i).fresh) {
                    return;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        panic!("never painted");
    }
    /// One frame of 20 ms: the mod's tick, the rows under the lock, the game's answer to them, our script.
    fn frame(&mut self) -> Screen {
        self.t += 20;
        FRAME.fetch_add(1, Ordering::Relaxed);
        DRAWN.lock().unwrap().clear();
        CLOCK.store(self.t, Ordering::Relaxed);
        tick_frame(self.t, self.input);
        if has_work(self.t) {
            pump_locked(self.t);
        }
        if let Some(why) = *GAME_ROWS.lock().unwrap() {
            sim_prompts::decide_talk(why);
        }
        script_step(self.t);
        self.see()
    }
    fn see(&self) -> Screen {
        let mut s = Screen { rows: sim_prompts::talk().into_iter().map(|r| r.0).collect(), ..Screen::default() };
        let marks = key_of(NAMES[MARKS].1);
        let marks_w = talk().marks.held.map_or(1, |h| h.1.0) as f32;
        for d in DRAWN.lock().unwrap().iter() {
            let f = |i: usize| f32::from_bits(d[i] as u32);
            if d[0] == marks {
                let tile = (f(11) * marks_w / (MARK * SCALE)).round() as usize;
                if tile < FIRST_KEY {
                    s.hearts += 1;
                } else if tile < TAG_AT {
                    if s.icons.is_empty() {
                        s.x = f(2) - f(4) / 2.0;
                    }
                    s.icons.push(tile - FIRST_KEY);
                }
            } else if f(3) > 0.85 {
                s.line = true;
            } else {
                s.texts += 1;
            }
        }
        assert!(s.icons.is_empty() || s.rows.is_empty(), "two at once: {s:?}");
        s
    }
    fn run(&mut self, ms: u64) -> Screen {
        let mut s = self.see();
        for _ in 0..ms / 20 {
            s = self.frame();
        }
        s
    }
    /// Until something can be answered, or it is over.
    fn ready(&mut self) -> Screen {
        self.painted();
        self.run(700)
    }
    fn key(&mut self, i: usize, down: bool) {
        if self.input.kbm { self.input.keys[i] = down } else { self.input.pad[i] = down }
    }
    fn press(&mut self, i: usize) {
        self.key(i, true);
        self.frame();
        self.key(i, false);
        self.frame();
    }
}

fn person() -> crate::adult::Person {
    crate::adult::pin(sim::ped(1), "test").unwrap()
}

type Take = fn() -> Option<Answer>;
fn kitchen(c: KitchenChoice) -> Answer {
    match c {
        KitchenChoice::Bikini => Answer::Accept,
        KitchenChoice::Nude => Answer::Option,
        KitchenChoice::Decline => Answer::Leave,
    }
}
fn flirt_answer() -> Option<Answer> {
    native_ui::take_flirt_choice().map(|c| match c {
        FlirtApproach::Smooth => Answer::Accept,
        FlirtApproach::Bold => Answer::Option,
        FlirtApproach::WalkAway => Answer::Leave,
    })
}

/// Every question of the mod: how it opens, how its answer is read, and whether it may float.
fn all() -> Vec<(&'static str, fn(), Take, bool)> {
    vec![
        ("partner", || native_ui::open_partner_modal(person(), Some("Valeria"), false), || native_ui::take_choice().map(|c| kitchen(c.0)), true),
        ("Mandy", || native_ui::open_kitchen_choice_modal(person(), false), || native_ui::take_choice().map(|c| kitchen(c.0)), true),
        ("Mandy at home", || native_ui::open_kitchen_choice_modal(person(), true), || native_ui::take_choice().map(|c| kitchen(c.0)), true),
        ("crib", || native_ui::open_companion_crib_choice_modal(person(), "Valeria", false, false), || native_ui::take_choice().map(|c| kitchen(c.0)), true),
        ("focus", || native_ui::open_focus_modal(person(), "V"), || native_ui::take_focus_choice().map(kitchen), true),
        ("street", || native_ui::open_street_escort_modal(sim::ped(1), 150, 300), || native_ui::take_street_escort_choice().map(kitchen), true),
        ("flirt", || native_ui::open_flirt_choice_modal(sim::ped(1), false), flirt_answer, true),
        ("chat", || native_ui::open_flirt_chat_modal(sim::ped(1), 2, "\"Well?\"", "\"Hi there.\"", "\"No.\""), flirt_answer, true),
        ("offer", || native_ui::open_club_offer_modal(sim::ped(1), 100, 300), || native_ui::take_club_offer_choice().map(kitchen), true),
        ("couch", || native_ui::open_incall_couch_modal(sim::ped(1), "Bob", 300, false, 0), || native_ui::take_incall_couch_choice().map(kitchen), true),
        ("standing", || native_ui::open_incall_standing_modal(sim::ped(1), "Bob", 300, true, 90), || native_ui::take_incall_standing_choice().map(kitchen), true),
        ("clockin", || native_ui::open_club_clockin_modal("Club"), || native_ui::take_club_clockin_choice().map(kitchen), false),
        ("upsell", || native_ui::open_club_upsell_modal(300, "Strip"), || native_ui::take_club_upsell_choice().map(kitchen), false),
        ("listing", || native_ui::open_lucia_listing_modal("Offline"), || native_ui::take_lucia_listing_choice().map(kitchen), false),
    ]
}

#[test]
fn every_question_shows_three_answers_and_each_key_gives_its_own() {
    isolated("talk_ui::tests::every_question_shows_three_answers_and_each_key_gives_its_own", || {
        let mut w = World::new();
        for (name, open, take, float) in all() {
            for pad in [false, true] {
                for i in 0..3 {
                    w.device(pad);
                    open();
                    assert!(native_ui::is_modal_open(), "{name}");
                    let s = w.ready();
                    assert!(s.line, "{name}: the sentence");
                    assert_eq!(s.hearts, if name == "chat" { 4 } else { 0 }, "{name}: hearts only in the chat");
                    if float {
                        let first = if pad { 3 } else { 0 };
                        assert_eq!((s.icons.clone(), s.texts), (vec![first + 1, first, first + 2], 3), "{name}");
                        assert!(s.rows.is_empty());
                    } else {
                        assert_eq!(s.rows.len(), 3, "{name}");
                        assert!(s.icons.is_empty(), "{name}");
                    }
                    assert!(take().is_none(), "{name}: nothing pressed yet");
                    // The buttons are held back meanwhile, floating or not.
                    let (held, keys) = held_back(w.t);
                    if pad {
                        assert_eq!(held, gamepad::BTN_A | gamepad::BTN_X | gamepad::BTN_B);
                    } else {
                        assert_eq!((held, keys), (0, [Some(b'C' as i32), Some(b'R' as i32)]));
                    }
                    w.press(i);
                    assert_eq!(take(), Some(ANSWERS[i]), "{name} {i} pad={pad}");
                    assert!(take().is_none() && !native_ui::is_modal_open(), "{name}: only once");
                    let s = w.run(1_000);
                    assert!(s.rows.is_empty() && s.icons.is_empty() && !s.line, "{name}: {s:?}");
                    assert_eq!(held_back(w.t), (0, [None; 2]), "{name}: the keys are the game's again");
                }
            }
        }
        // VISE has its pictures back.
        w.run(3_000);
        assert_eq!((0..3).filter(|&i| talk().pic(i).held.is_some()).count(), 0);
        assert!(TAKEN.load(Ordering::Relaxed) > 70 && GIVEN_BACK.load(Ordering::Relaxed) >= 3);
    });
}

#[test]
fn the_games_own_rows_answer_too() {
    isolated("talk_ui::tests::the_games_own_rows_answer_too", || {
        let mut w = World::new();
        for (row, want) in [(0, Answer::Option), (1, Answer::Accept), (2, Answer::Leave)] {
            native_ui::open_club_clockin_modal("Club");
            assert_eq!(w.ready().rows, ["Clock In (Keep Current Outfit)", "Clock In (Stage Lingerie)", "Not Now"]);
            sim_prompts::press_talk(row, true);
            w.frame();
            sim_prompts::press_talk(row, false);
            assert_eq!(native_ui::take_club_clockin_choice().map(kitchen), Some(want));
            w.run(400);
        }
    });
}

#[test]
fn backspace_leaves_as_well() {
    let i = Input::read(|k| k == VK_BACK, |_| false, true, true);
    assert_eq!(i.keys, [false, false, true]);
    assert_eq!(Input::read(|k| k == b'R' as i32, |_| false, true, true).keys, [false, false, true]);
    assert_eq!(Input::read(|_| false, |b| b == gamepad::BTN_X, false, true).pad, [false, true, false]);
}

#[test]
fn a_held_key_answers_once_and_only_what_was_seen() {
    isolated("talk_ui::tests::a_held_key_answers_once_and_only_what_was_seen", || {
        let mut w = World::new();
        let round = |ped| native_ui::open_flirt_chat_modal(ped, 2, "\"Well?\"", "\"Hi there.\"", "\"No.\"");
        // Down since before it opened: that is no answer.
        w.key(0, true);
        round(sim::ped(1));
        w.ready();
        assert!(native_ui::is_modal_open());
        w.key(0, false);
        w.frame();
        w.key(0, true);
        w.frame();
        assert_eq!(flirt_answer(), Some(Answer::Accept));
        // Still down in the next round.
        round(sim::ped(1));
        w.ready();
        assert!(native_ui::is_modal_open() && flirt_answer().is_none());
        w.key(0, false);
        w.frame();
        // Two in the same frame: one answer.
        w.input.keys = [true, true, false];
        w.frame();
        assert_eq!(flirt_answer(), Some(Answer::Accept));
        w.input.keys = [false; 3];
        w.run(200);
        assert!(flirt_answer().is_none() && !native_ui::is_modal_open());
        // Pressed while nothing is up yet.
        round(sim::ped(1));
        w.press(1);
        assert!(flirt_answer().is_none() && native_ui::is_modal_open());
    });
}

#[test]
fn the_icons_follow_the_device_in_use() {
    isolated("talk_ui::tests::the_icons_follow_the_device_in_use", || {
        let mut w = World::new();
        for list in [false, true] {
            if list { native_ui::open_club_clockin_modal("C") } else { native_ui::open_focus_modal(person(), "V") }
            w.ready();
            let before = sim_prompts::talk();
            w.device(true);
            w.run(100);
            assert!(list || w.see().icons == [1, 0, 2], "not for a touch of the stick");
            w.input.pad[0] = true;
            let s = w.run(500);
            assert!(native_ui::is_modal_open(), "the press that changed the device is no answer");
            if list {
                assert_eq!(s.rows.len(), 3);
                assert_ne!(sim_prompts::talk(), before, "other controls");
            } else {
                assert_eq!(s.icons, [4, 3, 5]);
            }
            // The keyboard says nothing now.
            w.input.keys[1] = true;
            w.frame();
            w.input.keys[1] = false;
            assert!(native_ui::is_modal_open());
            w.input.pad[0] = false;
            w.frame();
            w.press(0);
            assert!(!native_ui::is_modal_open());
            w.device(false);
            w.run(400);
        }
    });
}

#[test]
fn goes_to_the_rows_and_back_without_both() {
    isolated("talk_ui::tests::goes_to_the_rows_and_back_without_both", || {
        let mut w = World::new();
        type Set = fn(bool);
        let cases: [(&str, Set); 5] = [
            ("off the screen", |on| setf(&LOOK_X, if on { 9.0 } else { 2.0 })),
            ("too close", |on| setf(&METRE, if on { 800.0 } else { 260.0 })),
            ("the phone", sim::set_phone),
            ("he sits in a car", |on| sim::set_in_car(0, on)),
            ("no head", |on| HEADS.store(!on, Ordering::Relaxed)),
        ];
        for (name, set) in cases {
            native_ui::open_focus_modal(person(), "V");
            assert_eq!(w.ready().icons.len(), 3, "{name}");
            // A moment of it changes nothing.
            set(true);
            w.run(140);
            set(false);
            assert_eq!(w.run(60).icons.len(), 3, "{name}: no jump");
            set(true);
            // `see` checks in every frame that they are never both there.
            let s = w.run(800);
            assert_eq!((s.icons.len(), s.rows.len(), s.line), (0, 3, true), "{name}");
            set(false);
            assert!(w.run(500).icons.is_empty(), "{name}: not back at once");
            let s = w.run(800);
            assert_eq!((s.icons.len(), s.rows.len()), (3, 0), "{name}");
            // The key held while they move is not counted.
            w.key(2, true);
            w.frame();
            assert_eq!(native_ui::take_focus_choice(), Some(KitchenChoice::Decline), "{name}");
            w.key(2, false);
            w.run(400);
        }
        // Held through the change: neither the old place nor the new one takes it.
        native_ui::open_focus_modal(person(), "V");
        w.ready();
        setf(&LOOK_X, 9.0);
        w.run(300);
        w.key(1, true);
        w.run(800);
        assert!(native_ui::is_modal_open() && native_ui::take_focus_choice().is_none());
    });
}

/// A question about her, with one thing broken.
fn spoiled(spoil: fn(), check: fn(&mut World, Screen)) {
    let mut w = World::new();
    spoil();
    native_ui::open_flirt_choice_modal(sim::ped(1), false);
    w.painted();
    let s = w.run(2_600);
    check(&mut w, s);
}
/// The three answers are the game's rows, and they work.
fn rows_answer(w: &mut World, s: Screen) {
    assert_eq!((s.rows.len(), s.icons.len()), (3, 0), "{s:?}");
    w.press(1);
    assert_eq!(flirt_answer(), Some(Answer::Option));
}

#[test]
fn rows_and_vises_subtitle_without_a_picture() {
    isolated("talk_ui::tests::rows_and_vises_subtitle_without_a_picture", || {
        for (i, spoil) in [
            (|| STATUS.store(sprite::FULL, Ordering::Relaxed)) as fn(),
            || {
                STATUS.store(OK, Ordering::Relaxed);
                IN_DICT.store(false, Ordering::Relaxed)
            },
            || {
                IN_DICT.store(true, Ordering::Relaxed);
                STATUS.store(UNAVAILABLE, Ordering::Relaxed)
            },
        ]
        .into_iter()
        .enumerate()
        {
            SAID.lock().unwrap().clear();
            spoiled(spoil, rows_answer);
            let said = SAID.lock().unwrap().clone();
            assert_eq!(said.len(), 1, "{i}: once");
            assert!(said[0].0.starts_with("You catch her eye"));
            let mut w = World::new();
            w.run(200);
            assert_eq!(CLEARED.load(Ordering::Relaxed), i as u32 + 1, "taken away with the question");
        }
    });
}
#[test]
fn rows_and_the_bar_without_vises_subtitle() {
    isolated("talk_ui::tests::rows_and_the_bar_without_vises_subtitle", || {
        sim::bar::plant();
        sim::bar::game_sets("Meet Mandy");
        spoiled(
            || {
                STATUS.store(sprite::FULL, Ordering::Relaxed);
                KNOWS_VISE.store(false, Ordering::Relaxed);
            },
            |w, s| {
                assert!(sim::bar::now().unwrap().starts_with("You catch her eye"));
                rows_answer(w, s);
                w.run(200);
                assert_eq!((sim::bar::now().as_deref(), sim::bar::saved().as_str()), (Some("Meet Mandy"), "Meet Mandy"));
            },
        );
    });
}
#[test]
fn rows_without_our_script() {
    isolated("talk_ui::tests::rows_without_our_script", || {
        sprite::sim_hook(None);
        let mut w = World::new();
        sprite::sim_hook(None);
        native_ui::open_flirt_choice_modal(sim::ped(1), false);
        w.painted();
        let s = w.run(1_000);
        rows_answer(&mut w, s);
    });
}
#[test]
fn rows_when_the_game_refuses_to_draw() {
    isolated("talk_ui::tests::rows_when_the_game_refuses_to_draw", || {
        spoiled(|| REFUSE_DRAW.store(true, Ordering::Relaxed), rows_answer);
    });
}
#[test]
fn draws_the_list_when_the_game_does_not() {
    isolated("talk_ui::tests::draws_the_list_when_the_game_does_not", || {
        let mut w = World::new();
        for why in [Some(1), None] {
            *GAME_ROWS.lock().unwrap() = why;
            native_ui::open_club_clockin_modal("Club");
            w.painted();
            // Not one key counts before they are seen.
            w.run(900);
            w.press(0);
            assert!(native_ui::take_club_clockin_choice().is_none());
            let s = w.run(900);
            assert_eq!((s.icons, s.rows.len(), s.line), (vec![1, 0, 2], 0, true));
            assert!(s.x > 0.7, "bottom right: {}", s.x);
            // The phone is there: beside it.
            sim::set_phone(true);
            assert!(w.run(100).x < 0.75);
            sim::set_phone(false);
            w.press(2);
            assert_eq!(native_ui::take_club_clockin_choice(), Some(KitchenChoice::Decline));
            w.run(400);
        }
    });
}

#[test]
fn ends_by_itself_when_nothing_can_be_shown() {
    isolated("talk_ui::tests::ends_by_itself_when_nothing_can_be_shown", || {
        let mut w = World::new();
        STATUS.store(sprite::FULL, Ordering::Relaxed);
        *GAME_ROWS.lock().unwrap() = Some(1);
        for (name, open, take, _) in all() {
            open();
            w.painted();
            let begun = w.t;
            while native_ui::is_modal_open() && w.t < begun + 10_000 {
                w.frame();
                // Whatever he presses means nothing: he sees nothing.
                w.input.keys = [w.t % 200 < 100; 3];
            }
            w.input.keys = [false; 3];
            assert!(w.t - begun <= 2_500, "{name}: {} ms", w.t - begun);
            assert_eq!(native_ui::take_flirt_not_shown(), matches!(name, "flirt" | "chat"), "{name}");
            // Not Now, but for the listing, whose third answer takes her off line, and the chat.
            assert_eq!(take(), (!matches!(name, "flirt" | "chat" | "listing")).then_some(Answer::Leave), "{name}");
            let s = w.run(300);
            assert!(s.rows.is_empty() && s.icons.is_empty());
            assert_eq!(held_back(w.t), (0, [None; 2]));
        }
    });
}

#[test]
fn waits_while_it_cannot_be_seen() {
    isolated("talk_ui::tests::waits_while_it_cannot_be_seen", || {
        let mut w = World::new();
        type Set = fn(&mut World, bool);
        let cases: [(&str, Set); 2] = [("paused", |_, on| sim::set_paused(on)), ("another window", |w, on| w.input.front = !on)];
        for (name, set) in cases {
            native_ui::open_club_clockin_modal("Club");
            w.ready();
            set(&mut w, true);
            // The game takes the rows down, for as long as it likes.
            *GAME_ROWS.lock().unwrap() = Some(1);
            w.run(20_000);
            assert!(native_ui::is_modal_open(), "{name}");
            w.press(0);
            assert!(native_ui::take_club_clockin_choice().is_none(), "{name}");
            set(&mut w, false);
            *GAME_ROWS.lock().unwrap() = Some(0);
            w.run(500);
            w.press(0);
            assert_eq!(native_ui::take_club_clockin_choice(), Some(KitchenChoice::Bikini), "{name}");
            w.run(400);
        }
    });
}

#[test]
fn says_things_for_their_time_and_once() {
    isolated("talk_ui::tests::says_things_for_their_time_and_once", || {
        let mut w = World::new();
        let words = |ped, hearts| Say { ped, line: "She smiles. That landed.".into(), accent: true, ms: 2_500, hearts, must_tell: true };
        say(words(sim::ped(1), Some((3, Beat::Up))));
        w.painted();
        let s = w.run(200);
        assert!(s.line && s.hearts == 4 && s.icons.is_empty() && s.rows.is_empty());
        assert!(w.run(2_000).line);
        assert!(!w.run(700).line && talk().say.is_none());
        // While a photo for Strangers is taken it is not there, and has all its time afterwards.
        say(words(0, None));
        w.painted();
        crate::strangers_photo::sim_busy(true);
        assert!(!w.run(5_000).line);
        crate::strangers_photo::sim_busy(false);
        assert!(w.run(200).line && w.run(2_000).line);
        w.run(700);
        // The next question takes its place at once.
        say(words(0, None));
        w.painted();
        w.run(100);
        native_ui::open_flirt_chat_modal(sim::ped(1), 3, "\"Well?\"", "a", "b");
        assert!(talk().say.is_none());
        assert_eq!(w.ready().icons.len(), 3);
        w.press(2);
        // It cannot be drawn: a small line is asked for, once.
        w.run(400);
        STATUS.store(sprite::FULL, Ordering::Relaxed);
        KNOWS_VISE.store(false, Ordering::Relaxed);
        crate::notices::sim_take();
        say(words(0, None));
        w.painted();
        w.run(4_000);
        assert_eq!(crate::notices::sim_take(), ["She smiles. That landed."]);
        assert!(talk().say.is_none());
    });
}

#[test]
fn nobody_deciding_nothing_drawn() {
    isolated("talk_ui::tests::nobody_deciding_nothing_drawn", || {
        let mut w = World::new();
        native_ui::open_focus_modal(person(), "V");
        assert_eq!(w.ready().icons.len(), 3);
        // The mod's tick is gone.
        for i in 0..60 {
            w.t += 20;
            FRAME.fetch_add(1, Ordering::Relaxed);
            DRAWN.lock().unwrap().clear();
            script_step(w.t);
            assert!(i < 27 || DRAWN.lock().unwrap().is_empty(), "{i}");
        }
        assert_eq!(held_back(w.t), (0, [None; 2]));
        // Switched off: gone, and "Not Now".
        native_ui::drop_question("test");
        assert!(!native_ui::is_modal_open());
        assert_eq!(native_ui::take_focus_choice(), Some(KitchenChoice::Decline));
    });
}

#[test]
fn she_is_gone_and_somebody_else_is_there() {
    isolated("talk_ui::tests::she_is_gone_and_somebody_else_is_there", || {
        let mut w = World::new();
        native_ui::open_street_escort_modal(sim::ped(1), 100, 200);
        assert_eq!(w.ready().icons.len(), 3);
        sim::reuse_slot(1);
        let s = w.run(2_000);
        assert_eq!((s.icons.len(), s.rows.len()), (0, 3), "not beside another one");
    });
}

// The chat, with flirt.rs -------------------------------------------------------------------------

#[test]
fn both_replies_of_the_chat_on_both_devices() {
    isolated("talk_ui::tests::both_replies_of_the_chat_on_both_devices", || {
        let mut w = World::new();
        for right_is_accept in [false, true] {
            for pad in [false, true] {
                for i in 0..2 {
                    w.device(pad);
                    crate::flirt::sim_chat(right_is_accept, 2);
                    let a = sim_asked().unwrap();
                    assert_eq!((a.hearts, a.options[2].as_str()), (Some(2), "Walk Away"));
                    let s = w.ready();
                    assert_eq!((s.hearts, s.icons.len()), (4, 3));
                    w.press(i);
                    let right = (i == 0) == right_is_accept;
                    // The words are in the place of their key: the one that is pressed is the one that counts.
                    assert_eq!(crate::flirt::sim_answer(), Some(if right { 3 } else { 1 }), "{right_is_accept} {pad} {i}");
                    w.run(300);
                }
            }
        }
    });
}

#[test]
fn a_chat_that_cannot_be_shown_is_no_no() {
    isolated("talk_ui::tests::a_chat_that_cannot_be_shown_is_no_no", || {
        let mut w = World::new();
        STATUS.store(sprite::FULL, Ordering::Relaxed);
        *GAME_ROWS.lock().unwrap() = Some(1);
        crate::flirt::sim_chat(true, 2);
        w.painted();
        w.run(3_000);
        crate::notices::sim_take();
        unsafe { crate::flirt::pump_script_thread_locked(50_000) };
        assert_eq!(crate::flirt::sim_phase(), "idle");
        assert!(!crate::flirt::sim_waits(sim::ped(1)), "she may be talked to again at once");
        assert_eq!(crate::notices::sim_take(), ["The talk can't be shown right now."]);
        // He walks away from one he can see: that waits, as always.
        STATUS.store(OK, Ordering::Relaxed);
        *GAME_ROWS.lock().unwrap() = Some(0);
        crate::flirt::sim_chat(true, 2);
        assert_eq!(w.ready().icons.len(), 3, "a failure before does not last");
        w.press(2);
        unsafe { crate::flirt::pump_script_thread_locked(60_000) };
        assert_eq!(crate::flirt::sim_phase(), "idle");
        assert!(crate::flirt::sim_waits(sim::ped(1)));
    });
}

// The old box -------------------------------------------------------------------------------------

#[test]
fn nothing_opens_the_old_box() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for f in std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()) {
        let name = f.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".rs") || name == "undress.rs" || name == "talk_ui_tests.rs" {
            continue;
        }
        let text = std::fs::read_to_string(&f).unwrap();
        for old in ["request_open_modal(", "ModalCmd::Open"] {
            assert!(!text.contains(old), "{name}: {old}");
        }
    }
}

// Pictures to compare with the drawings -----------------------------------------------------------

/// With VISF_SHOTS=<folder>: what the player sees, over a plain background.
#[test]
fn sample_pictures() {
    let Ok(dir) = std::env::var("VISF_SHOTS") else { return };
    let marks = paint_marks().unwrap();
    let shot = |name: &str, w: f32, line: &str, accent: bool, opts: Option<[&str; 3]>, hearts: Option<(u8, Beat)>, pad: bool, list: bool| {
        // What somebody says is known with its quotes.
        let own = |t: &str| {
            let said = format!("\"{t}\"");
            let there = painted(&said);
            plain(&if there == said { painted(t) } else { there })
        };
        let p = paint(&Words { line: painted(line), accent, name: None, options: opts.map(|o| o.map(own)), size: text_size() as u8, side: None, lang: 0 }).unwrap();
        let (iw, ih) = (w as usize, 1_080usize);
        let mut rgb: Vec<u8> = (0..iw * ih).flat_map(|i| { let y = (i / iw) as f32 / 1_080.0; [(70.0 + 70.0 * y) as u8, (60.0 + 30.0 * y) as u8, (90.0 - 20.0 * y) as u8] }).collect();
        let v = View { w, head: (w * 0.56, 440.0), metre: 300.0, him: Some(w * 0.40), hearts: hearts.is_some(), line_top: 1_080.0 - LINE_BOTTOM - (p.at.line.h / SCALE - EDGE * 2.0) };
        let mut draws: Vec<(bool, Sprite)> = Vec::new();
        if let Some(h) = hearts {
            draws.extend(heart_sprites(w, h, (marks.w, marks.h), marks.at.line, v.head.0, hearts_bottom(&v)).into_iter().map(|s| (true, s)));
        }
        if opts.is_some() {
            let size = block_size(&p.at);
            let at = if list { (w - 54.0 - size.0, 1_080.0 - 236.0 - size.1) } else { let q = place(&v, size, None, false).unwrap(); (q.0, q.1) };
            draws.extend(answer_sprites(w, &p.at, (p.w, p.h), (marks.w, marks.h), pad, at, list));
        }
        draws.push((false, sprite_at(w, p.at.line, (p.w, p.h), (w - p.at.line.w / SCALE) / 2.0, v.line_top - EDGE)));
        // Her head, for the distances.
        for y in 0..ih {
            for x in 0..iw {
                let d = ((x as f32 - v.head.0) / 34.0).hypot((y as f32 - v.head.1) / 42.0);
                if d < 1.0 {
                    rgb[(y * iw + x) * 3..][..3].copy_from_slice(&[196, 150, 120]);
                }
            }
        }
        for (is_mark, s) in draws {
            let (px, pw, ph) = if is_mark { (&marks.rgba, marks.w, marks.h) } else { (&p.rgba, p.w, p.h) };
            let [cx, cy, sw, sh] = s.at;
            let (x0, y0, sw, sh) = ((cx - sw / 2.0) * w, (cy - sh / 2.0) * 1_080.0, sw * w, sh * 1_080.0);
            for y in y0.floor().max(0.0) as usize..((y0 + sh).ceil() as usize).min(ih) {
                for x in x0.floor().max(0.0) as usize..((x0 + sw).ceil() as usize).min(iw) {
                    // Four samples, as the screen's filter would.
                    for (ox, oy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                        let (u, v2) = ((x as f32 + ox - x0) / sw, (y as f32 + oy - y0) / sh);
                        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v2) {
                            continue;
                        }
                        let tx = ((s.uv[0] + (s.uv[2] - s.uv[0]) * u) * pw as f32) as usize;
                        let ty = ((s.uv[1] + (s.uv[3] - s.uv[1]) * v2) * ph as f32) as usize;
                        let c = &px[(ty.min(ph as usize - 1) * pw as usize + tx.min(pw as usize - 1)) * 4..][..4];
                        let a = f32::from(c[3]) / 255.0;
                        // An even share of each sample over what is there.
                        let k = 1.0 - (1.0 - a).powf(0.25);
                        for ch in 0..3 {
                            let o = &mut rgb[(y * iw + x) * 3 + ch];
                            *o = (f32::from(*o) * (1.0 - k) + f32::from(c[ch]) * k).round() as u8;
                        }
                    }
                }
            }
        }
        std::fs::write(format!("{dir}/{name}.png"), sprite::png(iw, ih, &rgb)).unwrap();
    };
    let long = ["I practiced this in the mirror. It went better there.", "You have great taste. You looked at me first.", "Walk Away"];
    shot("1-float", 1_920.0, "\"Okay, make me laugh. You've got one shot.\"", false, Some(long), Some((2, Beat::None)), false, false);
    shot("2-float-pad", 1_920.0, "\"Okay, make me laugh. You've got one shot.\"", false, Some(long), Some((3, Beat::None)), true, false);
    for i in 0..SIZES.len() {
        set_text_size(i);
        shot(&format!("8-size-{i}"), 1_920.0, "\"Okay, make me laugh. You've got one shot.\"", false, Some(long), Some((2, Beat::None)), false, false);
    }
    set_text_size(1);
    shot("3-right", 1_920.0, "She smiles. That landed.", true, None, Some((3, Beat::Up)), false, false);
    shot("4-wrong", 1_920.0, "She rolls her eyes. Wrong answer.", false, None, Some((1, Beat::Down)), false, false);
    shot("5-won", 1_920.0, "She laughs and takes your arm.", false, None, Some((4, Beat::Up)), false, false);
    shot("6-list", 1_920.0, CIGARS, false, Some(["Have Sex (Completely Nude)", "Have Sex (Her Bikini)", "Not Now"]), None, true, true);
    shot("7-ultrawide", 2_520.0, "What do you want to do with Valeria?", false, Some(["Send Home", "Spend Time", "Not Now"]), None, false, false);
}
