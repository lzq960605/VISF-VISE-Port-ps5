//! Scene probes run on the gameplay tick, never on the sprite thread.
use super::{rand_unit, SPEED};
use crate::{math::Vec3, skeleton::Tip};

const UP: Vec3 = Vec3::new(0.0, 0.0, 1.0);
type Ray = fn(Vec3, Vec3) -> Option<Vec3>;

fn probe(a: Vec3, b: Vec3) -> Option<Vec3> {
    #[cfg(test)]
    { let _ = (a,b); None }
    #[cfg(not(test))]
    { crate::rva::probe_world_ray(a,b,crate::rva::WORLD_PROBE_FLAGS_MAP_AND_PROPS) }
}

#[derive(Clone,Copy)]
struct Wall { point: Vec3, normal: Vec3, expires: u64 }

#[derive(Clone,Copy)]
pub(super) enum Impact { Ground, Wall(Vec3) }

#[derive(Clone)]
pub(super) struct Pool {
    pub pos: Vec3,
    pub radius: f32,
    pub age: f32,
    pub parts: Vec<(f32,f32,f32,usize)>,
    pub hidden: bool,
    small: bool,
    target: f32,
}

impl Pool {
    pub fn drying(&self) -> (f32,f32) {
        let dry = ((5.0-self.age)/2.5).clamp(0.0,1.0);
        (0.3+0.7*dry, 1.0-(1.0-dry).powi(2))
    }
}

pub(super) struct World {
    ray: Ray,
    now: u64,
    remaining: usize,
    cells: Vec<((i32,i32),f32,u64)>,
    next: [u64;3],
    walls: Vec<Wall>,
    pub pools: Vec<Pool>,
    cursor: usize,
}

impl World {
    pub const fn new() -> Self {
        Self { ray: probe, now:0, remaining:0, cells:Vec::new(), next:[0;3],
            walls:Vec::new(), pools:Vec::new(), cursor:0 }
    }

    pub fn begin(&mut self, now:u64, dt:f32, sources:&[Option<Tip>;3]) {
        self.now=now;
        self.remaining=10;
        self.cells.retain(|c| now.saturating_sub(c.2)<6000);
        self.walls.retain(|w| w.expires>now);
        for (i,tip) in sources.iter().enumerate() {
            if let Some(tip)=tip {
                if now>=self.next[i] {
                    self.next[i]=now+100;
                    self.trace(*tip);
                }
            } else { self.next[i]=0; }
        }
        self.pools.retain_mut(|p| {
            p.age+=dt;
            p.radius+=(p.target-p.radius)*(dt*3.0).clamp(0.0,1.0);
            p.age<=5.0
        });
    }

    // Five chords of the ballistic arc. VISF returns a position only, so sample
    // adjacent points on the same surface to reconstruct its outward normal.
    fn trace(&mut self, tip:Tip) {
        let mut a=tip.pos;
        for i in 1..=5 {
            let t=i as f32*0.16;
            let b=tip.pos.add(tip.forward.scale(SPEED*t)).sub(UP.scale(4.905*t*t));
            if let Some(point)=(self.ray)(a,b) {
                let d=b.sub(a).normalize();
                let side=d.cross(if d.z.abs()<0.95 { UP } else { Vec3::new(1.0,0.0,0.0) }).normalize();
                let adjacent=|v:Vec3| {
                    let p=point.add(v.scale(0.025));
                    (self.ray)(p.sub(d.scale(0.24)),p.add(d.scale(0.24))).map(|q|q.sub(point))
                };
                let mut n=match (adjacent(side),adjacent(side.cross(d))) {
                    (Some(x),Some(y)) if x.cross(y).len_sq()>1e-10 => x.cross(y).normalize(),
                    _ => d.scale(-1.0),
                };
                if n.dot(d)>0.0 { n=n.scale(-1.0); }
                if n.z.abs()<0.7 {
                    self.walls.retain(|w| w.point.dist(point)>0.2 || w.normal.dot(n)<0.98);
                    if self.walls.len()>=16 { self.walls.remove(0); }
                    self.walls.push(Wall{point,normal:n,expires:self.now+850});
                }
                return;
            }
            a=b;
        }
    }

    fn floor(&mut self, pos:Vec3, fallback:f32) -> f32 {
        let key=((pos.x*2.0).floor() as i32,(pos.y*2.0).floor() as i32);
        if let Some(c)=self.cells.iter().rev().find(|c| c.0==key && (c.1-pos.z).abs()<4.0) {
            return c.1;
        }
        if self.remaining==0 { return fallback; }
        self.remaining-=1;
        if let Some(hit)=(self.ray)(pos.add(UP.scale(1.0)),pos.sub(UP.scale(30.0))) {
            if (hit.z-pos.z).abs()<30.0 && hit.z<=pos.z+0.05 {
                if self.cells.len()>=512 { self.cells.swap_remove(0); }
                self.cells.push((key,hit.z,self.now));
                return hit.z;
            }
        }
        fallback
    }

    // The camera may be on the other side of a wall from the stream.
    pub fn occluded(&self, eye: Vec3, pos: Vec3) -> bool {
        self.walls.iter().any(|w| {
            let from = eye.sub(w.point).dot(w.normal);
            let to = pos.sub(w.point).dot(w.normal);
            from * to < 0.0 && eye.lerp(pos, from / (from - to)).dist(w.point) < 1.0
        })
    }

    pub fn impact(&mut self, a:Vec3, delta:Vec3, fallback:f32) -> Option<(f32,Impact)> {
        let b=a.add(delta);
        let mut best=None;
        let mut time=2.0;
        for w in &self.walls {
            let before=a.sub(w.point).dot(w.normal);
            let change=delta.dot(w.normal);
            if before>0.0 && before+change<=0.0 {
                let t=-before/change;
                if t<time && a.add(delta.scale(t)).dist(w.point)<1.0 {
                    time=t;
                    best=Some((t,Impact::Wall(w.normal)));
                }
            }
        }
        if delta.z<0.0 && (b.z<fallback+3.0 || !fallback.is_finite()) {
            let z=self.floor(Vec3::new(b.x,b.y,a.z),fallback);
            if b.z<=z {
                let t=((z-a.z)/delta.z).clamp(0.0,1.0);
                if t<time { return Some((t,Impact::Ground)); }
            }
        }
        best
    }

    pub fn wet(&mut self, pos:Vec3, size:f32, small:bool) {
        let area=0.000065*(size/0.02).powi(2);
        for p in &mut self.pools {
            let v=p.pos.sub(pos);
            let merge=if p.small {0.025} else {(p.radius*1.1).max(0.13)};
            if v.x*v.x+v.y*v.y<merge*merge && v.z.abs()<0.3 {
                p.target=(p.target*p.target+area).sqrt().min(if p.small {0.018} else {0.105});
                p.age=0.0;
                return;
            }
        }
        if small && rand_unit()>0.2 { return; }
        if self.pools.len()>=36 {
            self.pools.remove(self.pools.iter().position(|p|p.small).unwrap_or(0));
        }
        let variant=|| usize::from(rand_unit()>0.5);
        let mut parts=vec![(0.0,0.0,1.0,variant())];
        for _ in 0..if small {1} else {6} {
            let a=rand_unit()*std::f32::consts::TAU;
            let d=0.55+rand_unit()*0.75;
            parts.push((a.cos()*d,a.sin()*d,0.75-d*0.42+rand_unit()*0.15,variant()));
        }
        self.pools.push(Pool{pos:pos.add(UP.scale(0.01)),radius:0.008,age:0.0,parts,small,
            target:if small {0.005+rand_unit()*0.006} else {0.023},hidden:false});
    }

    pub fn visibility(&mut self, eye:Vec3) {
        for _ in 0..self.pools.len().min(10) {
            self.cursor%=self.pools.len();
            let p=&mut self.pools[self.cursor];
            p.hidden=(self.ray)(eye,eye.lerp(p.pos.add(UP.scale(0.05)),0.97)).is_some();
            self.cursor+=1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{Drop,Particle};

    const EAST:Vec3=Vec3::new(1.0,0.0,0.0);

    fn scene(a:Vec3,b:Vec3)->Option<Vec3>{
        // A wall at x=2, with a step on its near side.
        if a.x<2.0 && b.x>=2.0 {
            return Some(a.lerp(b,(2.0-a.x)/(b.x-a.x)));
        }
        let z=if a.x<1.0 {0.4} else {-0.25};
        (a.z>z && b.z<=z).then(|| a.lerp(b,(z-a.z)/(b.z-a.z)))
    }

    fn drop(pos:Vec3,velocity:Vec3)->Drop {
        Drop{particle:Particle::emitted(pos,velocity,0,0.0),previous:pos,size:0.02,
            age:0.0,adhered:0.0,splash:false}
    }

    #[test]
    fn arc_detects_wall_and_splash_moves_away_without_a_pool() {
        let mut world=World::new();
        world.ray=scene;
        let sources=[None,None,Some(Tip{pos:UP.add(EAST.scale(1.5)),forward:EAST})];
        world.begin(100,0.016,&sources);
        assert_eq!(world.walls.len(),1);
        assert!(world.occluded(Vec3::new(3.0,0.0,1.0),UP));
        assert!(!world.occluded(Vec3::new(1.0,0.0,1.0),UP));
        assert!(world.walls[0].normal.dot(EAST)< -0.99);
        let mut d=drop(Vec3::new(1.94,0.0,1.0),EAST.scale(SPEED));
        let mut spray=vec![];
        assert!(!d.advance(0.03,&[],&mut world,&mut spray));
        assert!((d.particle.pos.x-2.0).abs()<0.001);
        assert!((1..=2).contains(&spray.len()) && world.pools.is_empty());
        assert!(spray.iter().all(|d| d.splash && d.particle.pos.x<2.0));
        world.begin(2000,0.016,&[None;3]);
        assert!(world.walls.is_empty());
    }

    #[test]
    fn floor_uses_local_height_above_and_below_anchor_and_expires() {
        let mut world=World::new();
        world.ray=scene;
        world.begin(100,0.016,&[None;3]);
        for (x,z) in [(0.1,0.4),(0.2,0.4),(1.2,-0.25)] {
            let mut d=drop(Vec3::new(x,0.0,0.6),UP.scale(-10.0));
            let mut spray=vec![];
            assert!(!d.advance(0.1,&[],&mut world,&mut spray));
            assert!((d.particle.pos.z-z).abs()<0.001);
            assert!((1..=2).contains(&spray.len()));
        }
        assert_eq!(world.remaining,8);
        assert_eq!(world.pools.len(),2);
        world.begin(6100,6.0,&[None;3]);
        assert!(world.cells.is_empty() && world.pools.is_empty());
        for i in 0..20 { world.floor(Vec3::new(i as f32,0.0,1.0),0.0); }
        assert_eq!(world.remaining,0);
        assert_eq!(world.cells.len(),10);
    }

    #[test]
    fn pools_merge_by_area_dry_and_reactivate() {
        let mut w=World::new();
        w.wet(Vec3::ZERO,0.02,false);
        w.wet(EAST.scale(0.12),0.02,false);
        assert_eq!(w.pools.len(),1);
        assert!((w.pools[0].target.powi(2)-0.000594).abs()<1e-6);
        for _ in 0..200 {w.wet(Vec3::ZERO,0.02,false);}
        w.begin(3750,3.75,&[None;3]);
        let p=&w.pools[0];
        assert!((p.radius-0.105).abs()<0.001 && p.parts.len()==7);
        let (scale,opacity)=p.drying();
        assert!((scale-0.65).abs()<0.001 && (opacity-0.75).abs()<0.001);
        w.wet(Vec3::ZERO,0.02,false);
        assert_eq!(w.pools[0].age,0.0);
        w.wet(UP.scale(0.5),0.02,false);
        assert_eq!(w.pools.len(),2);
        for i in 1..50 {w.wet(EAST.scale(i as f32),0.02,false);}
        assert_eq!(w.pools.len(),36);
        w.begin(8800,5.05,&[None;3]);
        assert!(w.pools.is_empty());
    }

    #[test]
    fn pool_behind_wall_hidden_until_camera_moves() {
        let mut w=World::new();
        w.ray=scene;
        w.wet(Vec3::new(3.0,0.0,-0.25),0.02,false);
        w.visibility(UP);
        assert!(w.pools[0].hidden);
        w.visibility(Vec3::new(3.0,1.0,1.0));
        assert!(!w.pools[0].hidden);
    }
}
