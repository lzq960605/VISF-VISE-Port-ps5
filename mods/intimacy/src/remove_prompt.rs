//! Fork: "Remove" in the game's own list of buttons while a person of Strangers is focused in Contacts.
//!
//! - The game draws the row with the picture of the controller's Y. With the keyboard VODKA puts there the first
//!   key that `bindings.ini` has for Y, F as it comes. It has a picture of Delete as well, but only for a button
//!   that is bound to Delete, so the row cannot show that one next to a normal `bindings.ini`.
//! - That same key removes, next to Y and Delete, and only while the row is wanted. If it cannot be told which key
//!   is drawn, there is no row with the keyboard and no key: Delete works as always.
//! - The file is read when the mod starts, as VODKA draws its keys. If the key of Y changes later, the row and
//!   its key are away until the game is started again, because the old picture could still be there.
//! - It goes before any other option on Y, which has its button back when nobody is focused.
//! - The log says whether the game draws the row, or why not.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use crate::{keybinds, prompt, rva, stranger_list};

const VK_DELETE: i32 = 0x2E;
const PUMP_MS: u64 = 50;
const FILE_MS: u64 = 1_500;
/// The game needs a few frames to decide on a new row.
const SETTLE_MS: u64 = 400;

struct File {
    path: PathBuf,
    changed: Option<SystemTime>,
    /// The key of Y when the mod started.
    first: i32,
    looked: u64,
}

static FILE: OnceLock<Option<Mutex<File>>> = OnceLock::new();
/// The key drawn for Y, or 0.
static KEY: AtomicI32 = AtomicI32::new(0);
static SHOWN: AtomicBool = AtomicBool::new(false);
static SHOWN_AT: AtomicU64 = AtomicU64::new(0);
static PUMPED_AT: AtomicU64 = AtomicU64::new(0);
/// The last answer of the game that was written down. 0x100: none yet.
static SAID: AtomicI32 = AtomicI32::new(0x100);

/// The key VODKA draws for the controller's Y, if that is sure and no other control has it.
/// `style` is what the `LARP_PROMPTS` variable says; it goes before the file.
fn drawn_for_y(text: &str, style: Option<&str>) -> Result<i32, &'static str> {
    let mut lines: Vec<(String, &str)> = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.starts_with(['#', ';'])) {
        if let Some((k, v)) = line.split_once('=') {
            lines.push((k.trim().to_ascii_lowercase(), v.trim()));
        }
    }
    let one = |name: &str| lines.iter().rev().find(|l| l.0 == name).map(|l| l.1);
    if one("enabled") == Some("0") {
        return Err("the runner's keyboard is off");
    }
    let style = style.filter(|s| !s.is_empty()).or(one("prompts")).unwrap_or("auto");
    if !["auto", "keys"].iter().any(|s| style.eq_ignore_ascii_case(s)) {
        return Err("the runner draws controller buttons");
    }
    let mut y = lines.iter().filter(|l| l.0 == "y");
    let (Some((_, keys)), None) = (y.next(), y.next()) else { return Err("not one line for Y") };
    let codes = |keys: &str| keys.split(',').map(|k| keybinds::name_to_vk(k.trim()).unwrap_or(0)).collect::<Vec<_>>();
    let key = codes(keys)[0];
    if !matches!(key, 0x41..=0x5A | VK_DELETE) {
        return Err("the first key of Y is not a letter or Delete");
    }
    if lines.iter().any(|l| l.0 != "y" && codes(l.1).contains(&key)) {
        return Err("another control has the same key");
    }
    Ok(key)
}

fn style() -> Option<String> {
    std::env::var("LARP_PROMPTS").ok()
}

/// Called when the mod starts.
pub fn init() {
    FILE.get_or_init(|| {
        // The launcher hands the file it uses to the game in this variable.
        let path = std::env::var_os("LARP_MNK_BINDINGS")
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .or_else(keybinds::find_bindings_ini_path);
        let Some(path) = path else {
            tracing::info!("intimacy/strangers: no bindings.ini found: the 'Remove' row is for the controller only");
            return None;
        };
        let changed = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        let read = std::fs::read_to_string(&path).map_err(|_| "bindings.ini cannot be read");
        let first = match read.and_then(|t| drawn_for_y(&t, style().as_deref())) {
            Ok(key) => {
                tracing::info!("intimacy/strangers: the 'Remove' row has key {} with the keyboard", name(key));
                key
            }
            Err(why) => {
                tracing::info!("intimacy/strangers: the 'Remove' row is for the controller only: {why}");
                0
            }
        };
        KEY.store(first, Ordering::Release);
        Some(Mutex::new(File { path, changed, first, looked: 0 }))
    });
}

/// Sees changes made to the file while playing.
fn look_at_file(now: u64) {
    let Some(Some(file)) = FILE.get() else { return };
    let Ok(mut f) = file.try_lock() else { return };
    if f.first == 0 || now.saturating_sub(f.looked) < FILE_MS {
        return;
    }
    f.looked = now;
    let changed = std::fs::metadata(&f.path).and_then(|m| m.modified()).ok();
    if changed == f.changed {
        return;
    }
    let Ok(text) = std::fs::read_to_string(&f.path) else { return };
    f.changed = changed;
    let same = drawn_for_y(&text, style().as_deref()) == Ok(f.first);
    if KEY.swap(if same { f.first } else { 0 }, Ordering::AcqRel) != 0 && !same {
        tracing::info!("intimacy/strangers: the keys of the runner changed: 'Remove' has no key until the next start");
    }
}

fn name(key: i32) -> String {
    if key == VK_DELETE { "Delete".to_owned() } else { char::from(key as u8).to_string() }
}

/// Why the row may not be there while a person is focused.
fn not_wanted(slot: usize) -> Option<&'static str> {
    [
        (!crate::is_enabled(), "VISF is off"),
        (crate::is_scene_active(), "a scene"),
        (rva::is_game_paused(), "a pause"),
        (!crate::phone::contacts_open(), "Contacts is not on the screen"),
        (stranger_list::turning(), "the list is being filled"),
        (!crate::strangers::saved(slot), "she is not saved"),
        (crate::is_kbm_input_active() && KEY.load(Ordering::Acquire) == 0, "it has no key with the keyboard"),
        (prompt::y_in_use(), "another option of VISF has the button"),
    ]
    .into_iter()
    .find_map(|(is, why)| is.then_some(why))
}

/// The text of the row, when it has to be there.
fn wanted(now: u64) -> Option<&'static str> {
    let armed = stranger_list::remove_armed(now)?;
    if not_wanted(stranger_list::on_person()?).is_some() {
        return None;
    }
    Some(if armed { "Press again to remove" } else { "Remove" })
}

/// Once per frame: a line in the log each time that it changes whether the row is wanted, and why not.
pub fn say_why() {
    const LINES: u32 = 60;
    static LAST: Mutex<(Option<Result<(), &'static str>>, u32)> = Mutex::new((None, 0));
    let is = match stranger_list::on_person() {
        Some(slot) => not_wanted(slot).map_or(Ok(()), Err),
        // Only while the game says a place that is nobody's.
        None if stranger_list::open() && crate::phone::contacts_open() => Err("nobody of Strangers is focused"),
        None => return,
    };
    let Ok(mut last) = LAST.try_lock() else { return };
    if last.0 == Some(is) || last.1 >= LINES {
        return;
    }
    *last = (Some(is), last.1 + 1);
    let (what, why) = if let Err(why) = is { ("is not wanted: ", why) } else { ("is wanted", "") };
    tracing::info!("intimacy/strangers: Contacts: the 'Remove' row {what}{why} [{}]", stranger_list::seen());
}

/// The row is there to be read, or the game has not decided on it yet.
pub fn says_it(now: u64) -> bool {
    wanted(now).is_some() && matches!(SAID.load(Ordering::Relaxed), 0 | 0x100)
}

/// Whether the key drawn on the row went down.
pub fn key_pressed(now: u64, pressed: impl Fn(i32) -> bool) -> bool {
    let key = KEY.load(Ordering::Acquire);
    key != 0 && key != VK_DELETE && pressed(key) && wanted(now).is_some()
}

pub fn has_work() -> bool {
    has_work_at(crate::now_ms())
}

fn has_work_at(now: u64) -> bool {
    let open = stranger_list::person().is_some();
    if open { now.saturating_sub(PUMPED_AT.load(Ordering::Relaxed)) >= PUMP_MS } else { SHOWN.load(Ordering::Acquire) }
}

/// Runs on the game's script thread under `RVA_NATIVES_LOCK`.
pub fn pump_locked() {
    pump_at(crate::now_ms());
}

fn pump_at(now: u64) {
    if !has_work_at(now) {
        return;
    }
    PUMPED_AT.store(now, Ordering::Relaxed);
    look_at_file(now);
    let want = wanted(now);
    if want.is_none() && !SHOWN.load(Ordering::Acquire) {
        return;
    }
    // Busy: again the next time.
    let Some(row) = prompt::set_remove_prompt(want) else { return };
    if SHOWN.swap(want.is_some(), Ordering::AcqRel) != want.is_some() {
        SHOWN_AT.store(now, Ordering::Relaxed);
    }
    if want.is_none() || now.saturating_sub(SHOWN_AT.load(Ordering::Relaxed)) < SETTLE_MS {
        return;
    }
    let answer = if row.on { i32::from(row.why) } else { -1 };
    if SAID.swap(answer, Ordering::Relaxed) == answer {
        return;
    }
    match answer {
        -1 => tracing::warn!("intimacy/strangers: the 'Remove' row could not be made; Y and Delete work as always"),
        0 => tracing::info!("intimacy/strangers: the game DRAWS the 'Remove' row (control={:#x}, order={})", row.control, row.place),
        _ => tracing::warn!(
            "intimacy/strangers: the game does NOT draw the 'Remove' row: reason={} ({}) control={:#x} types={:#x} flags={:#x}",
            row.why,
            prompt::why_hidden(row.why),
            row.control,
            row.types,
            row.flags
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompt::sim_prompts;
    use crate::sim;

    /// As VODKA 0.9.0 writes it.
    const STOCK: &str = "Enabled = 1\nSensitivity = 0.135\nPrompts = auto\nHeadlights = H\nMoveUp = W\nSprint = none\nA = Shift, Enter\n\
        B = R, Backspace\nX = Space, X\nY = F\nLB = Tab\nRB = Q, Mouse5\nDpadLeft = Left\nDpadRight = E, Right\n";

    #[test]
    fn the_key_is_the_one_that_is_drawn() {
        let f = i32::from(b'F');
        let with = |from: &str, to: &str| drawn_for_y(&STOCK.replace(from, to), None);
        assert_eq!(with("", ""), Ok(f));
        assert_eq!(with("Y = F", "y = f, G"), Ok(f));
        assert_eq!(with("Y = F", "Y = G, F"), Ok(i32::from(b'G')));
        assert_eq!(with("Y = F", "Y = Delete, F"), Ok(VK_DELETE));
        assert_eq!(with("Y = F", "; Y = F\nY = T"), Ok(i32::from(b'T')));
        assert_eq!(with("auto", "keys"), Ok(f));
        // It cannot be told, or the press would do something else as well.
        for (from, to) in [
            ("Y = F", ""),
            ("Y = F", "Y ="),
            ("Y = F", "Y = none"),
            ("Y = F", "Y = F9, F"),
            ("Y = F", "Y = Mouse3"),
            ("Y = F", "Y = 1"),
            ("Y = F", "Y = F\nY = G"),
            ("Y = F", "Y = E"),
            ("B = R", "B = F, R"),
            ("Headlights = H", "Headlights = 0x46"),
            ("auto", "xbox"),
            ("auto", "playstation"),
            ("Enabled = 1", "Enabled = 0"),
        ] {
            assert!(with(from, to).is_err(), "{to}");
        }
        assert!(drawn_for_y(STOCK, Some("xbox")).is_err());
        assert_eq!(drawn_for_y(&STOCK.replace("auto", "xbox"), Some("auto")), Ok(f));
    }

    /// The row and the key from the card to the file. In a copy of this program, for a `strangers` folder of its own.
    #[test]
    fn the_row_is_only_there_for_a_contact() {
        const NAME: &str = "remove_prompt::tests::the_row_is_only_there_for_a_contact";
        if std::env::var("VISF_SIM").as_deref() != Ok(NAME) {
            let dir = std::env::temp_dir().join(format!("visf-remove-{}", std::process::id()));
            std::fs::create_dir_all(dir.join("strangers")).unwrap();
            let exe = dir.join("test.exe");
            std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
            let line = |slot: usize, name: &str| format!("{slot}|{name}|26|34ac974d6ddd663e|1|20804|1.00,2.00,3.00|00000001:00000000:00000009\n");
            std::fs::write(dir.join("strangers").join("people.txt"), line(0, "Rosie") + &line(4, "Maya")).unwrap();
            std::fs::write(dir.join("keys.ini"), STOCK).unwrap();
            let out = std::process::Command::new(&exe)
                .args([NAME, "--exact", "--test-threads=1", "--nocapture"])
                .env("VISF_SIM", NAME)
                .env("LARP_MNK_BINDINGS", dir.join("keys.ini"))
                .env_remove("LARP_PROMPTS")
                .output()
                .unwrap();
            let _ = std::fs::remove_dir_all(&dir);
            let text = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success() && text.contains("1 passed"), "{text}\n{}", String::from_utf8_lossy(&out.stderr));
            return;
        }
        sim::isolated(NAME, || {
            let f = i32::from(b'F');
            sim_prompts::install();
            crate::strangers_textures::sim_ready();
            crate::strangers::set_enabled(true);
            sim::set_phone(true);
            init();
            let people = || crate::strangers::roster().iter().filter(|p| p.model_key != 0).count();
            let mut t = 10_000;
            // What is on screen after a look at time `t`.
            let look = |t: u64| {
                pump_at(t);
                sim_prompts::remove()
            };
            let row = |s: &str| Some((s.to_owned(), sim_prompts::frontend_y()));
            let f_down = |t: u64| key_pressed(t, |vk| vk == f);

            // The phone with nobody focused, one of the game's people, and the "Strangers" row.
            crate::phone::sim_free(true);
            crate::stranger_list::filled(crate::stranger_list::suggested(), 4);
            let on = |id: u32| crate::stranger_list::focus_event(0x9847_50E7, id, 0, false);
            // By its place, as the game does it.
            let slot = |s: usize| {
                let at = crate::stranger_list::shown().iter().position(|&r| r == s).unwrap();
                crate::stranger_list::focus_event(0x9847_50E7, 0, 4 + at as i32, false);
            };
            assert_eq!(look(t), None);
            for id in [0x1234_5678, crate::stranger_list::OBJ_ID + crate::stranger_list::ALL as u32] {
                on(id);
                t += 100;
                assert_eq!(look(t), None);
            }
            assert!(!f_down(t));
            assert!(sim_prompts::others().is_empty() && !sim_prompts::remove_made(), "nothing was made for them");

            slot(4);
            t += 100;
            assert_eq!(look(t), row("Remove"));
            assert!(sim_prompts::others().is_empty());
            // Kept down, it is one press: only the first look at the keyboard counts.
            let first = crate::KeyLatch::from_test_state(&[], &[f], 0);
            let kept = crate::KeyLatch::from_test_state(&[f], &[f], 0);
            assert!(key_pressed(t, |vk| first.pressed(vk)) && !key_pressed(t, |vk| kept.pressed(vk)));
            // The first press asks and the row says so, for 4 seconds.
            assert!(f_down(t) && !key_pressed(t, |vk| vk == VK_DELETE));
            crate::stranger_list::on_remove_pressed(t);
            assert_eq!(look(t + 60), row("Press again to remove"));
            assert_eq!(look(t + 3_990), row("Press again to remove"));
            assert_eq!(look(t + 4_060), row("Remove"));
            assert_eq!(people(), 2);
            assert!(crate::notices::sim_take().is_empty(), "the row says it");
            // Pressed twice.
            t += 5_000;
            crate::stranger_list::on_remove_pressed(t);
            crate::stranger_list::on_remove_pressed(t + 600);
            assert_eq!(people(), 1);
            // The list is filled again before anybody else can be removed.
            assert_eq!(look(t + 650), None);
            assert_eq!(crate::stranger_list::filled(crate::stranger_list::suggested(), 4), Some(0));
            slot(0);
            let told = crate::notices::sim_take();
            assert!(told.len() == 1 && told[0].ends_with(" removed"), "{told:?}");
            assert_eq!(look(t + 700), row("Remove"), "the next one starts over");

            // Another row of the mod on the same button, and the ways out.
            t += 1_000;
            crate::prompt::set_flirt_prompt(Some("Flirt"));
            assert_eq!(look(t), None);
            assert!(!f_down(t));
            crate::prompt::set_flirt_prompt(None);
            assert_eq!(look(t + 100), row("Remove"));
            sim::set_phone(false);
            assert_eq!(look(t + 101), None, "at once");
            assert!(!has_work_at(t + 5_000));
            sim::set_phone(true);
            sim::set_paused(true);
            assert_eq!(look(t + 200), None);
            sim::set_paused(false);
            assert_eq!(look(t + 300), row("Remove"));

            // The key of Y changes while playing: no row and no key with the keyboard, but there is one with the controller.
            let ini = std::env::var("LARP_MNK_BINDINGS").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(30));
            std::fs::write(&ini, STOCK.replace("Y = F", "Y = G")).unwrap();
            t += 3_000;
            assert_eq!(look(t), None);
            assert!(!f_down(t) && !key_pressed(t, |vk| vk == i32::from(b'G')));
            // Without the row a small line says it.
            crate::stranger_list::on_remove_pressed(t);
            let told = crate::notices::sim_take();
            assert!(told.len() == 1 && told[0].starts_with("Press again to remove "), "{told:?}");
            t += 5_000;
            crate::sim_kbm(false);
            assert_eq!(look(t + 100), row("Remove"));
            crate::sim_kbm(true);
            // And back again.
            std::thread::sleep(std::time::Duration::from_millis(30));
            std::fs::write(&ini, STOCK).unwrap();
            t += 3_000;
            assert_eq!(look(t), row("Remove"));

            // Another option of the game is on Y: the row is there all the same, and gives the button back.
            let other = sim_prompts::plant_other();
            for _ in 0..3 {
                for i in 1..=20 {
                    assert_eq!(look(t + i * 50), row("Remove"));
                    sim_prompts::decide_y(other, 11_000.0);
                    assert_eq!(sim_prompts::why_of(other), 3, "it has lost its button to the row");
                }
                t += 2_000;
                sim::set_phone(false);
                assert_eq!(look(t), None);
                sim_prompts::decide_y(other, 11_000.0);
                assert_eq!(sim_prompts::why_of(other), 0, "at once");
                sim::set_phone(true);
            }

            // The last contact.
            t += 1_000;
            crate::stranger_list::on_remove_pressed(t);
            crate::stranger_list::on_remove_pressed(t + 600);
            assert_eq!(people(), 0);
            assert_eq!(look(t + 700), None);
            assert!(!f_down(t + 700));
        });
    }
}
