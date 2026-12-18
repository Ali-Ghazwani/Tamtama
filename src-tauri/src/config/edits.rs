//! `Settings` edits to Recent and the vocabulary.

use super::disk::purge_leftover_copies;
use super::model::Config;
use super::recents::clip_chars;
use super::recents::sanitize_recents;
use super::recents::RecentItem;
use super::recents::MAX_RECENT_CHARS;
use super::vocabulary::count_vocabulary_usage;
use super::vocabulary::normalize_vocabulary;
use super::Settings;

impl Settings {
    pub fn clear_recents(&self) -> Result<Config, String> {
        // Empties the recent list and writes it to disk, leaving every other
        // setting -- including any stored (DPAPI-sealed) API key -- intact. The
        // only other path that clears recents ("Reset to defaults") also wipes
        // the keys, so purging dictated text must not cost the user their
        // credentials.
        let next = self.save(serde_json::json!({
            "recents": [],
            "voice": { "pendingCorrections": [] },
        }))?;
        let _guard = self.write_tx.lock().unwrap_or_else(|e| e.into_inner());
        purge_leftover_copies(&self.path);
        Ok(next)
    }

    /// Persists one completed take as the newest recent, in Rust (HSA-009).
    ///
    /// The control panel used to write this from the
    /// `tamtama://transcription-completed` broadcast, which any webview can
    /// fire -- a forged event laundered attacker-chosen text into config.json
    /// through the panel's legitimate `recents` grant. The write now happens
    /// at the single Rust emit site, where the payload is the pipeline's own
    /// `VoiceResult` and not webview input.
    ///
    /// Deliberately not `save({"recents": ...})`: that would snapshot the list
    /// outside `write_tx`, so a Clear landing in between would be overwritten
    /// wholesale by the stale snapshot instead of losing a single take. The
    /// read-modify-write happens under the lock, and the F16-10 unread-config
    /// gate from `save_with` applies here too.
    pub fn append_recent(&self, item: RecentItem) -> Result<(), String> {
        self.refuse_while_unread()?;
        let _guard = self.write_tx.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = self.get();
        count_vocabulary_usage(&mut next.voice, &item.transcript);
        let mut items = vec![item];
        items.extend(next.recents);
        next.recents = sanitize_recents(items);
        let sealed = self
            .sealed
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        self.save_to_disk(&next, &sealed)?;
        *self.current.write().unwrap_or_else(|e| e.into_inner()) = next;
        Ok(())
    }

    /// Replaces the displayed `text` of one recent (the user fixed it inside
    /// Tamtama). `transcript` and every other item stay as they were. The
    /// text is trimmed and clipped to the per-item cap; unknown ids and blank
    /// text are errors and persist nothing. Read-modify-write under
    /// `write_tx`, like `append_recent`, so a take landing at the same moment
    /// is not overwritten by a stale snapshot.
    /// Feature B (6.7): counts pairs learned outside Tamtama and returns the
    /// rules they completed. Under `write_tx`, like a Correct.
    pub fn learn_pairs(
        &self,
        pairs: Vec<(String, String)>,
    ) -> Result<Vec<crate::replace::Replacement>, String> {
        self.refuse_while_unread()?;
        let _guard = self.write_tx.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = self.get();
        let voice = &mut next.voice;
        let learned = crate::learn::record(
            &mut voice.pending_corrections,
            &mut voice.replacements,
            pairs,
        );
        voice.replacements =
            crate::replace::normalize_replacements(std::mem::take(&mut voice.replacements));
        self.commit_locked(next)?;
        Ok(learned)
    }

    /// Feature B: also counts the words the user changed (`learn`) and
    /// returns the rules this correction completed, for the Undo toast.
    pub fn correct_recent(
        &self,
        id: &str,
        text: &str,
    ) -> Result<Vec<crate::replace::Replacement>, String> {
        self.refuse_while_unread()?;
        let text = text.trim();
        if text.is_empty() {
            return Err("The corrected text is empty.".into());
        }
        let _guard = self.write_tx.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = self.get();
        let item = next
            .recents
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| "That recent take no longer exists.".to_string())?;
        // Feature C: a command result is not a transcript; nothing to learn.
        if item.mode == crate::command::COMMAND_MODE {
            return Err(crate::command::NOT_CORRECTABLE.into());
        }
        let pairs = crate::learn::correction_pairs(&item.text, text, &item.transcript);
        item.text = clip_chars(text, MAX_RECENT_CHARS);
        let voice = &mut next.voice;
        let learned = crate::learn::record(
            &mut voice.pending_corrections,
            &mut voice.replacements,
            pairs,
        );
        voice.replacements =
            crate::replace::normalize_replacements(std::mem::take(&mut voice.replacements));
        self.commit_locked(next)?;
        Ok(learned)
    }

    /// Appends `terms` to `voice.sttVocabulary` (normalized: trimmed,
    /// case-insensitive dedupe, count and character caps) and returns the
    /// terms that are now stored and were not before. An empty result means
    /// nothing changed and nothing was written (already known, or the list is
    /// full). Read-modify-write under `write_tx`, so it cannot race another
    /// settings save into a lost update.
    pub fn add_vocabulary_terms(&self, terms: Vec<String>) -> Result<Vec<String>, String> {
        self.refuse_while_unread()?;
        let _guard = self.write_tx.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = self.get();
        let known: std::collections::HashSet<String> = next
            .voice
            .stt_vocabulary
            .iter()
            .map(|t| t.to_lowercase())
            .collect();
        let mut combined = next.voice.stt_vocabulary.clone();
        combined.extend(terms);
        let normalized = normalize_vocabulary(combined);
        let added: Vec<String> = normalized
            .iter()
            .filter(|t| !known.contains(&t.to_lowercase()))
            .cloned()
            .collect();
        if added.is_empty() {
            return Ok(added);
        }
        next.voice.stt_vocabulary = normalized;
        self.commit_locked(next)?;
        Ok(added)
    }
}
