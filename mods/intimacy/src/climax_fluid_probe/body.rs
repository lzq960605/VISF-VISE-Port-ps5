//! World-space collision proxies from the pose driver's published bone positions.
use crate::math::Vec3;
use crate::skeleton::{self, PartnerBodySnapshot};

const STRIDE: usize = 32;

#[derive(Clone, Copy, Debug)]
pub(super) struct Capsule {
    pub id: usize,
    pub a: Vec3,
    pub b: Vec3,
    pub radius: f32,
    pub side: Vec3,
}

pub(super) fn capsules() -> Vec<Capsule> {
    let poses = skeleton::body_snapshots();
    let mut caps = Vec::with_capacity(26 * poses.iter().flatten().count());
    for (actor, pose) in poses.into_iter().enumerate() {
        if let Some(p) = pose {
            append(&mut caps, actor, p);
        }
    }
    caps
}

fn append(caps: &mut Vec<Capsule>, actor: usize, p: PartnerBodySnapshot) {
    let spine = p.spine3.sub(p.pelvis);
    if !(0.01..1.0).contains(&spine.len_sq()) {
        return;
    }
    let up = spine.normalize();
    let x = Vec3::new(1.0, 0.0, 0.0);
    let y = Vec3::new(0.0, 1.0, 0.0);
    let side = [p.upper_arm, p.thigh, p.hip_side]
        .into_iter()
        .filter_map(|[l, r]| Some(r?.sub(l?)))
        .chain([x, y])
        .map(|lr| lr.sub(up.scale(lr.dot(up))))
        .find(|v| v.len_sq() > 0.001)
        .unwrap_or(x)
        .normalize();

    // Part IDs are independent of missing bones so a bound drop never changes limbs.
    // Radii in metres approximate the clearance solver's untapered, unscaled dimensions.
    let mut push = |part: usize, a: Option<Vec3>, b: Option<Vec3>, radius: f32| {
        if let (Some(a), Some(b)) = (a, b) {
            if a.dist(p.pelvis) < 2.0 && b.dist(p.pelvis) < 2.0 && a.dist(b) < 1.0 {
                caps.push(Capsule { id: actor * STRIDE + part, a, b, radius, side });
            }
        }
    };
    push(0, Some(p.pelvis), Some(p.spine3), 0.133);
    push(1, Some(p.spine3), Some(p.head), 0.068);
    push(2, Some(p.head), Some(p.head), 0.115);
    // The pelvis can extend well outside the narrow spine capsule in seated poses.
    push(3, Some(p.pelvis), Some(p.pelvis), 0.145);
    for i in 0..2 {
        let k = 4 + i * 11;
        let hip = p.hip_side[i].map(|v| v.lerp(p.pelvis, 0.32))
            .or_else(|| p.thigh[i].map(|v| v.add(up.scale(0.04))));
        let rib = p.upper_arm[i].map(|v| p.spine3.lerp(v, 0.58));
        push(k, hip, rib.or(hip), 0.084);
        push(k + 1, p.butt[i], p.butt[i], 0.112);
        let (base, mid) = (p.breast_full[i], p.breast_mid[i]);
        push(k + 2, base.or(mid), mid.or(base), 0.064);
        push(k + 3, p.thigh[i], p.calf[i], 0.097);
        push(k + 4, p.calf[i], p.foot[i], 0.063);
        push(k + 5, p.foot[i], p.foot[i], 0.056);
        push(k + 6, Some(p.neck0), p.upper_arm[i], 0.078);
        push(k + 7, p.upper_arm[i], p.forearm[i], 0.052);
        push(k + 8, p.forearm[i], p.hand[i], 0.040);
        push(k + 9, p.hand[i], p.hand[i], 0.048);
        push(k + 10, Some(p.spine3), p.upper_arm[i], 0.076);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(y: f32) -> PartnerBodySnapshot {
        PartnerBodySnapshot {
            pelvis: Vec3::new(0.0, y, 0.0),
            spine3: Vec3::new(0.0, y, 0.45),
            neck0: Vec3::new(0.0, y, 0.54),
            head: Vec3::new(0.0, y, 0.65),
            ..Default::default()
        }
    }

    #[test]
    fn missing_bones_preserve_ids_and_invalid_pose_is_ignored() {
        let mut caps = vec![];
        append(&mut caps, 1, PartnerBodySnapshot::default());
        assert!(caps.is_empty());
        let mut p = pose(0.0);
        p.hand[1] = Some(Vec3::new(0.25, 0.0, 0.1));
        append(&mut caps, 2, p);
        let hand_id = caps.last().unwrap().id;
        p.thigh[0] = Some(Vec3::new(-0.12, 0.0, 0.0));
        caps.clear();
        append(&mut caps, 2, p);
        assert_eq!(caps.last().unwrap().id, hand_id);
        assert!(hand_id >= 2 * STRIDE);
    }
}
