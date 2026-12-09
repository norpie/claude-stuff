# Brief: dictation in the app's composer, with Parakeet on the device

Role: worker. Branch: `worktree-dictation` from `main`. Files it may touch: `crates/claude-app/` (its `src/`,
`ui/`, `gen/android/`, `capabilities/`, `Cargo.toml`), `nix/android-shell.nix` and `nix/android-scripts.nix`
if the build needs it, `Cargo.lock`, this brief. Milestone `dictation` (`plans/dictation.md`, the lead's).

## Where it stands

Not started.

## The deliverable

A mic button in a session's composer (`ui/transcript.js`). Tap to record, tap again to stop; the clip is
transcribed on the phone and the text inserted at the cursor, for editing before sending. English only. The
button shows only once the model is installed and only on Android.

The model is downloaded only when asked for, from a new Dictation card on the settings screen
(`ui/settings.js`): its size before downloading, progress, cancel, resume after an interruption, a checksum
check, and delete. Stored in the app's private storage.

`RECORD_AUDIO` is asked for the first time the mic is tapped; a refusal is shown in words, not as a dead button.

## The evidence

- The native parts are Kotlin Tauri plugins with a Rust side: `NotifierPlugin.kt` + `src/notifier.rs`,
  `KeepAlivePlugin.kt` + `src/keepalive.rs` (`register_android_plugin`, `run_mobile_plugin`). A
  `DictationPlugin` in the same shape is the expected route: `AudioRecord` at 16 kHz mono, the model through
  sherpa-onnx's Kotlin API (`OfflineRecognizer` with a NeMo transducer config).
- Model: Parakeet TDT 0.6B v2 int8 for sherpa-onnx, `csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8`
  on Hugging Face (also in k2-fsa/sherpa-onnx's `asr-models` release); v3 int8 is about 487 MB as an archive.
  Download the individual files rather than the `.tar.bz2` if the repo serves them, so no extraction is needed.
- Settings are `src/settings.rs` (`<data>/settings.json`) and `settings`/`set_settings`; the download state
  needn't go there if the files on disk say it.
- The APK is built with `claude-app-apk` (`nix/android-scripts.nix`) in `nix develop .#android`.

## Steps

<Yours, before any code, after the spike.>

## What a good answer looks like

1. **Spike first**, and its numbers in Findings before the feature: how sherpa-onnx gets into the build (a
   Maven artifact, or the release AAR vendored, arm64 only), how much the APK grows, and Parakeet v2's time
   and peak memory on 10, 30 and 60 s English clips on the Note20 (and v3's, for comparison). If a 30 s clip
   takes more than about 5 s on the Note20, or the build route needs something large committed to the repo,
   message the lead with the numbers before building the feature.
2. **The feature** as above, checked on the Note20: download from settings, dictate a sentence, the text in the
   composer, delete the model, the button gone. The desktop build still builds and shows no button.
3. Tests where there is logic to test outside the device (download state, resume, checksum), the lint and
   tests from `AGENTS.md`, and `claude-app-apk` building.

The Note20 is the only device: `flock /tmp/note20.lock`, `ANDROID_SERIAL` set, the lock given back between
runs. Never the S24. Audio for the timings can be generated or a public-domain recording pushed to the phone;
a test path that transcribes a file is fine to keep if it's small.

## Findings
