//! Loading a config tolerantly: migration, clamping and legacy keys.

use super::model::Config;
use super::model::General;
use super::model::CONFIG_SCHEMA_VERSION;
use super::recents::RecentItem;
use super::vocabulary::normalize_vocabulary;
use super::vocabulary::prune_vocabulary_usage;

/// F16-10: the read-failure warning's stable prefix. `save_with` refuses
/// writes while a warning with this prefix is undelivered: the in-memory
/// config is `defaults()` and the file on disk is still the user's unopened
/// settings. A lossy parse (dropped fields, a reset base URL) is NOT this
/// case -- that file WAS read and its saves are legitimate.
pub(super) const READ_FAILURE_WARNING_PREFIX: &str = "Config could not be read";

/// B2: the parse-failure warning's stable prefix. Same situation as above: the
/// in-memory config is `defaults()` while the file on disk still holds the
/// user's settings and sealed keys, so writes are refused until the user
/// acknowledges the warning.
pub(super) const PARSE_FAILURE_WARNING_PREFIX: &str = "Config could not be parsed";

/// Maps the pre-1.0 theme vocabulary onto the names the Appearance tiles use.
/// Stored configs may still hold "night"/"warm"; the tiles compare by exact
/// equality, so without this an upgraded install shows no theme selected.
pub(super) fn migrate_theme(theme: &str) -> String {
    match theme {
        "night" => "dark".to_string(),
        "warm" => "light".to_string(),
        "system" | "light" | "dark" => theme.to_string(),
        _ => "dark".to_string(),
    }
}

/// Deserialises `raw` into `Config` one leaf at a time.
///
/// `#[serde(default)]` already covers *missing* fields. What it does not cover
/// is a field of the wrong JSON type: `from_value` on the whole struct then
/// fails, and the previous `unwrap_or_default()` threw away the entire config
/// -- including both DPAPI-encrypted API keys -- with no warning. Walking the
/// leaves keeps every value that does parse and reports the ones that do not.
///
/// The returned paths are field names only. They travel to the webview in the
/// same payload as the API keys, so they must never carry values.
pub(super) fn from_value_tolerant(raw: &serde_json::Value) -> (Config, Vec<String>) {
    let mut dropped = Vec::new();
    let mut merged = serde_json::to_value(Config::default()).unwrap_or_default();

    if let (Some(target), Some(source)) = (merged.as_object_mut(), raw.as_object()) {
        for (section, sec_val) in source {
            let Some(sec_target) = target.get_mut(section) else {
                // Unknown top-level section: serde would drop it silently anyway.
                dropped.push(section.clone());
                continue;
            };
            let (Some(sec_map), Some(sec_src)) = (sec_target.as_object_mut(), sec_val.as_object())
            else {
                // Top-level non-objects (the recents array) replace as a whole
                // when the JSON kinds match; otherwise they are dropped.
                if same_kind(sec_target, sec_val) {
                    *sec_target = sec_val.clone();
                } else {
                    dropped.push(section.clone());
                }
                continue;
            };
            for (field, val) in sec_src {
                match sec_map.get(field) {
                    // Same JSON kind as the default => safe to take, unless a
                    // known numeric leaf is outside its field's type domain
                    // (F16-09: one such leaf used to reset the whole struct).
                    Some(current)
                        if same_kind(current, val) && numeric_leaf_plausible(field, val) =>
                    {
                        sec_map.insert(field.clone(), val.clone());
                    }
                    _ => dropped.push(format!("{section}.{field}")),
                }
            }
        }
    } else if !raw.is_object() {
        dropped.push("<root>".to_string());
    }

    if let Some(arr) = merged.get_mut("recents").and_then(|v| v.as_array_mut()) {
        let before = arr.len();
        arr.retain(|item| item.is_object());
        if arr.len() != before {
            dropped.push("recents".into());
        }
        // A wrong-typed FIELD inside an entry ("id": 5) passes the array-level
        // check above and still fails the whole-struct deserialize -- which
        // used to take every other field down with it, API keys included.
        // Every RecentItem field is a String, so one template serialization is
        // the whole schema: a known key of another kind is fatal, and an
        // unknown key is not (serde's own default handling ignores those).
        let template = serde_json::to_value(RecentItem::default()).unwrap_or_default();
        if let Some(tmpl) = template.as_object() {
            let mut i = 0;
            while i < arr.len() {
                let bad_field = arr[i].as_object().and_then(|obj| {
                    obj.iter()
                        .find(|(key, val)| match tmpl.get(*key) {
                            Some(expected) => !same_kind(expected, val),
                            None => false,
                        })
                        .map(|(key, _)| key.clone())
                });
                match bad_field {
                    Some(field) => {
                        dropped.push(format!("recents.{field}"));
                        arr.remove(i);
                    }
                    None => i += 1,
                }
            }
        }
    }

    let mut cfg = config_from_merged(merged, &mut dropped);
    if cfg.general.widget_x == Some(-1.0) {
        cfg.general.widget_x = None;
    }
    if cfg.general.widget_y == Some(-1.0) {
        cfg.general.widget_y = None;
    }
    clamp_auto_stop_seconds(&mut cfg);
    clamp_ui_scale(&mut cfg);
    cfg.voice.stt_vocabulary = normalize_vocabulary(std::mem::take(&mut cfg.voice.stt_vocabulary));
    cfg.voice.app_rules =
        crate::app_style::normalize_app_rules(std::mem::take(&mut cfg.voice.app_rules));
    cfg.voice.replacements =
        crate::replace::normalize_replacements(std::mem::take(&mut cfg.voice.replacements));
    cfg.voice.pending_corrections =
        crate::learn::normalize_pending(std::mem::take(&mut cfg.voice.pending_corrections));
    cfg.voice.command_hotkey = crate::command::normalize_hotkey(&cfg.voice.command_hotkey);
    prune_vocabulary_usage(&mut cfg.voice);
    (cfg, dropped)
}

/// Deserialises the merged value, repairing instead of resetting on failure.
///
/// The per-leaf kind checks cannot see inside a container: `["a", 5]` is an
/// array, so it passes, then fails the whole-struct deserialize. Resetting
/// everything at that point threw away both API keys (DSS-01). Instead each
/// leaf is probed alone against the default config; the ones that fail are
/// swapped for their default and reported as `section.field`. Only if the
/// repaired value still fails does the whole config reset, marked "(merge)".
pub(super) fn config_from_merged(
    mut merged: serde_json::Value,
    dropped: &mut Vec<String>,
) -> Config {
    if let Ok(cfg) = serde_json::from_value::<Config>(merged.clone()) {
        return cfg;
    }
    let default_value = serde_json::to_value(Config::default()).unwrap_or_default();
    if let Some(top) = merged.as_object_mut() {
        for (key, val) in top.iter_mut() {
            if let Some(fields) = val.as_object_mut() {
                for (field, leaf) in fields.iter_mut() {
                    if leaf_fails_alone(Some(key), field, leaf) {
                        if let Some(fallback) = default_value.get(key).and_then(|s| s.get(field)) {
                            *leaf = fallback.clone();
                        }
                        dropped.push(format!("{key}.{field}"));
                    }
                }
            } else if leaf_fails_alone(None, key, val) {
                if let Some(fallback) = default_value.get(key) {
                    *val = fallback.clone();
                }
                dropped.push(key.clone());
            }
        }
    }
    match serde_json::from_value(merged) {
        Ok(cfg) => cfg,
        Err(_) => {
            dropped.push("(merge)".into());
            Config::default()
        }
    }
}

/// Whether `val` in the `section.field` slot (or the top-level `field` slot)
/// breaks deserialization even with every other slot at its default.
pub(super) fn leaf_fails_alone(
    section: Option<&str>,
    field: &str,
    val: &serde_json::Value,
) -> bool {
    let mut probe = serde_json::to_value(Config::default()).unwrap_or_default();
    let slot = match section {
        Some(name) => probe.get_mut(name).and_then(|v| v.as_object_mut()),
        None => probe.as_object_mut(),
    };
    let Some(slot) = slot else {
        return false;
    };
    slot.insert(field.to_string(), val.clone());
    serde_json::from_value::<Config>(probe).is_err()
}

/// Supported range for `voice.autoStopSeconds`. The UI offers 3..=600; these
/// constants are the backstop for values arriving from outside it (a
/// hand-edited file, a patch crafted by an old webview).
pub(super) const MIN_AUTO_STOP_SECONDS: u32 = 3;

pub(super) const MAX_AUTO_STOP_SECONDS: u32 = 600;

pub(super) fn clamp_auto_stop_seconds(cfg: &mut Config) {
    cfg.voice.auto_stop_seconds = cfg
        .voice
        .auto_stop_seconds
        .clamp(MIN_AUTO_STOP_SECONDS, MAX_AUTO_STOP_SECONDS);
}

/// Supported range for `general.uiScale`, mirroring theme.js's UI_SCALE_MIN /
/// UI_SCALE_MAX (the select offers 0.8..=2.0). The frontend clamps at render;
/// this keeps a hand-edited file or a crafted patch from persisting an
/// unusable scale that the select would then silently rewrite on the next
/// save — the same gap clamp_auto_stop_seconds closes for its field.
pub(super) const UI_SCALE_MIN: f64 = 0.8;

pub(super) const UI_SCALE_MAX: f64 = 2.0;

pub(super) fn clamp_ui_scale(cfg: &mut Config) {
    if !cfg.general.ui_scale.is_finite() {
        cfg.general.ui_scale = General::default().ui_scale;
        return;
    }
    cfg.general.ui_scale = cfg.general.ui_scale.clamp(UI_SCALE_MIN, UI_SCALE_MAX);
}

/// Settings keys that no longer exist in the schema. They are stripped BEFORE
/// the tolerant read so an upgraded install does not surface a "dropped
/// settings" warning (and a config.json.bak copy) on every launch until some
/// later save rewrites the file.
// F19: voice.onboarded and shortcuts.voice joined the legacy list — both
// were write-only/dead in the schema, and stripping them here (instead of
// just deleting the fields) keeps an existing config.json from tripping the
// unknown-key load warning and its .bak churn on first launch.
pub(super) const LEGACY_KEYS: [&str; 4] = [
    "voice.stopWordEnabled",
    "general.advancedFields",
    "voice.onboarded",
    "shortcuts.voice",
];

/// The layout version a stored file declares. Files written before M29
/// carry none, which is version 0.
pub(super) fn stored_schema_version(raw: &serde_json::Value) -> u64 {
    raw.get("schemaVersion")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0)
}

/// What [`migrate_raw`] did to a stored file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Migration {
    pub from: u64,
    /// The file came from a newer Tamtama; nothing was upgraded.
    pub newer: bool,
}

/// M29: the one place a stored config is upgraded. Each step moves the raw
/// JSON one version forward, in order, before any field is read; the result
/// always declares [`CONFIG_SCHEMA_VERSION`], which the next save writes.
pub(crate) fn migrate_raw(raw: &mut serde_json::Value) -> Migration {
    let from = stored_schema_version(raw);
    let newer = from > u64::from(CONFIG_SCHEMA_VERSION);
    if !newer {
        // 0 -> 1: keys earlier builds wrote and nothing reads any more.
        if from < 1 {
            strip_legacy_keys(raw);
        }
        // 1 -> 2 (R-46): the Live streaming switch is gone. A streaming
        // provider only works by streaming, so "off" only ever broke
        // dictation; the stored choice is dropped and streaming is always on.
        if from < 2 {
            if let Some(voice) = raw.get_mut("voice").and_then(|v| v.as_object_mut()) {
                voice.remove("sttStreaming");
            }
        }
    }
    if let Some(obj) = raw.as_object_mut() {
        obj.insert(
            "schemaVersion".to_string(),
            serde_json::Value::from(CONFIG_SCHEMA_VERSION),
        );
    }
    Migration { from, newer }
}

pub(super) fn strip_legacy_keys(raw: &mut serde_json::Value) {
    let Some(obj) = raw.as_object_mut() else {
        return;
    };
    for path in LEGACY_KEYS {
        let Some((section, field)) = path.split_once('.') else {
            continue;
        };
        if let Some(sec) = obj.get_mut(section).and_then(|v| v.as_object_mut()) {
            sec.remove(field);
        }
    }
}

/// F16-09: bounds for known numeric leaves, enforced in Value space BEFORE
/// the merge. One hand-edited out-of-range number used to pass same_kind,
/// fail from_value, and reset EVERY setting via the "(merge)" fallback.
/// Keys are the camelCase JSON leaf names, which are unique in the schema.
///
/// The bound is "can this number deserialize into the field's Rust type at
/// all" -- NOT the feature's UI range: range clamping stays owned by
/// `clamp_auto_stop_seconds` / `clamp_ui_scale`, which run after the merge.
/// Rejecting a merely out-of-range value here would turn today's
/// clamp-to-600 into a silent reset-to-default.
pub(super) fn numeric_leaf_plausible(key: &str, raw: &serde_json::Value) -> bool {
    match key {
        // voice.autoStopSeconds is u32: a negative, a float literal (serde_json
        // types `1.5` and `1.0` as f64) and anything above u32::MAX all fail
        // from_value on the whole struct. `as_u64` is None for every one of
        // those, so it is the exact test for "deserializes into u32".
        "autoStopSeconds" => raw.as_u64().is_some_and(|n| n <= u32::MAX as u64),
        // general.uiScale is f64: every JSON number deserializes.
        "uiScale" => raw.as_f64().is_some(),
        _ => true,
    }
}

/// Numbers are interchangeable; null and numbers are allowed for optional fields; everything else must match its default's type.
pub(super) fn same_kind(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    use serde_json::Value::*;
    match (a, b) {
        // widget_x / widget_y default to None, so their serialized default is
        // null and a stored coordinate is a number. The reverse -- a null in the
        // file for a plain f64 field -- must stay rejected: it deserializes into
        // nothing and would take the whole Config down with it.
        (Null, Null) | (Null, Number(_)) => true,
        (Bool(_), Bool(_)) => true,
        (Number(_), Number(_)) => true,
        (String(_), String(_)) => true,
        (Array(_), Array(_)) => true,
        (Object(_), Object(_)) => true,
        _ => false,
    }
}
