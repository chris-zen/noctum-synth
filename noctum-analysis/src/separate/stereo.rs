//! Telling what sits in the middle of the stereo image from what does not.

use crate::stft::{Grid, Stft};

/// How alike the two channels are in each cell: 1 when identical, 0 when one is
/// silent or they are unrelated or opposed.
pub fn similarity(left: &Stft, right: &Stft) -> Grid {
    let mut out = Grid::filled(left.frames, left.bins, 0.0);
    for frame in 0..left.frames {
        let cells = left.frame(frame).iter().zip(right.frame(frame));
        for (value, (left, right)) in out.frame_mut(frame).iter_mut().zip(cells) {
            let power = left.norm_sqr() + right.norm_sqr();
            if power > 0.0 {
                *value = (2.0 * (left * right.conj()).re / power).clamp(0.0, 1.0);
            }
        }
    }
    out
}
