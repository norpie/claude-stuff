// The speech model's state, shared by the settings card (settings.js) and the composer's mic
// button (transcript.js): read with `dictation_status`, kept current by the `dictation` event
// (src/dictation.rs). Also the one pure piece of dictation, where the text goes.
"use strict";

const Dictation = (() => {
  let status = { available: false, installed: false, bytes_total: 0, bytes_done: 0, downloading: false, error: null };
  const listeners = [];

  function receive(s) {
    status = s;
    for (const f of listeners) f(status);
  }

  async function refresh() {
    try { receive(await invoke("dictation_status")); } catch (e) { /* the card stays hidden */ }
  }

  // `inserted` goes in place of the selection start..end of `text`, with a space between it and a
  // word on either side. Returns the new text and the cursor, which sits right after the inserted
  // words. Nothing said (blank) changes nothing.
  function insertAt(text, start, end, inserted) {
    const words = inserted.trim();
    const s = Math.max(0, Math.min(start, end, text.length));
    const e = Math.min(text.length, Math.max(start, end));
    if (!words) return { text, cursor: s };
    const before = text.slice(0, s);
    const after = text.slice(e);
    const lead = before && !/[\s(\[{]$/.test(before) ? " " : "";
    const trail = after && !/^[\s.,;:!?)\]}]/.test(after) ? " " : "";
    return {
      text: before + lead + words + trail + after,
      cursor: before.length + lead.length + words.length,
    };
  }

  return {
    receive, refresh, insertAt,
    get: () => status,
    onChange(f) { listeners.push(f); },
  };
})();
