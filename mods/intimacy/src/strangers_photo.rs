//! Local one-shot portrait. The worker can read only the checked game window.
//! The render hook frames the live companion. GPU wait and compression stay on a worker.
//! BC1 encoder and slot layout adapted from kob-apps' Strangers contribution to VISF.

use crate::math::Vec3;
use crate::rva::{self, entity_bone_world_pos, entity_handle, is_ped_live, local_player_ped};
use crate::strangers_frame::{self, GameWindow};
use crate::undress::{self, Piece};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

pub const W: usize = 512;
pub const H: usize = 1024;
const RAW_LEN: usize = W * H / 2;
#[derive(Clone, Copy)]
struct Shot {
    window: GameWindow,
    id: u64,
    ped: usize,
    handle: u32,
    slot: usize,
    generation: u64,
    start: u64,
    first_frame: Option<u64>,
    frames: u32,
    angle: f32,
    requested: bool,
}

static NEXT: AtomicU64 = AtomicU64::new(1);
static SHOT: Mutex<Option<Shot>> = Mutex::new(None);
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Fork: the slot whose picture is being taken or written now, plus one. 0: none.
static COMING: AtomicUsize = AtomicUsize::new(0);

/// Fork: whether the photo of `slot` may still come.
pub fn coming(slot: usize) -> bool {
    COMING.load(Ordering::Acquire) == slot + 1
}
/// Nothing comes for `slot` any more.
fn over(slot: usize) {
    let _ = COMING.compare_exchange(slot + 1, 0, Ordering::AcqRel, Ordering::Relaxed);
}

pub fn cancel() {
    if let Ok(mut guard) = SHOT.lock() {
        *guard = None;
        ACTIVE.store(false, Ordering::Release);
        COMING.store(0, Ordering::Release);
    }
}

/// Fork: a photo is being taken: nothing of the mod may be on the screen. The small lines and what is said in a flirt
/// wait for its end. `camera` gives up 1.6 s after `start` at the latest.
pub fn busy() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

#[cfg(test)]
pub fn sim_coming() -> bool {
    COMING.load(Ordering::Acquire) != 0
}

#[cfg(test)]
pub fn sim_busy(on: bool) {
    ACTIVE.store(on, Ordering::Release);
}

// Fork: what counts as dressed. The names are the game's own clothing slots, as `undress.rs` has them.
/// Covers the upper body only. The three without a name are in its list of tops. Nipple covers, lingerie and
/// necklaces are left out on purpose.
const UPPER: [u32; 13] = [
    0xB717_4333, // tshirts
    0x3F50_F104, // tanktops
    0x1B3E_549C, // shirts
    0x70D4_BE6A, // hoodies
    0xB82D_0DBA, // jackets
    0x690F_FEE0, // sweatshirts
    0x485E_E834, // vests
    0x1F46_FAEE, // sweaters
    0xE06D_30CE, // coats
    0xAC64_1C9A,
    0x96B7_9275,
    0x1B2A_E76C,
    0x3459_6CE1, // basetops
];
/// Bikini tops are in this one too.
const BRAS: u32 = 0xA997_270C;
/// Covers both halves.
const WHOLE: [u32; 7] = [
    0xE067_789F, // dress
    0xAC82_AD6B, // fullbody
    0xA292_6F9B, // dresses
    0x8024_7D56, // jumpsuits
    0xBCFE_AD6C, // rompers
    0xF2A8_5059, // bodysuits
    0x1FA3_2872, // swimsuit
];
const LOWER: [u32; 6] = [
    0x1D4C_528A, // pants
    0x9173_11A8, // shorts
    0xA0E3_AB7F, // skirts
    0xA90A_E93C, // overalls
    0x768B_C00A, // undies
    0x4E34_7DC1, // basebottoms
];
/// Body parts that are only put on someone for a scene.
const BARE: [u32; 5] = [
    0x560B_FB65, // bodynipples
    0x0458_B227, // areolas
    0x8F42_DC14, // Vicki's skin
    0xC8BC_4E01, // female genitals
    0x2A7A_13A4, // male genitals
];

fn dressed(worn: &[Piece], female: bool) -> bool {
    let has = |list: &[u32]| worn.iter().any(|p| list.contains(&p.slot));
    !has(&BARE) && (has(&WHOLE) || (has(&LOWER) && (!female || has(&UPPER) || has(&[BRAS]))))
}

/// She has to be seen dressed: with nothing to read about her there is no photo.
fn subject_ok(ped: usize) -> bool {
    !undress::is_outfit_in_use(ped) && dressed(&undress::worn_pieces(ped), true)
}

/// Whether someone at `p` can be in the picture. Walls are not looked at.
fn in_picture(pos: Vec3, at: Vec3, p: Vec3) -> bool {
    let (dx, dy) = (at.x - pos.x, at.y - pos.y);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 0.01 {
        return true;
    }
    let (vx, vy) = (p.x - pos.x, p.y - pos.y);
    let ahead = (vx * dx + vy * dy) / len;
    let aside = (vx * dy - vy * dx).abs() / len;
    // The picture reaches 0.17 m to each side per metre ahead. The rest is for arms, legs and steps.
    ahead > -0.5 && ahead < 60.0 && aside < ahead.max(0.0) * 0.2 + 1.0
}

/// Someone else without clothes would be in the picture.
fn bare_company(pos: Vec3, at: Vec3, subject: usize) -> bool {
    let mut found = false;
    rva::for_each_live_ped(subject, |ped, p, _| {
        if found || !in_picture(pos, at, p) {
            return;
        }
        let female = rva::is_ped_female_human(ped);
        if !female && !rva::is_ped_male_human(ped) {
            return;
        }
        let worn = undress::worn_pieces(ped);
        found = undress::is_outfit_in_use(ped) || (!worn.is_empty() && !dressed(&worn, female));
    });
    found
}

pub fn start(ped: usize, slot: usize, generation: u64) {
    let Some(window) = strangers_frame::foreground() else {
        tracing::info!("intimacy/strangers: game window not in focus, contact retained");
        return;
    };
    let Some(handle) = entity_handle(ped) else { return };
    if crate::is_scene_active() || !subject_ok(ped) {
        tracing::info!("intimacy/strangers: a scene is on or she is not dressed: no photo, contact retained");
        return;
    }
    // The adoption pump runs under the script lock. Keep world probes out of the camera hook.
    let Some((head, viewer)) = heads(ped) else { return };
    let Some(angle) = [0.48, -0.48, 0.85, -0.85].into_iter().find(|&a| {
        frame_portrait(head, viewer, a)
            .is_some_and(|(pos, at)| rva::probe_world_ray(at, pos, rva::WORLD_PROBE_FLAGS_MAP_AND_PROPS).is_none()
                && !bare_company(pos, at, ped))
    }) else {
        tracing::info!("intimacy/strangers: no clear portrait angle, contact retained");
        return;
    };
    let Ok(mut guard) = SHOT.lock() else { return };
    *guard = Some(Shot {
        window,
        id: NEXT.fetch_add(1, Ordering::Relaxed),
        ped,
        handle,
        slot,
        generation,
        start: crate::now_ms(),
        first_frame: None,
        frames: 0,
        angle,
        requested: false,
    });
    COMING.store(slot + 1, Ordering::Release);
    ACTIVE.store(true, Ordering::Release);
}

/// The picture is given up.
fn finish(id: u64) -> bool {
    let slot = SHOT.lock().ok().and_then(|s| s.filter(|s| s.id == id)).map(|s| s.slot);
    let ended = end(id);
    if let Some(slot) = slot.filter(|_| ended) {
        over(slot);
    }
    ended
}

/// The screen is free again; the photo may still have to be written.
fn end(id: u64) -> bool {
    let Ok(mut guard) = SHOT.lock() else { return false };
    if !guard.is_some_and(|s| s.id == id) {
        return false;
    }
    *guard = None;
    ACTIVE.store(false, Ordering::Release);
    true
}

/// What is kept of the pixels of the screen. A face too dark to be seen is made lighter first, while all its tones are there.
fn picture(mut rgb: Vec<[u8; 3]>) -> Vec<u8> {
    if let Some(was) = crate::photo_light::lift(&mut rgb, W, crate::round_faces::HEAD_IN_PHOTO) {
        tracing::info!("intimacy/strangers: her face was very dark ({was} of 255): the photo is made lighter");
    }
    tile(&encode_bc1(&rgb))
}

fn take(shot: Shot) {
    let rgb = strangers_frame::capture(shot.window);
    // `camera` goes on checking during the capture. If it gave up, the picture is thrown away here.
    let scene = crate::is_scene_active();
    if !end(shot.id) || scene {
        over(shot.slot);
        tracing::info!("intimacy/strangers: photo given up during the capture, contact retained");
        return;
    }
    if let Some(rgb) = rgb {
        let bytes = picture(rgb);
        let stored = crate::strangers::store_portrait(shot.slot, shot.generation, &bytes);
        over(shot.slot);
        if stored {
            tracing::info!("intimacy/strangers: saved game-frame portrait in slot {}", shot.slot);
            return;
        }
    }
    over(shot.slot);
    tracing::warn!(
        "intimacy/strangers: portrait failed for slot {}, contact retained",
        shot.slot
    );
}

const FOV: f32 = 45.0;
const PORTRAIT_DISTANCE: f32 = 1.55;
fn heads(ped: usize) -> Option<(Vec3, Vec3)> {
    let tag = crate::math::joaat32("SKEL_Head");
    let viewer = local_player_ped().filter(|&p| is_ped_live(p) && rva::is_jason_ped(p))?;
    Some((entity_bone_world_pos(ped, tag)?, entity_bone_world_pos(viewer, tag)?))
}

fn frame_portrait(head: Vec3, viewer: Vec3, angle: f32) -> Option<(Vec3, Vec3)> {
    let flat = Vec3::new(viewer.x - head.x, viewer.y - head.y, 0.0);
    let d = flat.len_sq().sqrt();
    if !(0.3..=8.0).contains(&d) || !head.z.is_finite() || !viewer.z.is_finite() {
        return None;
    }
    let dir = flat.scale(1.0 / d).rotate_z(angle);
    let pos = head.add(dir.scale(PORTRAIT_DISTANCE)).add(Vec3::new(0.0, 0.0, 0.04));
    let at = head.add(Vec3::new(0.0, 0.0, -0.24));
    Some((pos, at))
}

/// Called by the native camera hook. Require a live subject and consecutive framed updates
/// before requesting a GPU readback. Cancel on a scene, UI, focus or entity change.
pub fn camera(scene_active: bool) -> Option<(Vec3, Vec3, f32)> {
    if !ACTIVE.load(Ordering::Acquire) {
        return None;
    }
    let mut shot = (*SHOT.try_lock().ok()?)?;
    let now = crate::now_ms();
    if scene_active
        || crate::is_scene_active()
        || !crate::is_enabled()
        || !crate::strangers::enabled()
        || strangers_frame::foreground() != Some(shot.window)
        || rva::is_game_paused()
        || rva::is_on_mission()
        || rva::is_cellphone_active()
        || now.saturating_sub(shot.start) > 1600
        || !is_ped_live(shot.ped)
        || entity_handle(shot.ped) != Some(shot.handle)
        || rva::is_ped_dead_or_dying(shot.ped)
    {
        finish(shot.id);
        return None;
    }
    // The adoption pump publishes the handle immediately after saving the contact.
    if !crate::bootycall::is_companion_with_him(shot.ped) {
        if shot.frames > 0 {
            finish(shot.id);
        }
        return None;
    }
    let Some((head, viewer)) = heads(shot.ped) else {
        finish(shot.id);
        return None;
    };
    let Some((pos, at)) = frame_portrait(head, viewer, shot.angle) else {
        finish(shot.id);
        return None;
    };
    if !subject_ok(shot.ped) || bare_company(pos, at, shot.ped) {
        tracing::info!("intimacy/strangers: someone in the picture is not dressed: no photo, contact retained");
        finish(shot.id);
        return None;
    }
    let initial = *shot.first_frame.get_or_insert(now);
    shot.frames += 1;
    let trigger = !shot.requested && shot.frames >= 6 && now.saturating_sub(initial) >= 240;
    shot.requested |= trigger;
    {
        let mut guard = SHOT.try_lock().ok()?;
        if !guard.is_some_and(|s| s.id == shot.id) {
            return None;
        }
        *guard = Some(shot);
    }
    if trigger {
        if let Err(e) = std::thread::Builder::new()
            .name("visf-portrait".into())
            .spawn(move || take(shot))
        {
            finish(shot.id);
            tracing::warn!("intimacy/strangers: could not start photo worker: {e}");
        }
    }
    Some((pos, at, FOV))
}

fn to565(c: [f32; 3]) -> u16 {
    let q = |v: f32, m: f32| (v.clamp(0.0, 255.0) * m / 255.0 + 0.5) as u16;
    (q(c[0], 31.0) << 11) | (q(c[1], 63.0) << 5) | q(c[2], 31.0)
}

fn from565(v: u16) -> [f32; 3] {
    [
        (v >> 11) as f32 * 255.0 / 31.0,
        ((v >> 5) & 63) as f32 * 255.0 / 63.0,
        (v & 31) as f32 * 255.0 / 31.0,
    ]
}

fn encode_block(px: &[[f32; 3]; 16]) -> [u8; 8] {
    let mut mean = [0.0f32; 3];
    for p in px {
        for c in 0..3 {
            mean[c] += p[c] / 16.0;
        }
    }
    // Main colour direction of the block (a few power iterations on its covariance).
    let mut cov = [[0.0f32; 3]; 3];
    for p in px {
        for a in 0..3 {
            for b in 0..3 {
                cov[a][b] += (p[a] - mean[a]) * (p[b] - mean[b]);
            }
        }
    }
    let mut axis = [0.6f32, 0.6, 0.5];
    // Start from the strongest row, so a direction at right angles to the first guess is still found.
    if let Some(row) = cov.iter().max_by(|a, b| dot(a, a).total_cmp(&dot(b, b)))
        && dot(row, row) > 1e-3
    {
        axis = *row;
    }
    for _ in 0..6 {
        let n = [dot(&cov[0], &axis), dot(&cov[1], &axis), dot(&cov[2], &axis)];
        let len = dot(&n, &n).sqrt();
        if len < 1e-3 {
            break;
        }
        axis = n.map(|v| v / len);
    }
    let len = dot(&axis, &axis).sqrt();
    axis = axis.map(|v| v / len);
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for p in px {
        let t = dot(&[p[0] - mean[0], p[1] - mean[1], p[2] - mean[2]], &axis);
        lo = lo.min(t);
        hi = hi.max(t);
    }
    let inset = (hi - lo) / 32.0;
    let at = |t: f32| [mean[0] + axis[0] * t, mean[1] + axis[1] * t, mean[2] + axis[2] * t];
    let (mut c0, mut c1) = (to565(at(hi - inset)), to565(at(lo + inset)));
    if c0 < c1 {
        std::mem::swap(&mut c0, &mut c1);
    }
    let mut bits = 0u32;
    if c0 != c1 {
        let (a, b) = (from565(c0), from565(c1));
        let mix = |t: f32| {
            [
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
            ]
        };
        let pal = [a, b, mix(1.0 / 3.0), mix(2.0 / 3.0)];
        for (i, p) in px.iter().enumerate() {
            let err = |q: &[f32; 3]| (0..3).map(|c| (p[c] - q[c]) * (p[c] - q[c])).sum::<f32>();
            let best = (0..4)
                .min_by(|&x, &y| err(&pal[x]).total_cmp(&err(&pal[y])))
                .unwrap_or(0);
            bits |= (best as u32) << (2 * i);
        }
    }
    let mut out = [0u8; 8];
    out[..2].copy_from_slice(&c0.to_le_bytes());
    out[2..4].copy_from_slice(&c1.to_le_bytes());
    out[4..].copy_from_slice(&bits.to_le_bytes());
    out
}

fn dot(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `rgb`: `W * H` 8-bit pixels. Returns BC1 blocks row by row.
fn encode_bc1(rgb: &[[u8; 3]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(RAW_LEN);
    for by in 0..H / 4 {
        for bx in 0..W / 4 {
            let mut px = [[0.0f32; 3]; 16];
            for (i, p) in px.iter_mut().enumerate() {
                *p = rgb[(by * 4 + i / 4) * W + bx * 4 + i % 4].map(f32::from);
            }
            out.extend_from_slice(&encode_block(&px));
        }
    }
    out
}

/// Byte offset of block `(x, y)` in the phone's tiled layout (confirmed on the shipped portraits).
fn tiled_offset(x: usize, y: usize) -> usize {
    let bit = |v: usize, from: usize, to: usize| ((v >> from) & 1) << to;
    let micro = bit(x, 0, 3) | bit(y, 0, 4) | bit(x, 1, 5) | bit(x, 2, 6) | bit(y, 1, 7);
    let upper = bit(y, 2, 8)
        | bit(x, 3, 9)
        | bit(y, 3, 10)
        | bit(x, 4, 11)
        | bit(y, 4, 12)
        | bit(x, 5, 13)
        | bit(y, 5, 14)
        | bit(x, 6, 15);
    (y / 64) * 65536 + (micro | upper)
}

fn tile(blocks: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; RAW_LEN];
    for y in 0..H / 4 {
        for x in 0..W / 4 {
            let (s, d) = ((y * (W / 4) + x) * 8, tiled_offset(x, y));
            out[d..d + 8].copy_from_slice(&blocks[s..s + 8]);
        }
    }
    out
}

/// Runs the test `name` from a copy of this program, so that the `strangers` folder is its own.
#[cfg(test)]
pub fn in_own_folder(name: &str, body: fn()) {
    if std::env::var("VISF_SIM").as_deref() == Ok(name) {
        return crate::sim::isolated(name, body);
    }
    let dir = std::env::temp_dir().join(format!("visf-photo-{}-{}", std::process::id(), name.len()));
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("test.exe");
    std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
    let out = std::process::Command::new(&exe).args([name, "--exact", "--test-threads=1", "--nocapture"]).env("VISF_SIM", name).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains("1 passed"), "{text}\n{}", String::from_utf8_lossy(&out.stderr));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim;
    use crate::strangers_frame::sim::{CAPTURE, WINDOW};
    use std::time::Duration;

    const SKIRT: u32 = 0xA0E3_AB7F;
    const SHIRT: u32 = 0xB717_4333;
    const NIPPLES: u32 = 0x560B_FB65;
    const BODY: u32 = 0x4492_5BFD;

    #[test]
    fn dressed_means_both_halves() {
        let worn = |slots: &[u32]| slots.iter().map(|&slot| Piece { item: 1, variant: 0, slot }).collect::<Vec<_>>();
        let her = |slots: &[u32]| dressed(&worn(slots), true);
        assert!(her(&[BODY, SHIRT, SKIRT]));
        assert!(her(&[BODY, WHOLE[0]]), "a dress");
        assert!(her(&[BODY, BRAS, 0x768B_C00A]), "a bikini");
        assert!(!her(&[]) && !her(&[BODY]));
        assert!(!her(&[BODY, SHIRT]) && !her(&[BODY, SKIRT]));
        assert!(!her(&[BODY, SKIRT, 0xB448_9362, 0x284F_1925]), "nipple covers and a necklace");
        assert!(!her(&[BODY, SHIRT, SKIRT, NIPPLES]), "undressed for a scene");
        assert!(dressed(&worn(&[BODY, SKIRT]), false) && !dressed(&worn(&[BODY, SHIRT]), false));
    }

    #[test]
    fn only_those_in_front_of_the_camera_count() {
        let (pos, at) = (Vec3::new(0.0, 0.0, 1.6), Vec3::new(0.0, 1.5, 1.4));
        assert!(in_picture(pos, at, Vec3::new(0.0, 10.0, 0.0)));
        assert!(in_picture(pos, at, Vec3::new(2.5, 10.0, 0.0)));
        assert!(!in_picture(pos, at, Vec3::new(5.0, 10.0, 0.0)));
        assert!(!in_picture(pos, at, Vec3::new(0.0, -2.0, 0.0)));
        assert!(!in_picture(pos, at, Vec3::new(0.0, 80.0, 0.0)));
    }

    extern "C" fn head_of(ped: usize, _tag: u32, out: *mut [f32; 4]) -> u8 {
        let p = rva::entity_world_pos(ped).unwrap();
        unsafe { *out = [p.x, p.y, p.z + 1.6, 0.0] };
        1
    }
    fn pending() -> bool {
        SHOT.lock().unwrap().is_some()
    }
    fn wait(what: &str, done: impl Fn() -> bool) {
        for _ in 0..1_500 {
            if done() {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("{what}");
    }
    /// Frames go by until the picture is asked for.
    fn frames_until_capture() {
        wait("no capture", || {
            assert!(camera(false).is_some(), "given up");
            CAPTURE.load(Ordering::SeqCst) == 1
        });
    }

    /// From her yes to the file. It runs from a copy of this program, so that the `strangers` folder is its own.
    #[test]
    fn messages_wait_for_the_photo_and_nobody_is_bare_in_it() {
        in_own_folder("strangers_photo::tests::messages_wait_for_the_photo_and_nobody_is_bare_in_it", || {
            let photo = |slot: usize| std::env::current_exe().unwrap().with_file_name("strangers").join(format!("portrait-{slot:02}.bc1"));
            let clothes = [[11, 0, 0, SHIRT], [12, 0, 0, SKIRT], [13, 0, 0, BODY]];
            let bare = [[13, 0, 0, BODY]];
            sim::plant(rva::RVA_GET_ENTITY_BONE_POS, head_of as *const () as usize);
            crate::strangers_textures::sim_ready();
            crate::strangers::set_enabled(true);
            crate::pester::set_enabled(true);
            assert!(crate::strangers::enabled());
            WINDOW.store(1, Ordering::SeqCst);
            sim::set_pos(1, 2.0);
            sim::set_worn(0, &clothes);
            sim::set_worn(1, &clothes);

            assert!(!busy());

            crate::bootycall::request_adopt_live_companion(sim::ped(1), "Vice City Date", false);
            for t in [1_000, 1_200] {
                unsafe { crate::bootycall::pump_script_thread_locked(t) };
            }
            assert_eq!(crate::bootycall::active_companion_ped(), Some(sim::ped(1)));
            assert!(pending(), "the photo has begun");
            // It is told that she is in the contacts, and that waits for as long as the picture is being taken.
            let told = crate::notices::sim_take();
            assert!(told.len() == 1 && told[0].ends_with(" added to your contacts"), "{told:?}");
            assert!(busy());
            frames_until_capture();
            assert!(busy(), "still not shown while the picture is taken");
            CAPTURE.store(2, Ordering::SeqCst);
            wait("no end", || !pending());
            assert!(!busy());
            wait("no file", || photo(0).exists());

            // The other ways out. Each one lets the lines come and leaves no new photo.
            let ped = sim::ped(1);
            let begin = || {
                CAPTURE.store(0, Ordering::SeqCst);
                start(ped, 5, 0);
                pending()
            };
            let given_up = |why: &str| {
                assert!(camera(false).is_none(), "{why}");
                assert!(!pending() && !busy(), "{why}");
            };
            // She loses her clothes while the picture is taken: what comes back is thrown away.
            assert!(begin());
            frames_until_capture();
            sim::set_worn(1, &bare);
            given_up("undressed during the capture");
            CAPTURE.store(2, Ordering::SeqCst);
            // Not dressed, or nothing known about her: it does not begin and nothing waits.
            assert!(!begin());
            sim::set_worn(1, &[]);
            assert!(!begin());
            sim::set_worn(1, &clothes);
            // A scene, or another window in front.
            for case in 0..2 {
                assert!(begin());
                assert!(camera(false).is_some());
                if case == 0 {
                    assert!(camera(true).is_none());
                    assert!(!pending() && !busy());
                } else {
                    WINDOW.store(2, Ordering::SeqCst);
                    given_up("window");
                    WINDOW.store(1, Ordering::SeqCst);
                }
            }
            // Someone bare right behind her, from every angle.
            sim::set_present(2, true);
            sim::set_pos(2, 2.3);
            sim::set_worn(2, &bare);
            assert!(!begin());
            sim::set_worn(2, &clothes);
            assert!(begin());
            assert!(camera(false).is_some());
            sim::set_worn(2, &bare);
            given_up("someone else");
            sim::set_worn(2, &clothes);
            // A capture that never ends: it is over 1.6 s after the start.
            assert!(begin());
            frames_until_capture();
            std::thread::sleep(Duration::from_millis(1_650));
            given_up("too long");
            CAPTURE.store(2, Ordering::SeqCst);
            // Turned off in the menu.
            assert!(begin());
            crate::strangers::set_enabled(false);
            assert!(!pending() && !busy());
            assert!(!photo(5).exists());
        });
    }

    /// H5: the second companion has her photo taken too. It used to be given up at once because she was not the
    /// first one.
    #[test]
    fn the_second_companion_gets_her_photo_too() {
        in_own_folder("strangers_photo::tests::the_second_companion_gets_her_photo_too", || {
            let clothes = [[11, 0, 0, SHIRT], [12, 0, 0, SKIRT], [13, 0, 0, BODY]];
            sim::plant(rva::RVA_GET_ENTITY_BONE_POS, head_of as *const () as usize);
            crate::strangers_textures::sim_ready();
            crate::strangers::set_enabled(true);
            WINDOW.store(1, Ordering::SeqCst);
            for i in 0..3 {
                sim::set_worn(i, &clothes);
            }
            crate::bootycall::sim_two::sim_two_with_him(1_000);
            // Whatever photo the meeting began is put aside.
            let first = SHOT.lock().unwrap().map(|s| s.id);
            if let Some(id) = first {
                finish(id);
            }
            assert!(!pending());
            CAPTURE.store(0, Ordering::SeqCst);
            // Bea is ped 2, the second: away from Ana so that nobody else is in the picture.
            sim::set_pos(2, 6.0);
            start(sim::ped(2), 6, 0);
            assert!(pending(), "the photo has begun");
            assert!(camera(false).is_some(), "the second one is with him: her photo is taken");
            assert!(pending());
        });
    }

    #[test]
    fn tiled_layout_uses_every_block_once() {
        let mut seen = vec![false; RAW_LEN / 8];
        for y in 0..H / 4 {
            for x in 0..W / 4 {
                let o = tiled_offset(x, y);
                assert_eq!(o % 8, 0);
                assert!(!std::mem::replace(&mut seen[o / 8], true));
            }
        }
    }

    #[test]
    fn encoded_portrait_matches_native_slot() {
        let rgb = vec![[30, 80, 210]; W * H];
        assert_eq!(tile(&encode_bc1(&rgb)).len(), 262144);
    }

    /// A face of `mid` on a lighter background, with some noise.
    fn someone(mid: u8) -> Vec<[u8; 3]> {
        (0..W * H)
            .map(|i| {
                let near = (i % W).abs_diff(256).pow(2) + (i / W).abs_diff(263).pow(2) < 110 * 110;
                let tone = (i / 3 * 7919 % 7) as u8;
                if near { [mid + tone, mid, mid.saturating_sub(tone)] } else { [90 + tone, 110, 130] }
            })
            .collect()
    }

    /// Made lighter before it is kept, and then not again when it is shown.
    #[test]
    fn a_dark_photo_is_made_lighter_once() {
        for mid in [5, 9, 14, 22, 30, 38, 45] {
            let kept = picture(someone(mid));
            assert_ne!(kept, tile(&encode_bc1(&someone(mid))), "{mid}");
            let (shown, again) = crate::round_faces::sim_shown(&kept);
            assert!(!again && (50..=60).contains(&shown), "{mid}: {shown} {again}");
            // One kept as it was, by an earlier version: when it is shown.
            let (shown, now) = crate::round_faces::sim_shown(&tile(&encode_bc1(&someone(mid))));
            assert!(now && (50..=60).contains(&shown), "{mid}: {shown} {now}");
        }
        for mid in [60, 98, 150] {
            assert_eq!(picture(someone(mid)), tile(&encode_bc1(&someone(mid))));
            assert!(!crate::round_faces::sim_shown(&picture(someone(mid))).1);
        }
    }

    #[test]
    fn blocks_keep_their_colours() {
        let mut px = [[200.0, 40.0, 30.0]; 16];
        px[8..].fill([20.0, 60.0, 180.0]);
        let b = encode_block(&px);
        let (c0, c1) = (u16::from_le_bytes([b[0], b[1]]), u16::from_le_bytes([b[2], b[3]]));
        assert!(c0 > c1, "four-colour mode");
        let idx = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        for (i, want) in [(0usize, px[0]), (15, px[15])] {
            let got = from565(if (idx >> (2 * i)) & 3 == 0 { c0 } else { c1 });
            assert!((0..3).all(|c| (got[c] - want[c]).abs() < 14.0), "{got:?} vs {want:?}");
        }
    }

    #[test]
    fn portrait_centres_the_face_above_the_midline() {
        let a = Vec3::new(0.0, 0.0, 1.64);
        let b = Vec3::new(0.0, 1.5, 1.82);
        let (pos, at) = frame_portrait(a, b, 0.48).unwrap();
        let half = pos.dist(at) * (0.5 * FOV.to_radians()).tan() * 0.8;
        assert!(at.z + half > a.z + 0.16 && at.z < a.z && pos.x.abs() > 0.55);
        assert!(frame_portrait(a, a, 0.48).is_none());
    }
}
