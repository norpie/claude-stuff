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

  function routed(hash) {
    const on = hash === "#settings";
    $("settings").hidden = !on;
    if (on) load();
  }

  for (const id of ["quiet-on", "quiet-start", "quiet-end"]) $(id).addEventListener("change", save);
  $("settings-open").addEventListener("click", () => { location.hash = "#settings"; });

  return { routed };
})();
