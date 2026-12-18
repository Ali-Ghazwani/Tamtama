# Privacy

Tamtama has no server of its own: no account, no telemetry, no automatic
update check and no crash reporting. *Check for updates* only opens the
releases page in your browser. This page lists what leaves your computer and
what stays on it. Technical detail is in [SECURITY.md](SECURITY.md).

## What leaves your computer

Only to the providers **you** configure under Settings → Voice & AI.

| What | Sent to | When |
|---|---|---|
| Your speech (audio) | Your speech provider | While you record. It includes the 300 ms before you press, so the first word is kept. If an upload fails for a passing reason (no connection, rate limit, server busy), it is sent once more |
| The transcript | Your text provider | Only in the Rewrite, Technical and Structured modes, and in As-is when it has to translate. Your own corrections are applied first |
| Your technical terms | Your text provider | Only if *Send technical terms to the text model too* is on (off by default) |
| The text you selected, and what you said about it | Your text provider | Only when you use the command shortcut (off by default) |
| The name of a writing style | Your text provider | Only if *Style per app* is on (off by default): "work" or "email", never the app's name |
| Your technical terms | Your speech provider | With each recording, up to that provider's limit. Deepgram, ElevenLabs and AssemblyAI receive them in the connection address, where the provider's own logs may record them. Cohere and OpenRouter receive none |
| Your API key | The provider it belongs to | With each request, as its authorization, and nowhere else |

- Connections use `https://` or `wss://`. Plain `http://` is accepted only for
  your own computer (`localhost`), for example a local model.
- Each provider has its own privacy policy and retention rules, which Tamtama
  cannot change. Read the policy of the provider you choose. What their
  documentation said on 2026-10-13:
  - Deepgram: Tamtama asks on every connection that your audio is kept out
    of Deepgram's Model Improvement Program (`mip_opt_out=true`). Deepgram
    says opting out may change the price.
  - Speechmatics real-time stores no audio or transcripts.
  - AssemblyAI offers zero retention for streaming only after you opt out of
    model training; its default is not stated.
  - ElevenLabs logs sessions unless its zero-retention mode, an Enterprise
    option, is on.
  - The retention terms of the other providers have not been checked.
- If your PC has no WebView2, the installer downloads it from Microsoft.
  WebView2 is a Microsoft component and follows Microsoft's own policy.

## What stays on your computer

In the app data folder (`%APPDATA%\io.github.alighazwani.tamtama`):

- **Settings**, in `config.json`.
- **API keys**, encrypted with Windows DPAPI, so only your Windows account on
  this PC can read them.
- **Recent dictations**: the last 20, as plain text in `config.json`.
  Overview → *Clear* removes them and keeps your keys. *Reset to defaults*
  removes them and your keys. A command's entry also keeps what you said and
  the text it replaced (up to 4,000 characters), so *Copy original* can give
  it back. Turn off *Keep recent dictations* (Appearance & system) to stop
  saving them; what is already there stays until you clear it. A dictation
  that goes into a field Windows reports as a password box is never added.
- **Your corrections** ("heard as" → "replace with") and the corrections
  waiting for a second time, in `config.json`. *Clear* under Recent also
  clears the waiting ones.
- **How often each technical term was used**, a count per term, so the most
  used terms are sent first.
- **Your style rules**: the process names you list (for example
  `outlook.exe`) and the style for each.
- **A log** (`logs\tamtama.log` and one backup, 2 MB each) with counts,
  timings and short error messages. It never contains your keys, audio or
  dictated text. A provider's own error message is cut to 200 bytes, because
  it could quote part of a request.
- **Backup copies**, only after a problem loading settings: `config.json.bak`
  (your settings, without recent dictations or plaintext keys) and
  `config_<time>.corrupt` (the file that could not be read). *Clear* and
  *Reset to defaults* delete the `.corrupt` copy.

In memory only, never written to disk:

- The last 1.5 seconds of microphone audio, constantly overwritten, so a
  recording can include the moment before you press.
- The audio of the recording in progress.

Tamtama does not store audio.

Uninstalling keeps your data unless you tick "Delete the application data" in
the uninstaller.

## What Tamtama reads from other apps

- **When a recording starts:** the process name of the app in front (for
  example `slack.exe`), to pick a style rule and to know a terminal or a chat
  app. Never the window title or its contents.
- **Command shortcut (off by default):** the text you selected, read through
  Windows UI Automation. If the app does not expose it, Tamtama presses
  Ctrl+C once after you release the shortcut, reads the copy and puts your
  clipboard back. The selection goes only to your text provider. Commands are
  refused in password fields, terminals, read-only text and apps running as
  administrator.
- **Learn from my edits (off by default):** after a paste, the text field you
  dictated into, for up to 30 seconds, to see whether you fixed a word. Never
  in a password field or a terminal. Nothing it reads is written to disk,
  logged or sent; only a correction you made twice is kept, and a notice lets
  you undo it.

Tamtama never reads your screen.

## Microphone

With a speech key saved, Tamtama keeps the microphone open while it runs, so
the start of a recording is not clipped. Windows shows its microphone
indicator. Audio is used only while you record. Without a key the microphone
is not opened. Removing the key closes it right away, or within about 30
seconds after a recording in progress ends.

## Clipboard

Delivered text is placed on the clipboard as plain text, marked so that
Windows clipboard history (Win+V) and cloud clipboard sync skip it. Other
clipboard managers may still record it.

Before a paste, Tamtama keeps a copy of your clipboard in memory: text,
formatted text, images and copied files, up to 32 MB. After the paste it puts
that copy back, unless *Auto-copy to clipboard* is on or you copied something
new in the meantime. The copy is never written to disk. What is too large or
of another kind is not kept, and a notice tells you.

## Questions

Open an issue. For anything security-related, follow
[SECURITY.md](SECURITY.md).
