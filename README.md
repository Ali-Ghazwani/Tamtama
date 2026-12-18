<div align="center">

<img src="docs/images/icon.png" width="112" height="112" alt="Tamtama application icon">

# Tamtama

**Voice dictation that gets Arabic right.**

For Windows. Hold a shortcut, speak, let go: your words appear in the app you
were typing in.

**English** · [العربية](README.ar.md)

[![Version](https://img.shields.io/badge/version-0.1.0-3ddc4a)](CHANGELOG.md)
[![Platform](https://img.shields.io/badge/platform-Windows-47848F)](https://github.com/Ali-Ghazwani/Tamtama/releases/latest)
[![License](https://img.shields.io/badge/license-MIT-3ddc4a)](LICENSE)

### [⬇️ Download the latest release](https://github.com/Ali-Ghazwani/Tamtama/releases/latest)

<img src="docs/images/overview-en.png" width="820" alt="The Tamtama overview page">

</div>

## Highlights

- 🎙️ **Hold and speak.** The text is typed into any app, where your cursor is.
- ↔️ **Arabic and English.** Pick one, or let Tamtama detect it.
- ⚡ **Live words** while you speak, with streaming providers.
- ✨ **Optional clean-up.** Tidy the text, or turn it into a technical or
  structured prompt.
- 🤫 **Stops on silence.** Escape cancels.
- 📝 **Last 20 results** to copy or correct. You can turn this off.
- 🔁 **Fix a word once**, when a provider keeps getting it wrong.
- 🎨 **Dark and light themes** and a full Arabic interface.
- 🔒 **Private.** Your own API keys. No account, no server, no telemetry.

|  Light theme  |  Voice & AI  |  Appearance & system  |
| :-----------: | :----------: | :-------------------: |
| ![The overview page in the light theme](docs/images/overview-light-en.png) | ![Choosing the speech and text providers](docs/images/voice-en.png) | ![The appearance and system page](docs/images/appearance-en.png) |

## Download

| Your system | File | Notes |
| ----------- | ---- | ----- |
| Windows 10 or 11 | `Tamtama_…_x64-setup.exe` | Installer. Adds WebView2 if missing |
| **macOS, Linux** | — | Not built and not tested |

> [!IMPORTANT]
> **The installer is not code-signed.** First compare its SHA-256 with the one
> on the release page ([how](docs/TROUBLESHOOTING.md#check-your-download)).
> Then, if Windows SmartScreen appears, choose **More info**, then **Run
> anyway**.

## Quick start

1. Open **Voice & AI**, paste a [Groq API key](https://console.groq.com/keys)
   and press **Save changes**. The models are already filled in.
2. Click where you want the text.
3. Hold **Win + Alt + Space**, speak, and release.

| Keys | Action |
| ---- | ------ |
| `Win+Alt+Space` | Dictate (hold, or toggle if you set it) |
| `Esc` | Cancel the recording |

Providers may charge you for what you use.

## Providers

| Type | Providers |
| ---- | --------- |
| Streaming (text while you speak) | Soniox, Deepgram, OpenAI Realtime, ElevenLabs, AssemblyAI, Speechmatics |
| Upload (text when you stop) | Groq, OpenAI, OpenRouter, Mistral, Cohere Transcribe Arabic, any OpenAI-compatible endpoint |

Only Groq and Soniox have been run against their live services. The others
follow their published documentation and are marked *experimental* in the app.

> [!NOTE]
> **The microphone stays open while Tamtama runs with a key saved**, so the
> first word is not clipped. Windows shows its microphone indicator. Audio is
> used only while you record, goes only to the speech provider you choose, and
> is never saved to disk.

## Code signing policy

Releases are **not code-signed yet**. We intend to apply to the
[SignPath Foundation](https://signpath.org/) program for open-source projects.

- Author, reviewer and release approver:
  [@Ali-Ghazwani](https://github.com/Ali-Ghazwani).
- Privacy: [PRIVACY.md](PRIVACY.md). Tamtama sends data only to the providers
  you configure.

## Learn more

[All features](docs/features.md) · [Troubleshooting](docs/TROUBLESHOOTING.md) · [Privacy](PRIVACY.md) · [Build from source](CONTRIBUTING.md) · [Changelog](CHANGELOG.md)

## Contributing

Bug reports are welcome through
[issues](https://github.com/Ali-Ghazwani/Tamtama/issues).
See [Contributing](CONTRIBUTING.md), [Code of Conduct](CODE_OF_CONDUCT.md), and
[Security](SECURITY.md).

<div align="center">

[MIT License](LICENSE) © 2026 Ali Ghazwani · [Third-party notices](THIRD-PARTY-NOTICES.md)

The bundled IBM Plex fonts are under the
[SIL Open Font License 1.1](src/assets/fonts/OFL.txt).

</div>
