//! Fork: a small panel on the bottom right with every control of the scene, named after the keys that are
//! really bound, or after the controller's buttons. Off unless `intimacy.scene_panel` is on.
//!
//! - The panel is painted once by Windows (GDI) on a worker thread, into one picture that holds all its
//!   forms, and handed to VISE with `picture_rgba`. VISE keeps 64 pictures for every mod together.
//! - The game draws parts of that picture with its own script sprite call, from a script of ours that
//!   `ViceHook.dll` runs every frame. No graphics hook and no overlay.
//! - It only informs: nothing here acts on the scene.
//! - `covers` says whether the panel is doing its job. While it is not, `scene_prompts` shows the three
//!   native prompts, so the controls are always somewhere.
//!
//! The picture table follows VISE's `game_ui.hpp` (MIT, letilav0 and the VISE contributors).

use std::ffi::{CStr, c_void};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use crate::gamepad;
use crate::keybinds::{self, Action, Bindings, KeyChord, KeyPair, PadAction, PadBind};
use crate::math::joaat32;
use crate::sprite::{Canvas, FULL, Font, Ink, N_FRAME, N_IN_DICT, NOT_FOUND, OK, Part, Pen, SCALE, Sprite, UNAVAILABLE};

/// How long the placement controls stay after the last one was used.
const PLACE_MS: u64 = 8_000;
/// Without a frame of ours for this long the native prompts come back.
const STALE_MS: u64 = 1_500;
/// The picture is given back this long after its last use, once no frame can still hold it.
const RELEASE_AFTER_MS: u64 = 300;
const RETRY_MS: u64 = 50;
const REPORT_FRAMES: u32 = 300;
/// The other device has to be in use for this long, without a break, before the panel follows it.
const FOLLOW_MS: u64 = 400;

/// A new picture goes in the other place, so that the panel is never gone: VISE lets go at once of what it had under a name.
const NAMES: [(&CStr, &str); 2] = [(c"visf.scene.panel", "visf.scene.panel"), (c"visf.scene.panel.b", "visf.scene.panel.b")];
static ON: AtomicBool = AtomicBool::new(false);
static FOLDED: AtomicBool = AtomicBool::new(false);
static FAILED: AtomicBool = AtomicBool::new(false);
static TOLD_STALE: AtomicBool = AtomicBool::new(false);
/// When the scene was first seen, 0 outside of one.
static SINCE: AtomicU64 = AtomicU64::new(0);
/// Last time the panel was drawn, or left out on purpose.
static LAST_OK: AtomicU64 = AtomicU64::new(0);
static PLACE_UNTIL: AtomicU64 = AtomicU64::new(0);
static TARGET: AtomicU8 = AtomicU8::new(Target::Both as u8);
/// A painted picture waits for VISE.
static PENDING: AtomicBool = AtomicBool::new(false);
/// "Panel Shows": the device used last, or always the same one.
const AUTO: u8 = 0;
const KEYBOARD: u8 = 1;
const CONTROLLER: u8 = 2;
static CONTROLS: AtomicU8 = AtomicU8::new(AUTO);
/// The panel says the controller's buttons.
static ON_PAD: AtomicBool = AtomicBool::new(false);
/// Since when the device in use is not the one on the panel, 0 when it is.
static OTHER_SINCE: AtomicU64 = AtomicU64::new(0);
static RUN: Mutex<Run> = Mutex::new(Run::new());

pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

pub fn controls() -> usize {
    CONTROLS.load(Ordering::Relaxed).into()
}

pub fn set_controls(i: usize) {
    CONTROLS.store(if i <= CONTROLLER.into() { i as u8 } else { AUTO }, Ordering::Relaxed);
}

/// Decides whose controls are shown. `fresh`: the scene has just begun, so there is nothing to hold on to.
fn follow_device(now: u64, fresh: bool) {
    let pad = match CONTROLS.load(Ordering::Relaxed) {
        KEYBOARD => false,
        CONTROLLER => true,
        _ => {
            let used = !crate::is_kbm_input_active();
            if !fresh && used != ON_PAD.load(Ordering::Relaxed) {
                let since = OTHER_SINCE.load(Ordering::Relaxed);
                if since == 0 {
                    OTHER_SINCE.store(now, Ordering::Relaxed);
                }
                if since == 0 || now.saturating_sub(since) < FOLLOW_MS {
                    return;
                }
            }
            used
        }
    };
    OTHER_SINCE.store(0, Ordering::Relaxed);
    if ON_PAD.swap(pad, Ordering::Relaxed) != pad {
        tracing::info!("intimacy/scene_panel: {} controls", if pad { "controller" } else { "keyboard" });
    }
}

fn run() -> MutexGuard<'static, Run> {
    RUN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Who the placement keys move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Target {
    Both = 0,
    You = 1,
    Partner = 2,
    Third = 3,
}
const TARGETS: [Target; 4] = [Target::Both, Target::You, Target::Partner, Target::Third];

impl Target {
    /// Modes 0/1 select the first two actors, 2 moves the group, 3 selects the third actor.
    pub fn of(mode: u8, player_is_actor1: bool) -> Self {
        match mode {
            0 | 1 if (mode == 1) == player_is_actor1 => Self::You,
            0 | 1 => Self::Partner,
            3 => Self::Third,
            _ => Self::Both,
        }
    }
    fn text(self) -> &'static str {
        match self {
            Self::Both => "Moving: Both",
            Self::You => "Moving: You",
            Self::Partner => "Moving: Partner",
            Self::Third => "Moving: Third",
        }
    }
    fn words(self, trio: bool) -> &'static str {
        if trio && self == Self::Both { "Moving: All" } else { self.text() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Folded,
    Normal,
    Place(Target),
}

fn view(now: u64) -> View {
    if FOLDED.load(Ordering::Relaxed) {
        View::Folded
    } else if now < PLACE_UNTIL.load(Ordering::Relaxed) {
        View::Place(TARGETS[TARGET.load(Ordering::Relaxed) as usize % TARGETS.len()])
    } else {
        View::Normal
    }
}

// What it says ------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
enum Line {
    Head(&'static str),
    /// The heading that also says who is being moved.
    PlaceHead,
    Row(Vec<Cap>, &'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Cap {
    /// A key or a button.
    Key(String),
    /// What stands between two of them.
    Join(&'static str),
}

/// The lines of each form.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Content {
    trio: bool,
    folded: Vec<Line>,
    normal: Vec<Line>,
    place: Vec<Line>,
    /// Buttons take more room: the columns are measured.
    measured: bool,
    /// `lang::stamp`: the same lines in another language are another picture.
    lang: u32,
}

/// The key that folds the panel. If another action of the scene has the same one, that action wins and the
/// panel does not fold.
fn fold_key(binds: &Bindings) -> Option<String> {
    let keys = binds.get(Action::FoldPanel);
    chord(keys).filter(|_| binds.taken_by(Action::FoldPanel, keys).is_none())
}

fn group(head: Line, rows: Vec<Option<Line>>) -> Vec<Line> {
    let rows: Vec<Line> = rows.into_iter().flatten().collect();
    if rows.is_empty() { rows } else { std::iter::once(head).chain(rows).collect() }
}

fn show_controls(binds: &Bindings) -> Vec<Line> {
    fold_key(binds).map(|k| Line::Row(vec![Cap::Key(k)], "Show controls")).into_iter().collect()
}

/// The controller's side of `content`: what its buttons and sticks do in `tick_frame`, and nothing else.
/// Folding has no button, so that row is only there while folded, with its key.
fn pad_content(binds: &Bindings) -> Content {
    let row = |actions: &[PadAction], label: &'static str| -> Option<Line> {
        let caps = pad_caps(&actions.iter().map(|&a| binds.get_pad(a)).filter(|b| b.button != 0).collect::<Vec<_>>());
        (!caps.is_empty()).then_some(Line::Row(caps, label))
    };
    let key = |t: &str| Cap::Key(t.to_owned());
    let mut normal = group(Line::Head("SCENE"), vec![
        row(&[PadAction::NextStage, PadAction::PrevStage], "Next / previous stage"),
        row(&[PadAction::NextPack, PadAction::PrevPack], "Next / previous animation"),
        row(&[PadAction::SpeedUp, PadAction::SpeedDown], "Faster / slower"),
        row(&[PadAction::CycleOutfit], "Change outfit"),
        if crate::climax_fluid_probe::enabled() { row(&[PadAction::Fluid], "Fluid") } else { None },
        row(&[PadAction::EndScene], "End scene"),
    ]);
    // The camera does not listen while a button of these is held, so a trigger among them cannot zoom.
    let busy = binds.scene_used_pad_modifiers();
    let free = |b: u32| busy & b == 0;
    let zoom = match (free(gamepad::BTN_RT), free(gamepad::BTN_LT)) {
        (true, true) => Some((vec![gamepad::BTN_RT, gamepad::BTN_LT], "Zoom in / out")),
        (true, false) => Some((vec![gamepad::BTN_RT], "Zoom in")),
        (false, true) => Some((vec![gamepad::BTN_LT], "Zoom out")),
        (false, false) => None,
    };
    normal.extend(group(Line::Head("VIEW"), vec![
        row(&[PadAction::CycleCamera], "Change camera"),
        Some(Line::Row(vec![key("Right stick")], "Look")),
        zoom.map(|(b, label)| Line::Row(b.into_iter().map(|b| Cap::Key(button_name(b))).collect(), label)),
    ]));
    let mut place = normal.clone();
    // Held, `mover` turns the sticks and the D-pad into moving.
    let mover = binds.move_mod_mask();
    let moving = |with: Vec<Cap>, label: &'static str| -> Option<Line> {
        let held = (0..32).map(|i| 1u32 << i).filter(|b| mover & b != 0);
        let caps = held.flat_map(|b| [Cap::Key(button_name(b)), Cap::Join("+")]).chain(with).collect();
        (mover != 0).then_some(Line::Row(caps, label))
    };
    let who = || moving(vec![key("R3")], "Choose who to move");
    let go = || moving(vec![key("Left stick")], "Move");
    let either = |arrows: &str| vec![key(&format!("Right stick {arrows}")), Cap::Join("or"), key(&format!("D-pad {arrows}"))];
    normal.extend(group(Line::Head("PLACE"), vec![who(), go()]));
    place.extend(group(Line::PlaceHead, vec![
        who(),
        go(),
        moving(either("\u{2191}\u{2193}"), "Up / down"),
        moving(either("\u{2190}\u{2192}"), "Rotate"),
        row(&[PadAction::ResetPos], "Reset position"),
        row(&[PadAction::ErectDown, PadAction::ErectUp], "Angle down / up"),
    ]));
    Content { trio: false, folded: show_controls(binds), normal, place, measured: true, lang: crate::lang::stamp() }
}

/// Buttons of one row. A held button they share is said once.
fn pad_caps(binds: &[PadBind]) -> Vec<Cap> {
    let mut caps = Vec::new();
    for (i, b) in binds.iter().enumerate() {
        if b.modifier != 0 && (i == 0 || binds[i - 1].modifier != b.modifier) {
            caps.extend((i != 0).then_some(Cap::Join("/")));
            caps.extend([Cap::Key(button_name(b.modifier)), Cap::Join("+")]);
        } else if i != 0 && binds[i - 1].modifier != b.modifier {
            caps.push(Cap::Join("/"));
        }
        caps.push(Cap::Key(button_name(b.button)));
    }
    caps
}

/// With both names: the mod reads PlayStation and Xbox controllers alike and cannot tell which one it is.
fn button_name(b: u32) -> String {
    match b {
        gamepad::BTN_DPAD_UP => "D-pad \u{2191}".to_owned(),
        gamepad::BTN_DPAD_DOWN => "D-pad \u{2193}".to_owned(),
        gamepad::BTN_DPAD_LEFT => "D-pad \u{2190}".to_owned(),
        gamepad::BTN_DPAD_RIGHT => "D-pad \u{2192}".to_owned(),
        _ => keybinds::pad_btn_to_display_name(b).to_owned(),
    }
}

fn content(binds: &Bindings) -> Content {
    keyboard_content(binds, crate::climax_fluid_probe::enabled())
}

fn keyboard_content(binds: &Bindings, fluid_enabled: bool) -> Content {
    let row = |actions: &[Action], label: &'static str| -> Option<Line> {
        let keys: Vec<Cap> = actions.iter().filter_map(|&a| chord(binds.get(a))).map(Cap::Key).collect();
        (!keys.is_empty()).then_some(Line::Row(keys, label))
    };
    let fold = || fold_key(binds).map(|k| Line::Row(vec![Cap::Key(k)], "Hide controls"));
    let mut normal = group(Line::Head("SCENE"), vec![
        row(&[Action::NextStage, Action::PrevStage], "Next / previous stage"),
        row(&[Action::NextPack, Action::PrevPack], "Next / previous animation"),
        row(&[Action::SpeedUp, Action::SpeedDown], "Faster / slower"),
        row(&[Action::CycleOutfit], "Change outfit"),
        row(&[Action::EndScene], "End scene"),
    ]);
    normal.extend(group(Line::Head("VIEW"), vec![
        row(&[Action::CycleCamera], "Change camera"),
        row(&[Action::CamPitchUp, Action::CamPitchDown, Action::CamYawLeft, Action::CamYawRight], "Look (or mouse)"),
        row(&[Action::CamZoomIn, Action::CamZoomOut], "Zoom (or wheel)"),
    ]));
    let mut place = normal.clone();
    let who = || row(&[Action::NudgeTarget], "Choose who to move");
    normal.extend(group(Line::Head("PLACE"), vec![who()]));
    place.extend(group(Line::PlaceHead, vec![
        who(),
        row(&[Action::NudgeLeft, Action::NudgeRight], "Left / right"),
        row(&[Action::NudgeForward, Action::NudgeBack], "Forward / back"),
        row(&[Action::NudgeUp, Action::NudgeDown], "Up / down"),
        row(&[Action::NudgeRotLeft, Action::NudgeRotRight], "Rotate"),
        row(&[Action::NudgeReset], "Reset position"),
        row(&[Action::ErectDown, Action::ErectUp], "Angle down / up"),
        row(&[Action::MoveMod], "Hold + WASD: move both"),
    ]));
    // Include the current key in the cached picture for both open views.
    // Folding hides all actions.
    if fluid_enabled {
        let fluid = row(&[Action::Fluid], "Fluid");
        normal.extend(fluid.clone());
        place.extend(fluid);
    }
    normal.extend(fold());
    place.extend(fold());
    Content { trio: false, folded: show_controls(binds), normal, place, measured: false, lang: crate::lang::stamp() }
}

/// Of the two keys an action may have, the first one named the same on every keyboard layout.
pub(crate) fn chord(pair: KeyPair) -> Option<String> {
    let keys: Vec<KeyChord> = [pair.0, pair.1].into_iter().filter(|c| !c.is_none()).collect();
    let c = keys.iter().find(|c| !crate::scene_prompts::is_layout_key(c.key)).or(keys.first())?;
    Some(if c.modifier == 0 { key_name(c.key) } else { format!("{}+{}", key_name(c.modifier), key_name(c.key)) })
}

/// Short, as printed on the key.
fn key_name(vk: i32) -> String {
    match vk {
        0x21 => "PgUp",
        0x22 => "PgDn",
        0x2D => "Ins",
        0x2E => "Del",
        0x60..=0x69 => return format!("Num {}", vk - 0x60),
        0x6A => "Num *",
        0x6B => "Num +",
        0x6D => "Num -",
        0x6E => "Num .",
        0x6F => "Num /",
        0xBA => ";",
        0xBB => "=",
        0xBC => ",",
        0xBD => "-",
        0xBE => ".",
        0xBF => "/",
        0xC0 => "`",
        0xDB => "[",
        0xDC => "\\",
        0xDD => "]",
        0xDE => "'",
        _ => return keybinds::vk_to_name(vk),
    }
    .to_owned()
}

// The picture -------------------------------------------------------------------------------------

/// Sizes are in units of a 1080-line screen.
const SCREEN: (f32, f32) = (1920.0, 1080.0);
const MARGIN: f32 = 28.0;
const WIDTH: f32 = 372.0;
const FOLDED_WIDTH: f32 = 212.0;
const PAD: f32 = 12.0;
const ROW_H: f32 = 25.0;
const HEAD_H: f32 = 26.0;
const LABEL_X: f32 = 158.0;
const GAP: f32 = 4.0;

const BOX: [u8; 4] = [20, 20, 28, 214];
const CAP: [u8; 3] = [62, 62, 76];
const WHITE: [u8; 3] = [240, 240, 244];
const PINK: [u8; 3] = [255, 92, 168];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Parts {
    folded: Part,
    normal: Part,
    place: Part,
    /// One for each of `TARGETS`, laid over `place`.
    who: [Part; TARGETS.len()],
    /// Where they go inside `place`.
    who_y: f32,
}

struct Painted {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    parts: Parts,
}

fn height_of(lines: &[Line]) -> f32 {
    let body: f32 = lines.iter().map(|l| if matches!(l, Line::Row(..)) { ROW_H } else { HEAD_H }).sum();
    if lines.is_empty() { 0.0 } else { body + PAD * 2.0 - 4.0 }
}

/// The panel's three kinds of text.
#[derive(Clone, Copy)]
enum Face {
    Label = 0,
    Key = 1,
    Head = 2,
}
fn fonts() -> [Font; 3] {
    let name = crate::sprite::chinese_now().unwrap_or("Segoe UI");
    [Font::new(name, 16.5, 400), Font::new(name, 13.5, 700), Font::new(name, 14.0, 700)]
}

/// The text of a line in the language of the mod. The keys and buttons keep their names.
fn shown(en: &str) -> std::borrow::Cow<'_, str> {
    crate::lang::text(crate::lang::Way::Painted, en)
}

fn cap_ink(pen: &Pen, cap: &Cap) -> Result<Ink, String> {
    match cap {
        Cap::Key(t) => pen.ink(t, Face::Key as usize),
        Cap::Join(t) => pen.ink(&shown(t), Face::Label as usize),
    }
}
fn cap_width(ink: &Ink, cap: &Cap) -> f32 {
    if matches!(cap, Cap::Key(_)) { (ink.units() + 11.0).max(22.0) } else { ink.units() }
}

fn paint(content: &Content) -> Result<Painted, String> {
    let pen = Pen::new(&fonts())?;
    let hs = [&content.folded, &content.normal, &content.place].map(|l| height_of(l));
    let (mut width, mut label_x) = (WIDTH, LABEL_X);
    if content.measured {
        let (mut caps_w, mut label_w) = (0f32, 0f32);
        for line in content.normal.iter().chain(&content.place) {
            let Line::Row(caps, label) = line else { continue };
            let mut w = 0.0;
            for c in caps {
                w += cap_width(&cap_ink(&pen, c)?, c) + 4.0;
            }
            caps_w = caps_w.max(w);
            label_w = label_w.max(pen.ink(&shown(label), Face::Label as usize)?.units());
        }
        label_x = PAD + caps_w + 6.0;
        width = WIDTH.max(label_x + label_w + PAD);
    }
    let mut folded_width = FOLDED_WIDTH;
    if crate::lang::of(crate::lang::Way::Painted) != crate::lang::Lang::En {
        // Other languages say it with more letters: the panel is as wide as its longest line.
        for (i, lines) in [&content.folded, &content.normal, &content.place].into_iter().enumerate() {
            for line in lines {
                let Line::Row(caps, label) = line else { continue };
                let mut x = PAD;
                for c in caps {
                    x += cap_width(&cap_ink(&pen, c)?, c) + 4.0;
                }
                let left = if i == 0 { x + 6.0 } else { label_x.max(x + 6.0) };
                let w = left + pen.ink(&shown(label), Face::Label as usize)?.units() + PAD;
                let widest = if i == 0 { &mut folded_width } else { &mut width };
                *widest = widest.max(w);
            }
        }
        for t in TARGETS {
            width = width.max(label_x + pen.ink(&shown(t.words(content.trio)), Face::Head as usize)?.units() + PAD);
        }
        width = width.max(folded_width).ceil();
    }
    let total = hs.iter().sum::<f32>() + GAP * hs.len() as f32 + (HEAD_H + GAP) * TARGETS.len() as f32;
    let mut cv = Canvas::new(width, total);
    let mut parts = Parts::default();
    let part = |y: f32, w: f32, h: f32| Part { x: 0.0, y: y * SCALE, w: w * SCALE, h: h * SCALE };
    let mut top = 0.0;
    for (i, lines) in [&content.folded, &content.normal, &content.place].into_iter().enumerate() {
        let (w, h) = (if i == 0 { folded_width } else { width }, hs[i]);
        let at = part(top, w, h);
        *[&mut parts.folded, &mut parts.normal, &mut parts.place][i] = at;
        if h > 0.0 {
            cv.round_box(0.0, top, w, h, 7.0, [BOX[0], BOX[1], BOX[2]], f32::from(BOX[3]) / 255.0);
        }
        let mut y = top + PAD - 2.0;
        for line in lines {
            match line {
                Line::Head(t) => {
                    cv.text(&pen.ink(&shown(t), Face::Head as usize)?, PAD, y + HEAD_H / 2.0, PINK);
                    y += HEAD_H;
                }
                Line::PlaceHead => {
                    cv.text(&pen.ink(&shown("PLACE"), Face::Head as usize)?, PAD, y + HEAD_H / 2.0, PINK);
                    parts.who_y = (y - top) * SCALE;
                    y += HEAD_H;
                }
                Line::Row(keys, label) => {
                    let mut x = PAD;
                    for k in keys {
                        let ink = cap_ink(&pen, k)?;
                        let cap = cap_width(&ink, k);
                        if matches!(k, Cap::Key(_)) {
                            cv.round_box(x, y + 2.5, cap, ROW_H - 5.0, 4.0, CAP, 1.0);
                        }
                        cv.text(&ink, x + (cap - ink.units()) / 2.0, y + ROW_H / 2.0, WHITE);
                        x += cap + 4.0;
                    }
                    let left = if i == 0 { x + 6.0 } else { label_x.max(x + 6.0) };
                    cv.text(&pen.ink(&shown(label), Face::Label as usize)?, left, y + ROW_H / 2.0, WHITE);
                    y += ROW_H;
                }
            }
        }
        top += h + GAP;
    }
    for (i, t) in TARGETS.into_iter().enumerate() {
        parts.who[i] = part(top, width, HEAD_H);
        cv.text(&pen.ink(&shown(t.words(content.trio)), Face::Head as usize)?, label_x, top + HEAD_H / 2.0, WHITE);
        top += HEAD_H + GAP;
    }
    Ok(Painted { width: cv.w as u32, height: cv.h as u32, rgba: cv.px, parts })
}

fn sprites(view: View, parts: &Parts, size: (u32, u32)) -> Vec<Sprite> {
    let main = match view {
        View::Folded => parts.folded,
        View::Normal => parts.normal,
        View::Place(_) => parts.place,
    };
    let (left, top) = (SCREEN.0 - MARGIN - main.w / SCALE, SCREEN.1 - MARGIN - main.h / SCALE);
    let sprite = |p: Part, x: f32, y: f32| {
        let (w, h) = (p.w / SCALE, p.h / SCALE);
        let (tw, th) = (size.0 as f32, size.1 as f32);
        Sprite {
            at: [(x + w / 2.0) / SCREEN.0, (y + h / 2.0) / SCREEN.1, w / SCREEN.0, h / SCREEN.1],
            uv: [p.x / tw, p.y / th, (p.x + p.w) / tw, (p.y + p.h) / th],
        }
    };
    let mut out = Vec::with_capacity(2);
    if main.h > 0.0 {
        out.push(sprite(main, left, top));
        if let View::Place(t) = view {
            out.push(sprite(parts.who[t as usize], left, top + parts.who_y / SCALE));
        }
    }
    out
}

/// The folded panel by itself, with other words: the same box, letters and place on the screen (`small_box.rs`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Small {
    caps: Vec<Cap>,
    label: &'static str,
    lang: u32,
}
pub(crate) struct SmallPicture {
    pub size: (u32, u32),
    pub rgba: Vec<u8>,
    pub sprite: Sprite,
}

impl Small {
    /// `None` without a key, or a button.
    pub(crate) fn key(keys: KeyPair, label: &'static str) -> Option<Self> {
        Some(Self { caps: vec![Cap::Key(chord(keys)?)], label, lang: crate::lang::stamp() })
    }
    pub(crate) fn button(bind: PadBind, label: &'static str) -> Option<Self> {
        (bind.button != 0).then(|| Self { caps: pad_caps(&[bind]), label, lang: crate::lang::stamp() })
    }
    pub(crate) fn label(&self) -> &'static str {
        self.label
    }
    /// In which language it was asked for.
    #[cfg(test)]
    pub(crate) fn lang(&self) -> u32 {
        self.lang
    }
    /// What is written on it, in its order.
    #[cfg(test)]
    pub(crate) fn words(&self) -> Vec<String> {
        let caps = self.caps.iter().map(|c| match c { Cap::Key(t) => t.clone(), Cap::Join(t) => (*t).to_owned() });
        caps.chain([shown(self.label).into_owned()]).collect()
    }

    pub(crate) fn paint(&self) -> Result<SmallPicture, String> {
        let pen = Pen::new(&fonts())?;
        let label = pen.ink(&shown(self.label), Face::Label as usize)?;
        let caps = self.caps.iter().map(|c| cap_ink(&pen, c).map(|i| (c, cap_width(&i, c), i))).collect::<Result<Vec<_>, _>>()?;
        let left = PAD + caps.iter().map(|c| c.1 + 4.0).sum::<f32>() + 6.0;
        let (w, h) = (FOLDED_WIDTH.max(left + label.units() + PAD), ROW_H + PAD * 2.0 - 4.0);
        let mut cv = Canvas::new(w, h);
        cv.round_box(0.0, 0.0, w, h, 7.0, [BOX[0], BOX[1], BOX[2]], f32::from(BOX[3]) / 255.0);
        let (mut x, y) = (PAD, PAD - 2.0);
        for (cap, wide, ink) in &caps {
            if matches!(cap, Cap::Key(_)) {
                cv.round_box(x, y + 2.5, *wide, ROW_H - 5.0, 4.0, CAP, 1.0);
            }
            cv.text(ink, x + (wide - ink.units()) / 2.0, y + ROW_H / 2.0, WHITE);
            x += wide + 4.0;
        }
        cv.text(&label, left, y + ROW_H / 2.0, WHITE);
        let size = (cv.w as u32, cv.h as u32);
        let parts = Parts { folded: Part { x: 0.0, y: 0.0, w: w * SCALE, h: h * SCALE }, ..Parts::default() };
        let sprite = sprites(View::Folded, &parts, size)[0];
        Ok(SmallPicture { size, rgba: cv.px, sprite })
    }
}

// Drawing it --------------------------------------------------------------------------------------

#[derive(Default)]
struct Stats {
    frames: u32,
    missed: u32,
    total_us: u64,
    max_us: u64,
}

/// The picture before `held`, which the game may still draw.
struct Old {
    key: u64,
    used: u64,
    next_release: u64,
}

struct Run {
    /// The words of the picture asked for last.
    content: Option<Content>,
    painting: bool,
    painted: Option<Painted>,
    /// What VISE holds: its key, its size and where everything is.
    held: Option<(u64, (u32, u32), Parts)>,
    /// In which of `NAMES`.
    place: usize,
    old: Option<Old>,
    /// VISE has no room for the other name: the panel goes away for a moment and the same one is used.
    alone: bool,
    checked: bool,
    last_used: u64,
    next_release: u64,
    last_frame: Option<u32>,
    stats: Stats,
}

impl Run {
    const fn new() -> Self {
        Self {
            content: None,
            painting: false,
            painted: None,
            held: None,
            place: 0,
            old: None,
            alone: false,
            checked: false,
            last_used: 0,
            next_release: 0,
            last_frame: None,
            stats: Stats { frames: 0, missed: 0, total_us: 0, max_us: 0 },
        }
    }

    /// Where the next picture goes. `None` while the game may still draw what is there.
    fn next_place(&self, now: u64) -> Option<usize> {
        let done = |used: u64| now >= used + RELEASE_AFTER_MS;
        if self.held.is_none() {
            Some(self.place)
        } else if self.alone {
            done(self.last_used).then_some(self.place)
        } else {
            self.old.as_ref().is_none_or(|o| done(o.used)).then_some(1 - self.place)
        }
    }
}

pub fn fail(why: &str) {
    if !FAILED.swap(true, Ordering::AcqRel) {
        tracing::warn!("intimacy/scene_panel: NOT DRAWN: {why}; the three native prompts are used in this scene");
    }
}

/// The panel is on screen, starting, or left out on purpose: no native prompts then.
pub fn covers(now: u64) -> bool {
    enabled()
        && !FAILED.load(Ordering::Acquire)
        && SINCE.load(Ordering::Acquire) != 0
        && now.saturating_sub(LAST_OK.load(Ordering::Acquire)) < STALE_MS
}

/// One of the placement keys or buttons was used.
pub fn place_used(now: u64) {
    PLACE_UNTIL.store(now + PLACE_MS, Ordering::Relaxed);
}

/// Once per frame from the mod's own tick, in and out of a scene.
pub fn frame(now: u64, paused: bool, binds: &Bindings, fold_pressed: bool, target: Target) {
    if !enabled() || !crate::is_scene_active() {
        if SINCE.swap(0, Ordering::AcqRel) != 0 {
            PLACE_UNTIL.store(0, Ordering::Relaxed);
        }
        return;
    }
    let now = now.max(1);
    TARGET.store(target as u8, Ordering::Relaxed);
    follow_device(now, SINCE.load(Ordering::Relaxed) == 0);
    if SINCE.load(Ordering::Relaxed) == 0 {
        FAILED.store(false, Ordering::Release);
        TOLD_STALE.store(false, Ordering::Relaxed);
        LAST_OK.store(now, Ordering::Release);
        SINCE.store(now, Ordering::Release);
        let mut r = run();
        r.stats = Stats::default();
        r.last_frame = None;
    }
    if paused {
        // Scripts stand still: not a fault of the panel.
        LAST_OK.store(now, Ordering::Release);
        return;
    }
    if FAILED.load(Ordering::Acquire) {
        return;
    }
    if fold_key(binds).is_none() {
        FOLDED.store(false, Ordering::Relaxed);
    } else if fold_pressed {
        let folded = !FOLDED.fetch_xor(true, Ordering::Relaxed);
        tracing::info!("intimacy/scene_panel: {}", if folded { "folded" } else { "unfolded" });
    }
    if let Err(why) = prepare(binds) {
        fail(&why);
    }
    if now.saturating_sub(LAST_OK.load(Ordering::Acquire)) >= STALE_MS && !TOLD_STALE.swap(true, Ordering::Relaxed) {
        let r = run();
        let why = if r.painting || r.painted.is_some() {
            "VISE has not taken the picture"
        } else if r.held.is_some() && !r.checked {
            "the game does not find the picture"
        } else {
            "our script does not run"
        };
        tracing::warn!("intimacy/scene_panel: NOT DRAWN for {STALE_MS} ms: {why}; the three native prompts are used until it is");
    }
}

/// Gets the script and the picture going, and a new picture when the keys or the device change.
fn prepare(binds: &Bindings) -> Result<(), String> {
    if crate::vise_phone::picture_api().is_none() {
        return Err("there is no VISE that takes pictures".into());
    }
    crate::sprite::start()?;
    let mut r = run();
    if r.painting {
        return Ok(());
    }
    let mut words = if ON_PAD.load(Ordering::Relaxed) { pad_content(binds) } else { content(binds) };
    // A scene for three goes on to its end when the option is switched off in the middle (design 4.4): it keeps its
    // words until then. With the option off and no such scene, nothing here runs, as ever.
    static SHOWN_TRIO: AtomicBool = AtomicBool::new(false);
    if crate::ENABLE_TRIO.load(Ordering::Relaxed) || SHOWN_TRIO.load(Ordering::Relaxed) {
        let Ok(scene) = crate::SESSION.try_lock() else { return Ok(()) };
        words.trio = scene.actor2.is_some();
        SHOWN_TRIO.store(words.trio, Ordering::Relaxed);
        if words.trio {
            for line in &mut words.place {
                if let Line::Row(_, label) = line {
                    if *label == "Hold + WASD: move both" { *label = "Hold + WASD: move all"; }
                }
            }
        }
    }
    if r.content.as_ref() == Some(&words) {
        return Ok(());
    }
    r.content = Some(words.clone());
    r.painting = true;
    drop(r);
    let work = move || {
        let begun = Instant::now();
        let done = paint(&words);
        let mut r = run();
        r.painting = false;
        match done {
            Ok(p) => {
                tracing::info!("intimacy/scene_panel: painted {}x{} in {} ms", p.width, p.height, begun.elapsed().as_millis());
                r.painted = Some(p);
                PENDING.store(true, Ordering::Release);
            }
            Err(why) => {
                r.content = None;
                drop(r);
                fail(&why);
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("intimacy-panel".into()).spawn(work) {
        let mut r = run();
        r.painting = false;
        r.content = None;
        return Err(format!("no painting thread ({e})"));
    }
    Ok(())
}

/// From natives that game scripts run, the way the phone's pictures already go. Free when idle.
#[inline]
pub fn script_tick() {
    if PENDING.load(Ordering::Acquire) {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        upload(crate::now_ms(), &NEXT);
    }
}

/// Hands the painted picture to VISE. Each caller has its own `next`: VISE may refuse one and take it from
/// the other.
fn upload(now: u64, next: &AtomicU64) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if now < next.load(Ordering::Relaxed) || BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    if let Some((ctx, put)) = crate::vise_phone::picture_api()
        && let Some((place, p)) = RUN.try_lock().ok().and_then(|mut r| Some((r.next_place(now)?, r.painted.take()?)))
    {
        PENDING.store(false, Ordering::Release);
        let mut key = 0;
        // SAFETY: entry checked against the table's size; VISE copies the pixels during the call.
        let status = unsafe { put(ctx as *mut c_void, NAMES[place].0.as_ptr(), p.width, p.height, p.rgba.as_ptr(), p.rgba.len(), &mut key) };
        let mut r = run();
        match status {
            OK if key != 0 => {
                tracing::info!("intimacy/scene_panel: VISE took the picture (key {key:#018x})");
                if place != r.place {
                    r.old = r.held.take().map(|h| Old { key: h.0, used: r.last_used, next_release: 0 });
                }
                r.place = place;
                r.held = Some((key, (p.width, p.height), p.parts));
                r.checked = false;
                r.last_used = now;
            }
            UNAVAILABLE => {
                next.store(now + RETRY_MS, Ordering::Relaxed);
                if r.painted.is_none() {
                    r.painted = Some(p);
                }
                PENDING.store(true, Ordering::Release);
            }
            // A small box has one, and gives it back now that there is a scene.
            FULL if crate::car_box::holds() || crate::stop_box::holds() => {
                next.store(now + RETRY_MS, Ordering::Relaxed);
                r.painted.get_or_insert(p);
                PENDING.store(true, Ordering::Release);
            }
            FULL if r.held.is_some() && !r.alone => {
                r.alone = true;
                r.painted.get_or_insert(p);
                PENDING.store(true, Ordering::Release);
            }
            _ => {
                // Painted again in the next scene.
                r.content = None;
                drop(r);
                fail(&if status == FULL { "VISE's 64 pictures are taken".to_owned() } else { format!("VISE refused the picture (status {status})") });
            }
        }
    }
    BUSY.store(false, Ordering::Release);
}

/// One turn of the script. Returns how long to wait, in ms; 0 is the next frame.
pub fn script_step(now: u64) -> u32 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    give_back_old(now);
    let wanted = enabled() && crate::is_scene_active() && SINCE.load(Ordering::Acquire) != 0 && !FAILED.load(Ordering::Acquire);
    if !wanted {
        report(&mut run(), true);
        give_back(now);
        return 100;
    }
    if PENDING.load(Ordering::Acquire) {
        upload(now, &NEXT);
    }
    let hidden = crate::rva::is_game_paused()
        || crate::rva::is_cellphone_active()
        || crate::native_ui::is_modal_open();
    let mut r = run();
    let Some(hook) = crate::sprite::hook() else { return 100 };
    let Some((key, size, parts)) = r.held else { return 0 };
    let name = NAMES[r.place].1;
    if r.alone && r.painted.is_some() {
        // Not drawn until the new one has its place.
        LAST_OK.store(now, Ordering::Release);
        return 0;
    }
    if hidden {
        LAST_OK.store(now, Ordering::Release);
        r.last_used = now;
        r.last_frame = None;
        return 0;
    }
    let (checked, last) = (r.checked, r.last_frame);
    r.last_used = now;
    // Never held across a call into the game.
    drop(r);
    let begun = Instant::now();
    if !checked {
        let hash = u64::from(joaat32(name));
        if hook.native(N_IN_DICT, &[key, hash]).is_none_or(|v| v & 0xFF == 0) {
            return 0;
        }
        run().checked = true;
    }
    let Some(frame) = hook.native(N_FRAME, &[]).map(|v| v as u32) else {
        fail("the game's frame number cannot be read");
        return 0;
    };
    if Some(frame) == last {
        return 0;
    }
    for s in sprites(view(now), &parts, size) {
        if !hook.draw(key, name, &s, 1.0) {
            fail("the game's sprite call was refused");
            return 0;
        }
    }
    let mut r = run();
    if let Some(last) = last {
        r.stats.missed += frame.wrapping_sub(last).saturating_sub(1).min(1_000);
    }
    r.last_frame = Some(frame);
    r.last_used = now;
    LAST_OK.store(now, Ordering::Release);
    TOLD_STALE.store(false, Ordering::Relaxed);
    let us = begun.elapsed().as_micros() as u64;
    r.stats.frames += 1;
    r.stats.total_us += us;
    r.stats.max_us = r.stats.max_us.max(us);
    if r.stats.frames == 1 {
        tracing::info!("intimacy/scene_panel: DRAWING: the game has the picture and got the first frame ({:?})", view(now));
    } else if r.stats.frames == REPORT_FRAMES {
        report(&mut r, false);
    }
    0
}

fn report(r: &mut Run, end: bool) {
    let s = &r.stats;
    if s.frames != 0 {
        tracing::info!(
            "intimacy/scene_panel: {}: {} frames drawn, {} us each (longest {} us), {} game frames without it",
            if end { "scene over" } else { "COST" },
            s.frames,
            s.total_us / u64::from(s.frames),
            s.max_us,
            s.missed
        );
    }
    if end {
        r.stats = Stats::default();
    }
}

/// The picture that another one took the place of goes back to VISE once the game is done with it.
fn give_back_old(now: u64) {
    let key = {
        let mut r = run();
        let Some(o) = r.old.as_mut().filter(|o| now >= o.used + RELEASE_AFTER_MS && now >= o.next_release) else { return };
        o.next_release = now + 1_000;
        o.key
    };
    // An older VISE keeps it: the next picture but one goes in the same place.
    let api = crate::vise_phone::picture_release_api();
    let status = api.map_or(OK, |(ctx, release)| unsafe { release(ctx as *mut c_void, key) });
    if status == OK || status == NOT_FOUND {
        run().old = None;
    }
}

/// Outside of a scene VISE gets its picture back.
fn give_back(now: u64) {
    let key = {
        let mut r = run();
        if r.painting {
            return;
        }
        r.painted = None;
        PENDING.store(false, Ordering::Release);
        r.content = None;
        let Some((key, ..)) = r.held else { return };
        if now < r.last_used + RELEASE_AFTER_MS || now < r.next_release {
            return;
        }
        r.next_release = now + 1_000;
        key
    };
    // An older VISE keeps it: the next scene puts its own in the same place.
    let Some((ctx, release)) = crate::vise_phone::picture_release_api() else { return };
    let status = unsafe { release(ctx as *mut c_void, key) };
    if status == OK || status == NOT_FOUND {
        let mut r = run();
        (r.held, r.alone) = (None, false);
        drop(r);
        tracing::info!("intimacy/scene_panel: picture given back to VISE");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sprite::N_DRAW;
    use crate::sprite::{Hook, png};
    use crate::keybinds::Preset;
    use crate::sim::isolated;
    use std::sync::atomic::{AtomicI32, AtomicU32};

    fn row(lines: &[Line], label: &str) -> Option<Vec<String>> {
        lines.iter().find_map(|l| match l {
            Line::Row(k, t) if *t == label => Some(
                k.iter().map(|c| match c { Cap::Key(t) => t.clone(), Cap::Join(t) => (*t).to_owned() }).collect(),
            ),
            _ => None,
        })
    }

    #[test]
    fn says_every_control_with_the_real_keys() {
        let mut b = Bindings::for_preset(Preset::VodkaSafe);
        let c = content(&b);
        for (label, keys) in [
            ("Next / previous stage", vec!["PgUp", "PgDn"]),
            ("Next / previous animation", vec!["Ins", "Del"]),
            ("Faster / slower", vec!["Num +", "Num -"]),
            ("Change outfit", vec!["F9"]),
            ("End scene", vec!["Backspace"]),
            ("Change camera", vec!["F6"]),
            ("Hide controls", vec!["Num ."]),
            ("Choose who to move", vec!["Num 0"]),
        ] {
            assert_eq!(row(&c.normal, label).unwrap(), keys, "{label}");
            assert_eq!(row(&c.place, label).unwrap(), keys, "{label}");
        }
        for (label, keys) in [
            ("Left / right", vec!["Num 4", "Num 6"]),
            ("Forward / back", vec!["Num 8", "Num 2"]),
            ("Up / down", vec!["Num 9", "Num 7"]),
            ("Rotate", vec!["Num /", "Num *"]),
            ("Reset position", vec!["Num 5"]),
            ("Angle down / up", vec!["Num 1", "Num 3"]),
        ] {
            assert_eq!(row(&c.place, label).unwrap(), keys, "{label}");
            assert!(row(&c.normal, label).is_none(), "{label}: only while placing");
        }
        assert_eq!(c.folded, [Line::Row(vec![Cap::Key("Num .".into())], "Show controls")]);
        assert!(c.place.contains(&Line::PlaceHead) && !c.normal.contains(&Line::PlaceHead));

        // Rebound, unbound and combined keys are said as they are.
        b.keys[Action::EndScene.idx()] = KeyPair::single(0x7B);
        b.keys[Action::CycleOutfit.idx()] = KeyPair::NONE;
        b.keys[Action::NudgeReset.idx()] = KeyPair::combo(keybinds::VK_CONTROL, i32::from(b'R'));
        let c = content(&b);
        assert_eq!(row(&c.normal, "End scene").unwrap(), ["F12"]);
        assert!(row(&c.normal, "Change outfit").is_none());
        assert_eq!(row(&c.place, "Reset position").unwrap(), ["Ctrl+R"]);

        b.keys[Action::FoldPanel.idx()] = KeyPair::single(i32::from(b'H'));
        let c = content(&b);
        assert_eq!(row(&c.folded, "Show controls").unwrap(), ["H"]);
        assert_eq!(row(&c.place, "Hide controls").unwrap(), ["H"]);

        // The fold key taken by an action, by hand in the file: it stays that action's.
        b.keys[Action::CycleOutfit.idx()] = b.get(Action::FoldPanel);
        for keys in [b.get(Action::FoldPanel), KeyPair::NONE] {
            b.keys[Action::FoldPanel.idx()] = keys;
            let c = content(&b);
            assert!(fold_key(&b).is_none() && c.folded.is_empty() && row(&c.normal, "Hide controls").is_none());
        }
    }

    #[test]
    fn every_preset_can_fold() {
        for (p, key) in [(Preset::Default, "Num ."), (Preset::Tkl, "N"), (Preset::VodkaSafe, "Num ."), (Preset::VodkaTkl, "N")] {
            assert_eq!(fold_key(&Bindings::for_preset(p)).as_deref(), Some(key));
        }
    }

    #[test]
    fn says_what_the_controller_really_does() {
        let mut b = Bindings::for_preset(Preset::VodkaSafe);
        for (swapped, act, mv) in [(false, "L1/LB", "R1/RB"), (true, "R1/RB", "L1/LB")] {
            b.pad = Bindings::pad_defaults(swapped);
            let c = pad_content(&b);
            for (label, caps) in [
                ("Next / previous stage", vec![act, "+", "D-pad \u{2192}", "D-pad \u{2190}"]),
                ("Next / previous animation", vec![act, "+", "Square/X", "Cross/A"]),
                ("Faster / slower", vec![act, "+", "D-pad \u{2191}", "D-pad \u{2193}"]),
                ("Change outfit", vec![act, "+", "Triangle/Y"]),
                ("End scene", vec![act, "+", "Circle/B"]),
                ("Change camera", vec![act, "+", mv]),
                ("Look", vec!["Right stick"]),
                ("Zoom in / out", vec!["R2/RT", "L2/LT"]),
                ("Choose who to move", vec![mv, "+", "R3"]),
                ("Move", vec![mv, "+", "Left stick"]),
            ] {
                assert_eq!(row(&c.normal, label).unwrap(), caps, "{label}");
                assert_eq!(row(&c.place, label).unwrap(), caps, "{label}");
            }
            for (label, caps) in [
                ("Up / down", vec![mv, "+", "Right stick \u{2191}\u{2193}", "or", "D-pad \u{2191}\u{2193}"]),
                ("Rotate", vec![mv, "+", "Right stick \u{2190}\u{2192}", "or", "D-pad \u{2190}\u{2192}"]),
                ("Reset position", vec![mv, "+", "L3"]),
            ] {
                assert_eq!(row(&c.place, label).unwrap(), caps, "{label}");
                assert!(row(&c.normal, label).is_none());
            }
            // Not bound, or without a button of its own.
            assert!(row(&c.place, "Angle down / up").is_none() && row(&c.place, "Hide controls").is_none());
            assert_eq!(row(&c.folded, "Show controls").unwrap(), ["Num ."]);
        }
        // Another button, another held button, none at all.
        b.pad = Bindings::pad_defaults(false);
        b.pad[PadAction::EndScene.idx()] = PadBind::single(gamepad::BTN_BACK);
        b.pad[PadAction::PrevStage.idx()] = PadBind::combo(gamepad::BTN_LTHUMB, gamepad::BTN_A);
        b.pad[PadAction::SpeedDown.idx()] = PadBind::single(gamepad::BTN_DPAD_DOWN);
        b.pad[PadAction::CycleOutfit.idx()] = PadBind::NONE;
        b.pad[PadAction::ErectUp.idx()] = PadBind::combo(gamepad::BTN_LB, gamepad::BTN_LTHUMB);
        b.pad[PadAction::MoveMod.idx()] = PadBind::single(gamepad::BTN_LT);
        let c = pad_content(&b);
        assert_eq!(row(&c.normal, "End scene").unwrap(), ["Create/Back"]);
        assert_eq!(row(&c.normal, "Next / previous stage").unwrap(), ["L1/LB", "+", "D-pad \u{2192}", "/", "L3", "+", "Cross/A"]);
        assert_eq!(row(&c.normal, "Faster / slower").unwrap(), ["L1/LB", "+", "D-pad \u{2191}", "/", "D-pad \u{2193}"]);
        assert!(row(&c.normal, "Change outfit").is_none());
        assert_eq!(row(&c.place, "Angle down / up").unwrap(), ["L1/LB", "+", "L3"]);
        assert_eq!(row(&c.normal, "Move").unwrap(), ["L2/LT", "+", "Left stick"]);
        assert_eq!(row(&c.normal, "Zoom in").unwrap(), ["R2/RT"], "the left trigger moves the scene");
        for (bind, caps) in [
            (PadBind::combo(gamepad::BTN_LB, gamepad::BTN_LTHUMB), Some(vec!["L1/LB", "+", "L3"])),
            (PadBind::combo(gamepad::BTN_LTHUMB, gamepad::BTN_RTHUMB), Some(vec!["L3", "+", "R3"])),
            (PadBind::NONE, None),
        ] {
            b.pad[PadAction::ResetPos.idx()] = bind;
            let shown = row(&pad_content(&b).place, "Reset position").map(|r| r.iter().map(|c| c.to_string()).collect::<Vec<_>>());
            assert_eq!(shown, caps.map(|c| c.into_iter().map(str::to_owned).collect()));
        }
        b.pad[PadAction::MoveMod.idx()] = PadBind::NONE;
        let c = pad_content(&b);
        assert!(row(&c.place, "Move").is_none() && row(&c.place, "Choose who to move").is_none());
        assert!(!c.normal.contains(&Line::Head("PLACE")));
    }

    #[test]
    fn names_who_is_moved() {
        for (mode, player_first, who) in [
            (2, true, Target::Both),
            (2, false, Target::Both),
            (3, true, Target::Third),
            (3, false, Target::Third),
            (1, true, Target::You),
            (0, true, Target::Partner),
            (1, false, Target::Partner),
            (0, false, Target::You),
        ] {
            assert_eq!(Target::of(mode, player_first), who);
        }
    }

    #[test]
    fn fluid_follows_the_keyboard_binding_in_both_open_views() {
        let mut b = Bindings::for_preset(Preset::VodkaSafe);
        b.keys[Action::Fluid.idx()] = KeyPair::single(0x7A);
        let shown = keyboard_content(&b, true);
        for lines in [&shown.normal, &shown.place] {
            assert_eq!(row(lines, "Fluid").unwrap(), ["F11"]);
        }
        assert!(row(&shown.folded, "Fluid").is_none());
        assert_eq!(row(&pad_content(&b).normal, "Fluid").is_some(), crate::climax_fluid_probe::enabled());
        let hidden = keyboard_content(&b, false);
        assert!(row(&hidden.normal, "Fluid").is_none());
        assert_eq!(height_of(&shown.place) - height_of(&hidden.place), ROW_H);
        b.keys[Action::Fluid.idx()] = KeyPair::single(0x7B);
        let changed = keyboard_content(&b, true);
        assert_ne!(shown, changed);
        assert_eq!(row(&changed.place, "Fluid").unwrap(), ["F12"]);
        b.keys[Action::Fluid.idx()] = KeyPair::NONE;
        assert_eq!(keyboard_content(&b, true), hidden);
    }

    #[test]
    fn fits_on_the_screen_and_in_the_picture() {
        let mut all: Vec<Content> =
            [Preset::Default, Preset::Tkl, Preset::VodkaSafe, Preset::VodkaTkl]
                .map(|p| keyboard_content(&Bindings::for_preset(p), true)).to_vec();
        for swapped in [false, true] {
            let mut b = Bindings::for_preset(Preset::VodkaSafe);
            b.pad = Bindings::pad_defaults(swapped);
            b.pad[PadAction::ErectUp.idx()] = PadBind::combo(gamepad::BTN_LB, gamepad::BTN_LTHUMB);
            all.push(pad_content(&b));
        }
        for c in all {
            let p = paint(&c).unwrap();
            assert!(p.width <= 1024 && p.height <= 4096, "{}x{}", p.width, p.height);
            assert_eq!(p.rgba.len(), (p.width * p.height * 4) as usize);
            for v in [View::Folded, View::Normal, View::Place(Target::You), View::Place(Target::Third)] {
                let s = sprites(v, &p.parts, (p.width, p.height));
                assert_eq!(s.len(), if matches!(v, View::Place(_)) { 2 } else { 1 });
                for Sprite { at: [x, y, w, h], uv: [u1, v1, u2, v2] } in s {
                    assert!(x - w / 2.0 > 0.5 && x + w / 2.0 < 1.0 && y - h / 2.0 > 0.0 && y + h / 2.0 < 1.0);
                    assert!(0.0 <= u1 && u1 < u2 && u2 <= 1.0 && 0.0 <= v1 && v1 < v2 && v2 <= 1.0);
                }
            }
        }
    }

    // The scene, with a pretended VISE, ViceHook and game --------------------------------------

    static STATUS: AtomicI32 = AtomicI32::new(OK);
    static IN_DICT: AtomicBool = AtomicBool::new(true);
    static REFUSE_DRAW: AtomicBool = AtomicBool::new(false);
    static GAME_FRAME: AtomicU32 = AtomicU32::new(1);
    static UPLOADS: AtomicU32 = AtomicU32::new(0);
    static RELEASED: AtomicU32 = AtomicU32::new(0);
    static CALL: Mutex<(u64, Vec<u64>)> = Mutex::new((0, Vec::new()));
    static DRAWN: Mutex<Vec<Vec<u64>>> = Mutex::new(Vec::new());
    const KEY: u64 = 0x1234_5678_9ABC;
    /// The keys VISE has, and until when the game may draw each one.
    static IN_VISE: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
    static CLOCK: AtomicU64 = AtomicU64::new(0);
    /// How many names it has room for.
    static ROOM: AtomicU32 = AtomicU32::new(64);

    fn game_is_done_with(key: u64) -> bool {
        IN_VISE.lock().unwrap().iter().all(|p| p.0 != key || CLOCK.load(Ordering::Relaxed) >= p.1)
    }

    unsafe extern "C" fn put(_: *mut c_void, name: *const i8, w: u32, h: u32, _: *const u8, len: usize, key: *mut u64) -> i32 {
        assert_eq!(len, (w * h * 4) as usize);
        UPLOADS.fetch_add(1, Ordering::Relaxed);
        let k = KEY + NAMES.iter().position(|n| n.0 == unsafe { CStr::from_ptr(name) }).unwrap() as u64;
        let mut s = STATUS.load(Ordering::Relaxed);
        let has = IN_VISE.lock().unwrap().iter().any(|p| p.0 == k);
        if s == OK && !has && IN_VISE.lock().unwrap().len() >= ROOM.load(Ordering::Relaxed) as usize {
            s = FULL;
        }
        if s == OK {
            assert!(game_is_done_with(k), "replaced while the game may draw it");
            let mut v = IN_VISE.lock().unwrap();
            v.retain(|p| p.0 != k);
            v.push((k, 0));
            unsafe { *key = k };
        }
        s
    }
    unsafe extern "C" fn release(_: *mut c_void, key: u64) -> i32 {
        assert!(game_is_done_with(key), "given back while the game may draw it");
        let mut v = IN_VISE.lock().unwrap();
        assert!(v.iter().any(|p| p.0 == key), "given back twice");
        v.retain(|p| p.0 != key);
        RELEASED.fetch_add(1, Ordering::Relaxed);
        OK
    }
    unsafe extern "C" fn register(_: *mut c_void, _: unsafe extern "C" fn()) {}
    unsafe extern "C" fn wait(_: u32) {}
    unsafe extern "C" fn init(h: u64) {
        *CALL.lock().unwrap() = (h, Vec::new());
    }
    unsafe extern "C" fn push(v: u64) {
        CALL.lock().unwrap().1.push(v);
    }
    unsafe extern "C" fn call() -> *mut u64 {
        static ANSWER: AtomicU64 = AtomicU64::new(0);
        let (h, args) = CALL.lock().unwrap().clone();
        let v = match h {
            N_FRAME => u64::from(GAME_FRAME.load(Ordering::Relaxed)),
            N_IN_DICT => {
                assert_eq!(args[1], u64::from(joaat32(NAMES[(args[0] - KEY) as usize].1)));
                u64::from(IN_DICT.load(Ordering::Relaxed))
            }
            N_DRAW if REFUSE_DRAW.load(Ordering::Relaxed) => return std::ptr::null_mut(),
            N_DRAW => {
                assert_eq!(args.len(), 15);
                let until = CLOCK.load(Ordering::Relaxed) + 300;
                IN_VISE.lock().unwrap().iter_mut().find(|p| p.0 == args[0]).expect("VISE does not have it").1 = until;
                DRAWN.lock().unwrap().push(args);
                0
            }
            _ => panic!("unknown call {h:#x}"),
        };
        ANSWER.store(v, Ordering::Relaxed);
        ANSWER.as_ptr()
    }
    unsafe extern "C" fn exists(_: u64) -> u8 {
        1
    }

    struct Scene {
        t: u64,
        binds: Bindings,
        target: Target,
    }
    impl Scene {
        fn new() -> Self {
            crate::prompt::sim_prompts::install();
            crate::vise_phone::set_picture_api(Some(put));
            crate::vise_phone::set_picture_release(Some(release));
            crate::sprite::sim_hook(Some(Hook { register, wait, init, push, call, exists }));
            set_enabled(true);
            crate::SCENE_ACTIVE.store(true, Ordering::Release);
            Self { t: crate::now_ms() + 1_000, binds: Bindings::for_preset(Preset::VodkaSafe), target: Target::Both }
        }
        /// One frame: the mod's tick, then our script if it runs. Returns what was drawn.
        fn step(&mut self, script: bool, fold: bool) -> Vec<Vec<u64>> {
            self.t += 20;
            GAME_FRAME.fetch_add(1, Ordering::Relaxed);
            DRAWN.lock().unwrap().clear();
            frame(self.t, crate::rva::is_game_paused(), &self.binds, fold, self.target);
            CLOCK.store(self.t, Ordering::Relaxed);
            if script {
                script_step(self.t);
            }
            DRAWN.lock().unwrap().clone()
        }
        fn until_drawn(&mut self) -> bool {
            for _ in 0..500 {
                if !self.step(true, false).is_empty() {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
                self.t -= 15;
            }
            false
        }
        /// Until the painting is over and VISE has answered.
        fn settle(&mut self) {
            for _ in 0..500 {
                self.step(true, false);
                if FAILED.load(Ordering::Relaxed) || UPLOADS.load(Ordering::Relaxed) != 0 {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("never settled");
        }
        fn end(&mut self) {
            crate::SCENE_ACTIVE.store(false, Ordering::Release);
            for _ in 0..40 {
                assert!(self.step(true, false).is_empty(), "nothing outside of the scene");
            }
        }
        /// Panel or prompts, by the panel's own clock.
        fn covered(&self) -> bool {
            covers(self.t)
        }
    }

    /// `scene_prompts` reads the real clock, so it is asked with the panel's state moved to it.
    fn native_prompts() -> usize {
        crate::scene_prompts::pump_locked(crate::now_ms());
        crate::prompt::sim_prompts::scene_texts().len()
    }

    #[test]
    fn draws_folds_and_follows_who_is_moved() {
        isolated("scene_panel::tests::draws_folds_and_follows_who_is_moved", || {
            let mut s = Scene::new();
            assert!(s.until_drawn());
            assert!(s.covered());
            assert_eq!(native_prompts(), 0, "no native prompts under the panel");
            let normal = s.step(true, false);
            assert_eq!(normal.len(), 1);
            assert_eq!(normal[0][..2], [KEY, u64::from(joaat32(NAMES[0].1))]);
            // Twice in one frame of the game: drawn once.
            DRAWN.lock().unwrap().clear();
            script_step(s.t);
            assert!(DRAWN.lock().unwrap().is_empty());

            // A placement key brings its part, with the name of who moves, for a while.
            place_used(s.t);
            let mut names = Vec::new();
            for who in TARGETS {
                s.target = who;
                let d = s.step(true, false);
                assert_eq!(d.len(), 2);
                assert_ne!(d[0], normal[0]);
                names.push(d[1].clone());
            }
            assert!(names[0] != names[1] && names[1] != names[2] && names[0] != names[2]);
            for _ in 0..PLACE_MS / 20 {
                s.step(true, false);
            }
            assert_eq!(s.step(true, false), normal);

            // Folded it stays folded, also while placing and in the next scene.
            let folded = s.step(true, true);
            assert!(folded.len() == 1 && folded != normal);
            place_used(s.t);
            assert_eq!(s.step(true, false), folded);
            s.end();
            assert_eq!(RELEASED.load(Ordering::Relaxed), 1, "VISE has its picture back, once");
            assert!(run().held.is_none());
            crate::SCENE_ACTIVE.store(true, Ordering::Release);
            assert!(s.until_drawn());
            assert_eq!(s.step(true, false), folded);
            assert_eq!(s.step(true, true), normal);
            assert_eq!(UPLOADS.load(Ordering::Relaxed), 2, "one picture a scene");

            // New keys: a new picture in the other place, and the panel is never gone meanwhile.
            s.binds.keys[Action::EndScene.idx()] = KeyPair::single(0x7B);
            for _ in 0..200 {
                assert_eq!(s.step(true, false).len(), 1);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            assert_eq!(UPLOADS.load(Ordering::Relaxed), 3);
            // The one before has gone back too.
            assert_eq!(RELEASED.load(Ordering::Relaxed), 2);
            assert!(run().old.is_none());
        });
    }

    /// Changed again and again, faster than the game is done with a picture. `put` and `release` fail if it is too soon.
    #[test]
    fn a_picture_in_use_is_not_replaced() {
        isolated("scene_panel::tests::a_picture_in_use_is_not_replaced", || {
            let mut s = Scene::new();
            assert!(s.until_drawn());
            let change = |s: &mut Scene, vk: i32, frames: usize| {
                s.binds.keys[Action::EndScene.idx()] = KeyPair::single(vk);
                (0..frames)
                    .filter(|_| {
                        std::thread::sleep(std::time::Duration::from_millis(4));
                        s.step(true, false).is_empty()
                    })
                    .count()
            };
            for vk in [0x7B, 0x7A, 0x79, 0x78, 0x77] {
                assert_eq!(change(&mut s, vk, 12), 0, "never a frame without it");
            }
            assert_eq!(change(&mut s, 0x76, 60), 0);
            assert!(!run().painting && run().painted.is_none());
            // An older VISE keeps them.
            crate::vise_phone::set_picture_release(None);
            for vk in [0x7B, 0x7A, 0x79] {
                assert_eq!(change(&mut s, vk, 40), 0);
            }
            crate::vise_phone::set_picture_release(Some(release));
            assert_eq!(change(&mut s, 0x78, 60), 0);
            // No room for the other name: away for a moment, never the prompts, and the new one comes.
            assert_eq!(IN_VISE.lock().unwrap().len(), 1);
            ROOM.store(1, Ordering::Relaxed);
            let gone = change(&mut s, 0x77, 100);
            assert!((10..=25).contains(&gone) && s.covered(), "{gone}");
            assert!(run().painted.is_none() && !FAILED.load(Ordering::Relaxed));
            s.end();
            assert!(IN_VISE.lock().unwrap().is_empty());
        });
    }

    #[test]
    fn hidden_when_it_should_be_without_the_prompts_coming_back() {
        isolated("scene_panel::tests::hidden_when_it_should_be_without_the_prompts_coming_back", || {
            let mut s = Scene::new();
            assert!(s.until_drawn());
            // One of our boxes is open.
            crate::native_ui::open_club_clockin_modal("t");
            for _ in 0..200 {
                assert!(s.step(true, false).is_empty() && s.covered());
            }
            crate::native_ui::dismiss_kitchen_choice_modal();
            assert_eq!(s.step(true, false).len(), 1);
            // Paused: scripts stand still for as long as it takes.
            let pauses = crate::rva::BASE.load(Ordering::Relaxed) + 0x0744_62F0;
            unsafe { crate::sim::put(pauses, 1u64) };
            assert!(crate::rva::is_game_paused());
            for i in 0..500 {
                assert!(s.step(i % 2 == 0, false).is_empty() && s.covered());
            }
            unsafe { crate::sim::put(pauses, 0u64) };
            assert_eq!(s.step(true, false).len(), 1);
            // Controller in hand: the panel stays, without the prompts.
            crate::ACTIVE_INPUT_KBM.store(false, Ordering::Relaxed);
            assert!(s.step(true, false).len() == 1 && s.covered());
            assert_eq!(native_prompts(), 0);
            crate::ACTIVE_INPUT_KBM.store(true, Ordering::Relaxed);
            assert_eq!(s.step(true, false).len(), 1);
            // Off in the middle of a scene.
            set_enabled(false);
            assert!(s.step(true, false).is_empty() && !s.covered());
            assert_eq!(native_prompts(), 0, "and nothing else either: both switches are off");
        });
    }

    /// Whose controls the panel says, once whatever was being painted is there. Never a frame without it.
    fn shown_after(s: &mut Scene, ms: u64) -> bool {
        for _ in 0..ms / 20 {
            assert!(s.step(true, false).len() == 1 && s.covered());
        }
        for _ in 0..500 {
            if !run().painting && !PENDING.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
            assert_eq!(s.step(true, false).len(), 1);
            s.t -= 20;
        }
        run().content.as_ref().unwrap().measured
    }

    #[test]
    fn follows_the_device_in_use_without_flicker() {
        isolated("scene_panel::tests::follows_the_device_in_use_without_flicker", || {
            let hand = |pad: bool| crate::ACTIVE_INPUT_KBM.store(!pad, Ordering::Relaxed);
            let mut s = Scene::new();
            // Begun with the controller: its controls at once.
            hand(true);
            assert!(s.until_drawn() && shown_after(&mut s, 0));
            assert_eq!(UPLOADS.load(Ordering::Relaxed), 1);
            assert_eq!(native_prompts(), 0);
            hand(false);
            assert!(shown_after(&mut s, FOLLOW_MS - 60), "not yet");
            assert!(!shown_after(&mut s, 200));
            assert_eq!(UPLOADS.load(Ordering::Relaxed), 2);
            // Both at once, for a long time: nothing moves.
            for i in 0..400 {
                hand(i % 3 != 0);
                assert_eq!(s.step(true, false).len(), 1);
            }
            hand(false);
            assert!(!shown_after(&mut s, 1_000));
            assert_eq!(UPLOADS.load(Ordering::Relaxed), 2);
            assert_eq!(native_prompts(), 0);
            // Chosen by hand it does not follow anything.
            set_controls(2);
            assert!(shown_after(&mut s, 100));
            hand(true);
            hand(false);
            assert!(shown_after(&mut s, 1_000));
            set_controls(1);
            assert!(!shown_after(&mut s, 100));
            hand(true);
            assert!(!shown_after(&mut s, 1_000));
            assert_eq!(native_prompts(), 0);
            set_controls(0);
            assert!(shown_after(&mut s, 1_000));
            // Placed with the controller: who is moved is said too.
            place_used(s.t);
            assert_eq!(s.step(true, false).len(), 2);
            // Over: each picture is given back once.
            s.end();
            assert_eq!(RELEASED.load(Ordering::Relaxed), UPLOADS.load(Ordering::Relaxed));
            // It breaks in the controller's version: its own prompts come back.
            crate::SCENE_ACTIVE.store(true, Ordering::Release);
            assert!(s.until_drawn());
            REFUSE_DRAW.store(true, Ordering::Relaxed);
            s.step(true, false);
            assert!(!s.covered());
            assert_eq!(native_prompts(), 3);
            assert!(crate::prompt::sim_prompts::scene_texts().iter().all(|t| t.contains("L1/LB")));
        });
    }

    /// Runs a scene that goes wrong and checks that the native prompts are there.
    fn goes_wrong(spoil: fn(), settle: bool) {
        let mut s = Scene::new();
        spoil();
        if settle {
            s.settle();
        }
        for _ in 0..STALE_MS / 20 + 5 {
            assert!(s.step(true, false).is_empty());
        }
        assert!(!s.covered());
        // The real clock is behind the pretended one.
        LAST_OK.store(0, Ordering::Relaxed);
        std::thread::sleep(std::time::Duration::from_millis(STALE_MS.saturating_sub(crate::now_ms()) + 10));
        assert_eq!(native_prompts(), 3);
        crate::SCENE_ACTIVE.store(false, Ordering::Release);
        assert_eq!(native_prompts(), 0);
    }

    #[test]
    fn prompts_without_vise() {
        isolated("scene_panel::tests::prompts_without_vise", || {
            goes_wrong(|| crate::vise_phone::set_picture_api(None), false);
            assert!(FAILED.load(Ordering::Relaxed));
        });
    }
    #[test]
    fn prompts_without_vicehook() {
        isolated("scene_panel::tests::prompts_without_vicehook", || {
            goes_wrong(|| crate::sprite::sim_hook(None), false);
            assert!(FAILED.load(Ordering::Relaxed));
        });
    }
    #[test]
    fn prompts_when_vise_is_full() {
        isolated("scene_panel::tests::prompts_when_vise_is_full", || {
            goes_wrong(|| STATUS.store(FULL, Ordering::Relaxed), true);
            assert_eq!(UPLOADS.load(Ordering::Relaxed), 1);
            assert!(FAILED.load(Ordering::Relaxed));
        });
    }
    #[test]
    fn prompts_while_vise_does_not_take_it() {
        isolated("scene_panel::tests::prompts_while_vise_does_not_take_it", || {
            goes_wrong(|| STATUS.store(UNAVAILABLE, Ordering::Relaxed), true);
            // Not given up: the next scene, or a later moment of this one, can work.
            assert!(!FAILED.load(Ordering::Relaxed) && UPLOADS.load(Ordering::Relaxed) > 5);
        });
    }
    #[test]
    fn prompts_when_the_game_lacks_the_picture() {
        isolated("scene_panel::tests::prompts_when_the_game_lacks_the_picture", || {
            goes_wrong(|| IN_DICT.store(false, Ordering::Relaxed), true);
        });
    }
    #[test]
    fn prompts_when_the_sprite_call_is_refused() {
        isolated("scene_panel::tests::prompts_when_the_sprite_call_is_refused", || {
            goes_wrong(|| REFUSE_DRAW.store(true, Ordering::Relaxed), true);
            assert!(FAILED.load(Ordering::Relaxed));
        });
    }

    #[test]
    fn prompts_when_our_script_stops_and_panel_again_when_it_runs() {
        isolated("scene_panel::tests::prompts_when_our_script_stops_and_panel_again_when_it_runs", || {
            let mut s = Scene::new();
            assert!(s.until_drawn());
            for _ in 0..STALE_MS / 20 + 1 {
                s.step(false, false);
            }
            assert!(!s.covered());
            assert_eq!(s.step(true, false).len(), 1);
            assert!(s.covered());
            // A fault in one scene is not carried into the next one.
            REFUSE_DRAW.store(true, Ordering::Relaxed);
            s.step(true, false);
            assert!(!s.covered());
            REFUSE_DRAW.store(false, Ordering::Relaxed);
            s.end();
            crate::SCENE_ACTIVE.store(true, Ordering::Release);
            assert!(s.until_drawn() && s.covered());
        });
    }

    #[test]
    fn does_nothing_when_off() {
        isolated("scene_panel::tests::does_nothing_when_off", || {
            let mut s = Scene::new();
            set_enabled(false);
            for _ in 0..50 {
                assert!(s.step(true, true).is_empty());
            }
            assert!(run().content.is_none() && UPLOADS.load(Ordering::Relaxed) == 0 && !FOLDED.load(Ordering::Relaxed));
        });
    }

    /// The box of the car with the panel's words is the folded panel, pixel by pixel, and in the same place.
    #[test]
    fn the_small_one_is_the_folded_panel() {
        let binds = Bindings::for_preset(Preset::VodkaSafe);
        for l in crate::lang::Lang::ALL {
            crate::lang::sim::with(l, || {
                let p = paint(&content(&binds)).unwrap();
                let s = Small::key(binds.get(Action::FoldPanel), "Show controls").unwrap().paint().unwrap();
                let f = p.parts.folded;
                assert_eq!(sprites(View::Folded, &p.parts, (p.width, p.height))[0].at, s.sprite.at);
                assert_eq!((f.x, f.y, s.size.0, s.size.1), (0.0, 0.0, f.w.ceil() as u32, f.h as u32));
                for y in 0..s.size.1 as usize {
                    let row = s.size.0 as usize * 4;
                    assert!(s.rgba[y * row..][..row] == p.rgba[y * p.width as usize * 4..][..row], "{l:?} line {y}");
                }
                // The longest names stay on it: nothing touches its right edge.
                let b = PadBind::combo(gamepad::BTN_LT, gamepad::BTN_DPAD_DOWN);
                let s = Small::button(b, "Show options").unwrap().paint().unwrap();
                assert!(s.size.0 <= 1024 && s.sprite.at[0] - s.sprite.at[2] / 2.0 > 0.5);
                let clear = |x: usize| (30..s.size.1 as usize - 30).all(|y| s.rgba[(y * s.size.0 as usize + x) * 4..][..3] == BOX[..3]);
                assert!((s.size.0 as usize - 20..s.size.0 as usize - 4).all(clear), "{l:?}");
            });
        }
    }

    /// What the box and the two notices of the car say, in every language: in it, whole, and with letters their font has.
    #[test]
    fn the_car_is_written_in_every_language() {
        use crate::lang::{Lang, Way, text};
        for l in Lang::ALL {
            crate::lang::sim::with(l, || {
                let own = shown("Show options").into_owned();
                assert_eq!(own == "Show options", l == Lang::En, "{l:?}");
                let pen = Pen::new(&fonts()).unwrap();
                assert!(pen.has(Face::Label as usize, &own), "{l:?}: {own}");
                let ink = pen.ink(&own, Face::Label as usize).unwrap();
                for bind in [PadBind::single(gamepad::BTN_LB), PadBind::combo(gamepad::BTN_LT, gamepad::BTN_DPAD_DOWN)] {
                    let s = Small::button(bind, "Show options").unwrap().paint().unwrap();
                    assert!(s.size.0 as f32 / SCALE >= ink.units() + 2.0 * PAD, "{l:?}: cut");
                }
                let pen = Pen::new(&[crate::talk_ui::plain_letters()]).unwrap();
                for key in ["Num .", "L1/LB+DpadDown"] {
                    for en in [format!("Car options hidden. {key} shows them again."), format!("Car options shown. {key} hides them.")] {
                        let own = text(Way::Painted, &en).into_owned();
                        assert_eq!(own == en, l == Lang::En, "{l:?}: {en}");
                        assert!(own.contains(key) && pen.has(0, &own), "{l:?}: {own}");
                        let p = crate::talk_ui::paint_line(&own, Default::default()).unwrap();
                        assert!(p.w > 0 && p.h > 0, "{l:?}");
                    }
                }
            });
        }
    }

    // Sample --------------------------------------------------------------------------------------

    /// Lays the sprites on a pretended screen the way the game is asked to.
    fn screen(p: &Painted, view: View, w: usize, h: usize) -> Vec<u8> {
        let mut out: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let (x, y) = (i % w, i / w);
                let v = 70 + (x * 60 / w + y * 50 / h) as u8;
                [v, v - 10, v - 25]
            })
            .collect();
        for s in sprites(view, &p.parts, (p.width, p.height)) {
            let [cx, cy, sw, sh] = s.at;
            let (x0, y0) = ((cx - sw / 2.0) * w as f32, (cy - sh / 2.0) * h as f32);
            let (pw, ph) = (sw * w as f32, sh * h as f32);
            for y in y0.max(0.0) as usize..((y0 + ph).ceil() as usize).min(h) {
                for x in x0.max(0.0) as usize..((x0 + pw).ceil() as usize).min(w) {
                    // Four samples a pixel.
                    let mut sum = [0f32; 4];
                    for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                        let (u, v) = ((x as f32 + dx - x0) / pw, (y as f32 + dy - y0) / ph);
                        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                            continue;
                        }
                        let tx = ((s.uv[0] + (s.uv[2] - s.uv[0]) * u) * p.width as f32) as usize;
                        let ty = ((s.uv[1] + (s.uv[3] - s.uv[1]) * v) * p.height as f32) as usize;
                        let t = &p.rgba[(ty * p.width as usize + tx) * 4..][..4];
                        let a = f32::from(t[3]) / 255.0;
                        (0..3).for_each(|i| sum[i] += f32::from(t[i]) * a / 4.0);
                        sum[3] += a / 4.0;
                    }
                    let o = &mut out[(y * w + x) * 3..][..3];
                    (0..3).for_each(|i| o[i] = (f32::from(o[i]) * (1.0 - sum[3]) + sum[i]) as u8);
                }
            }
        }
        out
    }

    /// Writes the sample pictures into the folder `VISF_PANEL_PNG`, with the keys of the file `VISF_PANEL_KEYS`.
    #[test]
    fn sample_pictures() {
        let Some(dir) = std::env::var_os("VISF_PANEL_PNG").map(std::path::PathBuf::from) else { return };
        let binds = std::env::var_os("VISF_PANEL_KEYS")
            .map_or_else(|| Bindings::for_preset(Preset::VodkaSafe), |f| Bindings::parse_ini(&std::fs::read_to_string(f).unwrap()));
        let views = [("folded", View::Folded), ("normal", View::Normal), ("place", View::Place(Target::Partner))];
        let mut shots = Vec::new();
        for (device, words) in [("", content(&binds)), ("controller-", pad_content(&binds))] {
            let p = paint(&words).unwrap();
            println!("picture {device}{}x{}", p.width, p.height);
            for (name, v) in views {
                for (w, h) in [(1920, 1080), (1280, 720), (3840, 2160)] {
                    std::fs::write(dir.join(format!("panel-{device}{name}-{h}.png")), png(w, h, &screen(&p, v, w, h))).unwrap();
                }
                if device.is_empty() || v != View::Folded {
                    shots.push(screen(&p, v, 1920, 1080));
                }
            }
        }
        // Side by side, cut from the 1080 screens: keyboard, then controller.
        let (cw, ch) = (520, 760);
        let count = shots.len();
        let all: Vec<u8> = (0..ch)
            .flat_map(|y| shots.iter().flat_map(move |s| s[((1080 - ch + y) * 1920 + 1920 - cw) * 3..][..cw * 3].iter().copied()))
            .collect();
        std::fs::write(dir.join("panel-muestra.png"), png(cw * count, ch, &all)).unwrap();
    }
}
