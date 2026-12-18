//! `TranscriptAssembler`: builds final and partial text from provider events.

use super::hub::StreamOutput;
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;

#[derive(Debug, Default, Clone)]
pub struct TranscriptAssembler {
    pub finals: String,
    pub hypothesis: String,
    /// The language that carried most of the final text, not the first one
    /// reported: a mixed Arabic and English take that opens on an English
    /// word is still an Arabic take.
    pub detected_language: Option<String>,
    /// Characters per language (normalised code, first reported spelling).
    language_weights: Vec<(String, String, usize)>,
    /// Final text whose language arrives with a later event (ElevenLabs
    /// reports it in a separate message after each commit).
    unattributed_chars: usize,
}

impl TranscriptAssembler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_final(&mut self, text: &str, language: Option<String>) {
        let chars = text.trim().chars().count();
        self.finals.push_str(text);
        let Some(language) = language.filter(|l| !l.trim().is_empty()) else {
            self.unattributed_chars += chars;
            return;
        };
        let weight = (chars + std::mem::take(&mut self.unattributed_chars)).max(1);
        let key = crate::ai::normalise_language(&language);
        match self.language_weights.iter_mut().find(|(k, _, _)| *k == key) {
            Some(entry) => entry.2 += weight,
            None => self.language_weights.push((key, language, weight)),
        }
        // Ties keep the language reported first.
        let mut best: Option<&(String, String, usize)> = None;
        for entry in &self.language_weights {
            if best.is_none_or(|b| entry.2 > b.2) {
                best = Some(entry);
            }
        }
        self.detected_language = best.map(|(_, spelling, _)| spelling.clone());
    }

    pub fn set_hypothesis(&mut self, text: &str) {
        self.hypothesis.clear();
        self.hypothesis.push_str(text);
    }

    pub fn current_partial_view(&self) -> String {
        // Local cap: 4 000 chars keeps the live partial preview bounded for UX
        // display. This does NOT affect the delivered finish text (F16-07).
        // The LAST 4 000 are kept: the pill shows the latest words, and a view
        // that stopped changing would end the partials the silence auto-stop
        // counts from, cutting a long take while the user is still talking.
        const PARTIAL_CAP: usize = 4000;
        let mut joined = String::with_capacity(self.finals.len() + self.hypothesis.len());
        joined.push_str(&self.finals);
        joined.push_str(&self.hypothesis);
        let count = joined.chars().count();
        if count > PARTIAL_CAP {
            joined.chars().skip(count - PARTIAL_CAP).collect()
        } else {
            joined
        }
    }

    /// FA-16: no production caller remains — only the finish drain delivers,
    /// via `assemble_finish_text`, so the two exits of one take can never
    /// disagree about a pending hypothesis. Tests still use it as a
    /// finals-buffer view. (Kept production-visible on purpose: source-pin
    /// tests slice this file at the first test-gate attribute, and gating
    /// this method would cut the real production region in half.)
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn assemble_final_text(&self) -> String {
        self.finals.trim().to_string()
    }

    pub fn assemble_finish_text(&self) -> String {
        // Build the full concatenation WITHOUT the partial-view cap: the finish
        // text is what the user gets, and it must not silently drop characters
        // at 4 000 (F16-07 — delivered transcripts were truncated while the
        // live preview stayed whole).
        let mut full = String::with_capacity(self.finals.len() + self.hypothesis.len());
        full.push_str(&self.finals);
        full.push_str(&self.hypothesis);
        full.trim().to_string()
    }

    /// F16-26: everything the provider already finalised is still the take's
    /// product when the transport dies mid-take. `None` when nothing was
    /// assembled, so the caller can error out as before. The reason rides on
    /// the output so the delivery can be marked partial end to end.
    pub fn degraded_output(&self, reason: &str) -> Option<StreamOutput> {
        let text = self.assemble_finish_text();
        if text.is_empty() {
            None
        } else {
            Some(StreamOutput {
                text,
                language: self.detected_language.clone(),
                degraded: Some(crate::log::bounded_provider_detail(reason)),
            })
        }
    }
}

/// Hand over what was assembled, or the reason when nothing was (F16-26).
pub(super) fn deliver_degraded(
    backend_id: &str,
    assembler: &Mutex<TranscriptAssembler>,
    finish_tx_slot: &mut Option<oneshot::Sender<Result<StreamOutput, String>>>,
    reason: String,
) {
    let degraded = {
        let assembler = assembler.lock().unwrap_or_else(|e| e.into_inner());
        assembler.degraded_output(&reason)
    };
    let result = match degraded {
        Some(degraded) => {
            crate::log::warn(&format!(
                "{backend_id} degraded delivery: {}",
                crate::log::bounded_provider_detail(&reason)
            ));
            Ok(degraded)
        }
        None => Err(reason),
    };
    if let Some(tx) = finish_tx_slot.take() {
        let _ = tx.send(result);
    }
}

/// A-028: the abort arms of `stt_stream_finish` kill the loop task that owns
/// the take's assembled text. The assembler is shared into the session
/// precisely so this moment can still deliver what the user watched appear:
/// a wedged finish (network half-dead, TCP alive) must cost the tail words,
/// never the whole take. `fallback` is the error shown when nothing was
/// assembled.
pub(super) fn salvage_aborted_assembly(
    assembler: &Arc<Mutex<TranscriptAssembler>>,
    fallback: &str,
) -> Result<StreamOutput, String> {
    let salvaged = {
        let assembler = assembler.lock().unwrap_or_else(|e| e.into_inner());
        assembler.degraded_output(fallback)
    };
    match salvaged {
        Some(out) => {
            crate::log::warn(&format!(
                "stt stream finish: salvaged {} chars from the aborted loop",
                out.text.chars().count()
            ));
            Ok(out)
        }
        None => Err(fallback.to_string()),
    }
}
