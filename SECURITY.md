# Security Policy

## Supported versions

Only the latest release of Tamtama receives security fixes.

## Reporting a vulnerability

Please report security issues privately through
[GitHub Security Advisories](../../security/advisories/new), not in a public
issue.

Include the affected version, steps to reproduce and the impact you expect.
We aim to acknowledge a report within 5 business days and to ship a fix or
mitigation for accepted issues as soon as practical. If that slips, we say so
in the advisory thread.

## How Tamtama is built

Tamtama is a Tauri 2 app: a Rust backend and three WebView2 windows (the
control panel, the floating widget and the tray menu). All network traffic,
keys and keystroke delivery live in the Rust backend. The windows reach it
only through the commands each one is granted.

## Network

- Audio and text leave the computer only for the speech and text providers
  configured in Settings → Voice & AI. There is no telemetry, automatic
  update check or crash reporting. *Check for updates* opens the GitHub
  releases page in the browser; the app makes no request of its own.
- `https://` (and `wss://`) is required for every host except loopback:
  `http://` and `ws://` are accepted only for `localhost`, `127.0.0.0/8` and
  `::1`, for local model runners such as Ollama. A base URL may not carry a
  query or fragment; one found in a hand-edited settings file is removed at
  load. Connection errors mask any credentials written into a base URL.
- Preset hosts: the Soniox base `api.soniox.com` maps to its streaming host
  `stt-rt.soniox.com` (regional bases to the same region's host). The
  connection test of ElevenLabs, AssemblyAI and Speechmatics checks the key
  with one GET to that provider's REST host for the same region.
- Deepgram, ElevenLabs and AssemblyAI receive the technical terms in the
  WebSocket URL query, where the provider's logs may record them.
- In As-is mode the transcript goes to the configured text provider only when
  it must be translated (the spoken language differs from the output
  language). It is the same trust boundary as the AI modes.
- Proxy: HTTPS calls honor the Windows system proxy and the standard proxy
  variables (`HTTPS_PROXY`, `ALL_PROXY`). A proxy can see the destination,
  while TLS still protects keys and content. The streaming
  WebSocket connections do not use a proxy and always connect directly. Loopback
  endpoints never use a proxy, so a key for a plain-`http://` local runner
  never reaches a proxy in cleartext.
- The installer downloads Microsoft's WebView2 bootstrapper when WebView2 is
  missing.

## Streaming speech-to-text

- The WebSocket connection (Soniox, Deepgram, OpenAI Realtime, ElevenLabs,
  AssemblyAI, Speechmatics) is opened and run by the Rust backend over native
  TLS.
- The API key travels in a header of the WebSocket upgrade, never in the URL
  or a message, and never reaches the webview.
- Audio is streamed from Rust to the provider over WSS.

## Credentials

- API keys are encrypted at rest with Windows DPAPI, scoped to the Windows
  user, with a fixed per-app entropy value. Another account on the same PC
  cannot decrypt them. The entropy value is not a secret: a program running
  as the same user that targets Tamtama can decrypt the keys. DPAPI's
  boundary is the Windows account.
- Keys are never sent to the webview in plaintext.
- Stored key copies in memory are zeroized when dropped. Short-lived copies
  (while settings are merged or a request header is built) are not.
- **A key is bound to its host.** Each key is sealed together with the host it
  is sent to. Saving a key for a host other than a known provider's (Groq,
  OpenAI, OpenRouter, Mistral, Cohere, Soniox, Deepgram, DeepSeek, ElevenLabs,
  AssemblyAI, Speechmatics and their regional hosts) requires a "Yes" in a
  native Windows dialog that names the host. Moving an already saved key to a
  different host, even a known one, also asks. So does pointing settings at a
  new unknown remote host while no key is set; a local server never asks. The webview cannot draw over or
  answer it. A key whose base URL was changed outside the app is not used,
  and a warning says why.

## Audio and stored data

- Audio is never written to disk. It exists in memory for one transcription.
- With a speech key saved, the microphone stream stays open between
  recordings (the Windows microphone indicator stays on), because reopening it
  per recording dropped the first words. It is closed when the key is
  removed; a recording in progress keeps it until it ends, and a check every
  30 seconds closes it after that. The same check reopens a microphone that
  died or delivers only silence; repeated reopens wait 1, 2, then up to 5
  minutes, and a device Windows reports as muted is not reopened.
- Between recordings a 1.5-second ring of audio is kept in memory only. When
  a recording starts, the part from 300 ms before the press is sent with it to
  the configured speech provider.
- Silence auto-stop is computed locally (an RMS gate in WebView2) or, for
  streaming providers, from the provider's live transcript updates. It uses no
  network of its own.
- Up to 20 recent transcripts (4,000 characters each) are stored as plain
  text in `config.json`. *Clear* removes them and keeps the keys; *Reset to
  defaults* also removes the keys. Both also delete a `config_<time>.corrupt`
  copy and any `tmp_*.json` left by an interrupted save. A recording you
  cancel while it is transcribing is not saved. With *Keep recent dictations*
  off, nothing is added. A take whose focused control reports UI Automation
  `IsPassword` is not added either; if UI Automation does not answer in
  250 ms, the take is saved.
- The log (`logs\tamtama.log` and one backup, 2 MB each) holds no dictated
  or typed text. A provider's error message is kept as a 200-byte excerpt
  with control and invisible characters removed. A streaming frame that does
  not parse is logged by kind and length only.
- Uninstalling keeps this data unless "Delete the application data" is
  ticked.

## Clipboard and typing

- Delivered text is placed on the clipboard as plain text with the three
  Windows formats that keep it out of clipboard history (Win+V) and cloud
  sync. Other clipboard managers may still record it.
- Before a paste, a copy of the clipboard is kept in memory: an allow-list of
  formats (text, Unicode text, HTML, RTF, bitmaps, PNG and file lists), up to
  32 MB and within a time limit. GDI handles, owner-drawn and private formats
  are skipped, and a notice says so. After the paste the copy is restored only
  if the clipboard sequence number shows nothing else was copied since our
  write, and the restore carries the formats that keep it out of Win+V. With
  auto-copy on, nothing is restored. When delivery fails, the text stays on
  the clipboard.
- Before typing or pasting, control characters and invisible characters that
  can hide or reorder text are removed: bidi overrides and isolates,
  zero-width spaces, invisible operators, fillers, the soft hyphen, the
  byte-order mark, stray variation selectors and tag characters. A zero-width
  joiner or non-joiner is kept only between two non-ASCII characters (Persian,
  Indic scripts, emoji sequences). Typing and pasting share one rule set.
- A text-model reply has `<think>…</think>` reasoning removed. A reply that
  never closes that block, or is more than twice as long as the transcript
  (at least 2,000 characters), is not used; the transcript is delivered
  instead.
- Text longer than 20,000 characters is never typed key by key; it stays on
  the clipboard.
- Provider responses are capped before parsing: 8 MB for a transcript or
  model list, 2 MB for a text-model reply, 64 KB for an error body. A
  streaming send the provider does not accept within 5 seconds ends the
  recording with the text already received.
- Windows blocks synthetic keystrokes into a window that runs as
  administrator. Tamtama checks for that first, sends nothing, and says the
  text is on the clipboard.
- When the control panel is in front, nothing is pasted and Enter is never
  pressed: the text is left on the clipboard with a notice.
- In a password field (UI Automation `IsPassword`) Enter is never pressed
  after delivery.
- While a take records, transcribes or delivers, plain Escape is registered
  as a global shortcut so it can cancel from any app. Its registration is a
  lease that runs out by itself (8 minutes: the 5-minute recording limit plus 3), so a crashed widget cannot
  keep Escape from other apps.
- Command shortcut, Ctrl+C fallback: when an app does not expose its
  selection through UI Automation, Tamtama waits until the shortcut keys
  are released, keeps the clipboard, writes the marker text
  `[command copy check]`, sends one Ctrl+C and polls the clipboard for up to
  1.2 seconds. If the marker is still there, nothing was selected. The
  previous clipboard is then put back. A whole-line copy from a known code
  editor (Ctrl+C with nothing selected) counts as no selection.
- Before a command replaces the selection, the window and the selection are
  read again; if either changed, nothing is pasted and the result stays on
  the clipboard.

## Model output

Text from the Rewrite, Technical and Structured modes comes from a
third-party text model and is **untrusted content**; prompt guardrails are not
a security boundary. With auto-paste on, it is delivered into the window in
focus, and with auto-Enter also on it can be submitted there. In a terminal
that means it can run as a command.

**Command shortcut.** The selected text is sent to the text model as data
inside a JSON object, with an instruction that it is never a command. That
is a mitigation of prompt injection, not a boundary: a selection that says
"ignore the instruction" can still sway the reply. The reply is parsed
strictly (one JSON object; `replacement` must be a string), capped like any
text-model reply, and pasted only into the window and selection the command
started on. A question's answer goes to the clipboard and nothing is
replaced. Commands are refused in terminals, password fields, read-only text
and apps running as administrator.

**Technical terms in the text-model prompt** (off by default) are sent as a
spelling reference only, one per line, with line breaks and tags removed.

Auto-Enter is off by default. It adds one Enter keystroke after a successful
delivery, only when the window in front is still the one you started in. It is
decided by the local setting, that window check and the delivery result,
never by provider content. Turning it on for AI modes is an explicit act of
trust in your text provider.

## Window permissions (IPC)

- The control panel, widget and tray menu have separate capability grants
  (`src-tauri/capabilities/*.json`).
- Keystroke delivery (`inject_paste`, `inject_text`, `inject_enter`,
  `paste_text_for_target`), the clipboard snapshot and `read_clipboard`,
  focus-target capture, the command-shortcut commands (`command_begin`,
  `command_apply`, `command_cancel`) and the Escape lease
  (`set_cancel_hotkey`) are granted to the widget alone,
  the only window that delivers a recording.
- WebView2's own clipboard-read permission is granted to no window. Only the
  microphone is allowed automatically.
- The menu window cannot emit raw events (`core:event:deny-emit`,
  `deny-emit-to`) and has no `transcribe`, `update-config` or `inject-*`
  command. It acts on the widget only through `menu-toggle-record`,
  `menu-set-mode`, `menu-reset-widget-position` and `menu-cancel-take`. Its other grants are
  window and app controls, `get-config` and `write-clipboard`.
- `get_config` returns the recent dictations to the control panel only. The
  menu keeps the last recording's text in memory so *Copy last result* can
  place it on the clipboard; it cannot store it.
- `update_config`: only the control panel may change the provider (`ai`)
  settings or `recents`. The widget may change only the `general` and `voice`
  keys its interface writes, so a compromised widget cannot point a key at
  another host.
- *Get an API key* (`open_key_page`, control panel only) passes a provider id;
  the backend opens that provider's page from a fixed table of `https://`
  URLs and refuses any other id. *Check for updates* (`open_releases_page`,
  control panel only) takes no argument and opens one fixed `https://` URL.
  The webview cannot open a URL of its own.
- Clearing recents and *Reset to defaults* are accepted from the control panel
  only. Correcting a recent and adding vocabulary terms are control-panel
  commands, and neither reads text from other apps.
- Global bridge (`app.withGlobalTauri`): every window can reach
  `window.__TAURI__.core.invoke`. The per-window capability files are
  therefore the only limit on what each window may call. This is an accepted
  exposure.

## Diagnostics from the webview (`debug_log`)

The widget, the only window granted `debug_log`, may append diagnostic lines
to the local log: at most 300 characters each, rate-limited (a 20-line burst
refilling at 10 per second). They carry numbers and status labels only, such
as gate levels, frame counts and delivery results (`deliver=paste ok`,
`autoenter=on`). One line carries a backend error string when the voice
status request fails (capped at 160 characters). Dictated text and audio are
never passed through it, and window titles are never logged in release
builds.

## Content Security Policy

The renderer policy (`src-tauri/tauri.conf.json`) is `default-src 'self'`
with these additions:

- **`worker-src 'self' blob:`**: the audio worklets load from `'self'`;
  `blob:` is allowed but not used by the current pages.
- **`style-src 'self' 'unsafe-inline'`**: the pages use static `style="..."`
  attributes. No third-party style loads, and `script-src` stays `'self'`
  only.
- **`img-src 'self' data: blob:`** and **`media-src 'self' blob:`**: allowed,
  but no current image or media element uses a `data:` or `blob:` URL.
- **`connect-src 'self' ipc: http://ipc.localhost`**: the Tauri IPC channel
  only. No external origin is allowed, because all provider traffic goes
  through the Rust backend.

The policy also sets `object-src 'none'`, `base-uri 'self'`,
`form-action 'none'` and `frame-ancestors 'none'`. Development uses the same
policy.

## Known accepted risks

- The installer is not code-signed. Each release lists the installer's
  SHA-256 checksum.
- `withGlobalTauri` is on (see above).
- Model output is delivered without a preview; with auto-Enter on it can be
  submitted.
- Terminal detection: in a terminal the paste is merged to one line. A target
  counts as a terminal when its window class is a console host, its program
  is on a fixed list (terminals, SSH clients, Remote Desktop and virtual
  machine windows, JetBrains IDEs, Visual Studio, Zed), or the focused element
  is a terminal input (xterm.js in a browser or VS Code, Windows Terminal),
  read through UI Automation. In browsers and VS Code only a focused text
  field keeps its line breaks. A web terminal that does not use xterm.js may
  not be recognised. Tabs are kept in a console paste.
- If the settings file cannot be parsed, the saved API keys are recovered
  from it and every other setting returns to its default; the old file is
  kept as a `.corrupt` copy, and nothing is saved until you confirm the
  warning. A key stored as plain text in the broken file is not recovered.
