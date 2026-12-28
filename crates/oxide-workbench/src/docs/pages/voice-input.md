---
id: voice-input
title: Voice Input
group: Editing
order: 24
summary: Speaking instead of typing, into the editor, a field or an agent's prompt: Whisper on this computer, or the system's dictation.
---
{{action:ide.voiceInput}} (**Edit ▸ Voice Input**) turns what you say into text, typed where the caret is: in the editor, a search field, a dialog's field, or an agent's prompt. In a coding agent's chat, the microphone beside **Add Context** does the same for the prompt.

## Speaking

1. Put the caret where the text should go, then choose **Edit ▸ Voice Input**. The status bar shows **Listening…**.
2. Speak. Words are typed at the caret about a second after you say them, once Whisper is sure of them; it doesn't change them afterwards.
3. Choose **Voice Input** again (or click the microphone again) to stop. After two minutes listening stops by itself.

The status bar shows **Transcribing what you said** for a moment while the last words are typed. In the editor and an agent's prompt, words keep coming if you click somewhere else; another field gets the rest when you stop. If the place you started from has gone, the text is copied instead and a notification shows it. Silence gives no text.

In an agent's prompt, a waveform moves while OxIDE listens, with the time so far: bars as tall as you're loud, dots when it's quiet. If it stays dots while you speak, the microphone isn't hearing you. Press Enter or click **Send** while you speak to stop, and to send the prompt once your last words are in it.

The first time, macOS asks whether OxIDE may use the microphone. If you said no, Voice Input says it heard nothing: allow OxIDE in **System Settings ▸ Privacy & Security ▸ Microphone**.

## Whisper, on this computer

By default OxIDE recognizes speech with OpenAI's Whisper model, run on your computer: nothing you say is sent anywhere. Whisper needs its model, which OxIDE downloads once from Hugging Face the first time you use Voice Input, after asking. While it downloads, the status bar shows its progress and a notification says when it's ready. Each file is checked against the checksum OxIDE expects. Models are kept in the `models/whisper` folder beside `settings.toml`.

## The system's dictation

OxIDE can use macOS's own dictation instead (as **Edit ▸ Start Dictation…** does), which types into the focused text as you speak; System Settings ▸ Keyboard ▸ Dictation sets its language and whether it runs on your Mac. OxIDE uses it when you choose it, when you decline Whisper's download, and when Whisper can't run (no microphone, a model that won't load). On Windows, press Win+H for Windows' dictation.

## Settings

In **Settings ▸ Tools ▸ Voice Input**:

| Setting | Default | What it does |
|---|---|---|
| **Recognize speech with** | Whisper, on this computer | Whisper, or the system's dictation. |
| **Whisper model** | Base, English (290 MB) | Tiny (151 MB) is fastest; Small (967 MB) hears best and takes longest. The English models are better at English; the others hear any language. A model you choose is downloaded the next time you speak. |
| **Language spoken** | empty | For a model that hears any language, its code (`en`, `de`, `fr`, `ja`…). Empty: Whisper tells from what it hears. |
