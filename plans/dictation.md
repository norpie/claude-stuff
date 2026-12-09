# Plan: `dictation`, speech to text in the composer (2026-12-09)

PLAN.md's `dictation`: dictation in the phone app's composer, on the device, with the model downloaded from
settings.

## Where it starts

The app (`crates/claude-app`) has no audio code and no `RECORD_AUDIO` permission. Its native parts are Kotlin
Tauri plugins in `gen/android/.../local/claude/app/` (`NotifierPlugin`, `KeepAlivePlugin`) with a Rust side
in `src/` (`notifier.rs`, `keepalive.rs`). The composer is in `ui/transcript.js`; the settings screen is
`ui/settings.js`, backed by `src/settings.rs`.

## Decisions

1. **The exit (the user's, 12-09).** As in PLAN.md.
2. **Scope (the user, 12-09).** English only. The composer only (not the queue's answer box or the questions'
   text fields). Record then transcribe; no text while speaking.
3. **The model (the user, 12-09).** Parakeet TDT 0.6B, int8, through sherpa-onnx; v2 (English only) over v3
   (multilingual, slightly worse on English, can pick the wrong language), unless the spike shows v3 clearly
   better on the device. Downloaded only when asked for in settings, removable there.

## Stages

1. **Spike** (in progress). sherpa-onnx's Android library in the Gradle project; the APK's growth; Parakeet
   v2 (and v3 for comparison) timed on 10, 30 and 60 s clips on the Note20, with peak memory. Exit: the
   numbers in the log, and the model and integration route settled.
   - [ ] the library builds into the APK (arm64 only), its size noted
   - [ ] timings and memory on the Note20
2. **The feature**. The settings card (download with progress, checksum, resume or cancel, size, delete); the
   mic button in the composer once the model is installed; `RECORD_AUDIO` asked on first use; the text
   inserted at the cursor; the button hidden on desktop. Exit: checked on the Note20, then on the S24 by the
   user.
   - [ ] settings card and download
   - [ ] recording and transcription
   - [ ] composer button

## Left open

## Log

- 2026-12-09 19:50 Milestone opened; worker started on `briefs/dictation.md`.
