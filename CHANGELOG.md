# Changelog

User-visible changes per release. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [0.1.0] - 2026-12-11

First release of Tamtama (Arabic: تمتمة).

- Push-to-talk dictation (hold or toggle) into any Windows app, pasted where
  the cursor is, with a typed fallback and optional Enter after delivery.
- Arabic and English speech, picked or detected automatically, and an Arabic
  and English interface with dark, light and system themes.
- Streaming speech-to-text with Soniox, Deepgram, OpenAI Realtime,
  ElevenLabs, AssemblyAI and Speechmatics; upload speech-to-text with Groq,
  OpenAI, OpenRouter, Mistral, Cohere Transcribe Arabic and any
  OpenAI-compatible endpoint.
- Text modes: As-is, Rewrite, Technical and Structured, with translation when
  the spoken language differs from the output language.
- Silence auto-stop, and audio kept from just before the press to just after
  the release so first and last words are not lost.
- Technical terms sent to the speech provider, and recent dictations that can
  be copied or corrected.
- Floating widget, tray menu and control panel, with Start with Windows and
  an optional auto-copy of every result.
- A switch to stop saving recent dictations; text going into a password box
  is never saved.
- API keys encrypted with Windows DPAPI, with a link to each provider's key
  page; no account, no telemetry.
- *Check for updates* opens the latest release in your browser; the app
  itself never checks.
- NSIS installer; each release page lists its SHA-256 checksum. Installing
  over an earlier version keeps settings and keys.
- Escape cancels a recording from any app while it records, transcribes or
  is delivered; the tray menu can cancel it too.
- The whole clipboard (text, formatted text, images, files, up to 32 MB) is
  put back after a paste; nothing is pasted while the control panel is in
  front.
- Corrections ("heard as" → "replace with") applied to every recording, with
  Arabic-aware matching; correcting the same word twice in Recent adds one.
- Technical terms are sent most-used first; a result that is only the term
  list read back is not typed.
- Line breaks in chat apps become Shift+Enter; Enter is never pressed in a
  password field.
- Saved keys are checked once in the background; a key the provider could
  not check is shown as not verified. A local server needs no key.
- Interface size zooms the whole panel, the layout adapts to narrow windows,
  and Windows contrast themes are followed.
- Experimental, off by default: a writing style per app, a command shortcut
  that rewrites or explains the selected text, and learning corrections from
  edits made after a paste.

[0.1.0]: https://github.com/Ali-Ghazwani/Tamtama/releases/tag/v0.1.0
