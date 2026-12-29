//! Fork: the places set by hand during a scene, kept for each animation.
//!
//! Whoever is moved with the position keys (or the controller), the whole scene and the male angle are saved by
//! themselves a moment after the last step, and are there again the next time that animation is on. They are kept by
//! the part each one has in the animation, never by who it is: `male` and `female` with a man and a woman, and
//! `person1` to `person3`, the places of the animation, with two of the same sex or three people.
//!
//! The file is `intimacy-positions.ini`, beside `intimacy-keys.ini`. It is read once, at the start, and written by a
//! thread of its own: only the lines that changed, and never over the file that is there. A line that cannot be
//! used, or an animation that is not installed, is left as it is and does nothing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

use crate::math::Vec3;
use crate::pack::{AnimPack, Stage};
use crate::roles::{self, ActorRole};
use crate::skeleton;

/// How long after the last step a place is saved.
const SETTLE_MS: u64 = 1_200;
/// How far from its own place somebody, or the whole scene, can be in the file.
const ACTOR_LIMIT_M: f32 = 5.0;
const SCENE_LIMIT_M: f32 = 50.0;
pub const ANGLE_RANGE: (f32, f32) = (-35.0, 45.0);

const BOTH: &str = "both";
const ANGLE: &str = "angle";
const FIELDS: [&str; 7] = ["male", "female", "person1", "person2", "person3", BOTH, ANGLE];

const HEADER: &str = "\
# VISF: the positions you set during a scene, one part for each animation.
# male, female, person1..3, both = right, forward, up (meters), turn (degrees)
# angle = male angle (degrees)
# To forget one, delete its line with the game closed. To forget all, delete this file.
";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub xyz: Vec3,
    pub yaw: f32,
}

impl Pose {
    pub const ZERO: Self = Self { xyz: Vec3::ZERO, yaw: 0.0 };
}

/// Where everybody is in a stage, apart from the animation itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub actors: [Pose; 3],
    /// The whole scene, seen from the way the scene faces. `None`: it stays where it is.
    pub both: Option<Pose>,
    pub angle_deg: f32,
}

impl Placement {
    pub const NONE: Self = Self { actors: [Pose::ZERO; 3], both: None, angle_deg: 0.0 };
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Actor(usize),
    Both,
    Angle,
}

/// One animation: its name in the file, and what each place in it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    key: String,
    roles: &'static [ActorRole],
}

impl Spot {
    /// By the names of the pack and the stage: their order can change.
    pub fn of(pack: &AnimPack, stage: &Stage) -> Self {
        Self { key: format!("{}/{}", plain(&pack.id), plain(&stage.id)), roles: roles::anchor_spec(&pack.anchor_type).roles }
    }

    fn field(&self, part: Part) -> Option<&'static str> {
        match part {
            Part::Both => Some(BOTH),
            Part::Angle => self.roles.contains(&ActorRole::Male).then_some(ANGLE),
            Part::Actor(i) => {
                let role = *self.roles.get(i)?;
                Some(match self.roles {
                    [a, b] if a != b => if role == ActorRole::Male { "male" } else { "female" },
                    _ => ["person1", "person2", "person3"][i],
                })
            }
        }
    }
}

/// A name that is safe between the brackets of the file.
fn plain(id: &str) -> String {
    let mut out = String::new();
    for c in id.trim().chars() {
        if c.is_control() || "[]/%".contains(c) {
            out += &format!("%{:02X}", c as u32);
        } else {
            out.push(c);
        }
    }
    out
}

type Saved = BTreeMap<String, BTreeMap<&'static str, Vec<f32>>>;
/// What has to change in the file: the new value of a line, or `None` to take it out.
type Edits = BTreeMap<(String, &'static str), Option<String>>;

struct Current {
    spot: Spot,
    /// As it is now, to tell a real step from one that a wall stopped.
    live: Placement,
    pending: BTreeMap<&'static str, Vec<f32>>,
    last_ms: u64,
}

struct State {
    saved: Saved,
    on: Option<Current>,
}

static STATE: Mutex<State> = Mutex::new(State { saved: BTreeMap::new(), on: None });

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn wrap_deg(d: f32) -> f32 {
    (d + 180.0).rem_euclid(360.0) - 180.0
}

/// As it is written, so that what is read later is the same.
fn value_of(at: &Placement, part: Part) -> Option<Vec<f32>> {
    let m = |v: f32, most: f32| (v.clamp(-most, most) * 10_000.0).round() / 10_000.0 + 0.0;
    let (pose, most) = match part {
        Part::Angle => return at.angle_deg.is_finite().then(|| vec![at.angle_deg.clamp(ANGLE_RANGE.0, ANGLE_RANGE.1).round() + 0.0]),
        Part::Both => (at.both?, SCENE_LIMIT_M),
        Part::Actor(i) => (*at.actors.get(i)?, ACTOR_LIMIT_M),
    };
    let v = [pose.xyz.x, pose.xyz.y, pose.xyz.z, pose.yaw];
    let turn = (wrap_deg(pose.yaw.to_degrees()) * 100.0).round() / 100.0 + 0.0;
    v.iter().all(|x| x.is_finite()).then(|| vec![m(v[0], most), m(v[1], most), m(v[2], most), turn])
}

fn pose_of(v: &[f32]) -> Pose {
    Pose { xyz: Vec3::new(v[0], v[1], v[2]), yaw: wrap_deg(v[3]).to_radians() }
}

fn usable(field: &str, v: &[f32]) -> bool {
    if !v.iter().all(|x| x.is_finite()) {
        return false;
    }
    match (field, v) {
        (ANGLE, [deg]) => (ANGLE_RANGE.0..=ANGLE_RANGE.1).contains(deg),
        (ANGLE, _) => false,
        (_, [xyz @ .., turn]) if xyz.len() == 3 => {
            let most = if field == BOTH { SCENE_LIMIT_M } else { ACTOR_LIMIT_M };
            xyz.iter().all(|x| x.abs() <= most) && turn.abs() <= 360.0
        }
        _ => false,
    }
}

/// What is saved for this animation. What was being moved until now is saved first.
pub fn placement_for(spot: &Spot) -> Placement {
    commit();
    let s = state();
    let mut out = Placement::NONE;
    let Some(saved) = s.saved.get(&spot.key) else { return out };
    let of = |part| spot.field(part).and_then(|f| saved.get(f));
    for (i, pose) in out.actors.iter_mut().enumerate() {
        if let Some(v) = of(Part::Actor(i)) {
            *pose = pose_of(v);
        }
    }
    out.both = of(Part::Both).map(|v| pose_of(v));
    out.angle_deg = of(Part::Angle).map_or(0.0, |v| v[0]);
    out
}

/// The animation is on, and everybody is in place.
pub fn entered(spot: Spot) {
    commit();
    let live = skeleton::live_placement().unwrap_or(Placement::NONE);
    state().on = Some(Current { spot, live, pending: BTreeMap::new(), last_ms: 0 });
}

/// The scene is over.
pub fn left() {
    commit();
    state().on = None;
}

/// Somebody was moved by hand.
pub fn moved(part: Part, now: u64) {
    let Some(live) = skeleton::live_placement() else { return };
    let mut s = state();
    let Some(on) = s.on.as_mut() else { return };
    let (Some(field), Some(value)) = (on.spot.field(part), value_of(&live, part)) else { return };
    let before = value_of(&on.live, part);
    on.live = live;
    if before.as_ref() != Some(&value) {
        on.pending.insert(field, value);
        on.last_ms = now;
    }
}

/// Back to its own place: nothing is kept of it for this animation.
pub fn forget(part: Part) {
    let live = skeleton::live_placement();
    let mut guard = state();
    let s = &mut *guard;
    let Some(on) = s.on.as_mut() else { return };
    let Some(field) = on.spot.field(part) else { return };
    if let Some(live) = live {
        on.live = live;
    }
    on.pending.remove(field);
    let key = on.spot.key.clone();
    let Some(saved) = s.saved.get_mut(&key) else { return };
    if saved.remove(field).is_none() {
        return;
    }
    if saved.is_empty() {
        s.saved.remove(&key);
    }
    drop(guard);
    tracing::info!("intimacy/positions: '{field}' forgotten for {key}");
    queue([((key, field), None)].into());
}

/// Whether the one in this place of the animation is a man: the angle is part of his position.
pub fn is_male(actor: usize) -> bool {
    state().on.as_ref().is_some_and(|on| on.spot.roles.get(actor) == Some(&ActorRole::Male))
}

/// Every frame of a scene. `true` once, when what was moved has just been saved. With `at_once` it does not wait:
/// from the pause menu, or another window, the game can be closed.
pub fn tick(now: u64, at_once: bool) -> bool {
    let due = state()
        .on
        .as_ref()
        .is_some_and(|on| !on.pending.is_empty() && (at_once || now.saturating_sub(on.last_ms) >= SETTLE_MS));
    due && commit()
}

/// Puts what was moved with the saved ones. Gives what has to change in the file.
fn settle(s: &mut State) -> Edits {
    let mut edits = Edits::new();
    let Some(on) = s.on.as_mut() else { return edits };
    for (field, value) in std::mem::take(&mut on.pending) {
        let entry = s.saved.entry(on.spot.key.clone()).or_default();
        if entry.get(field) != Some(&value) {
            edits.insert((on.spot.key.clone(), field), Some(text_of(&value)));
            entry.insert(field, value);
        }
    }
    edits
}

fn commit() -> bool {
    let edits = settle(&mut state());
    if edits.is_empty() {
        return false;
    }
    for ((key, field), value) in &edits {
        tracing::info!("intimacy/positions: {key} {field} = {}", value.as_deref().unwrap_or_default());
    }
    queue(edits);
    true
}

fn text_of(v: &[f32]) -> String {
    match v {
        [deg] => format!("{deg}"),
        _ => v.iter().map(|x| format!("{x}")).collect::<Vec<_>>().join(", "),
    }
}

// --- The file ---

fn path() -> Option<PathBuf> {
    // The tests only have a file when they say where.
    #[cfg(test)]
    std::env::var_os("BBC_INTIMACY_KEYS_INI")?;
    Some(crate::keybinds::ini_path()?.with_file_name("intimacy-positions.ini"))
}

/// The animation a line `[pack/stage]` is for.
fn section(line: &str) -> Option<&str> {
    line.trim().strip_prefix('[')?.strip_suffix(']').map(str::trim)
}

fn field_in(line: &str) -> Option<(&'static str, &str)> {
    let (name, value) = line.split_once('=')?;
    let field = FIELDS.into_iter().find(|f| name.trim().eq_ignore_ascii_case(f))?;
    Some((field, value))
}

fn lines(bytes: &[u8]) -> Vec<&[u8]> {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes).split_inclusive(|&b| b == b'\n').collect()
}

fn parse(bytes: &[u8]) -> Saved {
    let mut out = Saved::new();
    let mut at = String::new();
    for line in lines(bytes) {
        let line = String::from_utf8_lossy(line);
        if line.trim_start().starts_with('[') {
            // A broken name: what follows is nobody's.
            at = section(&line).unwrap_or_default().to_owned();
        } else if !at.is_empty() && let Some((field, value)) = field_in(&line) {
            let value: Result<Vec<f32>, _> = value.split(',').map(|x| x.trim().parse::<f32>()).collect();
            if let Ok(v) = value && usable(field, &v) {
                out.entry(at.clone()).or_default().insert(field, v);
            }
        }
    }
    out
}

/// `old` with the changes put in. Every other line stays as it is.
fn edited(old: &[u8], edits: &Edits) -> Vec<u8> {
    let eol = if old.windows(2).any(|w| w == b"\r\n") { "\r\n" } else { "\n" };
    // Each line with the animation it is for and what it says.
    struct Line {
        bytes: Vec<u8>,
        at: Option<String>,
        head: bool,
        field: Option<&'static str>,
    }
    let mut at: Option<String> = None;
    let mut all: Vec<Line> = Vec::new();
    for bytes in lines(old) {
        let text = String::from_utf8_lossy(bytes);
        let head = text.trim_start().starts_with('[');
        if head {
            at = section(&text).map(str::to_owned);
        }
        let field = if head { None } else { field_in(&text).map(|f| f.0) };
        all.push(Line { bytes: bytes.to_vec(), at: at.clone(), head, field });
    }
    if let Some(last) = all.last_mut().filter(|l| !l.bytes.ends_with(b"\n")) {
        last.bytes.extend_from_slice(eol.as_bytes());
    }
    for ((key, field), value) in edits {
        let here = |l: &Line| l.at.as_ref() == Some(key);
        let Some(value) = value else {
            all.retain(|l| !(here(l) && l.field == Some(field)));
            // Nothing left under its name: the name goes too.
            if !all.iter().any(|l| here(l) && !l.head && !l.bytes.trim_ascii().is_empty()) {
                all.retain(|l| !here(l));
            }
            continue;
        };
        let bytes = format!("{field} = {value}{eol}").into_bytes();
        if let Some(l) = all.iter_mut().rev().find(|l| here(l) && l.field == Some(field)) {
            l.bytes = bytes;
            continue;
        }
        let line = Line { bytes, at: Some(key.clone()), head: false, field: Some(field) };
        if let Some(n) = all.iter().rposition(|l| here(l) && !l.bytes.trim_ascii().is_empty()) {
            all.insert(n + 1, line);
        } else {
            all.push(Line { bytes: format!("{eol}[{key}]{eol}").into_bytes(), at: Some(key.clone()), head: true, field: None });
            all.push(line);
        }
    }
    all.into_iter().flat_map(|l| l.bytes).collect()
}

/// No log in here: it also runs while the game closes.
fn save(path: &Path, edits: &Edits) -> std::io::Result<()> {
    let old = match std::fs::read(path) {
        // Zeros are what is left of a file after a power cut, or another kind of text: kept apart, and a new one begins.
        Ok(old) if old.contains(&0) => {
            std::fs::copy(path, path.with_extension("ini.bad"))?;
            HEADER.into()
        }
        Ok(old) => old,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if edits.values().all(Option::is_none) {
                return Ok(());
            }
            HEADER.into()
        }
        Err(e) => return Err(e),
    };
    let new = edited(&old, edits);
    if new == old { Ok(()) } else { crate::keybinds::write_ini_atomic(path, &new) }
}

static EDITS: Mutex<Edits> = Mutex::new(Edits::new());
static WAKE: Condvar = Condvar::new();
static WRITER: AtomicBool = AtomicBool::new(false);

fn waiting() -> MutexGuard<'static, Edits> {
    EDITS.lock().unwrap_or_else(|e| e.into_inner())
}

fn queue(edits: Edits) {
    if path().is_none() {
        return;
    }
    waiting().extend(edits);
    if !WRITER.swap(true, Ordering::AcqRel)
        && let Err(e) = std::thread::Builder::new().name("visf-positions".into()).spawn(write_for_ever)
    {
        // The next change tries again, with this one.
        WRITER.store(false, Ordering::Release);
        tracing::warn!("intimacy/positions: nothing can be saved now: {e}");
    }
    WAKE.notify_one();
}

fn write_for_ever() {
    const FIRST: Duration = Duration::from_millis(200);
    let mut again = FIRST;
    loop {
        let edits = {
            let mut e = waiting();
            while e.is_empty() {
                e = WAKE.wait(e).unwrap_or_else(|e| e.into_inner());
            }
            e.clone()
        };
        let Some(path) = path() else { return };
        match save(&path, &edits) {
            Ok(()) => {
                // What changed again meanwhile is still to be written.
                waiting().retain(|k, v| edits.get(k) != Some(v));
                again = FIRST;
            }
            // Somebody else may have it open. The file is as it was, and nothing to write is lost.
            Err(e) => {
                if again == FIRST {
                    tracing::warn!("intimacy/positions: {} not saved yet: {e}", path.display());
                }
                std::thread::sleep(again);
                again = (again * 2).min(Duration::from_secs(30));
            }
        }
    }
}

/// Reads the file, at the start.
pub fn init() {
    let Some(path) = path() else { return };
    match std::fs::read(&path) {
        Ok(bytes) => {
            let saved = parse(&bytes);
            tracing::info!("intimacy/positions: {} animations with a position of yours in {}", saved.len(), path.display());
            state().saved = saved;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => tracing::warn!("intimacy/positions: {} cannot be read ({e}); left as it is", path.display()),
    }
}

/// The game closes and no other thread is left: what was not written yet is written here. It waits for nobody and
/// says nothing, as a lock of a thread that is gone stays closed.
pub fn closing() {
    let Ok(mut s) = STATE.try_lock() else { return };
    let new = settle(&mut s);
    let Ok(mut edits) = EDITS.try_lock() else { return };
    edits.extend(new);
    if !edits.is_empty() && let Some(path) = path() {
        let _ = save(&path, &edits);
    }
}

/// The file of the tests that run in a process of their own.
#[cfg(test)]
pub mod sim_file {
    use super::*;

    pub fn begin() {
        let dir = std::env::temp_dir().join(format!("visf-positions-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Before any other thread of this process reads it.
        unsafe { std::env::set_var("BBC_INTIMACY_KEYS_INI", dir.join("intimacy-keys.ini")) };
        let _ = std::fs::remove_file(path().unwrap());
    }
    pub fn text() -> Option<String> {
        std::fs::read_to_string(path().unwrap()).ok()
    }
    /// The file once nothing is left to write, without the notes at its top.
    pub fn written() -> String {
        for _ in 0..500 {
            if waiting().is_empty() {
                return text().unwrap_or_default().replace(HEADER, "");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("never written");
    }
    /// The game is closed and opened again.
    pub fn reopen() {
        written();
        *state() = State { saved: Saved::new(), on: None };
        init();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(key: &str, field: &'static str, value: &str) -> Edits {
        [((key.to_owned(), field), Some(value.to_owned()))].into()
    }
    fn unset(key: &str, field: &'static str) -> Edits {
        [((key.to_owned(), field), None)].into()
    }
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("visf-positions-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_broken_file_gives_what_can_be_used() {
        let text = "male = 1, 0, 0, 0\n[a/1]\nmale = 0.1, -0.2, 0.3, 370\nfemale = 0.1, NaN, 0, 0\nboth = 1, 2, 3\nangle = 90\n\
            [a/2]\r\n FEMALE=0.1,0.2 , 0.3,-15\r\nmale = 9, 0, 0, 0\r\nboth = inf, 0, 0, 0\r\nangle = -5\r\nother = 1\r\n\
            [broken\nmale = 0, 0, 0, 0\n[not/installed]\nboth = 0, 1, 0, 0\nmale = 0.0";
        let got = parse(text.as_bytes());
        assert_eq!(got.keys().collect::<Vec<_>>(), ["a/2", "not/installed"]);
        assert_eq!(got["a/2"], [("female", vec![0.1, 0.2, 0.3, -15.0]), ("angle", vec![-5.0])].into());
        assert_eq!(got["not/installed"], [("both", vec![0.0, 1.0, 0.0, 0.0])].into());
        for junk in [&b""[..], b"\0\0\0\0", b"\xFF\xFE[\0", b"[]\nmale = 0,0,0,0", b"\xEF\xBB\xBF"] {
            assert!(parse(junk).is_empty());
        }
        assert_eq!(parse(b"\xEF\xBB\xBF[a/1]\nangle = 5")["a/1"]["angle"], [5.0]);
    }

    #[test]
    fn a_change_leaves_every_other_line_as_it_is() {
        let old = b"; mine caf\xE9\r\n[a/1]\r\nmale = what\r\nfemale = 1, 1, 1, 1\r\n\r\n[gone/1]\r\nboth = 0, 1, 0, 0";
        let new = edited(old, &set("a/1", "angle", "5"));
        let expect = b"; mine caf\xE9\r\n[a/1]\r\nmale = what\r\nfemale = 1, 1, 1, 1\r\nangle = 5\r\n\r\n[gone/1]\r\nboth = 0, 1, 0, 0\r\n";
        assert_eq!(new, expect);
        let new = edited(&new, &set("a/1", "male", "0, 0, 0, 0"));
        assert!(String::from_utf8_lossy(&new).contains("[a/1]\r\nmale = 0, 0, 0, 0\r\nfemale"));
        let new = edited(&new, &unset("gone/1", "both"));
        assert!(!String::from_utf8_lossy(&new).contains("gone"));
        let new = edited(&new, &set("b/1", "both", "0, 0, 0, 0"));
        assert!(new.ends_with(b"\r\n[b/1]\r\nboth = 0, 0, 0, 0\r\n"));
        assert_eq!(edited(&new, &unset("b/1", "male")), new);
    }

    /// A name of a pack made by somebody else cannot break the file.
    #[test]
    fn any_name_of_an_animation_can_be_read_again() {
        for id in ["plain", "a]b[c", "a/b", "l\u{ed}nea\nnueva", " x ", "50%"] {
            let key = format!("{}/{}", plain(id), plain("s 1"));
            let file = edited(HEADER.as_bytes(), &set(&key, "angle", "5"));
            assert_eq!(parse(&file).keys().collect::<Vec<_>>(), [&key], "{id:?}");
        }
        assert_ne!(plain("a/b"), plain("a%2Fb"));
    }

    #[test]
    fn what_is_saved_is_within_the_limits_and_comes_back_the_same() {
        let far = Pose { xyz: Vec3::new(80.0, -0.123_456, 0.0), yaw: 7.0 };
        let at = Placement { actors: [far, Pose::ZERO, Pose::ZERO], both: Some(far), angle_deg: 45.0 };
        for (part, field) in [(Part::Actor(0), "male"), (Part::Both, BOTH), (Part::Angle, ANGLE)] {
            let v = value_of(&at, part).unwrap();
            assert!(usable(field, &v), "{field}: {v:?}");
            assert_eq!(parse(format!("[a/1]\n{field} = {}\n", text_of(&v)).as_bytes())["a/1"][field], v);
        }
        let bad = Placement { actors: [Pose { xyz: Vec3::new(f32::NAN, 0.0, 0.0), yaw: 0.0 }; 3], both: None, angle_deg: f32::NAN };
        assert!([Part::Actor(0), Part::Both, Part::Angle].into_iter().all(|p| value_of(&bad, p).is_none()));
    }

    #[test]
    fn a_save_that_fails_leaves_the_file_as_it_was() {
        let dir = folder("fails");
        let file = dir.join("intimacy-positions.ini");
        // Nothing to take out of a file that is not there: none is made.
        save(&file, &unset("a/1", "male")).unwrap();
        assert!(!file.exists());
        save(&file, &set("a/1", "male", "0, 0, 0, 0")).unwrap();
        let before = std::fs::read(&file).unwrap();
        assert!(before.starts_with(HEADER.as_bytes()));
        // The new one cannot be made beside it.
        let tmp = dir.join("intimacy-positions.ini.tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(save(&file, &set("a/1", "male", "1, 0, 0, 0")).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), before);
        std::fs::remove_dir(&tmp).unwrap();
        save(&file, &set("a/1", "male", "1, 0, 0, 0")).unwrap();
        assert!(!tmp.exists());
        // A file of zeros is put aside.
        std::fs::write(&file, [0u8; 40]).unwrap();
        save(&file, &set("a/1", "angle", "5")).unwrap();
        assert_eq!(parse(&std::fs::read(&file).unwrap())["a/1"]["angle"], [5.0]);
        assert_eq!(std::fs::read(dir.join("intimacy-positions.ini.bad")).unwrap(), [0u8; 40]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Once for each time somebody is moved, a moment after the last step, and when the game closes before that.
    #[test]
    fn it_is_saved_once_the_moving_stops() {
        crate::sim::isolated("positions::tests::it_is_saved_once_the_moving_stops", || {
            sim_file::begin();
            let spot = Spot { key: "a/1".into(), roles: roles::anchor_spec("bed").roles };
            let step = |x: f32, now: u64| {
                let mut s = state();
                let on = s.on.as_mut().unwrap();
                on.pending.insert("male", vec![x, 0.0, 0.0, 0.0]);
                on.last_ms = now;
            };
            entered(spot.clone());
            assert!(!tick(9_000, true));
            for i in 1..=5u64 {
                step(i as f32 / 10.0, 10_000 + i * 500);
                assert!(!tick(10_000 + i * 500, false));
            }
            assert!(!tick(12_500 + SETTLE_MS - 1, false) && tick(12_500 + SETTLE_MS, false) && !tick(20_000, false));
            assert!(sim_file::written().contains("male = 0.5, 0, 0, 0"));
            // The same place again is not a change.
            step(0.5, 21_000);
            assert!(!tick(30_000, false));
            step(0.6, 31_000);
            closing();
            assert!(sim_file::text().unwrap().contains("male = 0.6, 0, 0, 0"));
            // With its lock taken by a thread that is gone it gives up, and does not wait.
            let _held = state();
            closing();
        });
    }

    #[test]
    fn two_men_or_two_women_go_by_their_place() {
        let of = |anchor: &str| {
            let spot = Spot { key: String::new(), roles: roles::anchor_spec(anchor).roles };
            [Part::Actor(0), Part::Actor(1), Part::Actor(2), Part::Angle].map(|p| spot.field(p).unwrap_or("-"))
        };
        assert_eq!(of("bed"), ["male", "female", "-", "angle"]);
        assert_eq!(of("pair_ff"), ["person1", "person2", "-", "-"]);
        assert_eq!(of("trio_mmf"), ["person1", "person2", "person3", "angle"]);
        assert_eq!(of("trio_fff"), ["person1", "person2", "person3", "-"]);
    }
}
