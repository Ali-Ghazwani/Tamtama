//! Validating and merging config patches.

// A real config patch (e.g. { ai: { sttApiKey: "..." } }) is a handful of
// levels deep. update_config accepts free-form JSON from any webview holding
// the allow-update-config capability (main and widget), so nothing else
// bounds how deep a hostile or compromised renderer's patch is nested before
// it reaches this recursive merge.
pub(super) const MAX_CONFIG_PATCH_DEPTH: usize = 32;

/// Byte cap on a config patch, complementing the depth cap: a hostile or
/// compromised renderer could otherwise push a multi-hundred-megabyte
/// string/array through merge -> serialize -> disk write. 1 MiB is orders of
/// magnitude above the largest legitimate patch (the recents list, ~20 x
/// 4 KB transcripts) and the same order as the audio-payload cap.
pub(super) const MAX_CONFIG_PATCH_BYTES: usize = 1024 * 1024;

/// Rejects a patch whose serialized form exceeds MAX_CONFIG_PATCH_BYTES.
pub(super) fn patch_size_exceeds_cap(patch: &serde_json::Value) -> bool {
    serde_json::to_string(patch)
        .map(|s| s.len() > MAX_CONFIG_PATCH_BYTES)
        .unwrap_or(true)
}

/// True once a value is nested more than `limit` levels deep. Each recursive
/// call increments `depth` and returns as soon as `depth` exceeds `limit` --
/// on a single very deep chain (the shape a stack-overflow attack actually
/// sends) this bails out after `limit + 1` stack frames, not the attacker's
/// full claimed depth, so measuring the depth cannot itself be turned into
/// the same unbounded-recursion problem it exists to catch.
pub(super) fn depth_exceeds(value: &serde_json::Value, depth: usize, limit: usize) -> bool {
    if depth > limit {
        return true;
    }
    match value {
        serde_json::Value::Object(map) => map
            .values()
            .any(|child| depth_exceeds(child, depth + 1, limit)),
        serde_json::Value::Array(items) => items
            .iter()
            .any(|child| depth_exceeds(child, depth + 1, limit)),
        _ => false,
    }
}

/// Merges patch `b` onto base `a`, refusing a `b` nested past
/// MAX_CONFIG_PATCH_DEPTH. The merge below recurses once per nesting level
/// with no limit of its own; without this upfront check, a sufficiently deep
/// patch overflows the stack while being merged -- and merging only ever
/// recurses into `b`'s side when `a` already has an object at the same key,
/// so a brand-new deeply-nested key (the common case: introducing a section
/// the current config doesn't have yet) would otherwise skip any per-level
/// check entirely and hand back `b`'s untouched subtree unexamined.
///
/// This closes what this application's own code controls. It does not (and
/// cannot, from here) close the same unbounded-recursion shape one layer
/// up: Tauri's IPC transport parses the *entire* invoke body into a
/// `serde_json::Value` (`InvokeBody::Json`) before this function -- or even
/// the `update_config` command itself -- ever runs, and that parse has no
/// depth limit of its own. A payload nested deep enough can overflow the
/// stack during that framework-level parse before this cap gets a chance to
/// run at all. Reaching `invoke('update_config', ...)` with an adversarial
/// payload in the first place already requires JS execution in the `main`
/// or `widget` webview, which requires bypassing this app's CSP
/// (`script-src 'self'`) or another vulnerability such as a DOM-based XSS.
pub(super) fn merge_values(
    a: serde_json::Value,
    b: serde_json::Value,
) -> Result<serde_json::Value, String> {
    if depth_exceeds(&b, 0, MAX_CONFIG_PATCH_DEPTH) {
        return Err(format!(
            "Config patch is nested more than {MAX_CONFIG_PATCH_DEPTH} levels deep."
        ));
    }
    Ok(merge_values_unchecked(a, b))
}

pub(super) fn merge_values_unchecked(
    a: serde_json::Value,
    b: serde_json::Value,
) -> serde_json::Value {
    match (a, b) {
        (serde_json::Value::Object(mut a_map), serde_json::Value::Object(b_map)) => {
            for (key, b_val) in b_map {
                if b_val.is_null() {
                    continue;
                }
                let a_val = a_map.remove(&key).unwrap_or(serde_json::Value::Null);
                a_map.insert(key, merge_values_unchecked(a_val, b_val));
            }
            serde_json::Value::Object(a_map)
        }
        (_, b) => b,
    }
}

// ---------------------------------------------------------------- commands

/// When a save fails after the OS hotkey already rebound, include a failed
/// restore in the error the settings page sees instead of swallowing it.
pub(super) fn combine_save_and_hotkey_rollback(
    save_err: String,
    rollback: Result<(), String>,
) -> String {
    match rollback {
        Ok(()) => save_err,
        Err(rb) => format!("{save_err}; also failed to restore the previous shortcut: {rb}"),
    }
}

/// Leaf paths a webview other than `main` may patch through update_config.
/// Census of the widget's saveConfig calls: general.widgetX/widgetY/
/// widgetPositionSpace (position persist and reset), general.autoEnter
/// (ring toggle), voice.defaultMode (mode select). The control panel (`main`)
/// is the settings surface and keeps full access.
///
/// The line this draws is exfiltration, not config hygiene: `ai` carries the
/// provider base URLs, and update_config + transcribe together would let a
/// compromised widget renderer aim the DPAPI-sealed key and the recorded
/// audio at any https host by repointing sttBaseUrl before the next take.
/// `recents` is the transcript list. Neither is patched by any non-main code
/// that exists.
///
/// F16-42: the allowlist is LEAF-scoped, not section-scoped. `general` and
/// `voice` also carry the OS-wide hotkey (`voice.hotkey`), the locale and the
/// UI scale; a section-wide pass let a compromised widget rebind the global
/// shortcut (e.g. onto Ctrl+C) with one update_config call.
pub(super) const NON_MAIN_PATCH_LEAVES: [&str; 5] = [
    "general.widgetX",
    "general.widgetY",
    "general.widgetPositionSpace",
    "general.autoEnter",
    "voice.defaultMode",
];

/// Rejects a patch whose leaves fall outside what the calling webview is
/// allowed to change. Loud by design: silently dropping out-of-scope keys
/// would break a legitimate future widget save in a way no test surfaces.
pub(super) fn reject_out_of_scope_patch(
    patch: &serde_json::Value,
    label: &str,
) -> Result<(), String> {
    if label == "main" {
        return Ok(());
    }
    let Some(map) = patch.as_object() else {
        return Err(format!(
            "Window '{label}' may only send an object config patch."
        ));
    };
    for (section, value) in map {
        // A legitimate widget save is exactly section -> leaf -> scalar. A
        // bare section value or deeper nesting is not something the widget
        // produces, so it is refused rather than guessed at.
        let Some(leaves) = value.as_object() else {
            return Err(format!(
                "Window '{label}' may only patch section objects, not the bare '{section}' value."
            ));
        };
        for leaf in leaves.keys() {
            let path = format!("{section}.{leaf}");
            if !NON_MAIN_PATCH_LEAVES.contains(&path.as_str()) {
                return Err(format!(
                    "Window '{label}' may not patch '{path}' through update_config."
                ));
            }
        }
    }
    Ok(())
}
