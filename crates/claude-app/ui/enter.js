"use strict";

// Enter on a physical keyboard: "press", "repeat" while it is held, or null for an on-screen
// keyboard's and whenever it isn't certain. On Android only the app can tell (HardwareEnter.kt): it
// numbers the presses, and each number counts once.
let enterSeen = 0;
function hardwareEnter(e) {
  if (!/Android/.test(navigator.userAgent)) return e.repeat ? "repeat" : "press";
  const latest = window.HardwareEnter ? window.HardwareEnter.latest() : 0;
  const number = Math.abs(latest);
  if (!number || number === enterSeen) return null;
  enterSeen = number;
  return latest < 0 ? "repeat" : "press";
}

// What Enter does in the composer: "send", "newline", "pick" (the slash menu's first row), "none"
// (nothing at all), or null to leave the key to the page, which adds a newline.
function enterAction(e, hardware, menuOpen) {
  if (e.isComposing || e.keyCode === 229 || e.shiftKey || e.altKey) return null;
  if (e.ctrlKey || e.metaKey) return "newline";
  if (!hardware) return null;
  if (hardware === "repeat") return "none";
  return menuOpen ? "pick" : "send";
}
