//! Fork: people on the phone who write first (`intimacy.contact_texts`, on by default).
//!
//! - One in all, each one or two days of the game, drawn. Nobody writes while another one waits for an answer, and after
//!   12 hours of the game nobody waits any more.
//! - Never on a mission, in a scene, a chase or a talk, at work, with company or with the phone out, nor until
//!   `CALM_MS` after that. What cannot be read counts as one of them: without the time or the mission mark of the game,
//!   nobody writes.
//! - To Jason: Strangers, Mandy and people of Pester. To Lucia: her contacts and people of Pester. Never anybody of
//!   Fappages. First who, by kind, then which one; not the last two if there is somebody else, and each one of Pester once
//!   before anybody of there writes twice.
//! - It is a notice like the others (`notices.rs`), and the question is in their chat with the three answers (`phone.rs`).
//! - Only a yes calls anybody, as the invitation of always. "Maybe later." and "Not tonight." end the question, and nothing
//!   is answered to them.
//! - The dates are in `texts.txt`, in the folder of Strangers. Nothing is written in the saved game. An earlier save is
//!   told by its date: what had not been written yet is forgotten.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use crate::rva;
use crate::sprite::Hook;

const HOUR: u64 = 60;
/// In minutes of the game.
const APART: (u64, u64) = (24 * HOUR, 48 * HOUR);
const WAITS: u64 = 12 * HOUR;
const CALM_MS: u64 = 20_000;
const EVERY_MS: u64 = 1_000;

static ENABLED: AtomicBool = AtomicBool::new(true);
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

// Who and what -----------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Stranger,
    Mandy,
    Pester,
    Story,
}

/// Jason's second Lucia and Lucia's second Jason in the files of before: there is no chat with them any more, so what is
/// about them is left out.
const GONE: [&str; 2] = ["l0Lucia", "c1Jason"];
const LETTERS: [(Kind, char); 4] = [(Kind::Stranger, 's'), (Kind::Mandy, 'm'), (Kind::Pester, 'p'), (Kind::Story, 'c')];

fn words(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Stranger => &[
            "Hey, are you free tonight?",
            "I was thinking about the day we met. Want to hang out?",
            "I'm bored at home. Want to do something?",
            "What are you up to? I could use some company.",
        ],
        Kind::Mandy => &[
            "Hey Jason. What are you doing tonight?",
            "It's too quiet over here. Want to hang out?",
            "Jason, are you free? I could use some company.",
        ],
        Kind::Pester => &[
            "Hey, we matched on Pester. Are you free tonight?",
            "Hi from Pester. Want to meet up?",
            "So, we matched. Feel like going out?",
        ],
        Kind::Story => &[
            "Hey Lucia. Are you free tonight?",
            "Lucia, what are you up to? Let's hang out.",
            "Quiet night here. Want to come by?",
        ],
    }
}

/// Somebody who can write now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Person {
    pub kind: Kind,
    pub name: &'static str,
    pub portrait: u64,
}

/// A question that waits for an answer.
#[derive(Clone, Debug, PartialEq)]
struct Asked {
    kind: Kind,
    name: String,
    /// It is for Lucia.
    lucia: bool,
    words: usize,
    at: u64,
}
impl Asked {
    fn text(&self) -> &'static str {
        words(self.kind)[self.words]
    }
}

fn mix(seed: u64) -> u64 {
    let mut x = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ x >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ x >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ x >> 31
}
fn draw(seed: &mut u64, n: usize) -> usize {
    *seed = mix(*seed);
    (*seed % n as u64) as usize
}

fn key(kind: Kind, lucia: bool, name: &str) -> String {
    let letter = LETTERS.iter().find(|l| l.0 == kind).unwrap().1;
    format!("{letter}{}{name}", u8::from(lucia))
}

// When -------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
struct Book {
    /// Not before this.
    next: Option<u64>,
    asked: Option<Asked>,
    /// The last two who wrote.
    last: Vec<String>,
    /// Those of Pester who did already.
    pester: Vec<String>,
}

#[derive(Debug, PartialEq)]
enum News {
    Nothing,
    /// The one who waited does not any more.
    Over(Asked),
    Writes(Person, Asked),
}

impl Book {
    /// `t`: minutes of the game. `people`: who could write now, only asked for when somebody can.
    fn step(&mut self, t: u64, lucia: bool, calm: bool, mut seed: u64, people: impl FnOnce() -> Vec<Person>) -> News {
        // A save of before it was written, or half a day later.
        if let Some(a) = self.asked.take_if(|a| t < a.at || t >= a.at + WAITS) {
            return News::Over(a);
        }
        let latest = t + APART.1;
        let next = match self.next {
            Some(n) if n <= latest => n,
            // The first time, or a much earlier save.
            _ => *self.next.insert(t + APART.0 + draw(&mut seed, (APART.1 - APART.0 + 1) as usize) as u64),
        };
        if self.asked.is_some() || !calm || t < next {
            return News::Nothing;
        }
        let Some(who) = self.choose(lucia, people(), &mut seed) else { return News::Nothing };
        let asked = Asked { kind: who.kind, name: who.name.into(), lucia, words: draw(&mut seed, words(who.kind).len()), at: t };
        let key = key(who.kind, lucia, who.name);
        if who.kind == Kind::Pester {
            self.pester.push(key.clone());
        }
        self.last.retain(|k| *k != key);
        self.last.push(key);
        let old = self.last.len().saturating_sub(2);
        self.last.drain(..old);
        self.next = Some(t + APART.0 + draw(&mut seed, (APART.1 - APART.0 + 1) as usize) as u64);
        self.asked = Some(asked.clone());
        News::Writes(who, asked)
    }

    fn choose(&mut self, lucia: bool, people: Vec<Person>, seed: &mut u64) -> Option<Person> {
        let known = |list: &[String], p: &Person| list.contains(&key(p.kind, lucia, p.name));
        // Everybody of Pester has written: it starts over.
        if people.iter().any(|p| p.kind == Kind::Pester) && people.iter().all(|p| p.kind != Kind::Pester || known(&self.pester, p)) {
            let mine = key(Kind::Pester, lucia, "");
            self.pester.retain(|k| !k.starts_with(&mine));
        }
        let mut can: Vec<Person> = people.into_iter().filter(|p| p.kind != Kind::Pester || !known(&self.pester, p)).collect();
        if can.iter().any(|p| !known(&self.last, p)) {
            can.retain(|p| !known(&self.last, p));
        }
        let mut kinds: Vec<Kind> = can.iter().map(|p| p.kind).collect();
        kinds.sort_unstable();
        kinds.dedup();
        if kinds.is_empty() {
            return None;
        }
        let kind = kinds[draw(seed, kinds.len())];
        can.retain(|p| p.kind == kind);
        Some(can[draw(seed, can.len())])
    }

    // The file ---------------------------------------------------------------------------------------

    fn to_text(&self) -> String {
        let mut s = String::from("visf texts 1\n");
        if let Some(n) = self.next {
            s += &format!("next|{n}\n");
        }
        if let Some(a) = &self.asked {
            s += &format!("asked|{}|{}|{}\n", key(a.kind, a.lucia, &a.name), a.words, a.at);
        }
        for (what, list) in [("last", &self.last), ("pester", &self.pester)] {
            for k in list {
                s += &format!("{what}|{k}\n");
            }
        }
        s
    }
    /// `None` when anything in it is not as written here: it starts over.
    fn from_text(text: &str) -> Option<Self> {
        const DATE: std::ops::Range<u64> = 0..10_000 * 366 * 24 * HOUR;
        let date = |s: &str| s.parse().ok().filter(|d| DATE.contains(d));
        let of_key = |k: &str| {
            let mut c = k.chars();
            let letter = c.next()?;
            let kind = LETTERS.iter().find(|l| l.1 == letter)?.0;
            let lucia = match c.next()? {
                '0' => false,
                '1' => true,
                _ => return None,
            };
            let name = c.as_str();
            (!name.is_empty() && name.len() <= 40 && !name.chars().any(char::is_control)).then(|| (kind, lucia, name.to_owned()))
        };
        let mut lines = text.lines();
        if lines.next()? != "visf texts 1" {
            return None;
        }
        let mut b = Self::default();
        for line in lines.filter(|l| !l.is_empty()) {
            let f: Vec<&str> = line.split('|').collect();
            match f[..] {
                ["asked", k, ..] | ["last", k] if GONE.contains(&k) => {}
                ["next", n] => b.next = Some(date(n)?),
                ["asked", k, w, at] => {
                    let (kind, lucia, name) = of_key(k)?;
                    let words = w.parse().ok().filter(|&w: &usize| w < words(kind).len())?;
                    b.asked = Some(Asked { kind, name, lucia, words, at: date(at)? });
                }
                ["last", k] if b.last.len() < 2 => b.last.push(of_key(k).map(|_| k.to_owned())?),
                ["pester", k] if b.pester.len() < 200 => b.pester.push(of_key(k).map(|_| k.to_owned())?),
                _ => return None,
            }
        }
        Some(b)
    }
}

/// An error when there is a file and it cannot be read now: what is in it is not known, so it must not be written over.
fn load(path: &Path) -> std::io::Result<Book> {
    let read = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Book::default()),
        Err(e) => return Err(e),
    };
    let book = Some(&read).filter(|b| b.len() < 64 * 1024).and_then(|b| std::str::from_utf8(b).ok()).and_then(Book::from_text);
    if book.is_none() {
        tracing::warn!("intimacy/texts: {} cannot be understood: it starts over", path.file_name().unwrap_or_default().display());
    }
    Ok(book.unwrap_or_default())
}
fn save(path: &Path, book: &Book) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, book.to_text())?;
    std::fs::rename(&tmp, path)
}

// In the game ------------------------------------------------------------------------------------

struct State {
    book: Option<Book>,
    /// Whom the phone has been told of since the game started.
    told: Option<Asked>,
    look_at: u64,
    calm_since: Option<u64>,
    said: &'static str,
}
static STATE: Mutex<State> = Mutex::new(State { book: None, told: None, look_at: 0, calm_since: None, said: "" });

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}
fn file() -> Option<std::path::PathBuf> {
    crate::strangers::dir().map(|d| d.join("texts.txt"))
}
fn keep(book: &Book) {
    static SAID: AtomicBool = AtomicBool::new(false);
    let saved = file().ok_or_else(|| "no folder".to_owned()).and_then(|f| save(&f, book).map_err(|e| e.to_string()));
    if let Err(e) = saved
        && !SAID.swap(true, Ordering::Relaxed)
    {
        tracing::warn!("intimacy/texts: the dates cannot be kept: {e}");
    }
}

const N_PLAYER_PED: u64 = 0x6471_F11F_F69D_8A77; // PLAYER::PLAYER_PED_ID
const N_WANTED: u64 = 0xF674_0262_543A_CD06; // PLAYER::GET_PLAYER_WANTED_LEVEL
const WANTED_EVERY_MS: u64 = 1_000;
const WANTED_OLD_MS: u64 = 10_000;
/// The stars and one more; 0 when they are not known. And when that was.
static WANTED: AtomicU64 = AtomicU64::new(0);
static WANTED_AT: AtomicU64 = AtomicU64::new(0);

/// One turn of our script. The stars are read in two ways, and any star in either of them is a chase.
pub fn script_step(hook: &Hook, now: u64) {
    if !enabled() || now.saturating_sub(WANTED_AT.load(Ordering::Acquire)) < WANTED_EVERY_MS {
        return;
    }
    let read = rva::local_player_ped().ok_or_else(|| "nobody is played".to_owned()).and_then(rva::wanted_level);
    let told = ask_stars(hook);
    let stars = read.iter().chain(&told).max().copied();
    say_stars(&read, &told);
    WANTED.store(stars.map_or(0, |s| u64::from(s) + 1), Ordering::Release);
    WANTED_AT.store(now, Ordering::Release);
}

/// From the game's function. It takes the two words the game knows a person by, not the player's number.
fn ask_stars(hook: &Hook) -> Result<u32, String> {
    if !hook.knows(N_PLAYER_PED) || !hook.knows(N_WANTED) {
        return Err("ViceHook does not have it".into());
    }
    let who = hook.native2(N_PLAYER_PED, &[]).ok_or("the player: no answer")?;
    if who == [0; 2] {
        return Err("the player: 0".into());
    }
    let n = hook.native(N_WANTED, &who).ok_or("no answer")? as u32;
    if n <= 10 { Ok(n) } else { Err(format!("it says {n:#x}")) }
}

/// One line for each change, so that it is known which way fails and what it gave.
fn say_stars(read: &Result<u32, String>, told: &Result<u32, String>) {
    static SAID: Mutex<String> = Mutex::new(String::new());
    let one = |r: &Result<u32, String>| r.as_ref().map_or_else(|why| format!("not known ({why})"), u32::to_string);
    let line = format!("read: {}; from the game's function: {}", one(read), one(told));
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if *said != line {
        if read.is_err() && told.is_err() {
            tracing::warn!("intimacy/texts: the stars, {line}: nobody writes");
        } else {
            tracing::info!("intimacy/texts: the stars, {line}");
        }
        *said = line;
    }
}

/// What there is that nobody writes in.
fn busy(now: u64) -> Option<&'static str> {
    let chase = match WANTED.load(Ordering::Acquire) {
        _ if now.saturating_sub(WANTED_AT.load(Ordering::Acquire)) > WANTED_OLD_MS => Some("the stars are not known"),
        0 => Some("the stars are not known"),
        1 => None,
        _ => Some("a chase"),
    };
    let mission = match rva::mission_flag() {
        Some(false) => None,
        Some(true) => Some("a mission"),
        None => Some("it is not known whether a mission is on"),
    };
    [
        (rva::is_game_paused(), "a pause"),
        (rva::local_player_ped().is_none_or(rva::is_ped_dead_or_dying), "nobody is played"),
        (crate::is_scene_active(), "a scene"),
        (crate::talk_ui::is_open() || crate::native_ui::is_modal_open() || crate::flirt::has_script_work(), "a talk"),
        (rva::is_cellphone_active() || crate::strangers_photo::busy(), "the phone"),
        (crate::bootycall::active_scene_partner_ped().is_some() || crate::bootycall::try_idle() == Some(false), "company"),
        (crate::escort::is_active_dance_or_solicit_fast() || crate::strip_club::is_on_shift(), "work"),
    ]
    .into_iter()
    .find_map(|(is, what)| is.then_some(what))
    .or(mission)
    .or(chase)
}

/// Everybody who has a chat now and could write to who is played. The models that the game marks as a child's never do.
fn people(lucia: bool) -> Vec<Person> {
    let mut v: Vec<(Person, u64)> = Vec::new();
    let mut add = |kind, name, portrait, model| v.push((Person { kind, name, portrait }, model));
    if lucia {
        for c in crate::phone::story_males() {
            add(Kind::Story, c.display_name, c.avatar_tex_id, c.model_key);
        }
    } else {
        for p in crate::strangers::roster().iter() {
            add(Kind::Stranger, p.display_name, p.portrait_tex_id, p.model_key);
        }
        add(Kind::Mandy, "Mandy", crate::phone::mandy_avatar(), rva::MANDY_MODEL_KEY);
    }
    if crate::pester::is_lucia_mode() == lucia {
        for p in crate::pester::standard_profiles().iter() {
            add(Kind::Pester, p.display_name, p.portrait_tex_id, p.model_key);
        }
    }
    v.retain(|(p, model)| {
        !p.name.is_empty() && *model != 0 && crate::adult::model_key_ok(*model, "contact text") && crate::phone::text_chat(p.name, p.portrait).is_some()
    });
    v.into_iter().map(|p| p.0).collect()
}

const UNREAD: &str = "texts.txt is there and cannot be read";

/// Once per frame.
pub fn tick(now: u64) {
    if !crate::is_enabled() || !enabled() {
        if let Some(a) = state().told.take() {
            crate::phone::asks_no_more(&a.name);
        }
        return;
    }
    let mut s = state();
    if now < s.look_at {
        return;
    }
    s.look_at = now + EVERY_MS;
    let busy = busy(now);
    if busy.is_none() {
        s.calm_since.get_or_insert(now);
    } else {
        s.calm_since = None;
    }
    let lucia = match rva::active_protagonist() {
        Some(rva::ActiveProtagonist::Lucia) => true,
        Some(rva::ActiveProtagonist::Jason) => false,
        None => return,
    };
    let Some(t) = crate::client_notice::minutes(now) else { return };
    let calm = s.calm_since.is_some_and(|c| now - c >= CALM_MS);
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let s = &mut *s;
    if s.book.is_none() {
        // Nobody writes until the dates are read: at the next look.
        match file().map_or_else(|| Ok(Book::default()), |f| load(&f)) {
            Ok(b) => s.book = Some(b),
            Err(e) => {
                if s.said != UNREAD {
                    s.said = UNREAD;
                    tracing::warn!("intimacy/texts: {UNREAD}: {e}. Nobody writes and the file is left alone; it is tried again");
                }
                return;
            }
        }
        if s.said == UNREAD {
            s.said = "";
            tracing::info!("intimacy/texts: the dates are read now");
        }
    }
    let Some(book) = s.book.as_mut() else { return };
    let before = book.clone();
    // Removed from Strangers, or its switch is off now.
    let removed = book.asked.take_if(|a| {
        !crate::phone::enabled()
            || match a.kind {
                Kind::Stranger => !crate::strangers::enabled() || crate::strangers::slot_of_name(&a.name).is_none(),
                Kind::Pester => !crate::pester::is_enabled(),
                _ => false,
            }
    });
    book.last.retain(|k| !k.starts_with('s') || crate::strangers::slot_of_name(&k[2..]).is_some());
    let news = match removed {
        Some(a) => News::Over(a),
        None => book.step(t, lucia, calm, seed, || people(lucia)),
    };
    if *book != before {
        keep(book);
    }
    match news {
        News::Writes(p, a) => {
            tracing::info!("intimacy/texts: {} writes ({:?}); the next one not before {} h of the game", p.name, p.kind, (book.next.unwrap_or(t) - t) / HOUR);
            crate::phone::asks(p.name, p.portrait, a.text());
            crate::notices::message(crate::notices::Message {
                name: p.name,
                portrait: p.portrait,
                phone: a.text().into(),
                small: format!("{}: {}", p.name, a.text()),
                tone: true,
            });
            s.told = Some(a);
            s.said = "";
        }
        News::Over(a) => {
            tracing::info!("intimacy/texts: {} does not wait any more", a.name);
            crate::phone::asks_no_more(&a.name);
            s.told = None;
        }
        News::Nothing => {
            // Of before the game was started, or of before the setting was turned off.
            if let Some(a) = book.asked.as_ref().filter(|a| a.lucia == lucia && s.told.as_ref() != Some(a)) {
                let who = people(lucia).into_iter().find(|p| p.kind == a.kind && p.name == a.name);
                if let Some(p) = who {
                    crate::phone::asks(p.name, p.portrait, a.text());
                    s.told = Some(a.clone());
                }
            }
            let due = book.asked.is_none() && book.next.is_some_and(|n| t >= n);
            let why = if due { busy.unwrap_or("") } else { "" };
            if why != s.said {
                s.said = why;
                if !why.is_empty() {
                    tracing::info!("intimacy/texts: somebody would write now, but there is {why}");
                }
            }
        }
    }
}

/// The player has answered `name`, whatever it was.
pub fn answered(name: &str) {
    let mut s = state();
    s.told = None;
    if let Some(book) = s.book.as_mut()
        && book.asked.take_if(|a| a.name == name).is_some()
    {
        tracing::info!("intimacy/texts: {name} was answered");
        keep(book);
    }
}

#[cfg(test)]
pub fn sim_stars(now: u64, stars: Option<u32>) {
    WANTED.store(stars.map_or(0, |s| u64::from(s) + 1), Ordering::Release);
    WANTED_AT.store(now, Ordering::Release);
}
/// Who waits, and what was written.
#[cfg(test)]
pub fn sim_asked() -> Option<(Kind, String, &'static str)> {
    state().book.as_ref()?.asked.as_ref().map(|a| (a.kind, a.name.clone(), a.text()))
}
/// The game is started again.
#[cfg(test)]
pub fn sim_restart() {
    *state() = State { book: None, told: None, look_at: 0, calm_since: None, said: "" };
}

#[cfg(test)]
#[path = "contact_texts_tests.rs"]
mod tests;
