//! The config data model: sections, defaults and the schema version.

use super::recents::RecentItem;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct General {
    pub locale: String,
    pub theme: String,
    pub ui_scale: f64,
    pub autostart: bool,
    pub auto_paste: bool,
    /// Press one Enter keystroke into the target window after a successful
    /// paste/typing delivery. Plain bool, always defaulted false -- no
    /// migration flag needed because the default never changed.
    pub auto_enter: bool,
    /// Keep finished takes in Recent. Off, nothing dictated is written to disk.
    pub save_recents: bool,
    pub widget_x: Option<f64>,
    pub widget_y: Option<f64>,
    /// `"logical"` after a one-shot migrate. Empty or `"physical"` means on-disk
    /// values were saved as physical pixels (pre-O-18).
    pub widget_position_space: String,
    /// Kill switch: when true, skip logical conversion (old physical-save path).
    pub physical_widget_coords: bool,
    /// False on any config written before the Interface size control existed.
    /// See the one-shot bump in `Settings::new`.
    pub ui_scale_migrated: bool,
    /// False on any config written before paste-into-the-active-app became the
    /// default. Those files store `autoPaste: false` because that used to be
    /// `Default`, not because the user turned it off. See `Settings::new`.
    pub auto_paste_migrated: bool,
}

impl Default for General {
    fn default() -> Self {
        Self {
            locale: "en".into(),
            theme: "dark".into(),
            ui_scale: 1.0,
            autostart: false,
            auto_paste: true,
            auto_enter: false,
            save_recents: true,
            widget_x: None,
            widget_y: None,
            widget_position_space: String::new(),
            physical_widget_coords: false,
            // False, not true: a config written before this field existed
            // deserialises the missing key to this default, and that is
            // exactly the case the migration in `Settings::new` must catch.
            // A fresh install has no file at all, so it never reaches that
            // branch and simply starts at the new default size.
            ui_scale_migrated: false,
            auto_paste_migrated: false,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Ai {
    pub stt_provider: String,
    pub stt_base_url: String,
    /// Zeroizing (F4-04): the decrypted key is cloned into every `Config`
    /// snapshot; the wrapper zeroes each dropped copy instead of leaving it
    /// recoverable from freed heap in a crash dump. Serialization is the
    /// same plain string as before (sealed blob / sentinel / empty).
    pub stt_api_key: Zeroizing<String>,
    pub stt_model: String,
    pub text_provider: String,
    pub text_base_url: String,
    pub text_api_key: Zeroizing<String>,
    pub text_model: String,
}

/// F-40: `Zeroizing<String>` forwards Debug to the plain string, so a derived
/// Debug on `Ai` (and on `Config`, which holds it) printed both keys in any
/// `{:?}`. The keys are shown only as set or empty.
impl std::fmt::Debug for Ai {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ai")
            .field("stt_provider", &self.stt_provider)
            .field("stt_base_url", &self.stt_base_url)
            .field("stt_api_key", &redacted_key(&self.stt_api_key))
            .field("stt_model", &self.stt_model)
            .field("text_provider", &self.text_provider)
            .field("text_base_url", &self.text_base_url)
            .field("text_api_key", &redacted_key(&self.text_api_key))
            .field("text_model", &self.text_model)
            .finish()
    }
}

/// What Debug output shows in place of an API key (F-40).
pub(crate) fn redacted_key(key: &str) -> &'static str {
    if key.is_empty() {
        "<empty>"
    } else {
        "<redacted>"
    }
}

/// The Groq models of a fresh install, so a pasted key is all it takes to
/// dictate. They match the Groq presets in `src/core/providers.js`.
pub(super) const DEFAULT_STT_MODEL: &str = "whisper-large-v3-turbo";

pub(super) const DEFAULT_TEXT_MODEL: &str = "openai/gpt-oss-120b";

impl Default for Ai {
    fn default() -> Self {
        Self {
            stt_provider: "groq".into(),
            stt_base_url: "https://api.groq.com/openai/v1".into(),
            stt_api_key: Zeroizing::new(String::new()),
            stt_model: DEFAULT_STT_MODEL.into(),
            text_provider: "groq".into(),
            text_base_url: "https://api.groq.com/openai/v1".into(),
            text_api_key: Zeroizing::new(String::new()),
            text_model: DEFAULT_TEXT_MODEL.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Voice {
    pub default_lang: String,
    pub default_mode: String,
    pub recording_mode: String,
    pub hotkey: String,
    pub auto_copy: bool,
    /// Kill switch: when true, the widget always announces "Copied".
    pub legacy_copied_announcement: bool,
    /// Whether `auto` language detection runs the second, forced-language STT
    /// pass. On by default; the two-pass run doubles the STT cost, so a user
    /// willing to trust Whisper's one-shot detection can turn it off.
    #[serde(default = "default_true")]
    pub two_pass_auto: bool,
    /// Whether a take auto-stops after the configured silence.
    #[serde(default = "default_true")]
    pub auto_stop_enabled: bool,
    /// Seconds of continuous silence that end a take. Clamped to
    /// `MIN_AUTO_STOP_SECONDS..=MAX_AUTO_STOP_SECONDS` on every path that
    /// produces a Config (file load and settings save).
    #[serde(default = "default_auto_stop_seconds")]
    pub auto_stop_seconds: u32,
    /// Soniox endpoint-detection profile: `"dictation"` (PTT, official default)
    /// or `"live"` (faster turn-taking). Unknown values load as dictation.
    #[serde(default = "default_endpoint_profile")]
    pub stt_endpoint_profile: String,
    /// Terms the speech provider should expect (names, product and technical
    /// words spoken inside Arabic). Sent to Soniox as `context.terms`.
    /// Normalized by `normalize_vocabulary` on load and save.
    /// Empty by default: Soniox bills the whole list on every take.
    #[serde(default)]
    pub stt_vocabulary: Vec<String>,
    /// Feature A: a writing style per app. Off by default.
    #[serde(default)]
    pub app_styles_enabled: bool,
    /// Feature A: the rules, first match wins. A rule that does not parse is
    /// dropped alone (`lenient_rules`); `normalize_app_rules` cleans the rest.
    #[serde(
        default = "crate::app_style::default_rules",
        deserialize_with = "crate::app_style::lenient_rules"
    )]
    pub app_rules: Vec<crate::app_style::AppRule>,
    /// Feature B: the user's "wrong -> right" rules, applied to every take
    /// after speech-to-text. A rule that does not parse is dropped alone;
    /// `normalize_replacements` cleans the rest.
    #[serde(default, deserialize_with = "crate::replace::lenient_replacements")]
    pub replacements: Vec<crate::replace::Replacement>,
    /// Feature B: ى/ي and ة/ه match each other in a rule.
    #[serde(default = "default_true")]
    pub replace_loose_letters: bool,
    /// Feature B: an Arabic rule also matches after a joined و ف ب ل ك or ال.
    #[serde(default)]
    pub replace_arabic_prefixes: bool,
    /// Feature B: pairs from the "Correct" button seen once so far; a pair
    /// seen twice becomes a rule. Words from dictated text, so Clear recents
    /// empties it and the .bak copy and the other webviews never get it.
    #[serde(default, deserialize_with = "crate::learn::lenient_pending")]
    pub pending_corrections: Vec<crate::learn::PendingCorrection>,
    /// Feature B (6.4): also give the text model the vocabulary, as a
    /// spelling reference. Off by default: every rewrite then pays for it.
    #[serde(default)]
    pub vocabulary_to_text_model: bool,
    /// Feature B (6.5): how many takes used each term (key: the term in
    /// lower case). The list keeps the user's order; the providers get it
    /// most-used first (`vocabulary_by_usage`), so a provider that reads
    /// only the first 50 or 100 terms reads the ones that matter.
    #[serde(default)]
    pub vocabulary_usage: std::collections::BTreeMap<String, u32>,
    /// Feature B (6.7, experimental): after a paste, read the target field
    /// for up to 30 s and learn from the user's edit there. Off by default.
    #[serde(default)]
    pub auto_learn: bool,
    /// Feature C (experimental): the command shortcut. Empty means off.
    #[serde(default)]
    pub command_hotkey: String,
}

/// Serde default for a field that must be true when absent from an old config.
pub(super) fn default_true() -> bool {
    true
}

pub(super) fn default_auto_stop_seconds() -> u32 {
    5
}

pub(super) fn default_endpoint_profile() -> String {
    "dictation".into()
}

/// The push-to-talk shortcut of a fresh install. Ctrl + Alt + Space, the
/// previous default, is owned by other desktop apps on many machines (F-68),
/// so push-to-talk was dead on first run there.
pub const DEFAULT_HOTKEY: &str = "Win + Alt + Space";

/// The defaults the app may swap between on its own when the one in use is
/// taken by another program, in order of preference. A shortcut the user
/// picked is never on this list and is never replaced.
pub const DEFAULT_HOTKEY_CHAIN: [&str; 3] = [
    DEFAULT_HOTKEY,
    "Ctrl + Alt + Space",
    "Ctrl + Alt + Backquote",
];

impl Default for Voice {
    fn default() -> Self {
        Self {
            default_lang: "auto".into(),
            default_mode: "raw".into(),
            recording_mode: "hold".into(),
            hotkey: DEFAULT_HOTKEY.into(),
            auto_copy: false,
            legacy_copied_announcement: false,
            two_pass_auto: true,
            auto_stop_enabled: true,
            auto_stop_seconds: 5,
            stt_endpoint_profile: "dictation".into(),
            stt_vocabulary: Vec::new(),
            app_styles_enabled: false,
            app_rules: crate::app_style::default_rules(),
            replacements: Vec::new(),
            replace_loose_letters: true,
            replace_arabic_prefixes: false,
            pending_corrections: Vec::new(),
            vocabulary_to_text_model: false,
            vocabulary_usage: std::collections::BTreeMap::new(),
            auto_learn: false,
            command_hotkey: String::new(),
        }
    }
}

/// M29: the version of the stored settings layout. Raise it with every
/// change that needs a stored file upgraded, and add that upgrade as one
/// step in [`migrate_raw`].
pub const CONFIG_SCHEMA_VERSION: u32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    /// Always [`CONFIG_SCHEMA_VERSION`] in memory; the stored value only
    /// tells [`migrate_raw`] which upgrades a file still needs.
    pub schema_version: u32,
    pub general: General,
    pub ai: Ai,
    pub voice: Voice,
    pub recents: Vec<RecentItem>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            general: General::default(),
            ai: Ai::default(),
            voice: Voice::default(),
            recents: Vec::new(),
        }
    }
}

pub fn defaults() -> Config {
    let mut cfg = Config::default();
    // `General::default` keeps these flags false so a *missing* key in an old
    // file still looks unmigrated. A brand-new config (no file, or Reset) is
    // already at the current product defaults, so the flags must be true or
    // the next launch would treat a deliberate choice as "old default" and
    // bump it. Both one-shot migrations get the same treatment: autoPaste's
    // false would be reverted to true, and uiScale's 1.0 would be re-bumped
    // (a no-op here only because the default already is 1.0).
    cfg.general.auto_paste_migrated = true;
    cfg.general.ui_scale_migrated = true;
    cfg
}
