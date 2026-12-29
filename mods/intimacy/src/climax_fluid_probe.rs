//! Single tip-relative stream per male actor, adapted from vaca_lechera.luau.
mod body;
mod physics;
mod render;
mod world;
use world::{Impact, World};

use body::Capsule;
use physics::Particle;
use render::Bead;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::math::{Vec3, joaat32};
use crate::sprite::{Hook, N_IN_DICT, OK, FULL, UNAVAILABLE};

pub const KEY: &str = "intimacy.climax_fluid_probe";
const PREFIX: &str = "VISF-F0d";

// Texture constants.
const TEX_NAME: &std::ffi::CStr = c"visf.fluid.drop";
const TEX_NAME_STR: &str = "visf.fluid.drop";
const TEX_W: u32 = 256;
const TEX_H: u32 = 32;

// World-to-screen native hash.
const N_W2S: u64 = 0x3374_F139_34AF_2850;

const SPEED: f32 = 3.2;
const BRIGHTNESS: f32 = 0.69;
const RATE: f32 = 150.0;
const MAX_DROPS: usize = 460;
const LIFETIME: f32 = 2.0;

struct Drop {
    particle: Particle,
    previous: Vec3,
    size: f32,
    age: f32,
    adhered: f32,
    splash: bool,
}

impl Drop {
    #[cfg(test)]
    fn step(&mut self, dt: f32, caps: &[Capsule]) -> bool {
        self.advance(dt,caps,&mut World::new(),&mut Vec::new())
    }

    fn lifetime(&self) -> f32 {
        if self.splash { 1.2 } else { LIFETIME }
    }

    fn advance(&mut self, dt: f32, caps: &[Capsule], world: &mut World, splashes: &mut Vec<Drop>) -> bool {
        let flying = !self.particle.stuck();
        self.previous = self.particle.pos;
        self.age += dt;
        if self.age >= self.lifetime() || !self.particle.advance(dt, if self.splash { &[] } else { caps }, world) {
            return false;
        }
        if flying && self.particle.stuck() {
            self.splashes(splashes);
            if let Some(hit) = self.particle.impact {
                if matches!(hit, Impact::Ground) {
                    world.wet(self.particle.pos, self.size, self.splash);
                }
                return false;
            }
        }
        if self.particle.stuck() {
            self.adhered += dt;
        }
        true
    }

    fn splashes(&self, out: &mut Vec<Drop>) {
        if self.splash { return; }
        let Some(n) = self.particle.normal() else { return };
        for _ in 0..1 + lcg_next() % 2 {
            let v = n.scale(0.8 + rand_unit() * 1.6).add(Vec3::new(
                rand_signed() * 1.1, rand_signed() * 1.1, 0.5 + rand_unit() * 1.2,
            ));
            let particle = self.particle.splash(n, v);
            out.push(Drop {
                previous: particle.pos, particle, size: self.size * (0.35 + rand_unit() * 0.4),
                age: 0.0, adhered: 0.0, splash: true,
            });
        }
    }

    fn beads(&self, out: &mut Vec<Bead>) {
        let pos = self.particle.pos;
        let normal = self.particle.normal();
        let spread = (self.adhered / 0.16).min(1.0);
        let alpha = ((self.lifetime() - self.age) / 0.85).clamp(0.0, 1.0);
        if !self.splash && normal.is_none() && self.age < 0.18 {
            // Trace only the segment already travelled. No extrapolation through the hit.
            let back = self.previous.sub(pos);
            let len = back.len_sq().sqrt();
            if len > self.size * 0.25 {
                let tail = back.scale((1.6 * self.size / len).min(1.0));
                let samples = if self.age < 0.05 { 2 } else { 1 };
                for i in (1..=samples).rev() {
                    let t = i as f32 / samples as f32;
                    out.push(Bead {
                        pos: pos.add(tail.scale(t)),
                        size: self.size * (1.0 - 0.58 * t),
                        alpha: alpha * (1.0 - 0.68 * t),
                        normal: None,
                    });
                }
            }
        }
        out.push(Bead {
            pos,
            size: self.size * (1.0 + 0.75 * spread),
            alpha: alpha * (1.0 - 0.12 * spread),
            normal,
        });
    }
}

// The trail remains in tip-local space until gravity detaches the bead.
#[derive(Clone, Copy, Default)]
struct Trail {
    tip: Option<crate::skeleton::Tip>,
    elapsed: f32,
    wet: f32,
    bead: f32,
}

impl Trail {
    const EMPTY: Self = Self { tip: None, elapsed: 0.0, wet: 0.0, bead: 0.0 };

    fn point(tip: crate::skeleton::Tip, t: f32) -> Vec3 {
        let back = (tip.forward.z.max(0.0) * 0.030 + 0.005) * t;
        tip.pos.sub(tip.forward.scale(back)).sub(Vec3::new(0.0, 0.0, 0.016 * t.sqrt()))
    }

    fn update(&mut self, tip: Option<crate::skeleton::Tip>, held: bool, dt: f32, idx: usize, floor: f32) -> Option<Drop> {
        let Some(tip) = tip else { *self = Self::EMPTY; return None };
        self.tip = Some(tip);
        if held {
            self.wet = (self.wet + dt * 5.0).min(1.0);
            self.bead += dt * 2.7;
        } else {
            self.elapsed = 0.0;
            self.wet = (self.wet - dt / 1.6).max(0.0);
            self.bead += dt * self.wet * 1.4;
        }
        if self.wet <= 0.0 { *self = Self::EMPTY; return None; }
        if self.bead < 1.0 { return None; }
        self.bead -= 1.0;
        let pos = Self::point(tip, 1.0);
        let velocity = tip.forward.scale(0.035).sub(Vec3::new(0.0, 0.0, 0.13));
        Some(Drop {
            particle: Particle::emitted(pos, velocity, idx, floor.min(pos.z)),
            previous: pos, size: 0.009, age: 0.0, adhered: 0.0, splash: false,
        })
    }

    fn draw(&self, out: &mut Vec<Bead>) {
        let Some(tip) = self.tip else { return };
        for i in 0..=7 {
            let t = i as f32 / 7.0;
            out.push(Bead {
                pos: Self::point(tip, t * self.wet),
                size: if i == 7 { 0.005 + 0.006 * self.bead } else { 0.006 },
                alpha: self.wet * 0.72, normal: None,
            });
        }
    }
}

struct Frame {
    trails: [Trail; 3],
    world: World,
    drops: Vec<Drop>,
    fraction: [f32; 3],
    caps: Vec<Capsule>,
}

// --- Global state ---

/// On by default (1.2.0). A line in `mods.ini` wins, also `= 0`: the switch applies it after this.
const DEFAULT_ON: bool = true;
static ON: AtomicBool = AtomicBool::new(DEFAULT_ON);
static IN_SCENE: AtomicBool = AtomicBool::new(false);
static FAULTED: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);
static EMITTING: AtomicBool = AtomicBool::new(false);

pub(crate) fn emitting() -> bool {
    EMITTING.load(Ordering::Acquire)
}

/// Surface pools can outlive the animation and are cleared on scene teardown.
pub(crate) fn animation_finished() -> bool {
    !active() || (!emitting() && FRAME.lock().is_ok_and(|f|
        f.drops.is_empty() && f.trails.iter().all(|t| t.wet <= 0.0)))
}

/// Texture key returned by VISE. 0 = not uploaded yet.
static TEX_KEY: AtomicU64 = AtomicU64::new(0);
/// Whether the texture has been verified via N_IN_DICT.
static TEX_VERIFIED: AtomicBool = AtomicBool::new(false);
/// The game may still draw a sprite some frames after it was asked for: the texture is given back this long after the
/// last one, as in `fappages_screen`. Only our script uploads, draws and gives it back, so it is never done twice.
const RELEASE_AFTER_MS: u64 = 300;
static TEX_LAST_USED: AtomicU64 = AtomicU64::new(0);
static TEX_NEXT_RELEASE: AtomicU64 = AtomicU64::new(0);
/// The procedural RGBA bitmap (generated once, when the effect is first on).
static BITMAP: OnceLock<Vec<u8>> = OnceLock::new();
static FRAME: Mutex<Frame> = Mutex::new(Frame { trails: [Trail::EMPTY; 3], world: World::new(), fraction: [0.0; 3], drops: Vec::new(), caps: Vec::new() });

fn clear_frame() {
    if let Ok(mut frame) = FRAME.lock() {
        frame.trails = [Trail::EMPTY; 3];
        frame.fraction = [0.0; 3];
        frame.world = World::new();
        frame.drops.clear();
        frame.caps.clear();
    }
}

/// Simple LCG state for deterministic randomness.
static RNG_STATE: AtomicU64 = AtomicU64::new(0);

// --- Simple LCG random ---

fn lcg_next() -> u32 {
    let mut s = RNG_STATE.load(Ordering::Relaxed);
    s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    RNG_STATE.store(s, Ordering::Relaxed);
    (s >> 32) as u32
}

/// Returns a float in [-1.0, 1.0].
fn rand_signed() -> f32 {
    let v = lcg_next();
    (v as f32 / u32::MAX as f32) * 2.0 - 1.0
}

/// Returns a float in [0.0, 1.0].
fn rand_unit() -> f32 {
    let v = lcg_next();
    v as f32 / u32::MAX as f32
}

// --- Procedural texture generation ---

fn generate_circle_bitmap() -> Vec<u8> {
    let mut rgba = Vec::with_capacity((TEX_W * TEX_H * 4) as usize);
    for y in 0..TEX_H {
        for x in 0..TEX_W {
            let dx = ((x % 32) as f32 - 15.5) / 15.5;
            let dy = (y as f32 - 15.5) / 15.5;
            let dist_sq = dx * dx + dy * dy;
            // Atlas: drop, wet shadow, two edges, two milk silhouettes and reflection.
            let tile = x / 32;
            if tile > 0 {
                let seed = if tile % 2 == 0 { 0.4 } else { 2.1 };
                let a = dy.atan2(dx);
                let r = 0.82 + 0.09*(2.0*a+seed).sin() + 0.06*(3.0*a+2.3*seed).sin()
                    + 0.03*(7.0*a+4.1*seed).sin();
                let (light, alpha) = match tile {
                    1 => (0.0, (1.0-dist_sq).max(0.0).powi(2)),
                    2..=5 => (if tile<4 {0.52} else {0.84}, ((r-dist_sq.sqrt())*16.0+0.5).clamp(0.0,1.0)),
                    6 => (1.3, (1.0-dist_sq).max(0.0).powi(2)),
                    _ => (0.0,0.0),
                };
                let shade = (255.0*BRIGHTNESS*light) as u8;
                rgba.extend_from_slice(&[shade,shade,shade,(255.0*alpha) as u8]);
                continue;
            }
            let edge = ((1.0 - dist_sq) * 5.0).clamp(0.0, 1.0);
            let highlight = ((dx + 0.32).powi(2) + (dy + 0.35).powi(2)) * -18.0;
            let shade = ((256.0 - 54.0 * dist_sq + 28.0 * highlight.exp()).min(255.0) * BRIGHTNESS) as u8;
            let alpha = edge * (245.0 - 55.0 * dist_sq + 50.0 * highlight.exp());
            rgba.extend_from_slice(&[shade, shade, shade, alpha as u8]);
        }
    }
    rgba
}

// --- World to screen ---

fn on_screen(hook: &Hook, p: Vec3) -> Option<Option<(f32, f32)>> {
    #[repr(C, align(8))]
    struct Out(f32, f32);
    let (mut x, mut y) = (Out(-1.0, 0.0), Out(-1.0, 0.0));
    let xy = u64::from(p.x.to_bits()) | u64::from(p.y.to_bits()) << 32;
    let r = hook.native(
        N_W2S,
        &[
            xy,
            u64::from(p.z.to_bits()),
            &raw mut x as u64,
            &raw mut y as u64,
        ],
    )?;
    let (x, y) = unsafe {
        (
            (&raw const x.0).read_volatile(),
            (&raw const y.0).read_volatile(),
        )
    };
    Some((r & 0xFF != 0 && x.is_finite() && y.is_finite()).then_some((x, y)))
}

// --- Public interface ---

/// Nothing is made while the effect is off.
pub fn init() {
    if enabled() {
        BITMAP.get_or_init(generate_circle_bitmap);
    }
}

pub(crate) fn enabled() -> bool {
    ON.load(Ordering::Acquire)
}

pub(crate) fn set_enabled(on: bool) {
    if on {
        BITMAP.get_or_init(generate_circle_bitmap);
    }
    if ON.swap(on, Ordering::AcqRel) && !on {
        reset();
    }
}

fn live() -> bool {
    enabled() && IN_SCENE.load(Ordering::Acquire) && !FAULTED.load(Ordering::Acquire)
}

pub(crate) fn active() -> bool {
    live() && RUNNING.load(Ordering::Acquire)
}

pub fn on_scene_start() {
    reset();
    IN_SCENE.store(true, Ordering::Release);
}

pub fn on_scene_stop() {
    IN_SCENE.store(false, Ordering::Release);
    reset();
}

/// The texture stays: it may still be on the screen. `script_draw` gives it back later.
fn reset() {
    EMITTING.store(false, Ordering::Release);
    RUNNING.store(false, Ordering::Release);
    clear_frame();
}

/// Our script, with nothing to draw: VISE gets the texture back once the game is done with it.
fn give_back(now: u64) {
    let key = TEX_KEY.load(Ordering::Acquire);
    if key == 0
        || now < TEX_LAST_USED.load(Ordering::Relaxed) + RELEASE_AFTER_MS
        || now < TEX_NEXT_RELEASE.load(Ordering::Relaxed)
    {
        return;
    }
    // An older VISE keeps it: the next discharge uses the same one.
    let Some((ctx, release)) = crate::vise_phone::picture_release_api() else { return };
    TEX_KEY.store(0, Ordering::Release);
    TEX_VERIFIED.store(false, Ordering::Release);
    let status = unsafe { release(ctx as *mut c_void, key) };
    if status == OK || status == crate::sprite::NOT_FOUND {
        tracing::info!("{PREFIX}: texture released (key {key:#018x})");
    } else {
        // Still ours: tried again later.
        TEX_KEY.store(key, Ordering::Release);
        TEX_NEXT_RELEASE.store(now + 1_000, Ordering::Relaxed);
    }
}

pub fn tick(now: u64, dt: f32, held: bool) {
    if !live() || (!held && !active()) {
        return;
    }
    let mut sources = [None; 3];
    let mut emitting = false;
    for idx in [0, 2] {
        if crate::skeleton::male_actor(idx) {
            emitting = held;
            sources[idx] = crate::skeleton::tip(idx);
        }
    }
    let floor = crate::skeleton::current_scene_anchor().map_or(f32::NEG_INFINITY, |(p, _)| p.z - 0.965);
    let caps = body::capsules();
    let view = crate::camera::scene_view();
    let Ok(mut frame) = FRAME.lock() else { return };
    if !live() { return; }
    EMITTING.store(emitting, Ordering::Release);
    let mut splashes = Vec::new();
    let Frame { world, drops, .. } = &mut *frame;
    world.begin(now, dt, if held { &sources } else { &[None; 3] });
    drops.retain_mut(|d| d.advance(dt, &caps, world, &mut splashes));
    frame.caps = caps;
    for (idx, source) in sources.into_iter().enumerate() {
        if let Some(drip) = frame.trails[idx].update(source, held, dt, idx, floor) {
            if frame.drops.len() < MAX_DROPS { frame.drops.push(drip); }
        }
        if let Some(tip) = source.filter(|_| held) {
            frame.jet(idx, tip, dt, now, floor, &mut splashes);
        } else {
            frame.fraction[idx] = 0.0;
        }
    }
    // Give the primary stream priority over secondary impacts.
    let room = MAX_DROPS.saturating_sub(frame.drops.len());
    frame.drops.extend(splashes.into_iter().take(room));
    if let Some((eye, _, _)) = view { frame.world.visibility(eye); }
    RUNNING.store(emitting || frame.trails.iter().any(|t| t.wet > 0.0) || !frame.drops.is_empty() || !frame.world.pools.is_empty(), Ordering::Release);
}

impl Frame {
    fn jet(&mut self, idx: usize, tip: crate::skeleton::Tip, dt: f32, now: u64, floor: f32, splashes: &mut Vec<Drop>) {
        if !dt.is_finite() || dt <= 0.0 { return; }
        let dt = dt.min(0.05);
        let elapsed = self.trails[idx].elapsed;
        self.trails[idx].elapsed += dt;
        self.fraction[idx] += RATE * dt;
        let count = self.fraction[idx] as usize;
        self.fraction[idx] -= count as f32;
        let axis = tip.forward;
        let reference = if axis.z.abs() < 0.95 { Vec3::new(0.0, 0.0, 1.0) } else { Vec3::new(0.0, 1.0, 0.0) };
        let side = axis.cross(reference).normalize();
        let up = side.cross(axis);
        for i in 0..count {
            // Sub-frame spacing keeps the stream continuous at lower frame rates.
            let advance = (count - i - 1) as f32 / RATE;
            let age = elapsed + dt - advance;
            let pulse = (age / 0.55).floor();
            let phase_in_pulse = age - pulse * 0.55;
            if phase_in_pulse >= 0.22 { continue; }
            // Recycle old contacts first so a sustained stream never stalls.
            if self.drops.len() >= MAX_DROPS {
                let oldest = self.drops.iter().enumerate()
                    .max_by(|(_, a), (_, b)| a.age.total_cmp(&b.age)).map(|(i, _)| i).unwrap_or(0);
                self.drops.swap_remove(oldest);
            }
            let strength = (1.0 - 0.11 * pulse).max(0.48) * (1.0 - 0.85 * (phase_in_pulse / 0.22).powi(2));
            let time = (now % 1_000_000) as f32 * 0.001 - advance;
            let phase = time * 5.0 + idx as f32 * 1.7;
            let loose = rand_unit() < 0.2;
            let jitter = if loose { 1.0 } else { 0.12 };
            let angle = |a: f32| 2.5_f32.to_radians() * (0.35 * a.sin() + jitter * (rand_unit() + rand_unit() - 1.0));
            let (sy, cy) = angle(phase).sin_cos();
            let (sp, cp) = angle(phase * 1.3 + 2.0).sin_cos();
            let dir = axis.scale(cy * cp).add(side.scale(sy * cp)).add(up.scale(sp));
            let speed = SPEED * strength * (0.95 + 0.05 * rand_unit());
            let size = if loose { 0.005 + rand_unit().powi(2) * 0.005 } else { 0.010 + rand_unit() * 0.003 };
            let mut drop = Drop {
                particle: Particle::emitted(tip.pos, dir.scale(speed), idx, floor.min(tip.pos.z)),
                previous: tip.pos, size, age: 0.0, adhered: 0.0, splash: false,
            };
            if drop.advance(advance, &self.caps, &mut self.world, splashes) {
                self.drops.push(drop);
            }
        }
    }
}

/// Only this thread touches the projection and sprite APIs.
pub fn script_draw(hook: &Hook, now: u64) {
    if !active() {
        give_back(now);
        return;
    }

    // Step 1: Upload texture if needed.
    if TEX_KEY.load(Ordering::Acquire) == 0 {
        let Some(bitmap) = BITMAP.get() else { return };
        if let Some((ctx, put)) = crate::vise_phone::picture_api() {
            let mut key: u64 = 0;
            let status = unsafe {
                put(
                    ctx as *mut c_void,
                    TEX_NAME.as_ptr(),
                    TEX_W,
                    TEX_H,
                    bitmap.as_ptr(),
                    bitmap.len(),
                    &mut key,
                )
            };
            match status {
                OK if key != 0 => {
                    // If the scene stopped meanwhile, `give_back` finds it here.
                    TEX_KEY.store(key, Ordering::Release);
                    TEX_LAST_USED.store(now, Ordering::Relaxed);
                    TEX_VERIFIED.store(false, Ordering::Release);
                    tracing::info!("{PREFIX}: texture uploaded (key {key:#018x})");
                }
                FULL => {
                    tracing::warn!("{PREFIX}: VISE texture slots full, probe disabled");
                    FAULTED.store(true, Ordering::Release);
                    return;
                }
                UNAVAILABLE => {
                    // Will retry next frame.
                    return;
                }
                _ => {
                    tracing::warn!("{PREFIX}: texture upload failed (status={status}, key={key})");
                    return;
                }
            }
        } else {
            return;
        }
    }

    let key = TEX_KEY.load(Ordering::Relaxed);
    if key == 0 {
        return;
    }

    // Step 2: Verify texture with N_IN_DICT.
    if !TEX_VERIFIED.load(Ordering::Acquire) {
        let hash = u64::from(joaat32(TEX_NAME_STR));
        if hook
            .native(N_IN_DICT, &[key, hash])
            .is_some_and(|v| v & 0xFF != 0)
        {
            TEX_VERIFIED.store(true, Ordering::Release);
        } else {
            // Not ready yet, will retry.
            return;
        }
    }

    // Snapshot one coherent pose and release the lock before native calls.
    let eye = crate::camera::scene_view().map(|view| view.0);
    let (beads, caps, pools) = {
        let Ok(frame) = FRAME.lock() else { return };
        if frame.drops.is_empty() && frame.world.pools.is_empty() && frame.trails.iter().all(|t| t.wet <= 0.0) {
            return;
        }
        let mut beads = Vec::with_capacity(frame.drops.len() * 4);
        for trail in &frame.trails { trail.draw(&mut beads); }
        // Bound native projection/draw calls and prioritise the freshly emitted stream.
        let mut ordered: Vec<_> = frame.drops.iter().collect();
        ordered.sort_unstable_by(|a, b| a.age.total_cmp(&b.age));
        for drop in ordered {
            if beads.len() >= 256 { break; }
            if eye.is_some_and(|eye| frame.world.occluded(eye, drop.particle.pos)) { continue; }
            drop.beads(&mut beads);
        }
        (beads, frame.caps.clone(), frame.world.pools.clone())
    };
    TEX_LAST_USED.store(now, Ordering::Relaxed);
    render::draw(hook, key, &beads, &caps, &pools);
}

// --- Tests ---

#[cfg(test)]
mod tests {
    use super::*;

    /// The statics are shared: the tests that press the key go one at a time.
    fn alone() -> std::sync::MutexGuard<'static, ()> {
        static ONE: Mutex<()> = Mutex::new(());
        crate::skeleton::SIM_MAN.with(|m| m.set(Some(true)));
        ONE.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn drops() -> usize {
        FRAME.lock().unwrap().drops.len()
    }

    const TOTAL_DURATION_MS: u64 = 2_000;

    fn source() -> crate::skeleton::Tip {
        crate::skeleton::Tip { pos: Vec3::ONE, forward: Vec3::new(0.0, 1.0, 0.0) }
    }

    fn put_drops() {
        FRAME.lock().unwrap().jet(0, source(), 0.016, 100, 0.0, &mut vec![]);
    }

    #[test]
    fn stream_starts_at_tip_and_follows_axis() {
        let mut frame = Frame { trails: [Trail::EMPTY; 3], world: World::new(), fraction: [0.0; 3], drops: vec![], caps: vec![] };
        frame.jet(2, source(), 0.05, 100, 0.0, &mut vec![]);
        assert_eq!(frame.drops.len(), 7);
        assert_eq!(frame.drops.last().unwrap().particle.pos, source().pos);
        assert!((1.10..1.14).contains(&frame.drops[0].particle.pos.y));
        assert!(frame.drops.iter().all(|d| d.previous == source().pos));
    }

    #[test]
    fn trail_follows_pose_drips_down_and_drains_after_release() {
        let mut trail = Trail::EMPTY;
        let mut tip = source();
        assert!(trail.update(Some(tip), true, 0.2, 0, 0.0).is_none());
        tip.pos.x += 0.3;
        let mut d = trail.update(Some(tip), true, 0.2, 0, 0.0).unwrap();
        let start = d.particle.pos;
        assert_eq!(start.x, tip.pos.x);
        assert!(start.z < tip.pos.z);
        d.step(0.1, &[]);
        assert!(d.particle.pos.z < start.z - 0.04);
        let mut beads = vec![];
        trail.draw(&mut beads);
        assert_eq!(beads[0].pos, tip.pos);
        assert_eq!(beads.last().unwrap().pos, start);
        trail.update(Some(tip), false, 1.7, 0, 0.0);
        assert!(trail.tip.is_none());
    }

    #[test]
    fn pulses_have_quiet_intervals() {
        let mut frame = Frame { trails: [Trail::EMPTY; 3], world: World::new(), fraction: [0.0; 3], drops: vec![], caps: vec![] };
        for _ in 0..5 { frame.jet(0, source(), 0.05, 100, 0.0, &mut vec![]); }
        let count = frame.drops.len();
        assert!(count > 0);
        for _ in 0..5 { frame.jet(0, source(), 0.05, 100, 0.0, &mut vec![]); }
        assert_eq!(frame.drops.len(), count);
        for _ in 0..2 { frame.jet(0, source(), 0.05, 100, 0.0, &mut vec![]); }
        assert!(frame.drops.len() > count);
    }

    #[test]
    fn release_stops_emission_and_impacts_do_not_recurse() {
        let _one = alone();
        let old = enabled();
        set_enabled(true);
        on_scene_start();
        tick(100, 0.016, true);
        assert!(emitting());
        put_drops();
        let before = drops();
        tick(116, 0.016, false);
        assert!(!emitting() && drops() == before && before > 0);
        assert!(!animation_finished());
        tick(2200, LIFETIME, false);
        assert!(!active());
        on_scene_stop();
        set_enabled(old);

        let mut frame = Frame { trails: [Trail::EMPTY; 3], world: World::new(), fraction: [0.0; 3], drops: vec![], caps: vec![] };
        let mut splash = vec![];
        let mut down = source();
        down.forward = Vec3::new(0.0, 0.0, -1.0);
        frame.jet(0, down, 0.05, 100, 0.9, &mut splash);
        assert!(!splash.is_empty());
        let mut more = vec![];
        for mut d in splash {
            d.step(1.0, &[]);
            d.splashes(&mut more);
        }
        assert!(more.is_empty());
    }

    mod texture {
        use super::*;
        use std::sync::atomic::AtomicI32;

        const KEY_OF_IT: u64 = 0xABCD;
        static HELD: AtomicU64 = AtomicU64::new(0);
        static PUTS: AtomicU64 = AtomicU64::new(0);
        static GIVEN: AtomicU64 = AtomicU64::new(0);
        static ANSWER: AtomicI32 = AtomicI32::new(OK);

        unsafe extern "C" fn put(_: *mut c_void, _: *const std::ffi::c_char, w: u32, h: u32, _: *const u8, len: usize, key: *mut u64) -> i32 {
            assert_eq!((w, h, len), (TEX_W, TEX_H, (TEX_W * TEX_H * 4) as usize));
            assert_eq!(HELD.swap(1, Ordering::Relaxed), 0, "one at a time");
            PUTS.fetch_add(1, Ordering::Relaxed);
            unsafe { *key = KEY_OF_IT };
            OK
        }
        unsafe extern "C" fn release(_: *mut c_void, key: u64) -> i32 {
            assert_eq!(key, KEY_OF_IT);
            let answer = ANSWER.load(Ordering::Relaxed);
            if answer == OK {
                assert_eq!(HELD.swap(0, Ordering::Relaxed), 1, "never twice");
                GIVEN.fetch_add(1, Ordering::Relaxed);
            }
            answer
        }
        unsafe extern "C" fn register(_: *mut c_void, _: unsafe extern "C" fn()) {}
        unsafe extern "C" fn wait(_: u32) {}
        unsafe extern "C" fn native_init(_: u64) {}
        unsafe extern "C" fn push(_: u64) {}
        unsafe extern "C" fn call() -> *mut u64 {
            static mut YES: [u64; 4] = [1; 4];
            &raw mut YES as *mut u64
        }
        unsafe extern "C" fn exists(_: u64) -> u8 {
            1
        }

        /// How many were uploaded, how many given back, and whether one is held.
        fn count() -> (u64, u64, bool) {
            (PUTS.load(Ordering::Relaxed), GIVEN.load(Ordering::Relaxed), TEX_KEY.load(Ordering::Relaxed) != 0)
        }

        /// In a process of its own: other tests have their own VISE.
        #[test]
        fn it_is_given_back_once_and_only_after_the_last_drawing() {
            crate::sim::isolated("climax_fluid_probe::tests::texture::it_is_given_back_once_and_only_after_the_last_drawing", || {
                let _one = alone();
                let hook = Hook { register, wait, init: native_init, push, call, exists };
                crate::vise_phone::set_picture_api(Some(put));
                crate::vise_phone::set_picture_release(Some(release));
                init();
                set_enabled(true);
                let draw = |now: u64| {
                    put_drops();
                    script_draw(&hook, now);
                };
                on_scene_start();
                tick(1_000, 0.016, true);
                draw(1_000);
                assert_eq!(count(), (1, 0, true));
                // Pressed again and again: the same one, never given back.
                for t in (1_020..3_000).step_by(20) {
                    tick(t, 0.016, true);
                    draw(t);
                }
                assert_eq!(count(), (1, 0, true));
                // The end of the scene, last drawn at 2_980.
                on_scene_stop();
                script_draw(&hook, 3_000);
                script_draw(&hook, 2_980 + RELEASE_AFTER_MS - 1);
                assert_eq!(count(), (1, 0, true), "it may still be on the screen");
                script_draw(&hook, 2_980 + RELEASE_AFTER_MS);
                script_draw(&hook, 9_000);
                assert_eq!(count(), (1, 1, false));
                // Another scene at once after one: it goes on with the same one.
                on_scene_start();
                tick(10_000, 0.016, true);
                draw(10_000);
                on_scene_stop();
                script_draw(&hook, 10_020);
                on_scene_start();
                tick(10_040, 0.016, true);
                draw(10_040);
                assert_eq!(count(), (2, 1, true));
                // Switched off, and VISE does not take it the first time: later, once.
                set_enabled(false);
                ANSWER.store(UNAVAILABLE, Ordering::Relaxed);
                script_draw(&hook, 10_400);
                assert_eq!(count(), (2, 1, true));
                ANSWER.store(OK, Ordering::Relaxed);
                script_draw(&hook, 10_420);
                assert_eq!(count(), (2, 1, true), "not in every frame");
                script_draw(&hook, 11_400);
                assert_eq!(count(), (2, 2, false));
                // The effect ends by itself, with the scene going on.
                set_enabled(true);
                tick(20_000, 0.016, true);
                draw(20_000);
                tick(20_000 + TOTAL_DURATION_MS, LIFETIME, false);
                assert!(!active());
                script_draw(&hook, 20_000 + TOTAL_DURATION_MS);
                assert_eq!(count(), (3, 3, false));
                // An older VISE takes nothing back: one is enough for ever.
                crate::vise_phone::set_picture_release(None);
                for t in [40_000, 60_000] {
                    tick(t, 0.016, true);
                    draw(t);
                    tick(t + TOTAL_DURATION_MS, LIFETIME, false);
                    script_draw(&hook, t + TOTAL_DURATION_MS + 1_000);
                }
                assert_eq!(count(), (4, 3, true));
                on_scene_stop();
            });
        }
    }

    #[test]
    fn no_forbidden_calls() {
        let src = concat!(
            include_str!("climax_fluid_probe.rs"),
            include_str!("climax_fluid_probe/body.rs"),
            include_str!("climax_fluid_probe/physics.rs"),
            include_str!("climax_fluid_probe/render.rs"),
            include_str!("climax_fluid_probe/world.rs"),
        );
        for pattern in &[
            "set_stage(",
            "find_nearest_ped",
            "for_each_live_ped",
            "spawn_world_ped",
            "request_strip",
            "draw_sprite_ex",
            "ensure_texture",
        ] {
            let count = src.matches(pattern).count();
            let in_test = 1;
            assert!(
                count <= in_test,
                "climax_fluid_probe.rs must not contain '{pattern}' outside tests (found {count})"
            );
        }
    }

    #[test]
    fn default_is_on() {
        assert!(DEFAULT_ON);
    }

    /// Turned off: a scene and its key start nothing and make nothing, not even the picture. On, it is as ever.
    #[test]
    fn turned_off_the_key_does_nothing() {
        crate::sim::isolated("climax_fluid_probe::tests::turned_off_the_key_does_nothing", || {
            let _one = alone();
            assert!(enabled());
            set_enabled(false);
            init();
            assert!(!enabled());
            on_scene_start();
            for i in 0..50 {
                tick(1_000 + i * 20, 0.02, true);
            }
            assert!(!active() && !RUNNING.load(Ordering::Relaxed) && drops() == 0);
            assert!(BITMAP.get().is_none() && TEX_KEY.load(Ordering::Relaxed) == 0);
            set_enabled(true);
            assert!(BITMAP.get().is_some());
            tick(3_000, 0.02, true);
            assert!(active());
            on_scene_stop();
        });
    }

    #[test]
    fn toggle_clears_drops_and_rearms_in_the_same_scene() {
        let _one = alone();
        let old = enabled();
        set_enabled(true);
        on_scene_start();
        tick(10, 0.016, true);
        assert!(active());
        {
            let mut frame = FRAME.lock().unwrap();
            for _ in 0..200 { frame.jet(0, source(), 0.05, 100, 0.0, &mut vec![]); }
            assert_eq!(frame.drops.len(), MAX_DROPS);
        }
        set_enabled(false);
        assert!(FRAME.lock().unwrap().drops.is_empty());
        tick(20, 0.016, true);
        set_enabled(true);
        tick(30, 0.016, false);
        assert!(!active());
        tick(40, 0.016, true);
        assert!(active());
        tick(40 + TOTAL_DURATION_MS, LIFETIME, false);
        assert!(!active());
        tick(50 + TOTAL_DURATION_MS, 0.016, true);
        assert!(active());
        on_scene_stop();
        assert!(!active());
        set_enabled(old);
    }

    #[test]
    fn only_men_emit() {
        let _one = alone();
        let old = enabled();
        set_enabled(true);
        on_scene_start();
        tick(10, 0.016, false);
        assert!(!active());
        // No male participant.
        crate::skeleton::SIM_MAN.with(|m| m.set(Some(false)));
        tick(15, 0.016, true);
        assert!(!active());
        crate::skeleton::SIM_MAN.with(|m| m.set(Some(true)));
        tick(20, 0.016, true);
        assert!(active());
        on_scene_stop();
        assert!(!active());
        set_enabled(old);
    }

    #[test]
    fn pools_survive_release_but_not_scene_stop() {
        let _one = alone();
        let old = enabled();
        set_enabled(true);
        on_scene_start();
        tick(1, 0.016, true);
        FRAME.lock().unwrap().world.wet(Vec3::ZERO, 0.02, false);
        tick(1000, 1.0, false);
        assert!(active() && !emitting() && drops() == 0);
        assert!(animation_finished());
        tick(5100, 4.1, false);
        assert!(!active());
        FRAME.lock().unwrap().world.wet(Vec3::ZERO, 0.02, false);
        on_scene_stop();
        assert!(FRAME.lock().unwrap().world.pools.is_empty());
        set_enabled(old);
    }

    #[test]
    fn atlas_keeps_the_edge_shadow_and_reflection_separate() {
        let pixels = generate_circle_bitmap();
        let center = |tile: usize| pixels[4 * (15 * TEX_W as usize + 32 * tile + 15)];
        assert_eq!(center(1), 0);
        assert!(center(2) < center(4) && center(4) < center(6));
        assert_eq!(center(2), center(3));
        assert_eq!(center(4), center(5));
    }

    #[test]
    fn texture_has_configured_brightness() {
        let bmp = generate_circle_bitmap();
        assert_eq!(bmp.len(), (TEX_W * TEX_H * 4) as usize);

        // Center pixel (15, 15) should be opaque.
        let center = ((15 * TEX_W + 15) * 4) as usize;
        assert_eq!(bmp[center], 175); // R
        assert_eq!(bmp[center + 1], 175); // G
        assert_eq!(bmp[center + 2], 175); // B
        assert!(bmp[center + 3] > 200, "center alpha should be near-opaque, got {}", bmp[center + 3]);

        // Corner pixel (0, 0) should be transparent.
        assert_eq!(bmp[3], 0, "corner alpha should be 0");

        // Edge pixel (0, 15) should be transparent or near-zero.
        let edge = ((15 * TEX_W + 0) * 4) as usize;
        assert!(bmp[edge + 3] < 10, "edge alpha should be near-zero, got {}", bmp[edge + 3]);
    }

    #[test]
    fn drops_fade_and_die() {
        let mut drop = Drop {
            particle: Particle::new(Vec3::ZERO, Vec3::ZERO),
            previous: Vec3::ZERO,
            size: 0.012,
            age: 0.0,
            adhered: 0.0, splash: false,
        };
        assert!(drop.step(0.1, &[]));
        let mut beads = Vec::new();
        drop.beads(&mut beads);
        assert_eq!(beads.len(), 2);
        assert!(beads.iter().all(|b| (drop.particle.pos.z..0.0).contains(&b.pos.z)));
        assert!(drop.step(1.5, &[]));
        beads.clear();
        drop.beads(&mut beads);
        assert!(beads.last().unwrap().alpha < 0.5);
        assert!(!drop.step(0.5, &[]));
    }

}

/// Tests: whether it thinks a scene is on.
#[cfg(test)]
pub(crate) fn sim_in_scene() -> bool {
    IN_SCENE.load(Ordering::Acquire)
}
