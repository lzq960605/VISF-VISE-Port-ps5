//! Fork: the languages of the mod's texts.
//!
//! The code writes, compares and logs everything in English. What goes to the screen is translated on its way out: each
//! exit (the menu, a prompt, the objective bar, the phone, what the mod paints) asks here with the English text it has.
//! What has no translation stays in English.
//!
//! The texts are in `lang/*.tsv`: a context (mostly empty), the English and the translation. In the English of a line
//! with parts, `{name}` is a part that goes as it is and `{name!context}` one that is translated too. The order of the
//! parts may change. Every file has the same lines: the tests see to it.
//!
//! `lang/english_only.txt` has what stays in English on purpose: the ads of Fappages and the names of packs and
//! positions. None of it is taken for a line with parts either.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard, OnceLock};

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    En = 0,
    Es = 1,
    It = 2,
    PtBr = 3,
    Ru = 4,
    ZhHans = 5,
}

impl Lang {
    pub const ALL: [Lang; 6] = [Self::En, Self::Es, Self::It, Self::PtBr, Self::Ru, Self::ZhHans];

    fn from_u8(v: u8) -> Self {
        *Self::ALL.get(usize::from(v)).unwrap_or(&Self::En)
    }
    /// Whether the letters are others than those of English.
    fn other_letters(self) -> bool {
        matches!(self, Self::Ru | Self::ZhHans)
    }
    fn file(self) -> &'static str {
        match self {
            Self::En => "",
            Self::Es => include_str!("lang/es.tsv"),
            Self::It => include_str!("lang/it.tsv"),
            Self::PtBr => include_str!("lang/pt_br.tsv"),
            Self::Ru => include_str!("lang/ru.tsv"),
            Self::ZhHans => include_str!("lang/zh_hans.tsv"),
        }
    }
}

/// Where a text is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Pause > VISF Settings, in the letters of the game.
    Menu,
    /// The options next to somebody or something, in the letters of the game.
    Prompt,
    /// The objective at the bottom, in the letters of the game.
    Bar,
    /// The phone and its notices, in the letters of the game.
    Phone,
    /// What the mod paints with a font of Windows.
    Painted,
}

/// Whether Russian and Chinese go this way. If the letters of the game turn out not to have them somewhere, `false` here
/// leaves only that way in English.
const fn game_letters(way: Way) -> bool {
    match way {
        Way::Menu => true,
        Way::Prompt => true,
        Way::Bar => true,
        Way::Phone => true,
        Way::Painted => true,
    }
}

// The choice ------------------------------------------------------------------------------------

pub const KEY: &str = "intimacy.language";
/// Only in `mods.ini`. 0: in Russian and Chinese, what is shown in the letters of the game stays in English.
pub const FONT_KEY: &str = "intimacy.language_game_font";
/// What `mods.ini` has, in the order of `names`. A new one goes at the end.
pub const IDS: &[&str] = &["auto", "en", "es", "it", "pt-BR", "ru", "zh-Hans"];

/// 0: the language of Windows. Else the place in `IDS`.
static CHOICE: AtomicU8 = AtomicU8::new(0);
static GAME_FONT: AtomicBool = AtomicBool::new(true);

/// The names in the menu. Only "System" changes with the language, so that anybody finds theirs.
pub fn names() -> Vec<String> {
    ["System", "English", "Español", "Italiano", "Português (Brasil)", "Русский", "简体中文"].map(str::to_owned).to_vec()
}
pub fn choice() -> usize {
    usize::from(CHOICE.load(Ordering::Relaxed))
}
/// Called while the game starts too: it only keeps the value. `follow` does the rest.
pub fn set_choice(i: usize) {
    if i < IDS.len() {
        CHOICE.store(i as u8, Ordering::Relaxed);
    }
}

/// Before the rows of the menu are registered.
pub fn start() {
    GAME_FONT.store(bbc_mods::switches::saved_value(FONT_KEY).unwrap_or(true), Ordering::Relaxed);
    bbc_mods::switches::set_translator(menu);
    bbc_mods::pause_entries::set_label_translator(phone_c);
}

/// After them: what is on now, for the log.
pub fn started() {
    APPLIED.store(stamp(), Ordering::Relaxed);
    bbc_mods::pause_entries::translate_labels_again();
    crate::phone::translate_again();
    tracing::info!("intimacy/lang: {:?} (choice {}, system {:?}, letters of the game {})", current(), IDS[choice()], system(), GAME_FONT.load(Ordering::Relaxed));
}

static APPLIED: AtomicU32 = AtomicU32::new(0);

/// Once a frame. When the language has changed, what keeps its texts gets them again.
pub fn follow() {
    let now = stamp();
    if APPLIED.swap(now, Ordering::Relaxed) == now {
        return;
    }
    tracing::info!("intimacy/lang: now {:?}", current());
    bbc_mods::pause_entries::translate_labels_again();
    crate::phone::translate_again();
}

/// Primary language ids of Windows (`LANGID & 0x3FF`).
fn of_windows(langid: u16) -> Lang {
    match langid & 0x3FF {
        0x0A => Lang::Es,
        0x10 => Lang::It,
        0x16 => Lang::PtBr,
        0x19 => Lang::Ru,
        0x04 => Lang::ZhHans,
        _ => Lang::En,
    }
}

fn system() -> Lang {
    #[cfg(not(test))]
    {
        static SYSTEM: OnceLock<Lang> = OnceLock::new();
        // SAFETY: no arguments; it only reads the settings of the user.
        *SYSTEM.get_or_init(|| of_windows(unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() }))
    }
    #[cfg(test)]
    sim::system()
}

pub fn current() -> Lang {
    #[cfg(test)]
    if let Some(l) = sim::forced() {
        return l;
    }
    match CHOICE.load(Ordering::Relaxed) {
        0 => system(),
        i => Lang::from_u8(i - 1),
    }
}

/// The language of what goes that way now.
pub fn of(way: Way) -> Lang {
    let l = current();
    let shown = if !l.other_letters() {
        true
    } else if way == Way::Painted {
        l != Lang::ZhHans || crate::sprite::has_chinese()
    } else {
        game_letters(way) && GAME_FONT.load(Ordering::Relaxed)
    };
    if shown { l } else { Lang::En }
}

/// Another number when a text may be another. For whoever keeps what it has shown or painted.
pub fn stamp() -> u32 {
    current() as u32 | u32::from(GAME_FONT.load(Ordering::Relaxed)) << 8
}

// The texts -------------------------------------------------------------------------------------

struct Hole {
    name: &'static str,
    /// The context its own text is looked for in.
    inner: Option<&'static str>,
}
enum Piece {
    Text(String),
    Hole(usize),
}
/// A line with parts: `texts[0] holes[0] texts[1] holes[1] ...`.
struct Form {
    context: &'static str,
    texts: Vec<String>,
    holes: Vec<Hole>,
    out: Vec<Piece>,
}
struct Table {
    exact: HashMap<(&'static str, String), String>,
    /// The one with the most text of its own first.
    forms: Vec<Form>,
}

fn unescaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        out.push(match c {
            '\\' => match it.next() {
                Some('n') => '\n',
                Some('t') => '\t',
                Some(c) => c,
                None => '\\',
            },
            c => c,
        });
    }
    out
}

/// The text around the holes, and what the holes have in them.
fn split_holes(s: &'static str) -> (Vec<String>, Vec<&'static str>) {
    let (mut texts, mut holes, mut rest) = (Vec::new(), Vec::new(), s);
    while let Some((a, b)) = rest.split_once('{') {
        let Some((hole, after)) = b.split_once('}') else { break };
        texts.push(unescaped(a));
        holes.push(hole);
        rest = after;
    }
    texts.push(unescaped(rest));
    (texts, holes)
}

impl Table {
    fn read(file: &'static str) -> Self {
        let (mut exact, mut forms) = (HashMap::new(), Vec::new());
        for line in file.lines() {
            let mut f = line.split('\t');
            let (Some(context), Some(en), Some(own)) = (f.next(), f.next(), f.next()) else { continue };
            let (texts, holes) = split_holes(en);
            if holes.is_empty() {
                exact.insert((context, unescaped(en)), unescaped(own));
                continue;
            }
            let holes: Vec<Hole> = holes
                .into_iter()
                .map(|h| h.split_once('!').map_or(Hole { name: h, inner: None }, |(name, c)| Hole { name, inner: Some(c) }))
                .collect();
            let (own_texts, own_holes) = split_holes(own);
            let mut out = Vec::new();
            for (i, t) in own_texts.into_iter().enumerate() {
                out.push(Piece::Text(t));
                if let Some(at) = own_holes.get(i).and_then(|n| holes.iter().position(|h| h.name == *n)) {
                    out.push(Piece::Hole(at));
                }
            }
            forms.push(Form { context, texts, holes, out });
        }
        forms.sort_by_key(|f| std::cmp::Reverse(f.texts.iter().map(String::len).sum::<usize>()));
        Self { exact, forms }
    }

    fn find(&self, context: &'static str, en: &str, depth: u8) -> Option<String> {
        // The key is only borrowed for the search.
        if let Some(t) = self.exact.get(&(context, en.to_owned())) {
            return Some(t.clone());
        }
        if depth == 0 || en.len() > 400 {
            return None;
        }
        self.forms.iter().filter(|f| f.context == context).find_map(|f| {
            let parts = f.parts(en)?;
            let mut out = String::new();
            for p in &f.out {
                match p {
                    Piece::Text(t) => out.push_str(t),
                    Piece::Hole(i) => {
                        let own = match f.holes[*i].inner {
                            Some(c) => self.find(c, parts[*i], depth - 1),
                            None if NAMES.contains(&parts[*i]) => self.find("", parts[*i], 0),
                            None => None,
                        };
                        out.push_str(own.as_deref().unwrap_or(parts[*i]));
                    }
                }
            }
            Some(out)
        })
    }
}

/// What the mod calls somebody without a name. In any other place a name stays as it is.
const NAMES: [&str; 4] = ["Vice City Date", "Club Date", "Partner", "Client"];

impl Form {
    /// What `en` has in each hole, when it is this line.
    fn parts<'a>(&self, en: &'a str) -> Option<Vec<&'a str>> {
        let (first, last) = (&self.texts[0], &self.texts[self.texts.len() - 1]);
        let mut rest = en.strip_prefix(first.as_str())?.strip_suffix(last.as_str())?;
        let mut out = Vec::with_capacity(self.holes.len());
        for t in &self.texts[1..self.texts.len() - 1] {
            // A part is never empty.
            let from = rest.chars().next()?.len_utf8();
            let at = from + rest[from..].find(t.as_str())?;
            out.push(&rest[..at]);
            rest = &rest[at + t.len()..];
        }
        out.push(rest);
        let fits = |i: usize, p: &str| {
            let money = self.texts[i].ends_with('$');
            let whole = self.holes[i].inner.is_some() || self.holes[i].name == "line";
            !p.is_empty()
                && (whole || p.len() <= 80 && !p.contains(['~', '\n']))
                && (!money || p.bytes().all(|b| b.is_ascii_digit() || b"-,.".contains(&b)))
        };
        out.iter().enumerate().all(|(i, p)| fits(i, p)).then_some(out)
    }
}

fn table(l: Lang) -> &'static Table {
    static TABLES: [OnceLock<Table>; 6] = [const { OnceLock::new() }; 6];
    TABLES[l as usize].get_or_init(|| Table::read(l.file()))
}

/// How deep a line can have others inside.
const DEPTH: u8 = 3;

/// The list of what stays in English.
fn stays_english(en: &str) -> bool {
    static LIST: LazyLock<HashSet<String>> = LazyLock::new(|| include_str!("lang/english_only.txt").lines().map(unescaped).collect());
    LIST.contains(en)
}

fn find(l: Lang, context: &'static str, en: &str) -> Option<String> {
    (l != Lang::En && !en.is_empty() && !stays_english(en)).then(|| table(l).find(context, en, DEPTH)).flatten()
}

/// `en` as it is shown that way now.
pub fn text(way: Way, en: &str) -> Cow<'_, str> {
    find(of(way), "", en).map_or(Cow::Borrowed(en), Cow::Owned)
}

/// `en` as the bar may have it: in English and in every other language that has it, whatever the one of now is.
pub fn in_every_language(en: &str) -> Vec<String> {
    Lang::ALL.iter().filter_map(|&l| find(l, "", en)).chain([en.to_owned()]).collect()
}

fn menu(key: &str, what: bbc_mods::switches::Text, en: &str) -> Option<String> {
    let l = of(Way::Menu);
    // The names of the languages stay, but for "System". Those of keys too: "Back" is a button there.
    let keys = key.starts_with("intimacy.key_") && key != "intimacy.key_preset" || key.starts_with("intimacy.pad_");
    match what {
        bbc_mods::switches::Text::Value if key == KEY && en != "System" => None,
        bbc_mods::switches::Text::Value if keys => find(l, "key", en),
        _ => find(l, "", en),
    }
}

// Texts whose place in memory the game keeps -----------------------------------------------------

struct Kept {
    /// Never freed: the game may still have them.
    own: HashMap<(Lang, &'static str, &'static CStr), &'static CStr>,
    /// Where one that was given is, and the English of it.
    back: HashMap<usize, &'static CStr>,
}
static KEPT: LazyLock<Mutex<Kept>> = LazyLock::new(|| Mutex::new(Kept { own: HashMap::new(), back: HashMap::new() }));

fn kept() -> MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(|e| e.into_inner())
}

/// `en`, for the phone. The same text is always in the same place.
pub fn phone_c(en: &'static CStr) -> &'static CStr {
    let l = of(Way::Phone);
    let mut k = kept();
    // In English too: after a change it has to be known what is there.
    k.back.insert(en.as_ptr() as usize, en);
    let context = en.to_str().map_or("", phone_context);
    if l == Lang::En {
        return en;
    }
    if let Some(own) = k.own.get(&(l, context, en)) {
        return own;
    }
    let own = en.to_str().ok().and_then(|t| find(l, context, t)).and_then(|t| CString::new(t).ok());
    let Some(own) = own else { return en };
    let own: &'static CStr = Box::leak(own.into_boxed_c_str());
    k.own.insert((l, context, en), own);
    k.back.insert(own.as_ptr() as usize, en);
    own
}

/// The place of the text at `at` in the language of now, when it is one of `phone_c`'s or one of `english`.
pub fn phone_again(at: *const std::ffi::c_char, english: &[&'static CStr]) -> *const std::ffi::c_char {
    if at.is_null() {
        return at;
    }
    let en = kept().back.get(&(at as usize)).copied();
    // SAFETY: whoever calls has a text there that is never freed.
    let en = en.or_else(|| english.iter().find(|e| **e == unsafe { CStr::from_ptr(at) }).copied());
    en.map_or(at, |en| phone_c(en).as_ptr())
}

/// One line is said to Lucia by a client and to Jason by a woman, and some languages have two of it.
fn phone_context(en: &str) -> &'static str {
    if en == "Hey, are you free tonight?" && !crate::fappages::is_lucia_mode() { "a_jason" } else { "" }
}

/// What somebody writes, for a notice of the phone.
pub fn phone(en: &str) -> Cow<'_, str> {
    find(of(Way::Phone), phone_context(en), en).map_or(Cow::Borrowed(en), Cow::Owned)
}

/// Chinese: a letter is a word of its own and has no space next to it.
fn is_chinese(c: char) -> bool {
    matches!(c, '\u{2E80}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{FF00}'..='\u{FF60}' | '“' | '”')
}
/// A line of Chinese does not begin with one of these.
fn not_first(c: char) -> bool {
    "，。！？：；、）》」』”’…%".contains(c)
}
/// Nor end with one of these.
fn not_last(c: char) -> bool {
    "（《「『“‘".contains(c)
}

/// What a line can be cut into, and whether there is a space before each. Without Chinese, the words.
pub fn words(text: &str) -> Vec<(bool, &str)> {
    let chinese = text.chars().any(|c| matches!(c, '\u{2E80}'..='\u{9FFF}'));
    let mut out: Vec<(bool, &str)> = Vec::new();
    for word in text.split_whitespace() {
        let (mut from, mut first) = (0, true);
        let mut before: Option<char> = None;
        for (at, c) in word.char_indices() {
            let cut = chinese && before.is_some_and(|b| (is_chinese(b) || is_chinese(c)) && !not_first(c) && !not_last(b));
            if cut {
                out.push((first, &word[from..at]));
                (from, first) = (at, false);
            }
            before = Some(c);
        }
        out.push((first, &word[from..]));
    }
    if let Some(f) = out.first_mut() {
        f.0 = false;
    }
    out
}

#[cfg(test)]
pub mod sim {
    //! Each test has its own language, so that they do not see each other's. `VISF_TEST_LANG` (as in `mods.ini`) is the one
    //! they begin with: for the tests that write pictures.
    use super::*;
    use std::cell::Cell;
    thread_local! {
        static LANG: Cell<Option<Lang>> = Cell::new(at_first());
        static SYSTEM: Cell<u16> = const { Cell::new(0x0409) };
    }
    fn at_first() -> Option<Lang> {
        let id = std::env::var("VISF_TEST_LANG").ok()?;
        IDS.iter().position(|i| *i == id).map(|i| Lang::from_u8(i as u8 - 1))
    }
    pub fn forced() -> Option<Lang> {
        LANG.get()
    }
    pub fn system() -> Lang {
        of_windows(SYSTEM.get())
    }
    pub fn set_system(langid: u16) {
        SYSTEM.set(langid);
    }
    pub fn set(l: Option<Lang>) {
        LANG.set(l);
    }
    /// `f` with the mod in `l`.
    pub fn with<T>(l: Lang, f: impl FnOnce() -> T) -> T {
        struct Back(Option<Lang>);
        impl Drop for Back {
            fn drop(&mut self) {
                LANG.set(self.0);
            }
        }
        let _back = Back(LANG.replace(Some(l)));
        f()
    }
}

#[cfg(test)]
#[path = "lang_tests.rs"]
mod tests;
