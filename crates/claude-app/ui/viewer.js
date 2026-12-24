// The full-screen image viewer: pinch or wheel to zoom, drag to pan, double-tap to zoom in and out. Back,
// Escape, the close button and a tap at fit size close it. Loaded before the scripts that call `Viewer.open`,
// so it uses getElementById rather than their helpers.
const Viewer = (() => {
  const MAX_Z = 8;
  const DOUBLE_Z = 2.5;
  const TAP_MS = 300;
  const TAP_PX = 10;
  const DOUBLE_PX = 30;
  const FIT_EPS = 1.01;

  const el = document.getElementById("img-view");
  const img = el.querySelector(".iv-img");
  const bar = el.querySelector(".iv-bar");
  const labelEl = el.querySelector(".iv-label");
  const saveBtn = el.querySelector(".iv-save");
  const closeBtn = el.querySelector(".iv-close");

  let nw = 0, nh = 0, fit = 1, z = 1, tx = 0, ty = 0;
  let url = "", name = "";
  // Android's WebView drops `<a download>` clicks (no download listener), so the app saves there.
  const onAndroid = /Android/.test(navigator.userAgent);
  const pointers = new Map(); // pointer id -> { x, y }
  let tap = null; // the gesture's first press: { x, y, t, pinched }
  let lastTap = null;
  let tapTimer = 0;
  let animTimer = 0;

  const isOpen = () => !el.hidden;

  function clamp() {
    const s = fit * z;
    const w = nw * s, ht = nh * s;
    const vw = el.clientWidth, vh = el.clientHeight;
    tx = w <= vw ? (vw - w) / 2 : Math.min(0, Math.max(vw - w, tx));
    ty = ht <= vh ? (vh - ht) / 2 : Math.min(0, Math.max(vh - ht, ty));
  }

  function apply() {
    clamp();
    img.style.transform = `translate(${tx}px, ${ty}px) scale(${fit * z})`;
  }

  function zoomAt(px, py, nz) {
    nz = Math.min(MAX_Z, Math.max(1, nz));
    const r = nz / z;
    tx = px - (px - tx) * r;
    ty = py - (py - ty) * r;
    z = nz;
  }

  function layout() {
    if (!nw || !nh) return;
    fit = Math.min(el.clientWidth / nw, el.clientHeight / nh);
    z = 1;
    apply();
  }

  function animate(fn) {
    clearTimeout(animTimer);
    img.classList.add("anim");
    fn();
    apply();
    animTimer = setTimeout(() => img.classList.remove("anim"), 200);
  }

  function stopAnim() {
    clearTimeout(animTimer);
    img.classList.remove("anim");
  }

  function hide() {
    el.hidden = true;
    clearTimeout(tapTimer);
    pointers.clear();
    tap = null;
    lastTap = null;
    img.removeAttribute("src");
  }

  function close() {
    if (history.state && history.state.img) history.back(); else hide();
  }

  function open(src, { label, name: fileName } = {}) {
    url = src;
    name = fileName || label || "";
    labelEl.textContent = label || "";
    labelEl.hidden = !label;
    nw = nh = 0;
    z = 1;
    stopAnim();
    img.style.visibility = "hidden";
    img.onload = () => {
      nw = img.naturalWidth;
      nh = img.naturalHeight;
      img.style.width = `${nw}px`;
      img.style.height = `${nh}px`;
      layout();
      img.style.visibility = "";
    };
    img.src = src;
    const wasOpen = isOpen();
    el.hidden = false;
    if (!wasOpen) history.pushState({ ...(history.state || {}), img: true }, "");
  }

  function setBusy(on) {
    saveBtn.disabled = on;
    saveBtn.setAttribute("aria-busy", on);
  }

  function save() {
    if (onAndroid) {
      setBusy(true);
      invoke("save_image", { name: name || "image", url })
        .then((text) => toast(String(text)), (e) => toast(String(e)))
        .finally(() => setBusy(false));
      return;
    }
    const a = document.createElement("a");
    a.href = url;
    a.download = name || "image.png";
    document.body.appendChild(a);
    a.click();
    a.remove();
  }

  function pair() {
    const [a, b] = [...pointers.values()];
    return { dist: Math.hypot(a.x - b.x, a.y - b.y) || 1, mx: (a.x + b.x) / 2, my: (a.y + b.y) / 2 };
  }

  function onTap(x, y, t) {
    if (lastTap && t - lastTap.t <= TAP_MS && Math.hypot(x - lastTap.x, y - lastTap.y) <= DOUBLE_PX) {
      clearTimeout(tapTimer);
      lastTap = null;
      animate(() => {
        if (z > FIT_EPS) { z = 1; } else { zoomAt(x, y, DOUBLE_Z); }
      });
      return;
    }
    lastTap = { x, y, t };
    clearTimeout(tapTimer);
    tapTimer = setTimeout(() => {
      lastTap = null;
      if (isOpen() && z < FIT_EPS) close();
    }, TAP_MS);
  }

  bar.addEventListener("pointerdown", (e) => e.stopPropagation());
  closeBtn.addEventListener("click", close);
  saveBtn.addEventListener("click", save);

  el.addEventListener("pointerdown", (e) => {
    stopAnim();
    el.setPointerCapture(e.pointerId);
    pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (pointers.size === 1) tap = { x: e.clientX, y: e.clientY, t: Date.now(), pinched: false };
    else if (tap) tap.pinched = true;
  });

  el.addEventListener("pointermove", (e) => {
    const p = pointers.get(e.pointerId);
    if (!p) return;
    if (pointers.size === 2) {
      const before = pair();
      p.x = e.clientX;
      p.y = e.clientY;
      const now = pair();
      zoomAt(before.mx, before.my, z * now.dist / before.dist);
      tx += now.mx - before.mx;
      ty += now.my - before.my;
    } else if (pointers.size === 1) {
      tx += e.clientX - p.x;
      ty += e.clientY - p.y;
      p.x = e.clientX;
      p.y = e.clientY;
    } else {
      return;
    }
    apply();
  });

  function release(e, cancelled) {
    if (!pointers.delete(e.pointerId)) return;
    if (pointers.size > 0 || !tap) return;
    const t = Date.now();
    const g = tap;
    tap = null;
    if (cancelled || g.pinched) return;
    if (t - g.t <= TAP_MS && Math.hypot(e.clientX - g.x, e.clientY - g.y) <= TAP_PX) onTap(e.clientX, e.clientY, t);
  }
  el.addEventListener("pointerup", (e) => release(e, false));
  el.addEventListener("pointercancel", (e) => release(e, true));

  el.addEventListener("wheel", (e) => {
    e.preventDefault();
    if (!nw) return;
    stopAnim();
    zoomAt(e.clientX, e.clientY, z * Math.exp(-e.deltaY * (e.ctrlKey ? 0.01 : 0.0015)));
    apply();
  }, { passive: false });

  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && isOpen()) close();
  });
  window.addEventListener("popstate", hide);
  window.addEventListener("resize", () => { if (isOpen()) layout(); });

  return { open };
})();
