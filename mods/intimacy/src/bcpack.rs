//! Fork: unpacks BCPack, the console's lossless packing of texture blocks, for BC1 only. Some of the game's cards are
//! packed with it and the rest with zlib.
//!
//! From `bcpack.rs` of VODKA (<https://github.com/skuza-oss/vodka>), GPL-3.0, cut down to BC1 and to the plain path
//! without SIMD. Its notes credit @wish131400 (larpcity/larp#1855) and @SergeAx (skuza-oss/vodka#470) for how a stream
//! may end. Changed here: the other formats are gone, the table is checked again and is not part of this mod.
//!
//! The table is a part of the format, and nobody says where VODKA has it from. So it does not come with the mod: it is
//! looked for in the program that runs the game, which has it for itself. Without it there is no picture.
//!
//! A stream has no header: 12 lanes, each a run of pieces (header, length, bytes) coded with one of 128 models, and a
//! fixed order in which they take bytes. Each block is two references to earlier blocks and what differs from them.

const MODELS: usize = 128;
const BUCKETS: usize = 9;
const HISTORY: usize = 256;
const DICTIONARY: usize = 255;
/// A lane decodes while its state is above this, and reads while it is below.
const LOW: u32 = 1 << 24;
const ROUND_BYTES: usize = 8;
const LANES: usize = 12;
/// Bits of the largest symbol of each lane, less one.
const WIDTHS: [u8; LANES] = [7, 7, 4, 5, 4, 4, 5, 4, 7, 7, 7, 7];
const ENDS: [u32; 6] = [5, 6, 5, 5, 6, 5];

/// The whole table as VODKA has it, and where the parts for BC1 are in it.
const TABLE: usize = 77_982;
const RANK_AT: usize = MODELS * BUCKETS * 2;
const BLOCKS_AT: usize = RANK_AT + 256 + 64 + 256 + 64 + 64 + 1024;

#[derive(Clone, Copy, Default)]
struct Block {
    ends: [u8; 6],
    dots: [u8; 16],
}

pub struct Tables {
    freq: [[u32; BUCKETS]; MODELS],
    /// The first slot of each bucket, and 65536 after the last.
    start: [[u32; BUCKETS + 1]; MODELS],
    /// The bucket of the first slot of each 256.
    bucket: Vec<[u8; 256]>,
    rank: [u8; 256],
    blocks: Vec<Block>,
}

fn half(b: &[u8], i: usize) -> u32 {
    u32::from(u16::from_le_bytes([b[2 * i], b[2 * i + 1]]))
}

/// Whether the 18 bytes of model `m` are one: its buckets fill 65536 exactly, and there are no others.
fn is_model(m: usize, b: &[u8]) -> bool {
    let used = m / 16 + 2;
    let all: u32 = (0..used).map(|i| half(b, i) << i.saturating_sub(1)).sum();
    all == 1 << 16 && (0..BUCKETS).all(|i| (half(b, i) != 0) == (i < used))
}

impl Tables {
    /// Looks for the table in the bytes of a program. `None` unless there is exactly one kind of it.
    pub fn find(program: &[u8]) -> Option<Tables> {
        let mut found: Option<&[u8]> = None;
        // The first model has two buckets. The empty ones are looked at first: most places fail there.
        for at in 0..program.len().checked_sub(TABLE)? + 1 {
            let t = &program[at..at + TABLE];
            if t[4..18] != [0; 14] || !(0..MODELS).all(|m| is_model(m, &t[m * 18..])) {
                continue;
            }
            if found.is_some_and(|f| f != t) {
                return None;
            }
            found = Some(t);
        }
        Tables::parse(found?)
    }

    fn parse(t: &[u8]) -> Option<Tables> {
        if t.len() != TABLE || !(0..MODELS).all(|m| is_model(m, &t[m * 18..])) {
            return None;
        }
        let mut out = Tables {
            freq: [[0; BUCKETS]; MODELS],
            start: [[1 << 16; BUCKETS + 1]; MODELS],
            bucket: vec![[0; 256]; MODELS],
            rank: t[RANK_AT..RANK_AT + 256].try_into().ok()?,
            blocks: Vec::with_capacity(DICTIONARY),
        };
        for m in 0..MODELS {
            let mut at = 0;
            for b in 0..m / 16 + 2 {
                out.freq[m][b] = half(&t[m * 18..], b);
                out.start[m][b] = at;
                at += out.freq[m][b] << b.saturating_sub(1);
            }
            for (i, b) in out.bucket[m].iter_mut().enumerate() {
                *b = out.start[m][1..].iter().filter(|&&s| s <= (i as u32) << 8).count() as u8;
            }
        }
        // Each byte is a different order of the four dots, and the blocks have no more bits than they can.
        let mut seen = [false; 256];
        out.rank.iter().for_each(|&r| seen[usize::from(r)] = true);
        for b in t[BLOCKS_AT..].chunks_exact(22).take(DICTIONARY) {
            let block = Block { ends: b[..6].try_into().ok()?, dots: b[6..].try_into().ok()? };
            let fits = block.ends.iter().zip(ENDS).all(|(&e, bits)| u32::from(e) >> bits == 0) && block.dots.iter().all(|&d| d < 4);
            if !fits {
                return None;
            }
            out.blocks.push(block);
        }
        seen.iter().all(|&s| s).then_some(out)
    }
}

/// The table of the program we are in, looked for once: some 25 ms, not for the game's own threads.
pub fn table() -> Option<&'static Tables> {
    static TABLES: std::sync::OnceLock<Option<Tables>> = std::sync::OnceLock::new();
    let find = || {
        let program = std::env::current_exe().ok();
        #[cfg(test)]
        let program = std::env::var_os("VISF_TEST_RUNNER").map(std::path::PathBuf::from).or(program);
        let t = program.and_then(|p| std::fs::read(p).ok()).and_then(|p| Tables::find(&p));
        tracing::info!("intimacy/bcpack: table {}", if t.is_some() { "found" } else { "not found: some faces are missing" });
        t
    };
    TABLES.get_or_init(find).as_ref()
}

/// `size` bytes of BC1 blocks from `src`, which may have more at its end. An error for anything that is not whole.
pub fn bc1(src: &[u8], size: usize, t: &Tables) -> Result<Vec<u8>, &'static str> {
    if size == 0 || size % 8 != 0 {
        return Err("not a whole number of blocks");
    }
    let records = lanes(t, size / 8, src)?;
    let mut out = Vec::with_capacity(size);
    let mut history = [Block::default(); HISTORY];
    for (i, s) in records.chunks_exact(LANES).enumerate() {
        let delta = (s[0] >> 1) ^ (s[0] & 1).wrapping_neg();
        // 0 is none, else so many blocks back, and before the first one into the table.
        let from = |r: u8| match usize::from(r) {
            0 => Block::default(),
            r if r <= i => history[(i - r) % HISTORY],
            r => t.blocks[r - i - 1],
        };
        let (ends, dots) = (from(s[1].wrapping_add(delta)).ends, from(s[1]).dots);
        let mut b = Block::default();
        for (k, bits) in ENDS.into_iter().enumerate() {
            let mask = ((1u32 << bits) - 1) as u8;
            let v = s[2 + k];
            let diff = (v >> 1) ^ if v & 1 != 0 { mask } else { 0 };
            b.ends[k] = diff.wrapping_add(ends[k]) & mask;
        }
        for q in 0..4 {
            let v = t.rank[usize::from(s[8 + q])];
            for (k, p) in [0, 1, 4, 5].into_iter().enumerate() {
                let p = (q >> 1) * 8 + (q & 1) * 2 + p;
                b.dots[p] = ((v >> (2 * k) & 3) + dots[p]) & 3;
            }
        }
        history[i % HISTORY] = b;
        let colour = |e: &[u8]| (u16::from(e[0]) << 11 | u16::from(e[1]) << 5 | u16::from(e[2])).to_le_bytes();
        out.extend(colour(&b.ends[..3]));
        out.extend(colour(&b.ends[3..]));
        // In order along the line between both colours, not as BC1 numbers them.
        let bits = (0..16).fold(0u32, |all, p| all | [0, 2, 3, 1][usize::from(b.dots[p])] << (2 * p));
        out.extend(bits.to_le_bytes());
    }
    Ok(out)
}

// The lanes --------------------------------------------------------------------------------------

/// One or two zeros at the end of the state may have been left out.
fn legal_end(x: u32) -> bool {
    [LOW, LOW >> 8, LOW >> 16].contains(&x)
}

const BAD_END: &str = "a lane ends wrong";

#[derive(Clone, Copy, Default)]
struct Lane {
    width: u8,
    /// 0 header, 1 length, 2 second byte of the length, 3 the bytes.
    phase: u8,
    long: bool,
    reset: bool,
    model: u8,
    need: bool,
    latch: Option<u8>,
    out: Option<u8>,
    stalled: bool,
    x: u32,
    left: u32,
}

impl Lane {
    /// Takes the byte that waits and decodes one symbol at most.
    fn step(&mut self, t: &Tables, draining: bool) -> Result<(), &'static str> {
        if self.phase != 3 {
            let Some(b) = self.latch.take() else { return Ok(()) };
            self.need = true;
            match self.phase {
                0 => {
                    // The two bits at the top make the alphabet smaller. No lane is narrower than 4.
                    self.model = (self.width - (b >> 6)) * 16 + (b & 15);
                    self.reset = b & 0x10 != 0;
                    self.long = b & 0x20 != 0;
                    self.left = 0;
                    self.phase = 1;
                }
                1 if self.long => {
                    self.left = b.into();
                    self.phase = 2;
                }
                1 => {
                    self.left = u32::from(b) + 1;
                    self.phase = 3;
                }
                _ => {
                    self.left = (u32::from(b) << 8 | self.left) + 257;
                    self.phase = 3;
                }
            }
            return Ok(());
        }
        let mut x = self.x;
        let mut consumed = false;
        if x < LOW && let Some(b) = self.latch.take() {
            self.left = self.left.wrapping_sub(1);
            x = x << 8 | u32::from(b);
            consumed = true;
        }
        self.need = self.left != 0 && self.latch.is_none();
        if draining {
            // The last symbol is out: only the rest of the bytes, and no new piece.
            if x > LOW {
                return Err(BAD_END);
            }
            self.x = x;
        } else if x > LOW {
            let m = usize::from(self.model);
            let slot = x & 0xFFFF;
            let mut b = usize::from(t.bucket[m][(slot >> 8) as usize]);
            while t.start[m][b + 1] <= slot {
                b += 1;
            }
            // Bucket 0 is symbol 0, whose slot 0 is never used. Another one has 2^(b-1) symbols, all as frequent.
            let (symbol, f, rest) = if b == 0 {
                (0, t.freq[m][0] - 1, slot.wrapping_sub(1))
            } else {
                let (at, f) = (slot - t.start[m][b], t.freq[m][b]);
                ((1 << (b - 1)) + at / f, f, at % f)
            };
            self.x = (x >> 16).wrapping_mul(f).wrapping_add(rest);
            self.out = Some(symbol as u8);
        } else if self.left != 0 || (consumed && x < LOW) {
            self.x = x;
        } else {
            self.phase = 0;
            self.need = self.latch.is_none();
            if self.reset && !legal_end(x) {
                return Err(BAD_END);
            }
            self.x = if self.reset { 0 } else { x };
        }
        Ok(())
    }
}

/// A symbol of each lane for each block. In each round the lanes go in order and take 8 bytes at most between them.
fn lanes(t: &Tables, blocks: usize, src: &[u8]) -> Result<Vec<u8>, &'static str> {
    let mut lanes = WIDTHS.map(|width| Lane { width, need: true, ..Lane::default() });
    let mut records = vec![0; blocks * LANES];
    let mut src = src.iter().copied();
    let (mut at, mut done, mut idle) = (0, 0u32, 0);
    while at < blocks {
        let last = at + 1 == blocks;
        let (mut taken, mut moved) = (0, false);
        for (j, lane) in lanes.iter_mut().enumerate() {
            let bit = 1 << j;
            if !lane.stalled {
                lane.step(t, last && done & bit != 0)?;
            }
            let waiting = lane.out.is_some() && done & bit != 0;
            if lane.need && !waiting && taken < ROUND_BYTES && let Some(b) = src.next() {
                lane.latch = Some(b);
                taken += 1;
            }
            lane.stalled = waiting || (lane.need && lane.latch.is_none());
            if !lane.stalled && let Some(symbol) = lane.out.take() {
                records[at * LANES + j] = symbol;
                done |= bit;
                moved = true;
            }
        }
        if done == (1 << LANES) - 1 && (!last || lanes.iter().all(|l| l.left == 0)) {
            if last && lanes.iter().any(|l| !legal_end(l.x)) {
                return Err(BAD_END);
            }
            at += 1;
            done = 0;
            moved = true;
        }
        // No lane can go on: never forever.
        idle = if taken > 0 || moved { 0 } else { idle + 1 };
        if idle > 3 {
            return Err("it ends early or is damaged");
        }
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table of the right form that is nobody's: the rare symbols all alike, and empty blocks.
    fn table() -> Vec<u8> {
        let mut t = Vec::new();
        for m in 0..MODELS {
            let used = m / 16 + 2;
            let first = (1u32 << 16) + 1 - (1 << (used - 1));
            (0..BUCKETS).for_each(|b| t.extend((if b == 0 { first as u16 } else { u16::from(b < used) }).to_le_bytes()));
        }
        t.extend(0..=255u8);
        t.resize(TABLE, 0);
        t
    }

    #[test]
    fn the_table_is_found_only_when_it_is_whole_and_the_only_one() {
        let t = table();
        let mut program = vec![0; 5_001];
        program.extend(&t);
        assert!(Tables::find(&program).is_some(), "at the very end, and not aligned");
        program.extend([7; 300]);
        program.extend(&t);
        assert!(Tables::find(&program).is_some(), "twice the same");
        let last = program.len() - 1;
        program[last] = 9;
        assert!(Tables::find(&program).is_none(), "two of them");
        assert!(Tables::find(&[]).is_none() && Tables::find(&vec![0; 200_000]).is_none() && Tables::find(&t[1..]).is_none());
        let mut bad = t.clone();
        bad[18 * 40] ^= 1;
        assert!(Tables::find(&bad).is_none());
        let mut bad = t;
        bad[BLOCKS_AT] = 32;
        assert!(Tables::find(&bad).is_none(), "more bits than a colour has");
    }

    #[test]
    fn anything_else_is_refused_and_ends() {
        let t = Tables::parse(&table()).unwrap();
        let mut n = 0x9E37_79B9_7F4A_7C15u64;
        for len in [0, 1, 11, 12, 100, 5_000, 200_000] {
            for fill in 0..12 {
                let src: Vec<u8> = (0..len)
                    .map(|_| {
                        n ^= n << 13;
                        n ^= n >> 7;
                        n ^= n << 17;
                        match fill { 0 => 0, 1 => 255, _ => n as u8 }
                    })
                    .collect();
                assert!(bc1(&src, 262_144, &t).is_err(), "{len} {fill}");
            }
        }
        assert!(bc1(&[0; 64], 0, &t).is_err() && bc1(&[0; 64], 12, &t).is_err());
    }
}
