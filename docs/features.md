# Tamtama features

How Tamtama behaves, in more detail than the [README](../README.md).

## Recording

- **Shortcut.** The default is Win + Alt + Space. In *hold* mode you record
  while the keys are down; in *toggle* mode one press starts and the next
  stops. The record button on the widget always works as start/stop.
  If another program already holds the default shortcut, Tamtama moves to
  the next free default (Ctrl + Alt + Space, then Ctrl + Alt + Backquote) and
  tells you. A shortcut you picked yourself is never replaced.
- **Start with Windows.** Settings → Appearance & system → *Start with
  Windows* starts Tamtama in the tray when you sign in.
- **Accidental presses.** A press shorter than 300 ms is ignored.
- **Length.** A recording ends at 5 minutes. A streaming recording that
  receives no text in its first 45 seconds also ends, because the connection
  is not working.
- **Microphone.** Once a speech key is saved, Tamtama keeps the microphone
  open while it runs, so the start of a recording is never clipped. Windows
  shows its microphone indicator during that time. Audio is used only while
  you record. Removing the speech key closes the microphone. If the
  microphone stops working or delivers only silence, Tamtama reopens it; when
  that does not help, it tries again after 1, 2, then every 5 minutes, and it
  leaves a microphone Windows reports as muted alone.
- **First and last words.** A recording includes the 300 ms before you press,
  and continues for 200 ms after you release, so a word spoken right at the
  press or release is kept. The audio before the press is held in memory
  only and is constantly overwritten.
- **Back-to-back recordings.** If you start a new recording while the last
  one is still being transcribed, the earlier text is not lost: it is placed
  in front of the new text.
- **Cancel.** Escape cancels the recording from any app, while it records,
  transcribes or is being delivered. Escape belongs to Tamtama only during
  that time. The tray menu shows *Cancel recording* while a recording runs.

## Silence auto-stop

When it is on (Settings → Voice & AI, on by default), a recording stops by
itself after 5 seconds of silence. You can set 3 to 600 seconds.

- The timer starts only after you have spoken for a moment, so a pause
  before your first word never ends the recording.
- Any speech resets the timer; background noise can only make a recording
  longer, never cut it short.
- The level of the room's steady background noise (a fan, air conditioning)
  is learned continuously, so it does not keep the recording open.
- With a streaming provider the silence is counted from the last live text
  instead.
- Detection runs on your PC; nothing extra is sent anywhere.

A recording with no clear speech is not sent. If that happens twice within a
minute, Tamtama suggests checking that the microphone is not muted and is
the input device chosen in Windows.

## Spoken language

Choose **Arabic**, **English** or **Auto**.

- **Auto** detects the language. With Groq, OpenAI, OpenRouter or a Custom
  Endpoint, when the first pass hears Arabic or English, a second pass in the
  other language runs and the more confident result is kept (not with
  gpt-…-transcribe models, and not with Mistral). This doubles the speech requests and can be
  turned off in Settings.
- **Arabic or English** tells Tamtama which language you speak. If the
  provider hears a different language, the same check runs in the language
  you picked (same providers).
- Deepgram, Speechmatics and Cohere Transcribe Arabic cannot detect the
  language, so Auto is not offered with them.
- With streaming providers, your choice is sent as a language hint.

## Text modes

| Mode | What happens |
|---|---|
| As-is | Your words exactly as transcribed |
| Rewrite | The same text with hesitations and punctuation fixed |
| Tech prompt | One clear technical instruction |
| Structured prompt | A prompt for a coding agent with four sections: Task, Steps, Constraints, Done when |

In the three AI modes a correction made while speaking keeps only the final
version: "make the button red... no, blue" becomes "make the button blue".

As-is calls the text model only to translate, when the spoken language
differs from the output language.

If the text model fails, you still get your words as transcribed, with a note
explaining why.

## Technical terms

Settings → Voice & AI → *Technical terms* holds words the speech provider
should recognise, one per line (product names, people, jargon). Providers
accept different amounts; put the most important terms first. Settings tells
you when the selected provider does not use the list. Some providers charge
for terms (Soniox bills them as input text on every recording).

The terms you use most are sent first, then the rest in your order. Most
providers take only part of the list.

Some providers return the term list itself when they hear nothing. When the
whole result is your list, nothing is typed: the text is kept under Recent
and you are told. When a recording only ends with two of your terms in list
order, it is typed as heard, with a notice, since you may have said them.

*Send technical terms to the text model too* (off by default) lets Rewrite,
Technical and Structured spell your terms as listed. Every text-model request
then carries the list and costs more.

## Recent dictations

- Overview → Recent keeps the last 20 results on this PC, to copy or correct.
- Appearance & system → *Keep recent dictations* turns saving off. *Clear*
  removes what is already there.
- Text going into a password box is not saved.

## Corrections

Settings → Voice & AI → *Corrections* replaces a word the provider keeps
getting wrong ("heard as" → "replace with") in every recording, before any
rewrite.

- Whole words only; case does not matter.
- In Arabic, diacritics, tatweel and the forms of alef are always ignored.
  Two options: treat ى/ي and ة/ه as the same letter, and match after a joined
  و ف ب ل ك or ال.
- Overview → Recent → *Correct* fixes a past dictation. When you make the
  same change twice, it becomes a correction, with a notice and *Undo*. Words
  your fix adds (English or Arabic) are offered for the term list, and join
  it only when you press *Add*.
- *Learn from my edits in other apps* (experimental, off by default): after a
  paste, Tamtama reads that text field for up to 30 seconds. When you fix
  the same word twice, the fix becomes a correction. Never in password fields
  or terminals; nothing it reads is saved or sent.

## Style per app

Settings → Appearance & system → *Style per app* (experimental, off by
default). When a recording starts, Tamtama reads the process name of the
app in front (never its title or contents) and uses the first rule that lists
it.

- A rule has apps, a style (neutral, personal, work, email or technical), an
  optional mode and its own Enter setting.
- The style shapes Rewrite and Technical only.
- A rule's mode calls the text model for every recording in those apps: it
  needs a text key and adds to the cost. The setting says so.
- *Restore default rules* brings back the built-in rules: technical for
  terminals, code editors and AI apps; email for mail apps; work for work chat
  and Office; personal for WhatsApp, Telegram, Discord and other messengers;
  neutral for browsers and any other app.

## Command shortcut

Settings → Voice & AI → *Command shortcut* (experimental, off until you set
one). Select text in any app, hold the shortcut, and say what to do: "make it
shorter", "translate to English", "what does this mean?".

- The text model replaces the selection with its result. A question's answer
  goes to the clipboard instead, and the selection is left alone.
- With nothing selected, a notice says so and nothing happens.
- Not in terminals, password fields, read-only text, apps running as
  administrator or Tamtama itself.
- If the selection or the window changed before the result arrived, nothing
  is replaced and the result is on the clipboard.
- At most 6,000 characters of selection. The command needs a text key.
- Recent shows the command with what you said. *Copy original* copies the
  text it replaced; Ctrl+Z in the app usually undoes it too.
- It must differ from the dictation shortcut.

## Delivery

- The text is pasted into the window that is in front when it is ready. If
  pasting is not possible, it is typed instead. When the control panel is in
  front, nothing is pasted: the text is left on the clipboard with a notice,
  and Enter is not pressed. Both switches are under
  Settings → Appearance & system: turn off *Paste into the active app* to
  stop pasting, and turn on *Auto-copy to clipboard* to keep every result on
  the clipboard.
- In a terminal, every run of line breaks becomes one space, so one dictation
  can never run several commands.
- In chat apps where Enter sends (Slack, Teams, Discord, WhatsApp, Telegram),
  a typed line break is Shift+Enter, so a two-line dictation stays one
  message.
- Windows does not let other apps type into a program that runs as
  administrator. Tamtama leaves the text on the clipboard and tells you.
- After a paste, your previous clipboard is put back (text, formatted text,
  images and copied files, up to 32 MB), unless *Auto-copy to clipboard* is
  on or you copied something new meanwhile. What could not be kept is
  reported in a notice.

## Auto-Enter

When it is on (Settings → Appearance & system, off by default), Tamtama
presses Enter after the text is delivered, so a chat message sends itself.
The ⏎ button on the recording pill switches it on or off.

- Enter is pressed only after text was actually delivered.
- It is pressed only if the window in front is still the one you started
  dictating in.
- It is never pressed in a password field, or when the text went to the
  clipboard instead.
- A *Style per app* rule can turn it off for its apps, or on (not in
  browsers, terminals or chat apps where Enter sends).
- In a terminal it runs a single line, because line breaks were merged.

Turn it on only for apps where sending right away is what you want.

## Settings that depend on the speech provider

Providers support different features. Settings adapts to the one you pick:

- **Get an API key** under each key field opens that provider's key page in
  your browser (not shown for a custom endpoint).
- Settings a provider does not use are hidden, and keep their value.
- Options a provider refuses (for example Auto with Deepgram) are disabled,
  with the reason.
- Known provider limits are explained under the field.
- Groq and Soniox are the providers used against their live services during
  development. The other named providers are built from the provider's
  documentation and are marked *experimental*; the Custom Endpoint is not
  tested by us.
- When a provider announces that it will stop serving a model, the date and
  the replacement are shown under the model field.
- After you save, the saved key is checked once in the background. A
  rejected key shows in red; a provider that could not check it (busy, rate
  limit, timeout) shows *Not verified* in orange, and the settings stay saved.
- A local server (`localhost`) needs no key.

## Appearance and accessibility

- Settings → Appearance & system → *Interface size* scales the whole control
  panel. Narrow windows stack the settings in one column.
- Windows contrast themes are followed: borders, focus rings and states use
  the system colours.
- Every control can be reached with the keyboard and shows a focus ring.
- The Arabic interface runs right to left; addresses, model names and keys
  stay left to right.

## The widget

- The floating widget stays above other windows. If a monitor is unplugged
  or the resolution changes, it moves back onto a visible screen.
- Tray menu → *Reset position* brings it back to its default place.
- When something goes wrong, the widget shows a short message; hover over it
  to read the full text.

## Logs

Settings → Privacy & about → *Open logs folder* opens the log. It contains
counts, timings and short error messages, never your dictated text, your
keys or audio. It helps when reporting a problem.

## Updates

Tamtama does not check for updates by itself. Settings → Privacy & about →
*Check for updates* opens the latest release on GitHub in your browser.
