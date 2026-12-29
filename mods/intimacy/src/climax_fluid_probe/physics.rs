//! World-space flight and bone-relative contact. Units are metres and seconds.
use super::{body::Capsule, world::{World,Impact}};
use crate::math::Vec3;

const UP: Vec3 = Vec3::new(0.0, 0.0, 1.0);
const SLIDE: f32 = 0.014;

#[derive(Clone, Copy)]
pub(super) struct Particle {
    pub pos: Vec3,
    velocity: Vec3,
    contact: Option<Contact>,
    owner: usize,
    floor: f32,
    pub impact: Option<Impact>,
}

#[derive(Clone, Copy)]
struct Contact {
    id: usize,
    along: f32,
    local_normal: Vec3,
    normal: Vec3,
    side: Vec3,
}

fn closest(c: &Capsule, p: Vec3) -> (f32, Vec3) {
    let axis = c.b.sub(c.a);
    let t = (p.sub(c.a).dot(axis) / axis.len_sq().max(1e-10)).clamp(0.0, 1.0);
    (t, c.a.lerp(c.b, t))
}

// First entry into a sphere, or an infinite cylinder when the vectors have
// already been projected onto the plane perpendicular to its axis.
fn entry(offset: Vec3, delta: Vec3, radius: f32) -> Option<f32> {
    let a = delta.len_sq();
    let b = offset.dot(delta);
    let k = offset.len_sq() - radius * radius;
    let disc = b * b - a * k;
    if b >= 0.0 || disc < 0.0 || k < 0.0 {
        return None;
    }
    let t = k / (disc.sqrt() - b);
    (t <= 1.0).then_some(t)
}

fn sweep(c: &Capsule, p: Vec3, delta: Vec3, owner: usize) -> Option<f32> {
    let radial = p.sub(closest(c, p).1);
    if radial.len_sq() <= c.radius * c.radius {
        // The emitter can overlap its own proxy at birth. Allow outward travel.
        return (c.id / 32 != owner || radial.dot(delta) < 0.0).then_some(0.0);
    }
    let axis = c.b.sub(c.a);
    let from_a = p.sub(c.a);
    let mut first = entry(from_a, delta, c.radius).unwrap_or(2.0);
    let len2 = axis.len_sq();
    if len2 > 1e-10 {
        first = first.min(entry(p.sub(c.b), delta, c.radius).unwrap_or(2.0));
        let u = from_a.dot(axis) / len2;
        let v = delta.dot(axis) / len2;
        if let Some(t) = entry(from_a.sub(axis.scale(u)), delta.sub(axis.scale(v)), c.radius) {
            if (0.0..=1.0).contains(&(u + v * t)) {
                first = first.min(t);
            }
        }
    }
    (first <= 1.0).then_some(first)
}

// A projected lateral reference supplies roll. Keep the previous orientation
// near parallel limbs, where an arbitrarily small pose change can flip it.
fn frame(c: &Capsule, previous: Option<Vec3>) -> (Vec3, Vec3, Vec3) {
    let axis = c.b.sub(c.a);
    let z = if axis.len_sq() > 1e-10 { axis.normalize() } else { UP };
    let project = |v: Vec3| v.sub(z.scale(v.dot(z)));
    let mut x = project(c.side);
    if x.len_sq() < 0.0025 {
        x = project(previous.unwrap_or(Vec3::ZERO));
        if x.len_sq() < 0.0025 {
            x = project(if z.z.abs() < 0.9 { UP } else { Vec3::new(1.0, 0.0, 0.0) });
        }
    }
    if previous.is_some_and(|old| old.dot(x) < -0.01) {
        x = x.scale(-1.0);
    }
    x = x.normalize();
    (x, z.cross(x), z)
}

impl Particle {
    pub fn new(pos: Vec3, velocity: Vec3) -> Self {
        Self { pos, velocity, contact: None, owner: 0, floor: f32::NEG_INFINITY, impact: None }
    }

    pub fn emitted(pos: Vec3, velocity: Vec3, owner: usize, floor: f32) -> Self {
        Self { owner, floor, ..Self::new(pos, velocity) }
    }

    pub fn splash(&self, normal: Vec3, velocity: Vec3) -> Self {
        Self::emitted(self.pos.add(normal.scale(0.03)), velocity, self.owner, self.floor)
    }

    pub fn stuck(&self) -> bool {
        self.impact.is_some() || self.contact.is_some()
    }

    pub fn normal(&self) -> Option<Vec3> {
        match self.impact { Some(Impact::Ground) => Some(UP), Some(Impact::Wall(n)) => Some(n), None => self.contact.map(|hit| hit.normal) }
    }

    fn attach(&mut self, c: &Capsule, p: Vec3, fallback: Vec3) {
        let (along, center) = closest(c, p);
        let (x, y, z) = frame(c, self.contact.map(|hit| hit.side));
        let radial = p.sub(center);
        let normal = if radial.len_sq() > 1e-10 {
            radial.normalize()
        } else {
            // A centre-line spawn needs a direction perpendicular to the shaft.
            let projected = fallback.sub(z.scale(z.dot(fallback)));
            if projected.len_sq() > 1e-10 { projected.normalize() } else { x }
        };
        self.pos = center.add(normal.scale(c.radius));
        self.contact = Some(Contact {
            id: c.id,
            along,
            local_normal: Vec3::new(normal.dot(x), normal.dot(y), normal.dot(z)),
            normal,
            side: x,
        });
    }

    #[cfg(test)]
    pub fn step(&mut self, dt: f32, caps: &[Capsule]) -> bool {
        self.advance(dt, caps, &mut World::new())
    }

    pub fn advance(&mut self, dt: f32, caps: &[Capsule], world: &mut World) -> bool {
        if !dt.is_finite() || dt < 0.0 {
            return false;
        }
        if self.impact.is_some() { return true; }
        if let Some(hit) = self.contact {
            let Some(c) = caps.iter().find(|c| c.id == hit.id) else { return false };
            let (x, y, z) = frame(c, Some(hit.side));
            let n = hit.local_normal;
            let normal = x.scale(n.x).add(y.scale(n.y)).add(z.scale(n.z));
            let surface = c.a.lerp(c.b, hit.along).add(normal.scale(c.radius));
            // Project gravity onto the tangent plane, then back onto the proxy.
            let drift = normal.scale(normal.z).sub(UP).scale(SLIDE * dt);
            self.attach(c, surface.add(drift), normal);
            return true;
        }

        // Bound curvature error on slow frames. Each chord sweeps its entire length.
        let steps = ((dt * 30.0).ceil() as usize).clamp(1, 32);
        let h = dt / steps as f32;
        for _ in 0..steps {
            let dv = UP.scale(-9.81 * h);
            let delta = self.velocity.add(dv.scale(0.5)).scale(h);
            let mut first = None;
            let mut time = 2.0;
            for c in caps {
                if let Some(t) = sweep(c, self.pos, delta, self.owner) {
                    if t < time || (t == time && c.id / 32 != self.owner) {
                        time = t;
                        first = Some(c);
                    }
                }
            }
            if let Some((fraction, impact)) = world.impact(self.pos, delta, self.floor) {
                if fraction < time {
                    self.pos = self.pos.add(delta.scale(fraction));
                    self.impact = Some(impact);
                    break;
                }
            }
            if let Some(c) = first {
                self.attach(c, self.pos.add(delta.scale(time)), self.velocity.scale(-1.0));
                break;
            }
            self.pos = self.pos.add(delta);
            self.velocity = self.velocity.add(dv).scale(1.0 - 0.12 * h);
        }
        self.pos.len_sq().is_finite()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const X: Vec3 = Vec3::new(1.0, 0.0, 0.0);
    const Y: Vec3 = Vec3::new(0.0, 1.0, 0.0);

    fn body() -> Capsule {
        Capsule { id: 32, a: Vec3::ZERO, b: UP, radius: 0.1, side: X }
    }

    #[test]
    fn fast_drop_hits_nearest_shaft_then_follows_pose_and_slides() {
        let mut p = Particle::new(Vec3::new(-1.0, 0.0, 0.5), X.scale(100.0));
        let far = Capsule { id: 64, a: X, b: X.add(UP), ..body() };
        assert!(p.step(0.03, &[far, body()]));
        assert!(p.stuck());
        assert!((p.pos.x + 0.1).abs() < 1e-5);
        let z = p.pos.z;
        let moved = Capsule { a: X, b: X.add(UP), side: Y, ..body() };
        assert!(p.step(1.0, &[far, moved]));
        assert!(p.pos.dist(Vec3::new(1.0, -0.1, z - SLIDE)) < 1e-5);
        assert!(!p.step(0.01, &[far]));
    }

    #[test]
    fn end_caps_and_zero_length_bones_are_solid() {
        for c in [body(), Capsule { a: UP, ..body() }] {
            let t = sweep(&c, UP.scale(2.0), UP.scale(-2.0), 0).unwrap();
            assert!((t - 0.45).abs() < 1e-5);
            assert!(sweep(&c, X, UP, 0).is_none());
        }
    }

    #[test]
    fn second_male_can_emit_and_drops_stop_at_ground() {
        let own = Capsule { id: 64, ..body() };
        let mut p = Particle::emitted(X.scale(0.05), X, 2, -0.5);
        assert!(p.step(0.01, &[own]) && !p.stuck());
        assert!(p.step(0.5, &[]) && p.stuck());
        assert!((p.pos.z + 0.5).abs() < 0.001);
        assert_eq!(p.normal(), Some(UP));
    }

    #[test]
    fn overlapping_emitter_allows_exit_but_receiver_catches_drop() {
        let emitter = Capsule { id: 0, ..body() };
        let mut p = Particle::new(X.scale(0.05), X);
        assert!(p.step(0.01, &[emitter]));
        assert!(!p.stuck());
        assert!(p.step(0.01, &[emitter, body()]));
        assert!(p.stuck());
        assert!(p.step(0.01, &[body()]));
    }
}
