//! Fork: unpacks the two kinds of picture blocks the game uses for the men's photos (BC1 and BC7) and scales
//! pictures. Written from the public description of the formats. The tables were read out of a reference decoder.

/// How the 64 patterns split a block in two: one bit for each pixel.
const SPLIT_2: [u16; 64] = [
    0xcccc, 0x8888, 0xeeee, 0xecc8, 0xc880, 0xfeec, 0xfec8, 0xec80, 0xc800, 0xffec, 0xfe80, 0xe800,
    0xffe8, 0xff00, 0xfff0, 0xf000, 0xf710, 0x008e, 0x7100, 0x08ce, 0x008c, 0x7310, 0x3100, 0x8cce,
    0x088c, 0x3110, 0x6666, 0x366c, 0x17e8, 0x0ff0, 0x718e, 0x399c, 0xaaaa, 0xf0f0, 0x5a5a, 0x33cc,
    0x3c3c, 0x55aa, 0x9696, 0xa55a, 0x73ce, 0x13c8, 0x324c, 0x3bdc, 0x6996, 0xc33c, 0x9966, 0x0660,
    0x0272, 0x04e4, 0x4e40, 0x2720, 0xc936, 0x936c, 0x39c6, 0x639c, 0x9336, 0x9cc6, 0x817e, 0xe718,
    0xccf0, 0x0fcc, 0x7744, 0xee22,
];
/// And in three: two bits for each pixel.
const SPLIT_3: [u32; 64] = [
    0xaa685050, 0x6a5a5040, 0x5a5a4200, 0x5450a0a8, 0xa5a50000, 0xa0a05050, 0x5555a0a0, 0x5a5a5050,
    0xaa550000, 0xaa555500, 0xaaaa5500, 0x90909090, 0x94949494, 0xa4a4a4a4, 0xa9a59450, 0x2a0a4250,
    0xa5945040, 0x0a425054, 0xa5a5a500, 0x55a0a0a0, 0xa8a85454, 0x6a6a4040, 0xa4a45000, 0x1a1a0500,
    0x0050a4a4, 0xaaa59090, 0x14696914, 0x69691400, 0xa08585a0, 0xaa821414, 0x50a4a450, 0x6a5a0200,
    0xa9a58000, 0x5090a0a8, 0xa8a09050, 0x24242424, 0x00aa5500, 0x24924924, 0x24499224, 0x50a50a50,
    0x500aa550, 0xaaaa4444, 0x66660000, 0xa5a0a5a0, 0x50a050a0, 0x69286928, 0x44aaaa44, 0x66666600,
    0xaa444444, 0x54a854a8, 0x95809580, 0x96969600, 0xa85454a8, 0x80959580, 0xaa141414, 0x96960000,
    0xaaaa1414, 0xa05050a0, 0xa0a5a5a0, 0x96000000, 0x40804080, 0xa9a8a9a8, 0xaaaaaa44, 0x2a4a5254,
];
/// The pixels, besides the first one, whose index has a bit less.
const ANCHOR_2: [u8; 64] = [
    15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 2, 8, 2, 2, 8, 8, 15, 2, 8, 2, 2, 8, 8, 2, 2,
    15, 15, 6, 8, 2, 8, 15, 15, 2, 8, 2, 2, 2, 15, 15, 6, 6, 2, 6, 8, 15, 15, 2, 2, 15, 15, 15, 15, 15, 2, 2, 15,
];
const ANCHOR_3A: [u8; 64] = [
    3, 3, 15, 15, 8, 3, 15, 15, 8, 8, 6, 6, 6, 5, 3, 3, 3, 3, 8, 15, 3, 3, 6, 10, 5, 8, 8, 6, 8, 5, 15, 15,
    8, 15, 3, 5, 6, 10, 8, 15, 15, 3, 15, 5, 15, 15, 15, 15, 3, 15, 5, 5, 5, 8, 5, 10, 5, 10, 8, 13, 15, 12, 3, 3,
];
const ANCHOR_3B: [u8; 64] = [
    15, 8, 8, 3, 15, 15, 3, 8, 15, 15, 15, 15, 15, 15, 15, 8, 15, 8, 15, 3, 15, 8, 15, 8, 3, 15, 6, 10, 15, 15, 10, 8,
    15, 3, 15, 10, 10, 8, 9, 10, 6, 15, 8, 15, 3, 6, 6, 8, 15, 3, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 3, 15, 15, 8,
];

pub type Block = [[u8; 4]; 16];

pub fn bc1(b: &[u8; 8]) -> Block {
    let (a, z) = (u16::from_le_bytes([b[0], b[1]]), u16::from_le_bytes([b[2], b[3]]));
    let wide = |c: u16| {
        let (r, g, b) = ((c >> 11) as u32, (c >> 5 & 63) as u32, (c & 31) as u32);
        [r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2]
    };
    let (p, q) = (wide(a), wide(z));
    let mix = |m: u32, n: u32| std::array::from_fn::<u8, 4, _>(|i| if i == 3 { 255 } else { ((p[i] * m + q[i] * n) / (m + n)) as u8 });
    let colours = if a > z { [mix(1, 0), mix(0, 1), mix(2, 1), mix(1, 2)] } else { [mix(1, 0), mix(0, 1), mix(1, 1), [0; 4]] };
    let at = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
    std::array::from_fn(|i| colours[(at >> (2 * i) & 3) as usize])
}

struct Mode {
    subsets: usize,
    pattern: u32,
    turn: u32,
    pick: u32,
    colour: u32,
    alpha: u32,
    /// A shared low bit for each end, or for each pair.
    end_bit: bool,
    pair_bit: bool,
    index: u32,
    index_2: u32,
}
const fn mode(subsets: usize, pattern: u32, turn: u32, pick: u32, colour: u32, alpha: u32, bits: (bool, bool), index: u32, index_2: u32) -> Mode {
    Mode { subsets, pattern, turn, pick, colour, alpha, end_bit: bits.0, pair_bit: bits.1, index, index_2 }
}
const MODES: [Mode; 8] = [
    mode(3, 4, 0, 0, 4, 0, (true, false), 3, 0),
    mode(2, 6, 0, 0, 6, 0, (false, true), 3, 0),
    mode(3, 6, 0, 0, 5, 0, (false, false), 2, 0),
    mode(2, 6, 0, 0, 7, 0, (true, false), 2, 0),
    mode(1, 0, 2, 1, 5, 6, (false, false), 2, 3),
    mode(1, 0, 2, 0, 7, 8, (false, false), 2, 2),
    mode(1, 0, 0, 0, 7, 7, (true, false), 4, 0),
    mode(2, 6, 0, 0, 5, 5, (true, false), 2, 0),
];

fn weight(bits: u32, i: u32) -> u32 {
    const W2: [u32; 4] = [0, 21, 43, 64];
    const W3: [u32; 8] = [0, 9, 18, 27, 37, 46, 55, 64];
    const W4: [u32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];
    match bits {
        2 => W2[i as usize],
        3 => W3[i as usize],
        _ => W4[i as usize],
    }
}

pub fn bc7(b: &[u8; 16]) -> Block {
    let mut left = u128::from_le_bytes(*b);
    let kind = left.trailing_zeros();
    if kind > 7 {
        return [[0; 4]; 16];
    }
    let m = &MODES[kind as usize];
    let mut take = |n: u32| {
        let v = (left & ((1 << n) - 1)) as u32;
        left >>= n;
        v
    };
    take(kind + 1);
    let pattern = take(m.pattern) as usize;
    let (turn, pick) = (take(m.turn), take(m.pick));
    let mut ends = [[0u32; 4]; 6];
    let n = m.subsets * 2;
    for c in 0..4 {
        let bits = if c < 3 { m.colour } else { m.alpha };
        ends[..n].iter_mut().for_each(|e| e[c] = take(bits));
    }
    let shared: [u32; 6] = if m.end_bit {
        std::array::from_fn(|i| if i < n { take(1) } else { 0 })
    } else if m.pair_bit {
        let two = [take(1), take(1)];
        std::array::from_fn(|i| two[i / 2 % 2])
    } else {
        [0; 6]
    };
    for (e, low) in ends[..n].iter_mut().zip(shared) {
        for c in 0..4 {
            let mut bits = if c < 3 { m.colour } else { m.alpha };
            if bits == 0 {
                e[c] = 255;
                continue;
            }
            if m.end_bit || m.pair_bit {
                e[c] = e[c] << 1 | low;
                bits += 1;
            }
            let v = e[c] << (8 - bits);
            e[c] = v | v >> bits;
        }
    }
    let part = |i: usize| match m.subsets {
        1 => 0,
        2 => (SPLIT_2[pattern] >> i & 1) as usize,
        _ => (SPLIT_3[pattern] >> (2 * i) & 3) as usize,
    };
    let short = |i: usize| {
        i == 0
            || m.subsets == 2 && i == ANCHOR_2[pattern] as usize
            || m.subsets == 3 && (i == ANCHOR_3A[pattern] as usize || i == ANCHOR_3B[pattern] as usize)
    };
    let first: [u32; 16] = std::array::from_fn(|i| take(m.index - u32::from(short(i))));
    let second: [u32; 16] = std::array::from_fn(|i| if m.index_2 == 0 { 0 } else { take(m.index_2 - u32::from(i == 0)) });
    std::array::from_fn(|i| {
        let (lo, hi) = (ends[part(i) * 2], ends[part(i) * 2 + 1]);
        let one = weight(m.index, first[i]);
        let two = if m.index_2 == 0 { one } else { weight(m.index_2, second[i]) };
        let (colour, alpha) = if pick == 1 { (two, one) } else { (one, two) };
        let mut px: [u8; 4] = std::array::from_fn(|c| {
            let w = if c < 3 { colour } else { alpha };
            ((lo[c] * (64 - w) + hi[c] * w + 32) >> 6) as u8
        });
        if turn != 0 {
            px.swap(3, turn as usize - 1);
        }
        px
    })
}

/// A picture with its channels apart, from 0 to 255.
#[derive(Clone)]
pub struct Plane<const N: usize> {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[f32; N]>,
}

impl<const N: usize> Plane<N> {
    pub fn cut(&self, x: usize, y: usize, w: usize, h: usize) -> Self {
        Plane { w, h, px: (y..y + h).flat_map(|r| self.px[r * self.w + x..][..w].iter().copied()).collect() }
    }

    fn turned(&self) -> Self {
        Plane { w: self.h, h: self.w, px: (0..self.w).flat_map(|x| (0..self.h).map(move |y| self.px[y * self.w + x])).collect() }
    }

    /// Lanczos, three lobes.
    pub fn sized(&self, w: usize, h: usize) -> Self {
        self.row_sized(w).turned().row_sized(h).turned()
    }

    fn row_sized(&self, w: usize) -> Self {
        let step = self.w as f32 / w as f32;
        let wide = step.max(1.0);
        let lobe = |x: f32| {
            let s = |x: f32| if x == 0.0 { 1.0 } else { (x * std::f32::consts::PI).sin() / (x * std::f32::consts::PI) };
            if x.abs() < 3.0 { s(x) * s(x / 3.0) } else { 0.0 }
        };
        let taps: Vec<(usize, Vec<f32>)> = (0..w)
            .map(|x| {
                let mid = (x as f32 + 0.5) * step;
                let from = (mid - 3.0 * wide + 0.5).max(0.0) as usize;
                let to = ((mid + 3.0 * wide + 0.5) as usize).min(self.w);
                let k: Vec<f32> = (from..to).map(|i| lobe((i as f32 - mid + 0.5) / wide)).collect();
                let sum: f32 = k.iter().sum();
                (from, k.into_iter().map(|v| v / sum).collect())
            })
            .collect();
        let row = |r: &[[f32; N]]| -> Vec<[f32; N]> {
            taps.iter()
                .map(|(from, k)| {
                    let mut sum = [0.0; N];
                    for (p, k) in r[*from..].iter().zip(k) {
                        (0..N).for_each(|c| sum[c] += p[c] * k);
                    }
                    sum
                })
                .collect()
        };
        Plane { w, h: self.h, px: self.px.chunks_exact(self.w).flat_map(row).collect() }
    }

    /// Nearly a Gaussian: the mean of `2 * r + 1` pixels, three times each way.
    pub fn blurred(&self, r: usize) -> Self {
        let pass = |p: &Self| {
            let row = |v: &[[f32; N]]| -> Vec<[f32; N]> {
                let at = |i: isize| v[i.clamp(0, v.len() as isize - 1) as usize];
                let (r, all) = (r as isize, (2 * r + 1) as f32);
                let mut sum = [0.0; N];
                (-r..=r).for_each(|i| (0..N).for_each(|c| sum[c] += at(i)[c]));
                (0..v.len() as isize)
                    .map(|x| {
                        let out = sum.map(|s| s / all);
                        (0..N).for_each(|c| sum[c] += at(x + r + 1)[c] - at(x - r)[c]);
                        out
                    })
                    .collect()
            };
            Plane { w: p.w, h: p.h, px: p.px.chunks_exact(p.w).flat_map(row).collect() }
        };
        let three = |p: &Self| pass(&pass(&pass(p)));
        three(&three(self).turned()).turned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 8192 made-up blocks, 1024 of each mode, against what another decoder makes of them.
    #[test]
    fn every_mode_as_the_reference_has_it() {
        let mut s = 0x9E37_79B9_7F4A_7C15u64;
        let mut word = || {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (s ^ s >> 29) as u128
        };
        let mut out = vec![0u8; 64 * 2048 * 4];
        for i in 0..8192usize {
            let v = word() | word() << 64;
            let m = i % 8;
            let block = bc7(&(v >> (m + 1) << (m + 1) | 1 << m).to_le_bytes());
            for (k, px) in block.into_iter().enumerate() {
                let (x, y) = (i % 16 * 4 + k % 4, i / 16 * 4 + k / 4);
                out[(y * 64 + x) * 4..][..4].copy_from_slice(&px);
            }
        }
        assert_eq!(crate::photos::crc32(&out), 0xB33B_9594);
        assert_eq!(bc7(&[0; 16]), [[0; 4]; 16]);
    }

    #[test]
    fn four_and_three_colours() {
        let b = bc1(&[0x00, 0xF8, 0x1F, 0x00, 0b11_10_01_00, 0, 0, 0]);
        assert_eq!(b[..4], [[255, 0, 0, 255], [0, 0, 255, 255], [170, 0, 85, 255], [85, 0, 170, 255]]);
        let b = bc1(&[0x1F, 0x00, 0x00, 0xF8, 0b11_10_01_00, 0, 0, 0]);
        assert_eq!(b[..4], [[0, 0, 255, 255], [255, 0, 0, 255], [127, 0, 127, 255], [0; 4]]);
    }

    #[test]
    fn scaling_keeps_a_flat_picture_and_its_edges() {
        let flat = Plane { w: 7, h: 5, px: vec![[40.0]; 35] };
        for p in [flat.sized(20, 9), flat.sized(3, 2), flat.blurred(2)] {
            assert_eq!(p.px.len(), p.w * p.h);
            assert!(p.px.iter().all(|v| (v[0] - 40.0).abs() < 0.01));
        }
        let step = Plane { w: 8, h: 1, px: (0..8).map(|x| [if x < 4 { 0.0 } else { 100.0 }]).collect() };
        let big = step.sized(16, 1);
        assert!(big.px[0][0].abs() < 1.0 && (big.px[15][0] - 100.0).abs() < 1.0 && (big.px[7][0] + big.px[8][0] - 100.0).abs() < 1.0);
    }
}
