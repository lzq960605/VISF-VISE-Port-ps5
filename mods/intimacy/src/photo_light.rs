//! Fork: the photos of strangers taken in the dark. When the face is so dark that nobody can be told, the whole picture is
//! made lighter until the face is at `WANTED`. The others are not touched, and one made lighter is not touched again.

/// The middle brightness of the face, 0 to 255: below `DARK` it is brought to `WANTED`. What is lost when a photo is
/// kept takes less than the difference, so a new one is well above `DARK` when it is shown.
const DARK: u8 = 48;
const WANTED: f32 = 55.0;

fn light(p: &[u8]) -> f32 {
    0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2])
}

/// The middle one of the pixels inside `[x, y, radius]`.
pub fn middle<const N: usize>(px: &[[u8; N]], w: usize, [x, y, r]: [usize; 3]) -> u8 {
    let mut count = [0usize; 256];
    for (row, line) in px.chunks_exact(w).enumerate().skip(y - r).take(2 * r + 1) {
        for (col, p) in line.iter().enumerate().skip(x - r).take(2 * r + 1) {
            if col.abs_diff(x).pow(2) + row.abs_diff(y).pow(2) < r * r {
                count[light(p).round() as usize] += 1;
            }
        }
    }
    let half = count.iter().sum::<usize>().div_ceil(2);
    let mut sum = 0;
    count.iter().position(|n| {
        sum += n;
        sum >= half
    }).unwrap_or(255) as u8
}

/// `px`: rows of `w`, red, green and blue first; `head`: middle and radius. How dark the face was, if it was too dark.
/// With nothing but black there is nothing to be seen, whatever is done.
pub fn lift<const N: usize>(px: &mut [[u8; N]], w: usize, head: [usize; 3]) -> Option<u8> {
    let was = middle(px, w, head);
    if !(1..DARK).contains(&was) {
        return None;
    }
    let bend = (WANTED / 255.0).ln() / (f32::from(was) / 255.0).ln();
    let to: [u8; 256] = std::array::from_fn(|v| (255.0 * (v as f32 / 255.0).powf(bend)).round() as u8);
    for p in px {
        p[..3].iter_mut().for_each(|c| *c = to[usize::from(*c)]);
    }
    Some(was)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: [usize; 3] = [128, 120, 60];
    /// A face with tones around `mid`, on a background that is lighter.
    fn face(mid: u8) -> Vec<[u8; 4]> {
        (0..256 * 256usize)
            .map(|i| {
                let near = (i % 256).abs_diff(128).pow(2) + (i / 256).abs_diff(120).pow(2) < 70 * 70;
                let tone = (i * 7919 % 9) as u8;
                if near { [(mid + tone).saturating_sub(4); 3] } else { [120 + tone; 3] }
            })
            .map(|[r, g, b]| [r, g, b, 200])
            .collect()
    }

    #[test]
    fn only_very_dark_faces_and_only_once() {
        for mid in [12, 20, 31, 35, 47] {
            let mut px = face(mid);
            assert_eq!(lift(&mut px, 256, HEAD), Some(mid));
            assert!((54..=56).contains(&middle(&px, 256, HEAD)), "{mid}");
            assert!(px.iter().all(|p| p[3] == 200));
            let once = px.clone();
            assert_eq!(lift(&mut px, 256, HEAD), None);
            assert_eq!(px, once);
        }
        for mid in [48, 56, 98, 180] {
            let mut px = face(mid);
            assert_eq!(lift(&mut px, 256, HEAD), None);
            assert_eq!(px, face(mid));
        }
        // Nothing at all.
        let mut px = vec![[0u8; 3]; 256 * 256];
        assert_eq!(lift(&mut px, 256, HEAD), None);
        // The darkest and the lightest stay, and no tone changes places with another.
        let mut px = face(20);
        px[..256].iter_mut().enumerate().for_each(|(i, p)| p[..3].fill(i as u8));
        lift(&mut px, 256, HEAD);
        assert_eq!((px[0][0], px[255][0]), (0, 255));
        assert!(px[..256].is_sorted_by_key(|p| p[0]));
    }
}
