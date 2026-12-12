use std::sync::atomic::AtomicU32;
use std::sync::Arc;

use crate::audio::graph::LimiterData;

use super::util::{db_to_linear, load_f32, store_f32};
use super::{Effect, EffectControl};

/// Brick-wall limiter: input is delayed by `lookahead_frames`; gain envelope
/// reacts to the upcoming peak so reduction lands before the peak emerges.
/// Instant attack, exponential release.
pub struct LimiterEffect {
    ceiling: Arc<AtomicU32>,
    release_ms: Arc<AtomicU32>,
    sample_rate: u32,
    lookahead_frames: usize,
    /// Stereo-interleaved look-ahead delay; both channels share `current_gain`.
    delay_buf: Box<[f32]>,
    delay_pos: usize,
    peaks: PeakWindow,
    current_gain: f32,
    /// Min gain during the last block (1.0 = no limiting).
    pub gr_lin: Arc<AtomicU32>,
}

/// Leaves [n, 2n) mirror delay slots. Updating one path bounds the work
/// per frame even for descending peaks, without rounding n to a power of two.
struct PeakWindow(Box<[f32]>);

impl PeakWindow {
    fn new(n: usize) -> Self {
        Self(vec![0.0; 2 * n].into_boxed_slice())
    }

    #[inline]
    fn replace(&mut self, slot: usize, value: f32) -> f32 {
        let tree = &mut self.0;
        let mut i = tree.len() / 2 + slot;
        // The original scan ignored NaNs, including in a one-frame window.
        tree[i] = value.max(0.0);
        while i > 1 {
            i /= 2;
            let peak = tree[2 * i].max(tree[2 * i + 1]);
            if peak == tree[i] {
                break;
            }
            tree[i] = peak;
        }
        tree[1]
    }
}

impl LimiterEffect {
    pub fn new(d: LimiterData, sample_rate: u32) -> (Self, EffectControl, Arc<AtomicU32>) {
        let lookahead_frames =
            ((d.lookahead_ms.max(0.1) * sample_rate as f32 / 1000.0) as usize).max(1);
        let ceiling_lin = db_to_linear(d.ceiling_db).max(1e-6);
        let ceiling = Arc::new(AtomicU32::new(ceiling_lin.to_bits()));
        let release_ms = Arc::new(AtomicU32::new(d.release_ms.max(0.1).to_bits()));
        let gr_lin = Arc::new(AtomicU32::new(1.0f32.to_bits()));
        let control = EffectControl::Limiter {
            ceiling: ceiling.clone(),
            release_ms: release_ms.clone(),
        };
        (
            Self {
                ceiling,
                release_ms,
                sample_rate,
                lookahead_frames,
                delay_buf: vec![0.0; lookahead_frames * 2].into_boxed_slice(),
                delay_pos: 0,
                peaks: PeakWindow::new(lookahead_frames),
                current_gain: 1.0,
                gr_lin: gr_lin.clone(),
            },
            control,
            gr_lin,
        )
    }

    pub fn from_state(
        ceiling: Arc<AtomicU32>,
        release_ms: Arc<AtomicU32>,
        lookahead_frames: usize,
        sample_rate: u32,
        gr_lin: Arc<AtomicU32>,
    ) -> Self {
        Self {
            ceiling,
            release_ms,
            sample_rate,
            lookahead_frames,
            delay_buf: vec![0.0; lookahead_frames * 2].into_boxed_slice(),
            delay_pos: 0,
            peaks: PeakWindow::new(lookahead_frames),
            current_gain: 1.0,
            gr_lin,
        }
    }
}

impl Effect for LimiterEffect {
    fn process(&mut self, samples: &mut [f32], frames: usize) {
        let ceiling = load_f32(&self.ceiling).max(1e-6);
        let release_ms = load_f32(&self.release_ms).max(0.1);
        let release_coeff = 1.0 - (-1.0 / (release_ms * 0.001 * self.sample_rate as f32)).exp();

        let lookahead = self.lookahead_frames;
        let stereo = &mut samples[..frames * 2];
        let mut block_min_gr = 1.0f32;
        for f in 0..frames {
            let l_in = stereo[f * 2];
            let r_in = stereo[f * 2 + 1];

            // Read the emerging (oldest) sample, then overwrite that slot.
            let l_out = self.delay_buf[self.delay_pos * 2];
            let r_out = self.delay_buf[self.delay_pos * 2 + 1];
            self.delay_buf[self.delay_pos * 2] = l_in;
            self.delay_buf[self.delay_pos * 2 + 1] = r_in;
            let peak = self.peaks.replace(self.delay_pos, l_in.abs().max(r_in.abs()));
            self.delay_pos = if self.delay_pos + 1 == lookahead {
                0
            } else {
                self.delay_pos + 1
            };

            let target = if peak > ceiling { ceiling / peak } else { 1.0 };
            if target < self.current_gain {
                self.current_gain = target;
            } else {
                self.current_gain += (target - self.current_gain) * release_coeff;
            }

            if self.current_gain < block_min_gr {
                block_min_gr = self.current_gain;
            }
            stereo[f * 2] = l_out * self.current_gain;
            stereo[f * 2 + 1] = r_out * self.current_gain;
        }
        store_f32(&self.gr_lin, block_min_gr);
    }

    fn latency_frames(&self) -> usize {
        self.lookahead_frames
    }
}

#[cfg(test)]
mod tests {
    use super::PeakWindow;

    #[test]
    fn peak_matches_full_scan_across_wraps_and_ties() {
        for n in [1, 2, 3, 17, 240, 1024] {
            let mut peaks = PeakWindow::new(n);
            let mut window = vec![0.0_f32; n];
            for i in 0..6 * n {
                let slot = i % n;
                let value = match i / n {
                    0 => slot as f32,
                    1 => (n - slot) as f32,
                    2 => 0.5,
                    3 => f32::NAN,
                    4 => ((i * 73) % 101) as f32,
                    _ => 0.0,
                };
                window[slot] = value;
                let expected = window.iter().copied().fold(0.0_f32, f32::max);
                assert_eq!(peaks.replace(slot, value), expected);
            }
        }
    }
}
