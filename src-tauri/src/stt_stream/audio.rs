//! PCM16 helpers: resampling, framing and pacing.

use std::time::Duration;

/// Cross-chunk state for [`resample_pcm16_continuing`]: the absolute input
/// position, the previous chunk's final sample, the next output index, and
/// the one boundary output whose right-hand neighbour lives in the NEXT
/// chunk (deferred until that sample exists).
#[derive(Clone, Copy, Debug, Default)]
pub struct ResampleState {
    phase: f64,
    prev_tail: Option<i16>,
    next_i: u64,
    pending: Option<(f32, f32)>,
}

impl ResampleState {
    // Test-only surface, deliberately not gated cfg(test): source pins slice
    // this file at the first test-gate attribute (FA-16 precedent).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn prev_tail(&self) -> Option<i16> {
        self.prev_tail
    }
}

pub(super) fn push_sample(out_bytes: &mut Vec<u8>, sample: f32) {
    let clamped = sample.round().clamp(i16::MIN as f32, i16::MAX as f32) as i16;
    out_bytes.extend_from_slice(&clamped.to_le_bytes());
}

/// Resamples one Chunk of a continuing stream so that per-chunk outputs
/// concatenate to the one-shot resample of the concatenated input (the
/// stateless per-chunk form injected a zero-order-hold discontinuity at
/// every batch boundary instead).
pub fn resample_pcm16_continuing(
    pcm: &[u8],
    from_rate: u32,
    to_rate: u32,
    state: ResampleState,
) -> (Vec<u8>, ResampleState) {
    if pcm.is_empty() || from_rate == to_rate || from_rate == 0 || to_rate == 0 {
        return (pcm.to_vec(), state);
    }
    let n_in = pcm.len() / 2;
    if n_in == 0 {
        return (Vec::new(), state);
    }
    let mut st = state;
    let mut out_bytes = Vec::new();
    let ratio = from_rate as f64 / to_rate as f64;
    let sample_at = |idx: usize| -> f32 {
        let b = &pcm[idx * 2..idx * 2 + 2];
        i16::from_le_bytes([b[0], b[1]]) as f32
    };

    if let Some((left_val, frac)) = st.pending.take() {
        let completed = left_val * (1.0 - frac) + sample_at(0) * frac;
        push_sample(&mut out_bytes, completed);
    }

    let chunk_end = st.phase + n_in as f64;
    loop {
        let i = st.next_i;
        let pos = (i as f64) * ratio;
        if pos >= chunk_end {
            break;
        }
        let left_abs = pos.floor();
        let frac = (pos - left_abs) as f32;
        let local_left = left_abs - st.phase;
        let left_val = if local_left >= 0.0 {
            sample_at(local_left as usize)
        } else {
            st.prev_tail
                .map(|s| s as f32)
                .unwrap_or_else(|| sample_at(0))
        };
        let local_right = local_left + 1.0;
        if local_right < n_in as f64 {
            push_sample(
                &mut out_bytes,
                left_val * (1.0 - frac) + sample_at(local_right as usize) * frac,
            );
        } else if frac == 0.0 {
            push_sample(&mut out_bytes, left_val);
        } else {
            st.pending = Some((left_val, frac));
            st.next_i = i + 1;
            break;
        }
        st.next_i = i + 1;
    }
    st.phase = chunk_end;
    // FS-110: align to the last WHOLE sample -- the literal last two bytes
    // straddle an odd trailing byte and carried garbage into the next
    // chunk's boundary interpolation.
    let whole = pcm.len() & !1;
    let last_bytes = &pcm[whole - 2..whole];
    st.prev_tail = Some(i16::from_le_bytes([last_bytes[0], last_bytes[1]]));
    (out_bytes, st)
}

/// Resamples 16-bit signed linear PCM mono audio between sample rates.
/// The streaming loop threads [`ResampleState`] instead; this one-shot form
/// is the reference implementation the chunked form is pinned against
/// (test-only, deliberately not gated cfg(test) — FA-16 precedent).
#[cfg_attr(not(test), allow(dead_code))]
pub fn resample_pcm16(pcm: &[u8], from_rate: u32, to_rate: u32) -> Vec<u8> {
    if pcm.is_empty() || from_rate == to_rate || from_rate == 0 || to_rate == 0 {
        return pcm.to_vec();
    }
    let n_in = pcm.len() / 2;
    if n_in == 0 {
        return Vec::new();
    }
    let (mut out_bytes, st) =
        resample_pcm16_continuing(pcm, from_rate, to_rate, ResampleState::default());
    if let Some((left_val, _)) = st.pending {
        push_sample(&mut out_bytes, left_val);
    }
    out_bytes
}

/// Merges, splits and pads 16-bit mono PCM into messages inside a
/// provider's `(min, max)` duration bounds.
pub(crate) struct AudioFramer {
    min_bytes: usize,
    max_bytes: usize,
    pending: Vec<u8>,
}

impl AudioFramer {
    pub(crate) fn new(rate: u32, (min_ms, max_ms): (u32, u32)) -> Self {
        let bytes_for = |ms: u32| ((rate as usize * 2 * ms as usize) / 1000) & !1;
        let min_bytes = bytes_for(min_ms).max(2);
        Self {
            min_bytes,
            max_bytes: bytes_for(max_ms).max(min_bytes),
            pending: Vec::new(),
        }
    }

    /// The messages ready to send; a remainder shorter than the minimum waits
    /// for the next chunk.
    pub(crate) fn push(&mut self, pcm: Vec<u8>) -> Vec<Vec<u8>> {
        if self.pending.is_empty() {
            self.pending = pcm;
        } else {
            self.pending.extend_from_slice(&pcm);
        }
        let mut out = Vec::new();
        while self.pending.len() >= self.min_bytes {
            // Whole samples only: an odd byte waits for its other half.
            let n = self.pending.len().min(self.max_bytes) & !1;
            let rest = self.pending.split_off(n);
            out.push(std::mem::replace(&mut self.pending, rest));
        }
        out
    }

    /// The held remainder, padded with silence to the minimum, at finish.
    pub(crate) fn flush(&mut self) -> Option<Vec<u8>> {
        if self.pending.is_empty() {
            return None;
        }
        let mut tail = std::mem::take(&mut self.pending);
        let len = (tail.len() + 1) & !1;
        tail.resize(len.max(self.min_bytes), 0);
        Some(tail)
    }
}

/// Keeps the audio sent no further ahead of the wall clock than `lead`.
pub(crate) struct AudioPacer {
    bytes_per_sec: f64,
    lead: Duration,
    started: Option<tokio::time::Instant>,
    sent_secs: f64,
}

impl AudioPacer {
    pub(crate) fn new(rate: u32, lead: Duration) -> Self {
        Self {
            bytes_per_sec: f64::from(rate.max(1)) * 2.0,
            lead,
            started: None,
            sent_secs: 0.0,
        }
    }

    /// How long to wait before sending `frame_len` more bytes. The clock
    /// starts at the first frame.
    pub(crate) fn delay_before(&mut self, now: tokio::time::Instant, frame_len: usize) -> Duration {
        let started = *self.started.get_or_insert(now);
        let elapsed = now.saturating_duration_since(started).as_secs_f64();
        // Time the audio fell behind the clock is not credit for a later burst.
        self.sent_secs = self.sent_secs.max(elapsed) + frame_len as f64 / self.bytes_per_sec;
        let ahead = self.sent_secs - elapsed - self.lead.as_secs_f64();
        if ahead > 0.0 {
            Duration::from_secs_f64(ahead)
        } else {
            Duration::ZERO
        }
    }
}
