# Brief: dictation in the app's composer, with Parakeet on the device

Role: worker. Branch: `worktree-dictation` from `main`. Files it may touch: `crates/claude-app/` (its `src/`,
`ui/`, `gen/android/`, `capabilities/`, `Cargo.toml`), `nix/android-shell.nix` and `nix/android-scripts.nix`
if the build needs it, `Cargo.lock`, this brief. Milestone `dictation` (`plans/dictation.md`, the lead's).

## Where it stands

Done (20:26), on branch `worktree-agent-a80b1403140deaf34`, ready to land. Spike: Parakeet v2 decodes 30 s
in 3–4 s on the Note20 at 4 threads, peak RSS 1.1 GB; sherpa-onnx's AAR is pinned in nix (`SHERPA_ONNX_AAR`),
and the APK grows from 21.0 MB to 49.0 MB. The feature passed on the Note20 (Findings): download, cancel,
resume after a force-stop, the checksum, the mic permission, a dictated clip in the composer, delete, and
the button gone. Lint clean; 1143 workspace tests and 14 node tests pass; `claude-app-apk` builds.

Open: nobody has spoken into a real mic (the test path fed a file; the real mic recorded a quiet room), so
the user's check on the S24 is the first spoken test. The desktop's lack of a card and a button holds by
construction (`available` is false off Android) and wasn't seen on the page. `docs/code.md` needs
`src/dictation.rs`, `ui/dictation.js` and `DictationPlugin.kt` (the lead's file). Full workspace runs failed
timing tests in claude-notify/claude-hub under parallel load (told the lead; log `/tmp/dict-spike/nextest1.log`).
Nothing is left running. The coder's worktree is removed. Device settings are as they were.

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

Paths below are under `crates/claude-app/` unless they start with `nix/`; `app/` is `gen/android/app/`,
Kotlin is `app/src/main/java/local/claude/app/`. The model: Parakeet TDT 0.6B v2 int8, base URL
`https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/resolve/main/`, files:

| file | bytes | sha256 |
| --- | --- | --- |
| `encoder.int8.onnx` | 652282309 | `92a10bd9c23936ea0566c29f963bc57c2a5df4261b6a8921c39abea66557ca8b` |
| `decoder.int8.onnx` | 7257753 | `4d097bae3bac5c96018d5293ba39f1b657296102b142affda40378f38b020f41` |
| `joiner.int8.onnx` | 1739080 | `77a29f3e5ac7d37074e0af465391b80f314015d5b97f0f90c6c7767f1d56f428` |
| `tokens.txt` | 9384 | `ec182b70dd42113aff6c5372c75cac58c952443eb22322f57bbd7f53977d497d` |

1. **The library in the build** (done in the spike, by me): `nix/android-shell.nix` (`SHERPA_ONNX_AAR`),
   `app/build.gradle.kts` (the dependency, other ABIs excluded), `app/proguard-rules.pro` (keep
   `com.k2fsa.sherpa.onnx.**`). Check: `claude-app-apk` builds; the APK's growth noted in Findings.
2. **Download, in Rust**: new `src/dictation.rs`; `Cargo.toml` (`ureq` and `sha2`, workspace versions; add
   `sha2` to the root `Cargo.toml`'s `[workspace.dependencies]`); `src/lib.rs` (commands); `Cargo.lock`.
   - The model's files as a table (name, size, sha256) and a base URL, both passed in so tests can point
     at a local server. Kept in `<data>/dictation/parakeet-tdt-0.6b-v2-int8/`.
   - Status from disk plus the running download: `{ available, installed, bytes_total, bytes_done,
     downloading, error }`. `available` is true only on Android. `installed` = every file present at its
     final name with its size (hashes are checked once, when a file completes, not on every status).
   - Download on a thread (blocking `ureq`): each missing file to `<name>.part`, resumed from the part's
     length with a `Range` header (a 200 instead of 206 starts the file over; a part as long as the file
     skips the request); hashed as it is written (rehash the existing part's bytes first when resuming);
     on completion a wrong size or hash deletes the part and stops with an error naming the file, a right
     one renames it. Progress reaches the page as a `dictation` event (the status), at most every 250 ms
     and at the end. Cancel sets a flag checked between chunks and keeps the parts. Only one download at
     a time. Delete cancels any download, waits for it, removes the directory.
   - Commands: `dictation_status`, `dictation_download`, `dictation_cancel`, `dictation_delete`.
   - Tests (in the module or `tests/dictation.rs`) against a local `std::net::TcpListener` server that
     serves small fake files and honours `Range` (and a mode that ignores it): a fresh download installs;
     a cancel then download resumes with a `Range` request from the part's length and installs; a server
     ignoring `Range` still ends installed; a wrong hash leaves no part, not installed, and the error names
     the file; delete removes it all; status counts bytes from parts.
   Check: the lint and tests from `AGENTS.md`.
3. **Recording and transcription, on Android**: new Kotlin `DictationPlugin.kt`; new `src/dictation.rs`
   bridge part (or `src/dictation/` split if it grows) in the `keepalive.rs`/`notifier.rs` shape
   (`register_android_plugin`, `run_mobile_plugin_async`), registered in `src/lib.rs`;
   `app/src/main/AndroidManifest.xml` (`RECORD_AUDIO`).
   - Plugin commands: `start { modelDir }` asks `RECORD_AUDIO` through Tauri's plugin permission API
     (`@TauriPlugin(permissions = [Permission(strings = [RECORD_AUDIO], alias = "microphone")])`,
     `requestPermissionForAlias` with a `@PermissionCallback`); a refusal rejects with a message the page
     shows as is ("Microphone access was refused: allow it in Android's settings for Claude"). Granted:
     `AudioRecord` at 16 kHz mono PCM 16-bit (`VOICE_RECOGNITION` source) on a thread into a growing float
     buffer, and the recognizer (`OfflineRecognizer`, `assetManager` null, nemo transducer config, 4
     threads, greedy search) created on another thread if not already held. `stop` ends the recording,
     waits for the recognizer, decodes, resolves `{ text }` (trimmed). `cancel` drops the recording.
     `release` frees the recognizer (called by delete); the recognizer is also freed 2 minutes after its
     last use. Recording stops by itself at 5 minutes.
   - A test path: if `getExternalFilesDir(null)/dictation-test.wav` exists, `start` reads its samples
     (sherpa-onnx's `WaveReader`) instead of the mic, after the permission step. Logged when used.
   - Rust commands `dictation_start`, `dictation_stop` (returns the text), `dictation_cancel_recording`;
     on the desktop they return an error. `dictation_delete` calls `release` first on Android.
   - From step 2's review: a read stalled on a dead connection holds cancel and delete (ureq has no
     per-read timeout). `delete` waits at most 2 s for the download thread, then removes the files anyway;
     a cancelled thread never renames a part or sets an error afterwards. Log (keepalive's `log`) each
     file's request and response status (200 or 206), so the device run shows a resume through Hugging
     Face's redirect kept its `Range`.
   Check: the lint and tests; `claude-app-apk` builds.
4. **The page**: `ui/settings.js`, `ui/index.html`, `ui/transcript.js`, `ui/style.css`; a node test in
   `tests/` if the cursor insertion is a pure function worth one.
   - Settings: a Dictation card, hidden unless `available`. Not installed: "Speech model (Parakeet,
     English), 661 MB, kept on this phone" and Download (Resume, with the bytes so far, when parts exist).
     Downloading: a progress bar with MB done of total and Cancel. An error in words with Retry.
     Installed: "Installed, 661 MB" and Delete (with a confirm). Updated from the `dictation` event.
   - Composer: a mic button beside Send, shown only when `available && installed` (status read when the
     transcript opens and on the `dictation` event). Tap: recording (the button shows it, e.g. red with a
     stop square); tap again: transcribing (disabled, a spinner or "…"); then the text inserted at the
     cursor (replacing a selection, a space added between it and a word before or after), the cursor after
     it, the same input handling as typing (resize, draft). An error shows as the app's toast. Leaving the
     transcript while recording cancels the recording.
   Check: the lint and tests; `node --test crates/claude-app/tests/`; the desktop app starts and shows no
   card and no button; `claude-app-apk` builds.
5. **On the Note20** (me): install, download from settings (and cancel/resume once), dictate a sentence
   through the test path and once by the mic if a sound source is at hand, the text in the composer, delete
   the model, the button gone. Notes and timings in Findings.

Steps 2 to 4 write code, so a `coder` builds them, resumed step by step; step 1 is done in the spike and
step 5 is runs on the device, so both stay with me.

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

### Spike (12-09 19:45–)

Timings on the Note20 (Exynos 990, 8 cores, 11 GB) with sherpa-onnx v2.0.4's Android libraries (the
`android.tar.bz2` release's `jniLibs/arm64-v8a`, the same code as the AAR), driven by a small C program over
the C API (`/tmp/dict-spike/src/bench.c`, NDK clang; the termux CLI build needs a newer libc++ than NDK 29's).
Clips: 16 kHz mono cuts at 1:00 of LibriVox's *Art of War* ch. 1 (public domain), 10/30/60 s. Peak memory is
`toybox time -v`'s max RSS of the whole process. "Load" is creating the recognizer (reading 661 MB of model).

| model, threads | load | 10 s | 30 s | 60 s | peak RSS (10 / 30 / 60 s run) |
| --- | --- | --- | --- | --- | --- |
| v2, 4 | 4.9–6.4 s | 1.39 s | 3.30 s | 7.69 s | 0.85 / 1.09 / 1.44 GB |
| v2, 4, one process, all clips | 3.9 s | 0.74 s | 3.17 s, 3.68 s again | 9.13 s | 1.58 GB |
| v2, 2 / 6 / 8 (30 s) | 4.9 / 3.0 / 4.7 s | | 4.52 / 2.55 / 4.49 s | | 1.09 GB |
| v3, 4 | 4.5–6.5 s | 1.36 s | 4.10 s | 7.56 s | 0.86 / 1.10 / 1.45 GB |

- A 30 s clip decodes in about 3–4 s at 4 threads, under the brief's 5 s bar. Runs vary by about ±30%
  (thermal, page cache); 6 threads was fastest once but not tried twice, 8 is slower (the little cores).
  4 threads is the default.
- Loading takes 4–6 s on top, so the recognizer is created when recording starts (in parallel with speech)
  and kept for a while after, not per clip.
- Memory: about 0.85 GB with the model loaded, growing with clip length to 1.4 GB at 60 s. Fine on the
  Note20 (5.7 GB available at the time); the model is released when idle.
- Accuracy: v2 had the text right with punctuation and casing on all three clips. v3 heard "Commander" as
  "COMDER"/"CMDE" and dropped all punctuation and casing on the 60 s clip. **v2 it is**, as decided.
- Model files (Hugging Face `csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8`, served one by one with
  LFS sha256): `encoder.int8.onnx` 652,282,309 B `92a10bd9…a8b`, `decoder.int8.onnx` 7,257,753 B `4d097bae…41`,
  `joiner.int8.onnx` 1,739,080 B `77a29f3e…428`, `tokens.txt` 9,384 B (no LFS; sha256 to compute). Total
  661 MB; no archive to extract. Full hashes in the Steps.

Build route:
- sherpa-onnx has no Android artifact on Maven Central; JitPack's `com.github.k2-fsa:sherpa-onnx` is the JVM
  build (desktop natives), not Android. The route is the GitHub release AAR, pinned by nix `fetchurl` in
  `nix/android-shell.nix` as `SHERPA_ONNX_AAR`, read by `app/build.gradle.kts` as `implementation(files(..))`.
  Nothing large is committed.
- Of the two AARs, `sherpa-onnx-static-link-onnxruntime-2.0.4.aar` (42 MB, sha256 `0a8a733a…087`) has one
  `libsherpa-onnx-jni.so` per ABI (26.5 MB for arm64) against 29.2 MB for the shared one's jni + onnxruntime.
  Other ABIs are excluded in `packaging.jniLibs`. R8 needs `-keep class com.k2fsa.sherpa.onnx.** { *; }`
  since the JNI side reads the config classes' fields by name.
- **APK growth**: `claude-app-apk` built with it (19:55): 21.0 MB → 47.6 MB (+26.6 MB): the library stored
  uncompressed (26.5 MB, as AGP does for minSdk ≥ 23 so it loads straight from the APK) and the dex +75 KB.
  `useLegacyPackaging = true` would ship it deflated (9.8 MB) but extract it at install, so the phone holds
  both; left at the default. The Rust library is byte-identical to `main`'s.
- Neither stop condition holds (30 s in 3–4 s; nothing large committed), so the feature goes ahead without
  asking the lead.

### On the Note20 (12-09 20:17–20:23), step 4's APK (48.97 MB)

A temporary hub (`target/debug/claude-hub serve` on :47950, state in `/tmp/dict-hub`, machine `dict-test`)
with one fake session: `/mod/hello` and `/mod/events` by curl over the mod socket, and a curl loop on
`/mod/poll` to keep it live. Paired by paste; the Samsung keyboard put a space after `?` in the payload
(`unsupported pairing payload version`), so the payload went in as `pair?&v=1&...`.

- **Download**: Download showed "Downloading the speech model: 145 MB of 661 MB" with a bar and Cancel
  (about 25 MB/s here). Cancel at 258 MB: "Resume (258 MB so far)". Resume, then the app force-stopped
  mid-download at 354 MB, reopened: "Resume (354 MB so far)". Resume finished: "Installed, 661 MB". Log:
  `encoder.int8.onnx from byte 0: 200`, `from byte 258053051: 206`, `from byte 354010558: 206`, then the
  small files `200`: the `Range` survives Hugging Face's redirect to its CDN, and the hash over the resumed
  parts passed.
- **Permission**: the first mic tap showed Android's "Allow Code Remote to record audio?". Don't allow: the
  toast "Microphone access was refused: allow it in Android's settings for Claude" and the button back to
  idle. The app is called "Code Remote" on Android, so the text now says that (5c36e89). A second tap asked
  again; "While using the app" granted it.
- **The real mic**: recording showed the red stop square and Android's green mic dot; 5 s of a quiet room,
  stopped: "recognizer loaded in 2681 ms", "5 s decoded in 518 ms", nothing inserted (silence). Nobody
  spoke: no sound source was at hand that wouldn't play into the user's room.
- **Dictating a sentence** (the test path, `dictation-test.wav` in the app's external files dir): with
  "Note:" typed in the composer, 10 s of the LibriVox clip gave "Note: four, the Commander five, Method and
  Discipline The moral law causes the people to be in complete accord with their ruler," in the composer,
  spaced after the colon, the spinner on the mic while it decoded; "10 s decoded in 908 ms". The 30 s
  clip: "30 s decoded in 3225 ms" (the model already loaded).
- **Delete**: Delete, then "Delete the model" (with Cancel): the card back to "Speech model (...), 661 MB,
  kept on this phone" and Download; the session's composer without the mic button.
- Cleanup: the composer emptied (nothing sent), the test hub removed in the app and stopped by PID with its
  poll loop, `/data/local/tmp/dict` and the test clip deleted. `RECORD_AUDIO` set back to not granted with
  its user-set flags cleared, as before the run (revoking it restarted the app). The Note20's screen timeout
  (600000 ms) was read, not changed. The Note20 keeps step 4's APK installed.
