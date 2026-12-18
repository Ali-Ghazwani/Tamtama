//! Feature A (#1-#11): a writing style per app.
//!
//! Off by default (`voice.appStylesEnabled`). When on, the app a take starts
//! in (its process name only, never its title or contents) picks the first
//! enabled rule that lists it; a `*` rule catches the rest. A rule sets:
//!
//! - a style, which only shapes Rewrite and Technical (the other modes do not
//!   call the text model, or write a fixed form);
//! - optionally a mode for that app, which costs a text-model call;
//! - optionally auto-Enter on or off, which overrides the global switch.
//!
//! The style is resolved once, when the take starts, and travels with that
//! take (`TakeTarget`), so a second take in another app never reads it.

use serde::{Deserialize, Deserializer, Serialize};

/// Style ids. `neutral` adds nothing to the prompt.
pub const STYLES: [&str; 5] = ["neutral", "personal", "work", "email", "technical"];

/// The modes a rule may switch a take to (voice.js `VOICE_MODES`).
pub const RULE_MODES: [&str; 4] = ["raw", "rewrite", "tech", "structured"];

/// A rule that matches every app; it belongs last.
pub const ANY_APP: &str = "*";

const MAX_RULES: usize = 32;
const MAX_APPS_PER_RULE: usize = 64;
const MAX_APP_NAME_CHARS: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AppRule {
    pub enabled: bool,
    /// Process names, lower case (`slack.exe`), or `*`.
    pub exe: Vec<String>,
    pub style: String,
    /// "" keeps the take's own mode; otherwise one of `RULE_MODES`.
    pub mode: String,
    /// "" follows the global auto-Enter switch; "on" or "off" overrides it.
    pub auto_enter: String,
}

impl Default for AppRule {
    fn default() -> Self {
        Self {
            enabled: true,
            exe: Vec::new(),
            style: "neutral".into(),
            mode: String::new(),
            auto_enter: String::new(),
        }
    }
}

fn rule(style: &str, exe: &[&str]) -> AppRule {
    AppRule {
        style: style.into(),
        exe: exe.iter().map(|e| e.to_string()).collect(),
        ..AppRule::default()
    }
}

/// The built-in categories. The browser is one category (a page could be
/// mail, chat or anything else), so it stays neutral.
pub fn default_rules() -> Vec<AppRule> {
    vec![
        rule(
            "technical",
            &[
                "windowsterminal.exe",
                "wt.exe",
                "cmd.exe",
                "powershell.exe",
                "pwsh.exe",
                "code.exe",
                "cursor.exe",
                "windsurf.exe",
                "devenv.exe",
                "idea64.exe",
                "pycharm64.exe",
                "webstorm64.exe",
                "rider64.exe",
                "zed.exe",
                "sublime_text.exe",
                "notepad++.exe",
                "claude.exe",
                "chatgpt.exe",
                "warp.exe",
                "alacritty.exe",
                "wezterm-gui.exe",
                "mintty.exe",
            ],
        ),
        rule(
            "email",
            &[
                "outlook.exe",
                "olk.exe",
                "thunderbird.exe",
                "hxoutlook.exe",
                "mailspring.exe",
            ],
        ),
        rule(
            "work",
            &[
                "slack.exe",
                "ms-teams.exe",
                "teams.exe",
                "zoom.exe",
                "webex.exe",
                "notion.exe",
                "winword.exe",
                "excel.exe",
                "powerpnt.exe",
                "onenote.exe",
                "obsidian.exe",
            ],
        ),
        rule(
            "personal",
            &[
                "whatsapp.exe",
                "telegram.exe",
                "discord.exe",
                "signal.exe",
                "messenger.exe",
                "viber.exe",
                "botim.exe",
                "imo.exe",
            ],
        ),
        rule(
            "neutral",
            &[
                "chrome.exe",
                "msedge.exe",
                "firefox.exe",
                "brave.exe",
                "opera.exe",
                "vivaldi.exe",
                "arc.exe",
            ],
        ),
        rule("neutral", &[ANY_APP]),
    ]
}

/// What the settings page sends to put the built-in rules back (a `null`
/// leaf in a config patch means "unchanged", so it cannot say this).
pub const RESET_RULES: &str = "default";

/// Serde `deserialize_with`: a rule that does not parse is dropped alone, so
/// one bad hand edit never resets the whole list. `RESET_RULES` loads the
/// built-in rules. Anything else that is not a list fails, and the config
/// loader then puts the defaults back for this field only.
pub fn lenient_rules<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<AppRule>, D::Error> {
    let raw = serde_json::Value::deserialize(d)?;
    match raw {
        serde_json::Value::String(s) if s == RESET_RULES => Ok(default_rules()),
        serde_json::Value::Array(items) => Ok(items
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect()),
        _ => Err(serde::de::Error::custom("appRules must be a list")),
    }
}

/// The process name as rules store it: the file name only, lower case, with
/// `.exe` (a rule may be typed without it).
pub fn app_name(raw: &str) -> String {
    let name = raw
        .trim()
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if name.is_empty() || name == ANY_APP || name.ends_with(".exe") {
        name
    } else {
        format!("{name}.exe")
    }
}

/// Keeps what a rule can mean: a known style, a known mode or none, an
/// auto-Enter of on/off or none, and clean app names. A rule left with no
/// app or an unknown style is dropped; the list is capped.
pub fn normalize_app_rules(rules: Vec<AppRule>) -> Vec<AppRule> {
    rules
        .into_iter()
        .filter_map(|mut r| {
            if !STYLES.contains(&r.style.as_str()) {
                return None;
            }
            if !r.mode.is_empty() && !RULE_MODES.contains(&r.mode.as_str()) {
                r.mode.clear();
            }
            if !matches!(r.auto_enter.as_str(), "" | "on" | "off") {
                r.auto_enter.clear();
            }
            let mut seen = std::collections::HashSet::new();
            r.exe = r
                .exe
                .iter()
                .map(|e| app_name(e))
                .filter(|e| !e.is_empty() && e.chars().count() <= MAX_APP_NAME_CHARS)
                .filter(|e| seen.insert(e.clone()))
                .take(MAX_APPS_PER_RULE)
                .collect();
            (!r.exe.is_empty()).then_some(r)
        })
        .take(MAX_RULES)
        .collect()
}

/// What a take started in an app gets from its rule.
#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct AppMatch {
    pub style: Option<String>,
    pub mode: Option<String>,
    pub auto_enter: Option<bool>,
}

/// Browsers show any page, a terminal runs what it is given: a rule may turn
/// auto-Enter off there but never on.
const NO_FORCED_ENTER: &[&str] = &[
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "vivaldi.exe",
    "arc.exe",
];

fn enter_may_be_forced(name: &str) -> bool {
    !NO_FORCED_ENTER.contains(&name)
        && !crate::window::process_image_is_console(name)
        && !crate::window::enter_sends_message(name)
}

/// The first enabled rule that lists `process` (or `*`). `None` when the
/// feature is off, no rule matches, or the rule changes nothing.
pub fn resolve(enabled: bool, rules: &[AppRule], process: &str) -> Option<AppMatch> {
    if !enabled {
        return None;
    }
    let name = app_name(process);
    let rule = rules.iter().filter(|r| r.enabled).find(|r| {
        r.exe
            .iter()
            .any(|e| e == ANY_APP || (!name.is_empty() && *e == name))
    })?;
    let found = AppMatch {
        style: (STYLES.contains(&rule.style.as_str()) && rule.style != "neutral")
            .then(|| rule.style.clone()),
        mode: RULE_MODES
            .contains(&rule.mode.as_str())
            .then(|| rule.mode.clone()),
        auto_enter: match rule.auto_enter.as_str() {
            "off" => Some(false),
            "on" if enter_may_be_forced(&name) => Some(true),
            _ => None,
        },
    };
    (found != AppMatch::default()).then_some(found)
}

/// A style id from the webview, checked before it reaches a prompt.
pub fn validate_style(style: Option<&str>) -> Result<(), String> {
    match style {
        None => Ok(()),
        Some(s) if STYLES.contains(&s) => Ok(()),
        Some(_) => Err("Unknown writing style.".into()),
    }
}

/// The tone line a style adds to the Rewrite and Technical prompts. Arabic
/// output gets its own wording (register is part of the tone there).
pub fn style_instruction(style: &str, arabic: bool) -> Option<&'static str> {
    Some(match (style, arabic) {
        ("personal", false) => {
            "Tone: friendly and relaxed, like a personal chat message. Do not add greetings, emojis or content the speaker did not say."
        }
        ("personal", true) => {
            "Tone: friendly and relaxed, like a personal chat message; simple Modern Standard Arabic or light everyday wording is fine. Do not add greetings, emojis or content the speaker did not say."
        }
        ("work", false) => {
            "Tone: professional and concise, like a message to a colleague. Do not add content the speaker did not say."
        }
        ("work", true) => {
            "Tone: professional and concise, like a message to a colleague, in clear Modern Standard Arabic. Do not add content the speaker did not say."
        }
        ("email", false) => {
            "Tone: polished and complete, like an email. Keep any greeting or sign-off the speaker said; do not add ones they did not."
        }
        ("email", true) => {
            "Tone: polished and complete, like an email, in formal Modern Standard Arabic. Keep any greeting or sign-off the speaker said; do not add ones they did not."
        }
        ("technical", _) => {
            "Tone: precise and literal. Keep code, paths, commands and Latin technical terms exactly as said."
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
