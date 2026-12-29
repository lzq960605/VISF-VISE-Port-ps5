use super::*;
use crate::sprite::png;

const JASON: Who = Who { name: "Jason", portrait: 1 };
const LUCIA: Who = Who { name: "Lucia", portrait: 2 };

fn drawn(from: Who, to: Who, text: &'static str, k: f32) -> Painted {
    paint_with(&Sent { from, to, text }, &None, &None, k).unwrap()
}

/// Left, top, right and bottom on the screen, in units.
fn edges(w: f32, s: &Sprite) -> [f32; 4] {
    let [x, y, sw, sh] = s.at;
    [(x - sw / 2.0) * w, (y - sh / 2.0) * 1_080.0, (x + sw / 2.0) * w, (y + sh / 2.0) * 1_080.0]
}

#[test]
fn it_is_typed_and_then_ticked() {
    let p = drawn(LUCIA, JASON, "Hey you there", 1.0);
    let at = |age| p.plan.sprites(1_920.0, age);
    // The balloon and to whom are there from the start.
    assert_eq!(at(0).len(), 2);
    let mut wide = 0.0;
    for ms in (0..13 * LETTER_MS).step_by(20) {
        let s = at(ms);
        assert!(s.len() <= 3);
        let w = s.get(2).map_or(0.0, |s| s.at[2]);
        assert!(w >= wide);
        wide = w;
    }
    // All of it, and the ticks only after that.
    let typed = at(13 * LETTER_MS);
    assert!(typed.len() == 3 && typed[2].at[2] >= wide);
    assert_eq!(at(13 * LETTER_MS + TICKS_MS).len(), 4);
    assert_eq!(show_ms("Hey you there"), 13 * LETTER_MS + STAY_MS);
    assert_eq!(show_ms(&"a".repeat(400)), TYPED_MS + STAY_MS);
}

#[test]
fn a_second_line_waits_for_the_first() {
    let text = "Come on up to my apartment \u{2014} door's unlocked. Bring cash ;)";
    let p = drawn(LUCIA, Who { name: "TipDollaz", portrait: 0 }, text, 1.0);
    assert_eq!(p.plan.lines.len(), 2);
    let full = |s: &Sprite, l: usize| (s.at[2] * 1_920.0 * SCALE - p.plan.lines[l].0.part.w).abs() < 0.6;
    let mut two = 0;
    for ms in 0..=TYPED_MS {
        let s = p.plan.sprites(1_920.0, ms);
        assert!(s.len() < 4 || full(&s[2], 0), "{ms}");
        two += usize::from(s.len() == 4);
    }
    assert!(two > 500);
    let s = p.plan.sprites(1_920.0, TYPED_MS);
    assert!(full(&s[2], 0) && full(&s[3], 1));
}

/// Everything that can be sent, in every size and on every screen: in its corner, and no part over another.
#[test]
fn it_fits_the_corner() {
    for sent in crate::phone::sim_sent() {
        for k in [0.75, 1.0, 1.25, 1.5] {
            let p = paint_with(&sent, &None, &None, k).unwrap();
            assert_eq!(p.rgba.len(), (p.w * p.h * 4) as usize);
            assert!(p.w <= 1_400 && p.h <= 1_400 && p.plan.lines.len() <= 4, "{sent:?} {}x{}", p.w, p.h);
            let mut parts: Vec<(f32, f32)> = [&p.plan.balloon, &p.plan.ticks, &p.plan.to].into_iter().chain(p.plan.lines.iter().map(|l| &l.0)).map(|q| (q.part.y, q.part.y + q.part.h)).collect();
            parts.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert!(parts.windows(2).all(|w| w[0].1 <= w[1].0) && parts.last().unwrap().1 <= p.h as f32, "{parts:?}");
            for w in [1_440.0, 1_920.0, 2_560.0, 3_840.0] {
                let s = p.plan.sprites(w, 60_000);
                assert_eq!(s.len(), p.plan.lines.len() + 3);
                let e: Vec<_> = s.iter().map(|s| edges(w, s)).collect();
                let (b, to) = (e[0], e[1]);
                assert!((to[2] - (w - RIGHT)).abs() < 0.6 && (b[2] - to[2]).abs() < 0.6 && (to[3] - (1_080.0 - BOTTOM)).abs() < 0.6);
                assert!(b[0] > w - 620.0 && b[1] > 700.0 && b[3] < to[1], "{sent:?} {k} {b:?}");
                for l in &e[2..] {
                    assert!(l[0] >= b[0] && l[1] >= b[1] && l[2] <= b[2] - TAIL * k && l[3] <= b[3], "{sent:?} {k} {l:?} {b:?}");
                }
                for s in &s {
                    assert!(s.uv.iter().all(|v| (0.0..=1.0).contains(v)));
                }
            }
        }
    }
}

#[test]
fn a_broken_face_is_the_figure() {
    let sent = Sent { from: JASON, to: LUCIA, text: "Hi" };
    let none = paint_with(&sent, &None, &None, 1.0).unwrap().rgba;
    let bad = Image { width: 9, height: 9, rgba: vec![1; 5] };
    assert!(paint_with(&sent, &Some(bad), &None, 1.0).unwrap().rgba == none);
    let red = Image { width: 256, height: 256, rgba: [255, 0, 0, 255].repeat(256 * 256) };
    assert!(paint_with(&sent, &Some(red), &None, 1.0).unwrap().rgba != none);
    assert!(paint_with(&Sent { text: "  ", ..sent }, &None, &None, 1.0).is_err());
}

// The sample --------------------------------------------------------------------------------------

/// A made-up round face: no picture of the game.
fn made_up(back: [f32; 3], skin: [f32; 3], hair: [f32; 3], long: bool) -> Image {
    let mut rgba = Vec::new();
    for i in 0..256 * 256 {
        let (x, y) = ((i % 256) as f32 / 128.0 - 1.0, (i / 256) as f32 / 128.0 - 1.0);
        let mut c = back;
        if long && x.abs() < 0.52 && y > -0.2 && y < 0.62 {
            c = hair;
        }
        if (x / 0.75).hypot((y - 1.05) / 0.5) < 1.0 {
            c = [70.0, 76.0, 92.0];
        }
        if (x / 0.38).hypot((y - 0.02) / 0.5) < 1.0 {
            c = skin;
        }
        if (x / 0.46).hypot((y + 0.22) / 0.42) < 1.0 && y < -0.18 {
            c = hair;
        }
        rgba.extend(c.map(|v| v as u8));
        rgba.push(if x.hypot(y) < 1.0 { 255 } else { 0 });
    }
    Image { width: 256, height: 256, rgba }
}

/// Lays the sprites over `screen` as the game would.
fn lay(screen: &mut [u8], p: &Painted, age: u64) {
    for s in p.plan.sprites(1_920.0, age) {
        let [l, t, r, b] = edges(1_920.0, &s);
        for y in t.floor() as usize..(b.ceil() as usize).min(1_080) {
            for x in l.floor() as usize..(r.ceil() as usize).min(1_920) {
                let (mut sum, mut all) = ([0.0f32; 3], 0.0f32);
                for i in 0..16 {
                    let (px, py) = (x as f32 + (i % 4) as f32 / 4.0 + 0.125, y as f32 + (i / 4) as f32 / 4.0 + 0.125);
                    if px < l || px >= r || py < t || py >= b {
                        continue;
                    }
                    let u = (s.uv[0] + (px - l) / (r - l) * (s.uv[2] - s.uv[0])) * p.w as f32;
                    let v = (s.uv[1] + (py - t) / (b - t) * (s.uv[3] - s.uv[1])) * p.h as f32;
                    let q = &p.rgba[((v as usize).min(p.h as usize - 1) * p.w as usize + (u as usize).min(p.w as usize - 1)) * 4..][..4];
                    let a = f32::from(q[3]) / 255.0;
                    (0..3).for_each(|c| sum[c] += f32::from(q[c]) * a);
                    all += a;
                }
                let at = &mut screen[(y * 1_920 + x) * 3..][..3];
                for c in 0..3 {
                    at[c] = (sum[c] / 16.0 + f32::from(at[c]) * (1.0 - all / 16.0)).round() as u8;
                }
            }
        }
    }
}

/// `VISF_TEST_OUT`: where the pictures go. They have no picture of the game in them.
#[test]
#[ignore = "writes sample pictures"]
fn samples() {
    let out = std::path::PathBuf::from(std::env::var_os("VISF_TEST_OUT").unwrap());
    let mut back = Vec::with_capacity(1_920 * 1_080 * 3);
    for y in 0..1_080 {
        for x in 0..1_920 {
            let (fx, fy) = (x as f32 / 1_920.0, y as f32 / 1_080.0);
            let floor = fy > 0.62 + 0.1 * fx;
            let c = if floor { [150.0, 146.0, 160.0] } else { [58.0 + 50.0 * fx, 44.0, 74.0 + 30.0 * (1.0 - fy)] };
            back.extend(c.map(|v: f32| (v * (0.8 + 0.3 * fy)) as u8));
        }
    }
    let jason = made_up([128.0, 142.0, 158.0], [214.0, 164.0, 132.0], [44.0, 40.0, 44.0], false);
    let lucia = made_up([244.0, 150.0, 178.0], [196.0, 140.0, 106.0], [48.0, 30.0, 32.0], true);
    let other = made_up([150.0, 190.0, 170.0], [226.0, 178.0, 148.0], [150.0, 96.0, 50.0], true);
    let mandy = Sent { from: JASON, to: Who { name: "Mandy", portrait: 0 }, text: "Want to come over to my place?" };
    let client = Sent { from: LUCIA, to: Who { name: "Devon", portrait: 0 }, text: "Come on up to my apartment \u{2014} door's unlocked. Bring cash ;)" };
    let shots = [
        ("1-typing", &mandy, &jason, Some(&other), 1.0, 700),
        ("2-sent", &mandy, &jason, Some(&other), 1.0, 9_000),
        ("lucia", &client, &lucia, None, 1.0, 9_000),
        ("small", &client, &lucia, None, 0.75, 9_000),
        ("large", &client, &lucia, None, 1.25, 9_000),
        ("very-large", &client, &lucia, None, 1.5, 9_000),
    ];
    for (name, sent, from, to, k, age) in shots {
        let copy = |i: &Image| Image { width: i.width, height: i.height, rgba: i.rgba.clone() };
        let p = paint_with(sent, &Some(copy(from)), &to.map(copy), k).unwrap();
        let mut screen = back.clone();
        lay(&mut screen, &p, age);
        std::fs::write(out.join(format!("{name}.png")), png(1_920, 1_080, &screen)).unwrap();
    }
    std::fs::write(out.join("empty.png"), png(1_920, 1_080, &back)).unwrap();
}
