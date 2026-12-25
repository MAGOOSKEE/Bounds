//! Pictures in another size, every pixel the mean of those it stands for. (The settings window's own scaling leaves
//! pixels out, which makes small writing in a picture hard to read.)

/// For each new pixel along a side: the first old one it covers, and how much of each from there on, in 256ths.
fn shares(from: usize, to: usize) -> Vec<(usize, Vec<u32>)> {
    let one = from as f32 / to as f32;
    (0..to)
        .map(|i| {
            let (a, b) = (i as f32 * one, ((i + 1) as f32 * one).min(from as f32));
            let (first, last) = ((a as usize).min(from - 1), (b.ceil() as usize).clamp(a as usize + 1, from.max(a as usize + 1)));
            let mut parts: Vec<u32> = (first..last.min(from).max(first + 1)).map(|j| ((b.min(j as f32 + 1.0) - a.max(j as f32)).max(0.0) / (b - a) * 256.0).round() as u32).collect();
            // (They add up to one whole: what rounding took or gave goes to the largest.)
            let sum: u32 = parts.iter().sum();
            if let Some(most) = parts.iter_mut().max() {
                *most = (*most + 256).saturating_sub(sum);
            }
            (first, parts)
        })
        .collect()
}

/// `old` has `n` bytes per pixel (3 or 4) and is `from` (width, height) pixels large. Empty if the numbers do not fit.
pub fn scaled(old: &[u8], n: usize, from: (u32, u32), to: (u32, u32)) -> Vec<u8> {
    let ((fw, fh), (w, h)) = ((from.0 as usize, from.1 as usize), (to.0 as usize, to.1 as usize));
    if fw * fh * n == 0 || w * h == 0 || old.len() < fw * fh * n {
        return vec![];
    }
    let (across, down) = (shares(fw, w), shares(fh, h));
    // First every line in its new width...
    let mut lines = vec![0u32; w * fh * n];
    for (line, out) in old.chunks_exact(fw * n).zip(lines.chunks_exact_mut(w * n)) {
        for ((first, parts), px) in across.iter().zip(out.chunks_exact_mut(n)) {
            for (k, c) in parts.iter().zip(line[first * n..].chunks_exact(n)) {
                for (sum, v) in px.iter_mut().zip(c) {
                    *sum += k * *v as u32;
                }
            }
        }
    }
    // ...then those lines into the new ones.
    let mut out = Vec::with_capacity(w * h * n);
    let mut sums = vec![0u32; w * n];
    for (first, parts) in &down {
        sums.fill(0x8000);
        for (k, line) in parts.iter().zip(lines[first * w * n..].chunks_exact(w * n)) {
            for (sum, v) in sums.iter_mut().zip(line) {
                *sum += k * v;
            }
        }
        out.extend(sums.iter().map(|s| (s >> 16) as u8));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_are_means() {
        // Two by two pixels of three bytes become one.
        let old = [0, 10, 255, 100, 10, 255, 0, 30, 255, 100, 30, 255];
        assert_eq!(scaled(&old, 3, (2, 2), (1, 1)), vec![50, 20, 255]);
        assert_eq!(scaled(&old, 3, (2, 2), (2, 2)), old.to_vec());
    }

    #[test]
    fn one_colour_stays_that_colour_in_every_size() {
        for (from, to) in [((640, 360), (471, 265)), ((7, 5), (20, 9)), ((3, 3), (1, 7)), ((1, 1), (4, 4))] {
            let old = [9u8, 120, 255, 77].repeat((from.0 * from.1) as usize);
            let new = scaled(&old, 4, from, to);
            assert_eq!(new.len(), (to.0 * to.1 * 4) as usize);
            assert!(new.chunks(4).all(|p| p == [9, 120, 255, 77]), "{from:?} {to:?}");
        }
    }

    #[test]
    fn numbers_that_do_not_fit_give_nothing() {
        assert!(scaled(&[1, 2, 3], 3, (2, 2), (1, 1)).is_empty());
        assert!(scaled(&[1, 2, 3], 3, (1, 1), (0, 1)).is_empty());
    }
}
