//! Fork: sharper photos for the men Lucia sees in Pester, and for the Fappages clients who are the same men.
//!
//! No picture comes with the mod: each one is read from the player's own copy of the game
//! (`data\ttdb\ui\ttdb_ui.ttpf`), cut to the shape the phone needs and shown through VISE by `photos.rs`, which also
//! keeps the game's own picture when anything here fails. Nothing is written.
//!
//! A man is known by his name *and* the picture he has now, so that nobody else with either of them changes.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::blocks::{Plane, bc1, bc7};
use crate::photos::Image;
use crate::strangers_textures::{Entry, lookup};

static ON: AtomicBool = AtomicBool::new(true);

pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

struct Man {
    name: &'static str,
    /// The picture of the game to use.
    tex: u64,
    /// 512x512: where the upright half starts, and the circle for the small one. `None`: his own small picture.
    cut: Option<(usize, [usize; 3])>,
}

const fn man(name: &'static str, tex: u64, x: usize, circle: [usize; 3]) -> Man {
    Man { name, tex, cut: Some((x, circle)) }
}

const MEN: [Man; 12] = [
    man("Mateo", 0xA932_89E7_26B1_0FDC, 150, [283, 120, 118]),
    man("Devon", 0x066C_CB38_A8C8_58CF, 110, [238, 115, 113]),
    man("Luke", 0xE532_EE59_0759_6259, 36, [160, 135, 120]),
    man("Rafa", 0x2ACD_D9D7_7836_BE05, 122, [250, 130, 120]),
    man("Nico", 0xD6C7_3E65_4B78_76ED, 136, [262, 165, 135]),
    man("Darius", 0x8A06_8137_BAEE_7208, 187, [315, 150, 130]),
    man("Kenji", 0x7CC8_3F39_6558_DFE0, 132, [262, 165, 130]),
    man("Cole", 0xB8EE_2B75_5BB0_B423, 40, [170, 115, 112]),
    man("Santi", 0xB93A_BD0E_DAE7_E6A4, 90, [218, 130, 125]),
    Man { name: "Marcus", tex: 0x8354_75D2_46C0_D639, cut: None },
    man("Tariq", 0xD6B6_9060_9DD7_162F, 117, [248, 140, 135]),
    man("Dylan", 0x98C5_7742_03E4_C43B, 150, [295, 130, 125]),
];
/// The first ones are clients on Fappages too: their small pictures are on the screen together.
pub const CLIENTS: usize = 5;

/// Our own numbers for the pictures, in the place of the game's: `CARD | man` and `ROUND | man`.
const CARD: u64 = 0x5649_5346_4341_5200;
const ROUND: u64 = 0x5649_5346_524E_4400;

fn index(id: u64, kind: u64) -> Option<usize> {
    let i = (id ^ kind) as usize;
    (i < MEN.len()).then_some(i)
}
pub fn card(id: u64) -> Option<usize> {
    index(id, CARD)
}
pub fn round(id: u64) -> Option<usize> {
    index(id, ROUND)
}

fn who(name: &str, stock: u64) -> Option<usize> {
    if !enabled() || !crate::photos::enabled() {
        return None;
    }
    let i = MEN.iter().position(|f| f.name == name)?;
    let his = crate::pester::PESTER_MALE_PROFILES.iter().any(|p| p.display_name == name && p.portrait_tex_id == stock)
        || crate::fappages::FAPPAGES_LUCIA_CLIENT_ADS.iter().any(|a| a.display_name == name && a.portrait_tex_id == stock);
    his.then_some(i)
}

/// The tall picture of `name`, who has `stock` in the game: a number of ours, or `stock` if he has no other.
pub fn card_of(name: &str, stock: u64) -> u64 {
    who(name, stock).map_or(stock, |i| CARD | i as u64)
}

/// The same for the small round one.
pub fn round_of(name: &str, stock: u64) -> u64 {
    who(name, stock).filter(|&i| MEN[i].cut.is_some()).map_or(stock, |i| ROUND | i as u64)
}

/// The small picture that goes with a tall one, for his chat. 0 if there is none.
pub fn round_with(id: u64) -> u64 {
    card(id).filter(|&i| MEN[i].cut.is_some()).map_or(0, |i| ROUND | i as u64)
}

/// The small pictures of the Fappages clients.
pub fn client_rounds() -> impl Iterator<Item = u64> {
    (0..CLIENTS).map(|i| ROUND | i as u64)
}

/// What to draw: `pic`, unless it is still one of our numbers.
pub fn or_stock(pic: u64, stock: u64) -> u64 {
    if card(pic).is_some() || round(pic).is_some() { stock } else { pic }
}

pub fn name_of(id: u64) -> Option<String> {
    match (card(id), round(id)) {
        (Some(i), _) => Some(format!("{}, card", MEN[i].name)),
        (_, Some(i)) => Some(format!("{}, round", MEN[i].name)),
        _ => None,
    }
}

// The game's file ----------------------------------------------------------------------------------

fn path() -> Option<PathBuf> {
    #[cfg(test)]
    return tests::ARCHIVE.lock().unwrap().clone();
    #[cfg(not(test))]
    crate::strangers_textures::game_ui_path()
}

/// On the worker thread of `photos.rs`. The file is open only while something is read from it.
pub struct Archive {
    path: PathBuf,
    entries: Vec<Entry>,
}

impl Archive {
    pub fn open() -> Result<Archive, String> {
        let a = Archive::with(&|key| MEN.iter().any(|f| f.tex == key))?;
        tracing::info!("intimacy/men_photos: {} of {} pictures found in the game", a.entries.len(), MEN.len());
        Ok(a)
    }

    fn with(wanted: &dyn Fn(u64) -> bool) -> Result<Archive, String> {
        let path = path().ok_or("the game's folder is not known")?;
        let file = File::open(&path).map_err(|e| format!("the game's pictures cannot be read ({e})"))?;
        let entries = lookup(&file, wanted).ok_or("the game's pictures are in an unknown form")?;
        Ok(Archive { path, entries })
    }

    /// The bytes of a picture, as the graphics card gets them.
    fn unpacked(&self, key: u64, (w, h): (usize, usize), form: u32, size: usize) -> Result<Vec<u8>, String> {
        let mut same = self.entries.iter().filter(|e| e.key == key);
        let e = same.next().ok_or("not in the game")?;
        if same.next().is_some() || (e.width, e.height, e.form, e.size) != (w as u32, h as u32, form, size as u64) {
            return Err("not the picture it was".into());
        }
        // Never larger than what comes out, or it is something else.
        if e.packed as usize > size + 1024 {
            return Err("not the picture it was".into());
        }
        let mut data = vec![0; e.packed as usize];
        File::open(&self.path)
            .and_then(|mut f| f.seek(SeekFrom::Start(e.start)).and_then(|_| f.read_exact(&mut data)))
            .map_err(|e| format!("cannot be read ({e})"))?;
        if e.kind == 1 {
            let table = crate::bcpack::table().ok_or("packed in a way that cannot be read here")?;
            return if form == BC1 { crate::bcpack::bc1(&data, size, table).map_err(String::from) } else { Err("not the picture it was".into()) };
        }
        match miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&data, size) {
            Ok(out) if out.len() == size => Ok(out),
            _ => Err("damaged".into()),
        }
    }

    pub fn picture(&self, id: u64) -> Result<Image, String> {
        let (i, tall) = card(id).map(|i| (i, true)).or(round(id).map(|i| (i, false))).ok_or("nobody")?;
        let f = &MEN[i];
        match f.cut {
            Some((x, [cx, cy, r])) => {
                let all = large(&self.unpacked(f.tex, (LARGE, LARGE), BC1, LARGE * LARGE / 2)?);
                Ok(if tall {
                    image(&all.cut(x, 0, LARGE / 2, LARGE).sized(CARD_W, CARD_H), |_, _, _| 255.0)
                } else {
                    let half = ROUND_SIDE as f32 / 2.0;
                    let edge = |x: usize, y: usize| half - (x as f32 + 0.5 - half).hypot(y as f32 + 0.5 - half) + 0.5;
                    image(&all.cut(cx - r, cy - r, 2 * r, 2 * r).sized(ROUND_SIDE, ROUND_SIDE), |x, y, _| edge(x, y).clamp(0.0, 1.0) * 255.0)
                })
            }
            None if tall => Ok(from_small(&small(&self.unpacked(f.tex, (SMALL, SMALL), BC7, SMALL * SMALL)?))),
            None => Err("he keeps his own".into()),
        }
    }
}

/// A picture of the game as it is: a card of 512x1024 or a small round one of 128x128. for `round_faces.rs`.
pub fn of_the_game(tex: u64) -> Result<Plane<4>, String> {
    let a = Archive::with(&|key| key == tex)?;
    if a.entries.first().is_some_and(|e| e.width == SMALL as u32) {
        return Ok(small(&a.unpacked(tex, (SMALL, SMALL), BC7, SMALL * SMALL)?));
    }
    Ok(tall(&a.unpacked(tex, (CARD_W, CARD_H), BC1, CARD_W * CARD_H / 2)?))
}

// The pictures ---------------------------------------------------------------------------------------

const BC1: u32 = 0x0020_0239;
const BC7: u32 = 0x0120_0310;
const LARGE: usize = 512;
const SMALL: usize = 128;
const CARD_W: usize = 512;
const CARD_H: usize = 1024;
const ROUND_SIDE: usize = 256;

/// `alpha` is told where the pixel is and its last channel.
fn image<const N: usize>(p: &Plane<N>, alpha: impl Fn(usize, usize, &[f32; N]) -> f32) -> Image {
    let byte = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    let px = |(i, c): (usize, &[f32; N])| [byte(c[0]), byte(c[1]), byte(c[2]), byte(alpha(i % p.w, i / p.w, c))];
    Image { width: p.w as u32, height: p.h as u32, rgba: p.px.iter().enumerate().flat_map(px).collect() }
}

const X: usize = 0;
const Y: usize = 1;
/// Where the block at (`x`, `y`) is, from the bits of both: `from[i]` gives bit `i`.
fn place(x: usize, y: usize, from: &[(usize, usize)]) -> usize {
    from.iter().enumerate().map(|(i, &(axis, bit))| ([x, y][axis] >> bit & 1) << i).sum()
}

/// 512 wide, BC1: tiles of 64 KB with 128x64 blocks each.
const LARGE_ORDER: [(usize, usize); 13] =
    [(X, 0), (Y, 0), (X, 1), (X, 2), (Y, 1), (Y, 2), (X, 3), (Y, 3), (X, 4), (Y, 4), (X, 5), (Y, 5), (X, 6)];
/// 128x128, BC7: one tile.
const SMALL_ORDER: [(usize, usize); 10] = [(Y, 0), (Y, 1), (X, 0), (X, 1), (Y, 2), (X, 2), (Y, 3), (X, 3), (X, 4), (Y, 4)];

fn large_at(x: usize, y: usize) -> usize {
    (y / 64 << 13) + place(x, y % 64, &LARGE_ORDER)
}

fn spread<const N: usize>((w, h): (usize, usize), block: impl Fn(usize, usize) -> crate::blocks::Block) -> Plane<N> {
    let mut px = vec![[0.0; N]; w * h];
    for (by, bx) in (0..h / 4).flat_map(|y| (0..w / 4).map(move |x| (y, x))) {
        for (k, c) in block(bx, by).into_iter().enumerate() {
            px[(by * 4 + k / 4) * w + bx * 4 + k % 4] = std::array::from_fn(|i| c[i] as f32);
        }
    }
    Plane { w, h, px }
}

fn large(data: &[u8]) -> Plane<3> {
    spread((LARGE, LARGE), |x, y| bc1(data[large_at(x, y) * 8..][..8].try_into().unwrap()))
}

/// 512x1024, in the same order: the game's cards and the photos of strangers.
pub fn tall(data: &[u8]) -> Plane<4> {
    spread((CARD_W, CARD_H), |x, y| bc1(data[large_at(x, y) * 8..][..8].try_into().unwrap()))
}

fn small(data: &[u8]) -> Plane<4> {
    spread((SMALL, SMALL), |x, y| bc7(data[place(x, y, &SMALL_ORDER) * 16..][..16].try_into().unwrap()))
}

/// There is only the small round picture of Marcus. His face as large as it goes, on a dark and blurred copy of it.
fn from_small(all: &Plane<4>) -> Image {
    // Colours by how solid they are, so that nothing shines through from outside the circle.
    let mut solid = all.cut(30, 1, 62, 124);
    solid.px.iter_mut().for_each(|p| (0..3).for_each(|c| p[c] *= p[3] / 255.0));
    let front = solid.sized(CARD_W, CARD_H);
    // The middle half of a square around him, small to begin with: it will be blurred anyway.
    let mut behind = Plane { w: 38, h: 76, px: all.cut(45, 26, 38, 76).px.iter().map(|p| [p[0] * 0.5, p[1] * 0.5, p[2] * 0.5]).collect() };
    behind = behind.sized(64, 128).blurred(7).sized(CARD_W, CARD_H);
    let edge = eroded(&Plane { w: CARD_W, h: CARD_H, px: front.px.iter().map(|p| [p[3]]).collect() }, 4).blurred(6);
    let px = front.px.iter().zip(&behind.px).zip(&edge.px).map(|((f, b), e)| {
        let (e, a) = (e[0].clamp(0.0, 255.0) / 255.0, (f[3] / 255.0).max(0.01));
        std::array::from_fn(|c| (f[c] / a).clamp(0.0, 255.0) * e + b[c] * (1.0 - e))
    });
    image(&Plane::<3> { w: CARD_W, h: CARD_H, px: px.collect() }, |_, _, _| 255.0)
}

/// The smallest value within `r` pixels.
fn eroded(p: &Plane<1>, r: usize) -> Plane<1> {
    let at = |x: usize, y: usize| p.px[y * p.w + x][0];
    let min = |a: f32, b: f32| a.min(b);
    let rows: Vec<f32> = (0..p.h)
        .flat_map(|y| (0..p.w).map(move |x| (x.saturating_sub(r)..=(x + r).min(p.w - 1)).map(|i| at(i, y)).fold(255.0, min)))
        .collect();
    let px = (0..p.h).flat_map(|y| {
        let rows = &rows;
        (0..p.w).map(move |x| [(y.saturating_sub(r)..=(y + r).min(p.h - 1)).map(|i| rows[i * p.w + x]).fold(255.0, min)])
    });
    Plane { w: p.w, h: p.h, px: px.collect() }
}

#[cfg(test)]
pub use tests::{sim, use_archive, use_test_archive};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fappages::FAPPAGES_LUCIA_CLIENT_ADS as ADS;
    use crate::pester::PESTER_MALE_PROFILES as PROFILES;
    use crate::photos::{self, drawn, held_names, wait_for};
    use std::sync::Mutex;

    pub static ARCHIVE: Mutex<Option<PathBuf>> = Mutex::new(None);

    /// Colours that BC1 can hold as they are.
    fn colour(i: usize) -> [u8; 4] {
        let c = (i as u32 + 1) * 2;
        [(c << 3 | c >> 2) as u8, 0, 255, 255]
    }

    fn plain(i: usize) -> Vec<u8> {
        let c = ((i as u16 + 1) * 2) << 11 | 31;
        [&c.to_le_bytes()[..], &[0; 6]].concat().repeat(128 * 128)
    }

    /// A file of the game's form with one plain colour for each man, Marcus all empty.
    fn archive(change: impl Fn(usize, &mut Vec<u8>)) -> Vec<u8> {
        let head = 24 + 8 * (MEN.len() + 2);
        let etpf = head.next_multiple_of(256);
        let mut table = b"ETPF".to_vec();
        table.extend([0; 4]);
        table.extend((MEN.len() as u32).to_le_bytes());
        table.extend([0; 4]);
        let (mut body, mut hashes, mut places) = (Vec::new(), Vec::new(), Vec::new());
        let mut at = 0x1000u32;
        for (i, m) in MEN.iter().enumerate() {
            let (side, form, raw) = if m.cut.is_some() { (512, 0x0020_0239, plain(i)) } else { (128, 0x0120_0310, vec![0; 16384]) };
            let mut data = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6);
            change(i, &mut data);
            let pad = data.len().next_multiple_of(256) - data.len();
            body.extend(data);
            body.extend(vec![0; pad]);
            places.push((body.len(), at, pad));
            for v in [(side - 1) | (side - 1) << 14, form, at >> 12, 0u32] {
                table.extend(v.to_le_bytes());
            }
            hashes.extend(m.tex.to_le_bytes());
            at += raw.len() as u32;
        }
        table.extend(hashes);
        table.resize(table.len().next_multiple_of(256), 0);
        let mut out = b"RDS5".to_vec();
        out.extend((MEN.len() as u32 + 2).to_le_bytes());
        out.extend([0; 8]);
        out.extend((etpf as u32 >> 8).to_le_bytes());
        out.extend([0; 4]);
        // Where each part ends in the file and in memory, and how the next one is packed.
        let mut bound = |end: usize, memory: u32, next: Option<usize>| {
            let (kind, pad) = next.map_or((0, 0), |p| (8, p as u32));
            out.extend((end as u32 >> 8 | kind << 26 | (memory >> 12 & 3) << 30).to_le_bytes());
            out.extend((memory >> 14 | pad << 20).to_le_bytes());
        };
        let first = etpf + table.len();
        bound(first, 0x1000, Some(places[0].2));
        for i in 0..places.len() {
            let memory = places.get(i + 1).map_or(at, |p| p.1);
            bound(first + places[i].0, memory, places.get(i + 1).map(|p| p.2));
        }
        out.resize(etpf, 0);
        out.extend(table);
        out.extend(body);
        out
    }

    fn archive_file() -> PathBuf {
        std::env::temp_dir().join(format!("visf-men-{}.ttpf", std::process::id()))
    }

    fn put(change: impl Fn(usize, &mut Vec<u8>)) {
        std::fs::write(archive_file(), archive(change)).unwrap();
        *ARCHIVE.lock().unwrap() = Some(archive_file());
    }

    pub fn use_archive(path: PathBuf) {
        *ARCHIVE.lock().unwrap() = Some(path);
    }

    pub fn use_test_archive() {
        put(|_, _| ());
    }

    pub fn sim(name: &str, body: fn()) {
        photos::sim(name, body);
        if let Some(path) = ARCHIVE.lock().unwrap().take() {
            _ = std::fs::remove_file(path);
        }
    }

    fn start() {
        photos::start();
        set_enabled(true);
    }

    #[test]
    fn the_men_are_those_of_pester_and_the_first_are_clients_too() {
        crate::sim::isolated("men_photos::tests::the_men_are_those_of_pester_and_the_first_are_clients_too", || {
            set_enabled(true);
            photos::set_enabled(true);
            for (i, m) in MEN.iter().enumerate() {
                let p = PROFILES.iter().find(|p| p.display_name == m.name).unwrap();
                assert_eq!(card_of(m.name, p.portrait_tex_id), CARD | i as u64);
                let ad = ADS.iter().find(|a| a.display_name == m.name);
                assert_eq!(ad.is_some(), i < CLIENTS, "{}", m.name);
                if let Some(ad) = ad {
                    assert_eq!(round_of(m.name, ad.portrait_tex_id), round_of(m.name, p.portrait_tex_id), "one face for one name");
                }
                if let Some((x, [cx, cy, r])) = m.cut {
                    assert!(x + 256 <= 512 && cx >= r && cy >= r && cx + r <= 512 && cy + r <= 512, "{}", m.name);
                }
            }
            assert_eq!(PROFILES.len(), MEN.len());
            // The others keep theirs: the rest of the clients, the women, and anyone with only the name or only the picture.
            for a in ADS.iter().filter(|a| !MEN.iter().any(|m| m.name == a.display_name)) {
                assert_eq!(round_of(a.display_name, a.portrait_tex_id), a.portrait_tex_id);
            }
            for a in crate::fappages::FAPPAGES_ADS.iter().chain(&crate::fappages::FAPPAGES_MALE_ADS) {
                assert_eq!(round_of(a.display_name, a.portrait_tex_id), a.portrait_tex_id);
            }
            for p in crate::pester::PESTER_PROFILES.iter() {
                assert_eq!(card_of(p.display_name, p.portrait_tex_id), p.portrait_tex_id);
            }
            assert_eq!(card_of("Devon", 0x1234), 0x1234);
            assert_eq!(card_of("Rosie", PROFILES[0].portrait_tex_id), PROFILES[0].portrait_tex_id);
            // Each switch turns them off.
            let devon = PROFILES[1].portrait_tex_id;
            for (men, all) in [(false, true), (true, false)] {
                set_enabled(men);
                photos::set_enabled(all);
                assert_eq!((card_of("Devon", devon), round_of("Devon", devon)), (devon, devon));
            }
        });
    }

    #[test]
    fn everyone_gets_his_own() {
        sim("men_photos::tests::everyone_gets_his_own", || {
            use_test_archive();
            start();
            photos::want_clients(true);
            for i in (0..MEN.len()).chain(0..MEN.len()) {
                let (card, round) = (CARD | i as u64, ROUND | i as u64);
                photos::show(card, CARD | ((i + 1) % MEN.len()) as u64);
                assert!(wait_for(|| photos::picture(card) != card), "{}", MEN[i].name);
                if MEN[i].cut.is_some() {
                    assert_eq!(drawn(photos::picture(card)), Some(colour(i)));
                    assert!(wait_for(|| photos::picture(round) != round));
                    let [r, g, b, _] = colour(i);
                    assert_eq!(drawn(photos::picture(round)), Some([r, g, b, 0]), "clear outside the circle");
                }
            }
            for i in 0..CLIENTS {
                assert_eq!(drawn(photos::picture(ROUND | i as u64)).unwrap()[..3], colour(i)[..3]);
            }
            assert!(held_names().len() <= 4 + 7 + 2, "of the 64 of VISE");
        });
    }

    #[test]
    fn the_chat_keeps_its_face_while_cards_pass() {
        sim("men_photos::tests::the_chat_keeps_its_face_while_cards_pass", || {
            use_test_archive();
            start();
            let show = |i: usize| {
                photos::show(CARD | i as u64, 0);
                let round = ROUND | i as u64;
                assert!(MEN[i].cut.is_none() || wait_for(|| photos::picture(round) != round));
            };
            show(5);
            let key = photos::open_chat(ROUND | 5);
            for i in [6, 7, 8, 10, 11, 0, 6, 7] {
                show(i);
                assert_eq!(photos::chat_picture(ROUND | 5), key);
                assert_eq!(drawn(key).unwrap()[..3], colour(5)[..3]);
            }
        });
    }

    fn keeps_the_games() {
        for i in 0..MEN.len() {
            let card = CARD | i as u64;
            photos::show(card, 0);
            assert!(!wait_quick(|| photos::picture(card) != card));
            assert_eq!(or_stock(photos::picture(card), 7), 7);
        }
        assert!(!held_names().iter().any(|n| n.contains("men") || n.contains("photo")));
    }

    fn wait_quick(done: impl Fn() -> bool) -> bool {
        (0..40).any(|_| {
            photos::script_tick();
            std::thread::sleep(std::time::Duration::from_millis(3));
            done()
        })
    }

    #[test]
    fn no_archive() {
        sim("men_photos::tests::no_archive", || {
            start();
            keeps_the_games();
        });
    }

    #[test]
    fn unknown_archive() {
        sim("men_photos::tests::unknown_archive", || {
            std::fs::write(archive_file(), b"RDS5 and then something else").unwrap();
            *ARCHIVE.lock().unwrap() = Some(archive_file());
            start();
            keeps_the_games();
        });
    }

    #[test]
    fn damaged_pictures() {
        sim("men_photos::tests::damaged_pictures", || {
            put(|i, data| match i % 4 {
                0 => data[20..30].fill(0xFF),
                1 => data.truncate(data.len() / 2),
                2 => *data = miniz_oxide::deflate::compress_to_vec_zlib(&vec![0; 300_000], 6),
                _ => *data = miniz_oxide::deflate::compress_to_vec_zlib(&[0; 999], 6),
            });
            start();
            keeps_the_games();
            // The women still have theirs.
            let tex = crate::pester::PESTER_PROFILES[3].portrait_tex_id;
            photos::show(tex, 0);
            assert!(wait_for(|| photos::picture(tex) != tex));
        });
    }

    /// One picture that says it has more padding than bytes is left out alone, unless it is zlib, as always.
    #[test]
    fn a_piece_that_does_not_fit_is_skipped() {
        let path = std::env::temp_dir().join(format!("visf-piece-{}.ttpf", std::process::id()));
        let marcus = MEN.iter().position(|m| m.name == "Marcus").unwrap();
        for (kind, pad, left) in [(8u32, None, Some(12)), (1, Some(4_000u32), Some(11)), (8, Some(4_000), None), (1, Some(0), Some(12))] {
            let mut file = archive(|_, _| ());
            let at = 24 + 8 * marcus;
            let word = |f: &[u8], at: usize| u32::from_le_bytes(f[at..at + 4].try_into().unwrap());
            let (a, b) = (word(&file, at) & !(15 << 26) | kind << 26, word(&file, at + 4));
            file[at..at + 4].copy_from_slice(&a.to_le_bytes());
            file[at + 4..at + 8].copy_from_slice(&pad.map_or(b, |p| b & 0xF_FFFF | p << 20).to_le_bytes());
            std::fs::write(&path, file).unwrap();
            let found = lookup(&File::open(&path).unwrap(), &|_| true);
            assert_eq!(found.map(|f| f.len()), left, "{kind} {pad:?}");
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn vise_is_full() {
        sim("men_photos::tests::vise_is_full", || {
            use_test_archive();
            start();
            photos::set_room(0);
            photos::want_clients(true);
            keeps_the_games();
            for i in 0..CLIENTS {
                assert_eq!(or_stock(photos::picture(ROUND | i as u64), 7), 7);
            }
        });
    }

    /// Reads the player's own file. `VISF_MEN_OUT` gets the pictures, to look at them.
    #[test]
    #[ignore = "requires a local game directory, read-only"]
    fn the_real_ones() {
        let game = PathBuf::from(std::env::var_os("VISF_TEST_GAME").unwrap());
        *ARCHIVE.lock().unwrap() = Some(game.join("data/ttdb/ui/ttdb_ui.ttpf"));
        let since = std::time::Instant::now();
        let archive = Archive::open().unwrap();
        println!("opened in {:?}", since.elapsed());
        assert_eq!(archive.entries.len(), MEN.len());
        for (i, m) in MEN.iter().enumerate() {
            for id in [CARD | i as u64, ROUND | i as u64] {
                let since = std::time::Instant::now();
                let made = archive.picture(id);
                if round(id).is_some() && m.cut.is_none() {
                    assert!(made.is_err());
                    continue;
                }
                let image = made.unwrap();
                println!("{} in {:?}", name_of(id).unwrap(), since.elapsed());
                assert_eq!((image.width, image.height), if card(id).is_some() { (512, 1024) } else { (256, 256) });
                assert_eq!(image.rgba.len(), (image.width * image.height * 4) as usize);
                if let Some(out) = std::env::var_os("VISF_MEN_OUT") {
                    std::fs::write(PathBuf::from(out).join(format!("{}.rgba", name_of(id).unwrap())), &image.rgba).unwrap();
                }
            }
        }
    }
}
