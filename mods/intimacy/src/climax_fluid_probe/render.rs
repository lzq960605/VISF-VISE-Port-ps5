//! One projected billboard per droplet. The HUD has no depth buffer, so test the
//! camera-to-bead segment against the same body proxies used by the physics.
use super::{Hook, TEX_NAME_STR, body::Capsule, on_screen};
use crate::sprite::Sprite;
use crate::math::Vec3;

#[derive(Clone, Copy)]
pub(super) struct Bead {
    pub pos: Vec3,
    pub size: f32,
    pub alpha: f32,
    pub normal: Option<Vec3>,
}

fn blocked(eye: Vec3, pos: Vec3, cap: &Capsule) -> bool {
    masked(eye, pos, cap, 0.0)
}

fn masked(eye: Vec3, pos: Vec3, cap: &Capsule, padding: f32) -> bool {
    let axis = cap.b.sub(cap.a);
    let len2 = axis.len_sq().max(1e-10);
    let nearest = |p: Vec3| cap.a.add(axis.scale((p.sub(cap.a).dot(axis) / len2).clamp(0.0, 1.0)));
    // A small inset prevents grazing the support itself. Ignore a head
    // enclosing the eye in first-person mode.
    let r2 = (cap.radius * 0.94).powi(2);
    if eye.sub(nearest(eye)).len_sq() <= r2 {
        return false;
    }

    // Closest point on the axis to the infinite sight line, clamped to
    // the finite axis. If the sight line parameter is out of bounds, the
    // closest pair must include the corresponding endpoint of the ray.
    let ray = pos.sub(eye);
    let ray2 = ray.len_sq().max(1e-10);
    let perpendicular = axis.sub(ray.scale(axis.dot(ray) / ray2));
    let u = (eye.sub(cap.a).dot(perpendicular) / perpendicular.len_sq().max(1e-10)).clamp(0.0, 1.0);
    let t = cap.a.add(axis.scale(u)).sub(eye).dot(ray) / ray2;
    let p = eye.add(ray.scale(t.clamp(0.0, 1.0)));
    p.sub(nearest(p)).len_sq() < (cap.radius * 0.94 + padding).powi(2)
}

fn height(depth: f32, fov: f32, size: f32) -> f32 {
    (size / (2.0 * depth * (0.5 * fov.to_radians()).tan())).min(0.085)
}

fn stamp(hook: &Hook,key:u64,tile:usize,x:f32,y:f32,w:f32,h:f32,alpha:f32,clip:[f32;4]) {
    let l=(x-w).max(clip[0]);
    let r=(x+w).min(clip[2]);
    let t=(y-h).max(clip[1]);
    let b=(y+h).min(clip[3]);
    if !(l<r && t<b && alpha>0.0) {return;}
    let u=|a:f32| (tile as f32+0.5+(a-x)/(2.0*w))/8.0;
    let v=|a:f32| 0.5+(a-y)/(2.0*h);
    let sprite=Sprite{at:[(l+r)*0.5,(t+b)*0.5,r-l,b-t],uv:[u(l),v(t),u(r),v(b)]};
    hook.draw(key,TEX_NAME_STR,&sprite,alpha);
}

fn pool(hook:&Hook,key:u64,p:&super::world::Pool,eye:Vec3,caps:&[Capsule],budget:&mut usize) {
    if p.hidden || eye.z<=p.pos.z || *budget==0 {return;}
    let project=|v|on_screen(hook,v).flatten();
    let Some((x,y))=project(p.pos) else {return};
    let Some((ax,ay))=project(p.pos.add(Vec3::new(p.radius,0.0,0.0))) else {return};
    let Some((bx,by))=project(p.pos.add(Vec3::new(0.0,p.radius,0.0))) else {return};
    let (ux,uy,vx,vy)=(ax-x,ay-y,bx-x,by-y);
    let (w,h)=(ux.hypot(vx),uy.hypot(vy));
    if !(w>0.00001 && h>0.00001 && w<2.0 && h<2.0) {return;}
    let (shrink,alpha)=p.drying();
    let alpha = alpha * 0.78;
    // Invert the projected ground basis. This also handles camera roll and steep views.
    let det = ux * vy - uy * vx;
    if det.abs() < 1e-12 { return; }
    let mut clips=Vec::new();
    let nearby:Vec<_>=caps.iter().filter(|c| masked(eye,p.pos,c,p.radius*2.7+0.025)).collect();
    if nearby.is_empty() {
        clips.push([0.0,0.0,1.0,1.0]);
    } else {
        let cols=if p.parts.len()>2 {40} else {6};
        let rows=if cols>6 {14} else {4};
        for j in 0..rows {
            let fy=(j as f32+0.5)/rows as f32;
            let mut start=None;
            for k in 0..=cols {
                let fx=(k as f32+0.5)/cols as f32;
                let dx=(fx-0.5)*3.8*w;
                let dy=(fy-0.5)*3.8*h;
                let sample=p.pos.add(Vec3::new(
                    (dx*vy-dy*vx)*p.radius/det, (dy*ux-dx*uy)*p.radius/det, 0.0
                ));
                let visible=k<cols && !nearby.iter().any(|c|masked(eye,sample,c,0.023));
                if visible && start.is_none() {start=Some(k);}
                if !visible {
                    if let Some(i)=start.take(){
                        let sx=|n:i32| x+(n as f32/cols as f32-0.5)*3.8*w;
                        let sy=|n:i32| y+(n as f32/rows as f32-0.5)*3.8*h;
                        clips.push([sx(i),sy(j),sx(k),sy(j+1)]);
                    }
                }
            }
        }
        if clips.len()==rows as usize && clips.iter().all(|c|c[0]<=x-1.89*w && c[2]>=x+1.89*w) {
            clips=vec![[0.0,0.0,1.0,1.0]];
        }
    }
    for layer in 0..4 {
        for (i,&(dx,dy,r,variant)) in p.parts.iter().enumerate() {
            if layer==3 && i!=0 {break;}
            let (cx,cy)=(x+ux*dx+vx*dy,y+uy*dx+vy*dy);
            let (rw,rh)=(w*r*shrink,h*r*shrink);
            let edge=(rh*0.12).clamp(0.6/1080.0,3.5/1080.0);
            let (tile,sx,sy,sw,sh,a)=match layer {
                0=>(1,cx+edge*0.28,cy+edge*1.6,rw*1.3+1.0/1920.0,rh*1.35+1.0/1080.0,alpha*0.20),
                1=>(2+variant,cx,cy+edge,rw,rh,alpha),
                2=>(4+variant,cx,cy,rw,rh,alpha),
                _=>(6,cx-rw*0.15,cy-rh*0.25,rw*0.7,rh*0.5,alpha*0.22),
            };
            for &clip in &clips {
                if sx+sw<=clip[0] || sx-sw>=clip[2] || sy+sh<=clip[1] || sy-sh>=clip[3] {continue;}
                if *budget==0 {return;}
                *budget-=1;
                stamp(hook,key,tile,sx,sy,sw,sh,a,clip);
            }
        }
    }
}

pub(super) fn draw(hook: &Hook, key: u64, beads: &[Bead], caps: &[Capsule], pools:&[super::world::Pool]) {
    if beads.is_empty() && pools.is_empty() { return; }
    // Skip missing frames instead of flashing occluded beads on top.
    let Some((eye, forward, fov)) = crate::camera::scene_view() else { return };
    let aspect = crate::talk_ui::screen_w(hook) / 1080.0;
    let mut budget=1024;
    // Never paint a ground overlay through an actor whose pose is unavailable.
    let complete = (0..3).all(|i| crate::skeleton::actor_pelvis_world(i).is_none()
        || caps.iter().any(|c| c.id == i*32));
    if complete && !caps.is_empty() {
        for p in pools { pool(hook,key,p,eye,caps,&mut budget); }
    }
    for bead in beads {
        if !(bead.alpha > 0.0 && bead.size > 0.0 && bead.pos.len_sq().is_finite()) { continue; }
        let depth = bead.pos.sub(eye).dot(forward);
        let facing = bead.normal.map_or(1.0, |n| n.dot(eye.sub(bead.pos).normalize()));
        if depth <= 0.045 || facing <= 0.0 || caps.iter().any(|c| if bead.normal.is_some() { blocked(eye, bead.pos, c) } else { masked(eye, bead.pos, c, 0.012) }) {
            continue;
        }
        let h = height(depth, fov, bead.size);
        let Some(Some((x, y))) = on_screen(hook, bead.pos) else { continue };
        let (w, h) = if bead.normal.is_some() {
            (h * 1.12 / aspect, h * (0.65 + 0.25 * facing))
        } else {
            (h * 0.88 / aspect, h)
        };
        let sprite = Sprite { at: [x, y, w, h], uv: [0.0, 0.0, 0.125, 1.0] };
        hook.draw(key, TEX_NAME_STR, &sprite, bead.alpha * (facing * 5.0).min(1.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn body_hides_far_surface_only() {
        let eye = Vec3::new(0.0, -2.0, 0.0);
        let cap = Capsule { id: 0, a: Vec3::new(0.0, 0.0, -0.8), b: Vec3::new(0.0, 0.0, 0.4), radius: 0.2, side: Vec3::new(1.0, 0.0, 0.0)};
        assert!(blocked(eye, Vec3::new(0.0, 0.2, 0.0), &cap));
        assert!(!blocked(eye, Vec3::new(0.0, -0.2, 0.0), &cap));
        assert!(!blocked(eye, Vec3::new(1.0, 0.2, 0.0), &cap));
        assert!(!blocked(Vec3::ZERO, eye, &cap));
        let sphere = Capsule { a: Vec3::ZERO, b: Vec3::ZERO, ..cap};
        assert!(blocked(eye, Vec3::new(0.0, 1.0, 0.0), &sphere));
        assert!(blocked(Vec3::new(0.0, 0.0, -1.0), Vec3::new(0.0, 0.0, 1.0), &cap));
    }

    #[test]
    fn expanded_pool_bounds_do_not_treat_the_camera_as_inside_the_body() {
        let eye = Vec3::new(0.0, -0.5, 0.1);
        let leg = Capsule { id: 7, a: Vec3::ZERO, b: Vec3::new(0.0, 0.0, 0.3), radius: 0.09, side: Vec3::ONE };
        let ground = Vec3::new(0.0, 0.3, 0.0);
        assert!(masked(eye, ground, &leg, 0.7));
        assert!(masked(eye, ground, &leg, 0.023));
        assert!(!masked(eye, Vec3::new(0.0, -0.25, 0.1), &leg, 0.012));
    }

    #[test]
    fn perspective_scales_and_caps_macro_views() {
        assert_eq!(height(1.0, 55.0, 0.02), 2.0 * height(2.0, 55.0, 0.02));
        assert!(height(1.0, 70.0, 0.02) < height(1.0, 40.0, 0.02));
        assert_eq!(height(0.06, 30.0, 0.03), 0.085);
    }
}
