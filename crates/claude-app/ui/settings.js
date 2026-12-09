// The settings screen (#settings), opened from the gear on home: one card per group of settings,
// read with `settings` and written with `set_settings` (src/settings.rs).
"use strict";

const Settings = (() => {
  const quiet = () => ({
    on: $("quiet-on").checked,
    start: $("quiet-start").value,
    end: $("quiet-end").value,
  });

  async function load() {
    try {
      const s = await invoke("settings");
      $("quiet-on").checked = s.quiet.on;
      $("quiet-start").value = s.quiet.start;
      $("quiet-end").value = s.quiet.end;
    } catch (e) { toast(String(e)); }
  }

  async function save() {
    const quietNow = quiet();
    if (!quietNow.start || !quietNow.end) { toast("Pick both times."); load(); return; }
    try {
      await invoke("set_settings", { settings: { quiet: quietNow } });
    } catch (e) { toast(String(e)); load(); }
  }

  // ---- the speech model: Download, progress with Cancel, Delete after a second tap ----

  const mb = (n) => `${Math.round(n / 1e6)} MB`;
  let confirmingDelete = false;

  function renderDictation() {
    const s = Dictation.get();
    $("dict-card").hidden = !s.available;
    if (!s.available) return;
    if (!s.installed || s.downloading) confirmingDelete = false;
    const main = $("dict-main");
    const text = $("dict-text");
    $("dict-bar").hidden = !s.downloading;
    $("dict-cancel").hidden = !s.downloading && !confirmingDelete;
    $("dict-cancel").textContent = "Cancel";
    $("dict-error").hidden = !s.error || s.downloading;
    $("dict-error").textContent = s.error || "";
    main.hidden = s.downloading;
    main.disabled = false;
    if (s.downloading) {
      $("dict-fill").style.width = `${s.bytes_total ? Math.min(100, (100 * s.bytes_done) / s.bytes_total) : 0}%`;
      text.textContent = `Downloading the speech model: ${mb(s.bytes_done)} of ${mb(s.bytes_total)}`;
    } else if (s.installed) {
      text.textContent = `Installed, ${mb(s.bytes_total)}`;
      main.textContent = confirmingDelete ? "Delete the model" : "Delete";
    } else {
      text.textContent = `Speech model (Parakeet, English), ${mb(s.bytes_total)}, kept on this phone`;
      main.textContent = s.error ? "Retry"
        : s.bytes_done > 0 ? `Resume (${mb(s.bytes_done)} so far)` : "Download";
    }
  }

  $("dict-main").addEventListener("click", async () => {
    const s = Dictation.get();
    try {
      if (s.installed) {
        if (!confirmingDelete) { confirmingDelete = true; renderDictation(); return; }
        confirmingDelete = false;
        $("dict-main").disabled = true;
        await invoke("dictation_delete");
      } else {
        await invoke("dictation_download");
      }
    } catch (e) { toast(String(e)); }
    renderDictation();
  });
  $("dict-cancel").addEventListener("click", () => {
    if (confirmingDelete) { confirmingDelete = false; renderDictation(); return; }
    invoke("dictation_cancel").catch((e) => toast(String(e)));
  });
  Dictation.onChange(renderDictation);

  function routed(hash) {
    const on = hash === "#settings";
    $("settings").hidden = !on;
    if (on) { load(); Dictation.refresh(); }
  }

  for (const id of ["quiet-on", "quiet-start", "quiet-end"]) $(id).addEventListener("change", save);
  $("settings-open").addEventListener("click", () => { location.hash = "#settings"; });

  return { routed };
})();
