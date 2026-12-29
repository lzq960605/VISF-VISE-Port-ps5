//! Fork: how a message the player sends looks on the screen: a light blue balloon at the bottom right with the round face
//! and the name of who writes, the words letter by letter, two ticks once they are all there, and under it to whom.
//! `notices.rs` says when. Here it is painted, once and whole, into one picture, and cut into the parts of each frame.
//!
//! Measured on a screenshot of the game's own; the letters are Windows'. Nothing of it is in the phone or in the save.

use crate::photos::Image;
use crate::sprite::{Canvas, Font, Ink, Part, Pen, SCALE, Sprite};
use crate::talk_ui::{pick, sprite_at, text_scale};

/// Somebody, with the picture the phone has of them.
#[derive(Clone, Copy, Debug)]
pub struct Who {
    pub name: &'static str,
    pub portrait: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Sent {
    pub from: Who,
    pub to: Who,
    /// What the chat shows as sent.
    pub text: &'static str,
}

/// Where everything is in the picture, and on the screen from the right end and the bottom of the whole.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    size: (u32, u32),
    balloon: Piece,
    ticks: Piece,
    to: Piece,
    /// Each line, with how wide it is after each letter.
    lines: Vec<(Piece, Vec<f32>)>,
}

/// A part of the picture and its left upper corner, in units, from the bottom right one of everything.
#[derive(Clone, Copy, Debug, Default)]
struct Piece {
    part: Part,
    x: f32,
    y: f32,
}

pub struct Painted {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    pub plan: Plan,
}

const LETTER_MS: u64 = 45;
/// However long it is.
const TYPED_MS: u64 = 2_500;
/// The ticks come a moment after the last letter, and all of it stays for so long after that letter.
const TICKS_MS: u64 = 250;
const STAY_MS: u64 = 3_000;

/// From the edges of the screen, whatever the size of the letters.
const RIGHT: f32 = 38.0;
const BOTTOM: f32 = 28.0;
const TEXT_W: f32 = 340.0;
const TAIL: f32 = 8.0;
const FACE: f32 = 32.0;
const LETTERS: f32 = 22.0;
const LINE: f32 = 29.5;
/// The round corners and the shape's own soft edge need no more than this between two parts.
const APART: f32 = 2.0;

const BLUE: [u8; 3] = [200, 211, 236];
const GREY: [u8; 3] = [232, 231, 237];
const DARK: [u8; 3] = [32, 34, 46];

fn typed_ms(letters: usize) -> u64 {
    (letters as u64 * LETTER_MS).min(TYPED_MS)
}

/// In the language of the mod.
fn painted(text: &str) -> std::borrow::Cow<'_, str> {
    crate::lang::text(crate::lang::Way::Painted, text)
}

/// From the first letter to the end.
pub fn show_ms(text: &str) -> u64 {
    typed_ms(painted(text).chars().count()) + STAY_MS
}

fn letters(size: f32, weight: i32) -> Font {
    if let Some(name) = crate::sprite::chinese_now() {
        return Font::new(name, size, weight);
    }
    static NAME: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    let names = ["Arial", "Liberation Sans", "Segoe UI", "Verdana"];
    Font::new(NAME.get_or_init(|| pick("what the player sends is", &names, LETTERS, 400)), size, weight)
}

pub fn paint(s: &Sent) -> Result<Painted, String> {
    paint_with(s, &crate::round_faces::image(s.from.name, s.from.portrait), &crate::round_faces::image(s.to.name, s.to.portrait), text_scale())
}

/// `k`: the size, 1 is "Normal". Without a face there is a figure.
fn paint_with(s: &Sent, from: &Option<Image>, to: &Option<Image>, k: f32) -> Result<Painted, String> {
    let u = |v: f32| v * k;
    let pen = Pen::new(&[letters(u(LETTERS), 400), letters(u(LETTERS), 700)])?;
    let (from_name, to_name) = (pen.ink(s.from.name, 1)?, pen.ink(s.to.name, 1)?);
    let mut lines: Vec<(String, Ink)> = Vec::new();
    let text = painted(s.text);
    for (gap, word) in crate::lang::words(&text) {
        let longer = lines.last().map(|l| format!("{}{}{word}", l.0, if gap { " " } else { "" }));
        match longer.map(|l| pen.ink(&l, 0).map(|i| (l, i))).transpose()? {
            Some((l, i)) if i.units() <= u(TEXT_W) => *lines.last_mut().ok_or("no line")? = (l, i),
            _ => lines.push((word.to_owned(), pen.ink(word, 0)?)),
        }
    }
    if lines.is_empty() {
        return Err("there are no words".into());
    }
    let text_w = lines.iter().map(|l| l.1.units()).fold(0.0, f32::max);
    let w = (text_w + u(37.0)).max(from_name.units() + u(66.0 + 24.0 + 32.0 + 16.0));
    let h = u(99.0) + u(LINE) * (lines.len() - 1) as f32;
    let to_w = to_name.units() + u(18.0 + 21.0 + 14.0 + 12.0 + FACE + 15.0);
    let (to_h, tail) = (u(48.0), u(TAIL));
    let line_h = lines[0].1.h as f32 / SCALE;
    let ticks = (u(34.0), u(20.0));
    let full_h = h + to_h + ticks.1 + lines.len() as f32 * (line_h + APART) + APART * 4.0;
    let mut cv = Canvas::new((w + tail).max(to_w) + APART, full_h);
    let part = |y: f32, w: f32, h: f32| Part { x: 0.0, y: (y * SCALE).round(), w: (w * SCALE).round(), h: (h * SCALE).round() };
    let mut plan = Plan { size: (cv.w as u32, cv.h as u32), ..Plan::default() };
    // The balloon starts at `left` and `top` from the corner of everything, whose end is that of its tail.
    let (left, top) = (-(w + tail), -(h + u(8.0) + to_h));

    let r = u(8.0);
    fill(&mut cv, 0.0, w + tail, h, BLUE, 0.93, |x, y| {
        let body = x <= w && {
            // The corner with the tail is not round.
            let sharp = x > w / 2.0 && y > h / 2.0;
            let (dx, dy) = (((x - w / 2.0).abs() - (w / 2.0 - r)).max(0.0), ((y - h / 2.0).abs() - (h / 2.0 - r)).max(0.0));
            sharp || dx.hypot(dy) <= r
        };
        body || (x > w && y > h - u(16.0) + (x - w) * 2.0)
    });
    face(&mut cv, from, u(32.0), u(32.0), u(FACE));
    cv.text(&from_name, u(66.0), u(32.0), DARK);
    plan.balloon = Piece { part: part(0.0, w + tail, h), x: left, y: top };
    let mut y = h + APART;

    let at = |x: f32, dy: f32| (u(x + 1.0), y + u(dy + 1.0));
    for x in [0.0, 13.0] {
        stroke(&mut cv, &[at(x + 1.0, 12.5), at(x + 5.5, 17.0), at(x + 18.0, 1.5)], u(2.4), DARK, 0.62);
    }
    plan.ticks = Piece { part: part(y, ticks.0, ticks.1), x: left + w - u(16.0) - ticks.0, y: top + u(32.0) - ticks.1 / 2.0 };
    y += ticks.1 + APART;

    fill(&mut cv, y, to_w, to_h, GREY, 0.95, |x, y| {
        let (dx, dy) = (((x - to_w / 2.0).abs() - (to_w / 2.0 - r)).max(0.0), ((y - to_h / 2.0).abs() - (to_h / 2.0 - r)).max(0.0));
        dx.hypot(dy) <= r
    });
    let mid = y + to_h / 2.0;
    stroke(&mut cv, &[(u(18.0), mid), (u(38.0), mid)], u(1.8), DARK, 0.6);
    stroke(&mut cv, &[(u(30.0), mid - u(8.0)), (u(38.0), mid), (u(30.0), mid + u(8.0))], u(1.8), DARK, 0.6);
    cv.text(&to_name, u(53.0), mid, DARK);
    face(&mut cv, to, to_w - u(15.0 + FACE / 2.0), mid, u(FACE));
    plan.to = Piece { part: part(y, to_w, to_h), x: -to_w, y: -to_h };
    y += to_h + APART;

    for (i, (text, ink)) in lines.iter().enumerate() {
        // From above: the letters are placed by whole pixels.
        cv.text(ink, 0.0, y + line_h / 2.0, DARK);
        let ends = text.char_indices().map(|(at, c)| pen.ink(&text[..at + c.len_utf8()], 0).map(|i| i.units())).collect::<Result<Vec<_>, _>>()?;
        let mid = top + u(72.0) + u(LINE) * i as f32;
        plan.lines.push((Piece { part: part(y, ink.units(), line_h), x: left + u(16.0), y: mid - line_h / 2.0 }, ends));
        y += line_h + APART;
    }
    Ok(Painted { w: cv.w as u32, h: cv.h as u32, rgba: cv.px, plan })
}

impl Plan {
    /// Where all of it begins, on a screen 1080 high.
    pub fn top(&self) -> f32 {
        1_080.0 - BOTTOM + self.balloon.y
    }
    /// What there is of it after `age` ms, on a screen `w` wide.
    pub fn sprites(&self, w: f32, age: u64) -> Vec<Sprite> {
        let put = |p: &Piece, part: Part| sprite_at(w, part, self.size, w - RIGHT + p.x, 1_080.0 - BOTTOM + p.y);
        let all: usize = self.lines.iter().map(|l| l.1.len() + 1).sum::<usize>() - 1;
        let typed = typed_ms(all);
        let mut left = if age >= typed { all } else { (age * all as u64 / typed.max(1)) as usize };
        let mut out = vec![put(&self.balloon, self.balloon.part), put(&self.to, self.to.part)];
        for (p, ends) in &self.lines {
            let Some(&end) = left.min(ends.len()).checked_sub(1).and_then(|i| ends.get(i)) else { break };
            out.push(put(p, Part { w: (end * SCALE).min(p.part.w), ..p.part }));
            // The one where the line breaks.
            left = left.saturating_sub(ends.len() + 1);
        }
        if age >= typed + TICKS_MS {
            out.push(put(&self.ticks, self.ticks.part));
        }
        out
    }
}

/// Fills what is `inside`, given in units from `(0, top)`, with a soft edge.
fn fill(cv: &mut Canvas, top: f32, w: f32, h: f32, c: [u8; 3], a: f32, inside: impl Fn(f32, f32) -> bool) {
    let from = (top * SCALE).round() as usize;
    for y in 0..(h * SCALE).ceil() as usize {
        for x in 0..(w * SCALE).ceil() as usize {
            let hits = (0..16).filter(|i| inside((x as f32 + (i % 4) as f32 / 4.0 + 0.125) / SCALE, (y as f32 + (i / 4) as f32 / 4.0 + 0.125) / SCALE)).count();
            cv.blend(x, from + y, c, a * hits as f32 / 16.0);
        }
    }
}

/// A line through `points`, in units, with round ends.
fn stroke(cv: &mut Canvas, points: &[(f32, f32)], wide: f32, c: [u8; 3], a: f32) {
    let p: Vec<(f32, f32)> = points.iter().map(|p| (p.0 * SCALE, p.1 * SCALE)).collect();
    let half = wide * SCALE / 2.0;
    let ends = |v: fn(&(f32, f32)) -> f32| p.iter().map(v).fold((f32::MAX, 0.0f32), |(a, b), v| (a.min(v), b.max(v)));
    let ((x0, x1), (y0, y1)) = (ends(|p| p.0), ends(|p| p.1));
    for y in (y0 - half - 1.0).max(0.0) as usize..=(y1 + half + 1.0) as usize {
        for x in (x0 - half - 1.0).max(0.0) as usize..=(x1 + half + 1.0) as usize {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let far = p
                .windows(2)
                .map(|s| {
                    let (dx, dy) = (s[1].0 - s[0].0, s[1].1 - s[0].1);
                    let t = (((px - s[0].0) * dx + (py - s[0].1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                    (px - s[0].0 - t * dx).hypot(py - s[0].1 - t * dy)
                })
                .fold(f32::MAX, f32::min);
            cv.blend(x, y, c, a * (half + 0.5 - far).clamp(0.0, 1.0));
        }
    }
}

/// A round face `d` across, or the figure of nobody.
fn face(cv: &mut Canvas, image: &Option<Image>, cx: f32, cy: f32, d: f32) {
    let side = (d * SCALE).round() as usize;
    let (left, top) = ((cx * SCALE) as usize - side / 2, (cy * SCALE) as usize - side / 2);
    let of = image.as_ref().filter(|i| i.width != 0 && i.height != 0 && i.rgba.len() == i.width as usize * i.height as usize * 4);
    for y in 0..side {
        for x in 0..side {
            if let Some(i) = of {
                let span = |v: usize, n: u32| v * n as usize / side..((v + 1) * n as usize).div_ceil(side);
                let (mut sum, mut a, mut n) = ([0.0f32; 3], 0.0f32, 0.0f32);
                for sy in span(y, i.height) {
                    for sx in span(x, i.width) {
                        let p = &i.rgba[(sy * i.width as usize + sx) * 4..][..4];
                        let v = f32::from(p[3]) / 255.0;
                        (0..3).for_each(|c| sum[c] += f32::from(p[c]) * v);
                        a += v;
                        n += 1.0;
                    }
                }
                cv.blend(left + x, top + y, sum.map(|c| (c / a.max(0.001)).round() as u8), a / n);
                continue;
            }
            let (px, py) = ((x as f32 + 0.5) / side as f32 * 2.0 - 1.0, (y as f32 + 0.5) / side as f32 * 2.0 - 1.0);
            let soft = |far: f32| (0.5 - far * side as f32 / 2.0).clamp(0.0, 1.0);
            let disc = soft(px.hypot(py) - 1.0);
            cv.blend(left + x, top + y, [146, 152, 168], disc);
            let head = soft(px.hypot(py + 0.22) - 0.34);
            let body = soft((px / 0.62).hypot((py - 0.86) / 0.58) * 0.6 - 0.6);
            cv.blend(left + x, top + y, [236, 238, 244], head.max(body).min(disc));
        }
    }
}

#[cfg(test)]
#[path = "sent_bubble_tests.rs"]
mod tests;
