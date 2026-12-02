"use strict";

// The study controls: theme and window size. Not part of the app.

function setTheme(t) {
  if (t === "system") document.documentElement.removeAttribute("data-theme");
  else document.documentElement.setAttribute("data-theme", t);
  document.querySelectorAll("[data-theme-set]").forEach((b) => b.setAttribute("aria-pressed", b.dataset.themeSet === t));
  try { localStorage.setItem("theme", t); } catch {}
  requestAnimationFrame(() => window.usageWindow.render());
}
function setSize(s) {
  const [w, h] = s.split("x");
  const win_ = document.getElementById("win");
  win_.style.setProperty("--w", `${w}px`);
  win_.style.setProperty("--h", `${h}px`);
  win_.classList.toggle("narrow", +w < 520);
  document.querySelectorAll("[data-size]").forEach((b) => b.setAttribute("aria-pressed", b.dataset.size === s));
  try { localStorage.setItem("size", s); } catch {}
  setTimeout(() => window.usageWindow.render(), 280);
}
document.querySelectorAll("[data-theme-set]").forEach((b) => (b.onclick = () => setTheme(b.dataset.themeSet)));
document.querySelectorAll("[data-size]").forEach((b) => (b.onclick = () => setSize(b.dataset.size)));
if (window.VIEW) {
  const when = new Intl.DateTimeFormat(undefined, { weekday: "short", hour: "2-digit", minute: "2-digit" });
  document.getElementById("study-note").textContent =
    `Data from ${window.VIEW.state.shared?.host ?? "this machine"}, ${when.format(new Date(window.VIEW.generated_at))}`;
}

let stored = {};
try { stored = { theme: localStorage.getItem("theme"), size: localStorage.getItem("size") }; } catch {}
setTheme(stored.theme ?? "system");
setSize(stored.size ?? "560x700");
