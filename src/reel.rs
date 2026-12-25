//! The demonstration recordings inside the settings program. The build script packs each GIF in
//! `assets/demos` into a reel: the same pictures and times, less than half the size. A picture is one byte
//! per pixel (a colour of the recording's own list, or `SAME`: as in the picture before), and every
//! `BLOCK` pictures are compressed together with the compressor that comes with Windows.
//! (Also part of the build script, so it uses nothing but the standard library and Windows.)
use std::ffi::c_void;

const LZMS: u32 = 5;
const BLOCK: usize = 24;
const SAME: u8 = 255;

#[link(name = "cabinet")]
unsafe extern "system" {
    fn CreateCompressor(algorithm: u32, routines: *const c_void, handle: *mut *mut c_void) -> i32;
    fn Compress(handle: *mut c_void, data: *const u8, size: usize, out: *mut u8, room: usize, used: *mut usize) -> i32;
    fn CloseCompressor(handle: *mut c_void) -> i32;
    fn CreateDecompressor(algorithm: u32, routines: *const c_void, handle: *mut *mut c_void) -> i32;
    fn Decompress(handle: *mut c_void, data: *const u8, size: usize, out: *mut u8, room: usize, used: *mut usize) -> i32;
    fn CloseDecompressor(handle: *mut c_void) -> i32;
}

fn compress(data: &[u8]) -> Option<Vec<u8>> {
    unsafe {
        let mut h = std::ptr::null_mut();
        if CreateCompressor(LZMS, std::ptr::null(), &mut h) == 0 {
            return None;
        }
        let mut n = 0;
        // (The first call only says how much room it needs.)
        Compress(h, data.as_ptr(), data.len(), std::ptr::null_mut(), 0, &mut n);
        let mut out = vec![0; n];
        let ok = Compress(h, data.as_ptr(), data.len(), out.as_mut_ptr(), out.len(), &mut n);
        CloseCompressor(h);
        out.truncate(n);
        (ok != 0).then_some(out)
    }
}

fn decompress(data: &[u8], size: usize) -> Option<Vec<u8>> {
    unsafe {
        let mut h = std::ptr::null_mut();
        if CreateDecompressor(LZMS, std::ptr::null(), &mut h) == 0 {
            return None;
        }
        let (mut out, mut n) = (vec![0; size], 0);
        let ok = Decompress(h, data.as_ptr(), data.len(), out.as_mut_ptr(), size, &mut n);
        CloseDecompressor(h);
        (ok != 0 && n == size).then_some(out)
    }
}

/// Pack a recording: its pictures (RGB, `w` x `h`) with how long each is shown, in milliseconds.
/// `once`: it plays once and stays on its last picture. None if it has more than 255 colours.
pub fn pack(w: u16, h: u16, once: bool, frames: &[(Vec<[u8; 3]>, u16)]) -> Option<Vec<u8>> {
    let mut place = std::collections::HashMap::new();
    let mut colours: Vec<[u8; 3]> = vec![];
    let mut pictures: Vec<Vec<u8>> = vec![];
    for (f, (px, _)) in frames.iter().enumerate() {
        let mut picture = Vec::with_capacity(px.len());
        let before = f.checked_sub(1).map(|b| (&frames[b].0, &pictures[b]));
        let mut last = None;
        for (i, c) in px.iter().enumerate() {
            // (Most pixels are the same as in the picture before, or as the one beside them.)
            let n = match (before, last) {
                (Some((old, numbers)), _) if old.get(i) == Some(c) => numbers[i],
                (_, Some((same, n))) if same == *c => n,
                _ => *place.entry(*c).or_insert_with(|| {
                    colours.push(*c);
                    (colours.len() - 1).min(255) as u8
                }),
            };
            last = Some((*c, n));
            picture.push(n);
        }
        pictures.push(picture);
    }
    if colours.len() > SAME as usize || frames.iter().any(|(p, _)| p.len() != w as usize * h as usize) {
        return None;
    }
    let mut out = vec![];
    for v in [w, h, once as u16, frames.len() as u16, colours.len() as u16] {
        out.extend(v.to_le_bytes());
    }
    out.extend(colours.concat());
    frames.iter().for_each(|(_, ms)| out.extend(ms.to_le_bytes()));
    for start in (0..pictures.len()).step_by(BLOCK) {
        let mut raw = vec![];
        for i in start..(start + BLOCK).min(pictures.len()) {
            match i.checked_sub(1) {
                Some(before) => raw.extend(pictures[i].iter().zip(&pictures[before]).map(|(a, b)| if a == b { SAME } else { *a })),
                None => raw.extend(&pictures[i]),
            }
        }
        let packed = compress(&raw)?;
        out.extend((packed.len() as u32).to_le_bytes());
        out.extend(packed);
    }
    Some(out)
}

/// Plays a reel, unpacking one block at a time.
pub struct Reel {
    data: &'static [u8],
    pub w: usize,
    pub h: usize,
    pub once: bool,
    pub count: usize,
    colours: Vec<[u8; 3]>,
    times: Vec<u16>,
    /// Where the first block starts, and the next one.
    first: usize,
    next: usize,
    block: Vec<u8>,
    /// The number of the next picture.
    pub at: usize,
    /// The picture as it is now, RGBA.
    pub picture: Vec<u8>,
}

impl Reel {
    pub fn new(data: &'static [u8]) -> Option<Reel> {
        let n = |i: usize| data.get(i * 2..i * 2 + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize);
        let (w, h, once, count, colours) = (n(0)?, n(1)?, n(2)? != 0, n(3)?, n(4)?);
        let list = data.get(10..10 + colours * 3)?;
        let times = data.get(10 + list.len()..10 + list.len() + count * 2)?;
        let first = 10 + list.len() + times.len();
        Some(Reel {
            data, w, h, once, count, first,
            colours: list.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(),
            times: times.chunks_exact(2).map(|t| u16::from_le_bytes([t[0], t[1]])).collect(),
            next: first,
            block: vec![],
            at: 0,
            picture: vec![255; w * h * 4],
        })
    }

    pub fn rewind(&mut self) {
        (self.at, self.next) = (0, self.first);
    }

    /// Go to the next picture and say how long to show it, in milliseconds. None after the last one.
    pub fn step(&mut self) -> Option<u64> {
        let ms = *self.times.get(self.at)?;
        let size = self.w * self.h;
        let i = self.at % BLOCK;
        if i == 0 {
            let len = u32::from_le_bytes(self.data.get(self.next..self.next + 4)?.try_into().ok()?) as usize;
            let packed = self.data.get(self.next + 4..self.next + 4 + len)?;
            self.block = decompress(packed, size * BLOCK.min(self.count - self.at))?;
            self.next += 4 + len;
        }
        for (px, c) in self.picture.chunks_exact_mut(4).zip(&self.block[i * size..(i + 1) * size]) {
            if let Some(c) = self.colours.get(*c as usize) {
                px[..3].copy_from_slice(c);
            }
        }
        self.at += 1;
        Some(ms as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reel_shows_what_was_recorded() {
        // 60 pictures of a small square crossing a plain background: more than two blocks.
        let frames: Vec<(Vec<[u8; 3]>, u16)> = (0..60u16).map(|f| {
            let px = (0..40 * 30u16).map(|i| if (i % 40).abs_diff(f % 40) < 4 && i / 40 < 9 { [200, f as u8, 7] } else { [1, 2, 3] }).collect();
            (px, 40 + f)
        }).collect();
        let packed = pack(40, 30, true, &frames).unwrap();
        assert!(packed.len() < 40 * 30 * 20);
        let mut r = Reel::new(packed.leak()).unwrap();
        assert_eq!((r.w, r.h, r.once, r.count), (40, 30, true, 60));
        for _ in 0..2 {
            for (px, ms) in &frames {
                assert_eq!(r.step(), Some(*ms as u64));
                assert!(r.picture.chunks_exact(4).zip(px).all(|(a, b)| a[..3] == b[..] && a[3] == 255));
            }
            assert_eq!(r.step(), None);
            r.rewind();
        }
        // Too many colours for one byte each.
        let many = (0..300u32).map(|i| [i as u8, (i >> 8) as u8, 0]).collect();
        assert!(pack(20, 15, false, &[(many, 10)]).is_none());
    }
}
