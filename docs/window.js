// Goby's own window, from the app's UI code built for the web (goby.wasm, site/dsp-wasm).
// This file only draws what the wasm asks for on a canvas and passes input back to it.
const TEXT = '"Segoe UI Variable Text", "Segoe UI", system-ui, -apple-system, sans-serif';
const DISPLAY = '"Segoe UI Variable Display", "Segoe UI", system-ui, -apple-system, sans-serif';
const FONTS = [`12px ${TEXT}`, `14px ${TEXT}`, `600 14px ${TEXT}`, `600 20px ${DISPLAY}`, `600 28px ${DISPLAY}`];
// In the order of ui_key's list in site/dsp-wasm/src/window.rs.
const KEYS = ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "Escape", "Backspace", "s",
  "Tab", "Shift+Tab", "Enter", " "];
const HOTKEYS = { KeyG: 0, PageDown: 1, PageUp: 2, KeyR: 3 };
const LINKS = [, "https://azer.one", "https://vb-audio.com/Cable/"];
const PIXELS = 16e6; // Safari on a phone leaves a canvas of more than 16.7 million blank
const BG = "#201e1b"; // Mica over a warm wallpaper, as near as a flat colour gets
const $ = id => document.getElementById(id);
const T = JSON.parse($("texts").textContent); // the page's texts, in its language

let x, bytes, frameEl, canvas, ctx, menuEl, audio = null;
let W = 1000, H = 680, k = 1, running = false, wantsLive = false, sent = "", lastLatency = 0, told = [];
const dec = new TextDecoder(), colors = new Map(), paths = new Map(), fits = new Map();
const str = (p, n) => dec.decode(new Uint8Array(x.memory.buffer, p, n));
const css = v => {
  let c = colors.get(v);
  if (!c) colors.set(v, c = `rgba(${v >>> 24},${v >> 16 & 255},${v >> 8 & 255},${(v & 255) / 255})`);
  return c;
};
// DirectWrite cuts a line that does not fit with an ellipsis; so does this.
function fit(s, w) {
  const key = ctx.font + w + s;
  let out = fits.get(key);
  if (out === undefined) {
    out = s;
    if (ctx.measureText(s).width > w + 0.5) {
      let lo = 0, hi = s.length;
      while (lo < hi) {
        const mid = (lo + hi + 1) >> 1;
        if (ctx.measureText(s.slice(0, mid) + "…").width <= w) lo = mid; else hi = mid - 1;
      }
      out = s.slice(0, lo).trimEnd() + "…";
    }
    if (fits.size > 800) fits.clear();
    fits.set(key, out);
  }
  return out;
}

const env = {
  begin() {
    ctx.setTransform(k, 0, 0, k, 0, 0);
    ctx.fillStyle = BG;
    ctx.fillRect(0, 0, W, H);
  },
  fill(l, t, r, b, rad, c) {
    ctx.fillStyle = css(c);
    ctx.beginPath();
    ctx.roundRect(l, t, r - l, b - t, rad);
    ctx.fill();
  },
  stroke(l, t, r, b, rad, c, w) {
    ctx.strokeStyle = css(c);
    ctx.lineWidth = w;
    ctx.beginPath();
    ctx.roundRect(l + w / 2, t + w / 2, r - l - w, b - t - w, rad);
    ctx.stroke();
  },
  circle(cx, cy, rad, c) {
    ctx.fillStyle = css(c);
    ctx.beginPath();
    ctx.arc(cx, cy, rad, 0, 7);
    ctx.fill();
  },
  line(p, n, c, w) {
    const a = new Float32Array(x.memory.buffer, p, n * 2);
    ctx.beginPath();
    ctx.moveTo(a[0], a[1]);
    for (let i = 2; i < n * 2; i += 2) ctx.lineTo(a[i], a[i + 1]);
    ctx.strokeStyle = css(c);
    ctx.lineWidth = w;
    ctx.lineCap = ctx.lineJoin = "round";
    ctx.stroke();
  },
  text(p, n, f, l, t, r, b, align, c) {
    ctx.font = FONTS[f];
    ctx.fillStyle = css(c);
    ctx.textBaseline = "middle";
    ctx.textAlign = ["left", "center", "right"][align];
    ctx.fillText(fit(str(p, n), r - l), [l, (l + r) / 2, r][align], (t + b) / 2 + 1);
  },
  shape(p, n, filled, l, t, size, c) {
    let path = paths.get(p);
    if (!path) paths.set(p, path = new Path2D(str(p, n)));
    ctx.save();
    ctx.translate(l, t);
    ctx.scale(size / 16, size / 16);
    if (filled) {
      ctx.fillStyle = css(c);
      ctx.fill(path);
    } else {
      ctx.strokeStyle = css(c);
      ctx.lineWidth = 16 / size;
      ctx.lineCap = ctx.lineJoin = "round";
      ctx.stroke(path);
    }
    ctx.restore();
  },
  measure(p, n, f) {
    ctx.font = FONTS[f];
    return ctx.measureText(str(p, n)).width;
  },
  clip(l, t, r, b) {
    ctx.save();
    ctx.beginPath();
    ctx.rect(l, t, r - l, b - t);
    ctx.clip();
  },
  unclip: () => ctx.restore(),
  shift(dy, o) {
    ctx.save();
    ctx.translate(0, dy);
    ctx.globalAlpha = o;
  },
  unshift: () => ctx.restore(),
  // The voice and the sliders in words. A screen reader reads out what is put in #said, so
  // only the lines that changed go there, and none at the start.
  tell(p, n) {
    const lines = str(p, n).split("\n"), news = lines.filter((line, i) => line && line !== told[i]);
    if (told.length && news.length) $("said").textContent = news.join(". ");
    told = lines;
  },
  // The app opens a native menu here; the page opens its own, under the same card.
  menu(p, n, checked, mx, my) {
    menuEl.textContent = "";
    str(p, n).split("\n").filter(Boolean).forEach((label, i) => {
      const b = document.createElement("button");
      b.type = "button";
      b.setAttribute("role", "menuitemradio");
      b.setAttribute("aria-checked", i === checked);
      const [name, note] = label.split("\t");
      b.textContent = name;
      if (note) b.append(Object.assign(document.createElement("small"), { textContent: note }));
      b.addEventListener("click", () => closeMenu(i));
      menuEl.append(b);
    });
    if (!menuEl.children.length) return x.ui_menu(-1);
    const s = canvas.clientWidth / W;
    menuEl.hidden = false;
    menuEl.style.left = Math.min(mx * s, canvas.clientWidth - menuEl.offsetWidth - 8) + "px";
    menuEl.style.top = canvas.offsetTop + Math.min(my * s, canvas.clientHeight - menuEl.offsetHeight) + "px";
    (menuEl.children[checked] ?? menuEl.firstChild).focus();
  },
};

function closeMenu(i) {
  if (menuEl.hidden) return;
  menuEl.hidden = true;
  x.ui_menu(i);
  canvas.focus();
  after();
}

function size() {
  const cssW = frameEl.clientWidth;
  W = Math.max(820, cssW);
  H = Math.max(560, Math.round(W * 0.68));
  const s = cssW / W, zoom = visualViewport?.scale || 1;
  k = Math.min(s * devicePixelRatio * zoom, Math.sqrt(PIXELS / (W * H)));
  canvas.style.height = H * s + "px";
  canvas.width = Math.round(W * k);
  canvas.height = Math.round(H * k);
  x.ui_resize(W, H);
  kick();
}

function loop(now) {
  let heard = false;
  if (audio) {
    const n = x.ui_scope_len(), view = new Float32Array(x.memory.buffer, x.ui_heard(), 2 * n);
    audio.scope(view.subarray(0, n), view.subarray(n));
    heard = true;
    if (now - lastLatency > 500) {
      lastLatency = now;
      x.ui_latency(audio.latency());
    }
  }
  if (x.ui_frame(now, heard) || audio) requestAnimationFrame(loop);
  else running = false;
}
function kick() {
  if (!running) {
    running = true;
    requestAnimationFrame(loop);
  }
}

// The soundboard: the window makes a sound's samples, the page plays them, four at most.
let boardContext = null;
const sounding = [];
function board() {
  const n = x.ui_sound();
  if (n < 0) return;
  sounding.splice(0, n ? Math.max(0, sounding.length - 3) : sounding.length).forEach(s => s.stop());
  if (!n) return;
  boardContext ??= new AudioContext();
  boardContext.resume();
  const buffer = boardContext.createBuffer(1, n, 48000);
  buffer.copyToChannel(new Float32Array(x.memory.buffer, x.ui_sound_data(), n), 0);
  const source = new AudioBufferSourceNode(boardContext, { buffer });
  source.connect(boardContext.destination);
  source.onended = () => {
    const i = sounding.indexOf(source);
    if (i >= 0) sounding.splice(i, 1);
  };
  source.start();
  sounding.push(source);
}

// After every event: draw, follow a link, and start, stop or retune the voice.
function after() {
  kick();
  board();
  const wants = x.ui_wants(), link = LINKS[wants >> 8];
  if (link) window.open(link, "_blank", "noopener");
  if (!!(wants & 1) !== wantsLive) live(wantsLive = !wantsLive);
  const p = [...new Float32Array(x.memory.buffer, x.ui_params(), 7)];
  if (audio && p.join() !== sent) {
    sent = p.join();
    audio.set({ voice: p[0], tone: p[1], volume: p[2], gain: p[3], gate: p[4], mix: p[5], enabled: p[6] });
  }
}

// The voices on the visitor's microphone, or on a recording of speech, through the same
// wasm in an AudioWorklet. One source plays at a time: `source` says which, and `run`
// numbers the starts, so one that is stopped or replaced while it is still starting
// shuts itself down instead of playing.
const tryBtn = $("try"), tryLabel = $("try-label"), note = $("try-note"), note0 = note.innerHTML;
const sampleBtn = $("sample"), sampleLabel = $("sample-label");
let source = "mic", pending = null, run = 0;

function ui() {
  const mic = wantsLive && source === "mic", playing = wantsLive && source === "sample";
  tryBtn.classList.toggle("on", mic);
  tryLabel.textContent = mic ? T["try.on"] : T["try.off"];
  sampleBtn.classList.toggle("on", playing);
  if (!sampleBtn.disabled) sampleLabel.textContent = playing ? T["sample.stop"] : T["sample.play"];
}

async function live(on) {
  if (on) {
    source = pending ?? "mic";
    pending = null;
  } else {
    run++;
    audio?.stop();
    audio = null;
    source = "mic";
    note.innerHTML = note0;
  }
  ui();
  if (on) await begin();
}

// Starts the source, and stops the one playing. Called inside a click, so the audio
// context made here is allowed to play.
async function begin() {
  const mine = ++run;
  audio?.stop();
  audio = null;
  if (!window.AudioWorkletNode || (source === "mic" && !navigator.mediaDevices?.getUserMedia)) return failed(T.unsupported);
  note.textContent = source === "mic" ? T.asking : T["sample.note"];
  let ac;
  try {
    ac = new AudioContext({ latencyHint: "interactive" });
    const { start } = await import("./live.js");
    const started = await start(ac, bytes, source === "sample" ? sampleBuf : null, why => mine === run && failed(T[why]));
    if (mine !== run) return started.stop();
    audio = started;
    sent = "";
    after();
    note.textContent = source === "mic" ? T.listening : T["sample.note"];
  } catch (err) {
    ac?.close();
    if (mine !== run) return;
    failed(err?.name === "NotAllowedError" ? T.denied
      : err?.name === "NotFoundError" ? T.nomic
      : err?.name === "NotReadableError" ? T.busy
      : T.failed + (err?.message || err));
  }
}
function failed(text) {
  x.ui_monitor(false);
  after();
  note.textContent = text;
}

function monitor(on) {
  x.ui_monitor(on);
  after();
}

// The microphone button: it starts the microphone, or takes it over from the sample.
export function toggle() {
  if (wantsLive && source === "sample") {
    source = "mic";
    ui();
    return begin();
  }
  monitor(!wantsLive);
}

// The recording: a few seconds of speech, decoded once. Its ends fade in and out and a
// short silence follows, so it loops without a click and the voices' tails die away
// before it comes round again. Without it, or if it cannot be decoded, the button says so.
// sample.mp3 is a public-domain dialogue from VOA Learning English ("Oh, hi, Pete. How's
// it going?"), taken from Wikimedia Commons, with its pauses shortened.
let sampleBuf = null, sampleReady;
function loadSample() {
  return sampleReady ??= fetch(new URL("sample.mp3", import.meta.url), { signal: AbortSignal.timeout(60_000) })
    .then(r => r.ok ? r.arrayBuffer() : Promise.reject(new Error("sample.mp3: " + r.status)))
    .then(bytes => new OfflineAudioContext(1, 1, 48000).decodeAudioData(bytes))
    .then(speech => {
      const rate = speech.sampleRate, fade = Math.round(rate * 0.015);
      const buf = new AudioBuffer({ length: speech.length + Math.round(rate * 0.4), sampleRate: rate });
      const d = buf.getChannelData(0);
      d.set(speech.getChannelData(0));
      for (let i = 0; i < fade; i++) {
        d[i] *= i / fade;
        d[speech.length - 1 - i] *= i / fade;
      }
      return sampleBuf = buf;
    })
    // A failed load is forgotten, so the next press asks again.
    .catch(err => { sampleReady = undefined; throw err; });
}
function sampleUnavailable() {
  sampleLabel.textContent = T["sample.none"];
}

export async function sample() {
  if (!sampleBuf) {
    try { await loadSample(); } catch { sampleUnavailable(); return; }
  }
  if (!wantsLive) {
    pending = "sample";
    monitor(true);
  } else if (source === "sample") {
    monitor(false);
  } else {
    source = "sample";
    ui();
    begin();
  }
}

export async function open(wasm) {
  bytes = wasm;
  const imports = { env };
  x = (await WebAssembly.instantiate(bytes, imports)).instance.exports;
  frameEl = $("win");
  menuEl = $("menu");
  canvas = document.createElement("canvas");
  canvas.tabIndex = 0;
  canvas.setAttribute("role", "application");
  canvas.setAttribute("aria-label", T.window);
  ctx = canvas.getContext("2d");
  await document.fonts?.ready;
  // The window starts in the language of the page, not of the browser.
  const language = new TextEncoder().encodeInto(document.documentElement.lang,new Uint8Array(x.memory.buffer, x.ui_language(), 35));
  x.ui_start(1000, 680, matchMedia("(prefers-reduced-motion: reduce)").matches, language.written);
  x.ui_tell();
  frameEl.querySelector(".shot").replaceWith(canvas);
  size();
  new ResizeObserver(size).observe(frameEl);
  visualViewport?.addEventListener("resize", size);
  // The sample is fetched ahead; if that fails the button says so, and a press asks again.
  loadSample().catch(sampleUnavailable);
  // A context a browser left suspended starts with the next touch.
  document.addEventListener("pointerdown", () => audio?.resume(), true);

  const at = e => {
    const r = canvas.getBoundingClientRect(), s = r.width / W;
    return [(e.clientX - r.left) / s, (e.clientY - r.top) / s];
  };
  let lastDown = 0, lastAt = [0, 0], touch = null;
  canvas.addEventListener("pointerdown", e => {
    if (e.button !== 0 || !e.isPrimary) return;
    const p = at(e);
    if (e.pointerType !== "mouse" && !x.ui_draggable(...p)) {
      touch = { p, moved: false }; // a tap, unless it turns into a scroll
      return;
    }
    const double = e.timeStamp - lastDown < 500 && Math.hypot(p[0] - lastAt[0], p[1] - lastAt[1]) < 4;
    [lastDown, lastAt] = [e.timeStamp, p];
    canvas.setPointerCapture(e.pointerId);
    x.ui_move(...p);
    x.ui_down(...p, double);
    after();
  });
  canvas.addEventListener("pointermove", e => {
    if (touch || !e.isPrimary) return;
    x.ui_move(...at(e));
    kick();
    if (e.buttons) after();
  });
  canvas.addEventListener("pointerup", e => {
    if (!e.isPrimary) return;
    if (touch) {
      const { p, moved } = touch;
      touch = null;
      if (moved) return;
      x.ui_move(...p);
      x.ui_down(...p, false);
    }
    x.ui_up();
    after();
  });
  canvas.addEventListener("pointercancel", () => { touch = null; x.ui_up(); after(); });
  canvas.addEventListener("pointerleave", e => { if (e.pointerType === "mouse") { x.ui_leave(); kick(); } });
  canvas.addEventListener("contextmenu", e => {
    e.preventDefault();
    touch = null;
    x.ui_right(...at(e));
    after();
  });
  canvas.addEventListener("wheel", e => {
    if (e.ctrlKey) return; // the browser's zoom; a pinch on a trackpad comes as this too
    // In pixels, lines or pages. A page is half the window: the panes are a little taller.
    const unit = [1, 40, canvas.clientHeight / 2][e.deltaMode];
    const p = at(e), dy = -e.deltaY * unit * W / canvas.clientWidth;
    if (x.ui_drag_scroll(...p, dy)) {
      e.preventDefault();
      kick();
    }
  }, { passive: false });
  // A finger scrolls the pane under it while it can, and the page after that. `own` is whether
  // the gesture is the window's; its first move decides.
  let lastY = 0, own = null;
  // A slider or scrollbar under the finger (pointerdown comes first) keeps the whole gesture.
  // Two fingers are the browser's, to zoom the page, until both are up.
  canvas.addEventListener("touchstart", e => {
    lastY = e.touches[0].clientY;
    own = e.touches.length > 1 ? false : touch ? null : true;
    if (touch && e.touches.length > 1) touch.moved = true; // no tap either
  }, { passive: true });
  canvas.addEventListener("touchmove", e => {
    const y = e.touches[0].clientY, dy = (y - lastY) * W / canvas.clientWidth;
    lastY = y;
    if (own === false) return;
    if (touch) {
      touch.moved = true;
      const used = x.ui_drag_scroll(...at(e.touches[0]), dy);
      own ??= used;
    }
    // Left to the browser, the finger pans the page, and the drag under it is cancelled.
    if (own && e.cancelable) {
      e.preventDefault();
      kick();
    }
  }, { passive: false });
  const keyOf = e => {
    if (e.key === "Tab" && e.shiftKey) return "Shift+Tab";
    if (e.key.length > 1) return e.key;
    // On a layout without Latin letters S is the key they would be on, as Windows has it.
    return e.code === "KeyS" && e.key > "\x7f" ? "s" : e.key.toLowerCase();
  };
  // Arrows and Tab go on while they are held. Any other key counts once, as the app's hotkeys
  // do; `taken` keeps its repeats from the page when the press was for the window.
  let taken = false;
  const press = (e, act) => {
    const fresh = !e.repeat || /^(Arrow|Tab)/.test(e.key);
    if (fresh) taken = act();
    if (taken) e.preventDefault();
    if (!taken || !fresh) return;
    after();
    x.ui_tell();
  };
  canvas.addEventListener("keydown", e => {
    const i = KEYS.indexOf(keyOf(e));
    if (i >= 0 && !e.ctrlKey && !e.altKey && !e.metaKey) press(e, () => x.ui_key(i));
  });
  // Not for the window's own menu, nor when another tab or program comes to the front: the
  // canvas is still the page's active element then.
  canvas.addEventListener("blur", () => {
    if (menuEl.hidden && document.activeElement !== canvas) {
      x.ui_blur();
      kick();
    }
  });
  // The app's hotkeys work here too, while its switch for them is on.
  document.addEventListener("keydown", e => {
    if (e.ctrlKey && e.altKey && e.code in HOTKEYS) press(e, () => x.ui_hotkey(HOTKEYS[e.code]));
  });
  document.addEventListener("pointerdown", e => { if (!menuEl.hidden && !menuEl.contains(e.target)) closeMenu(-1); }, true);
  menuEl.addEventListener("keydown", e => {
    const items = [...menuEl.children], i = items.indexOf(document.activeElement);
    // Still held from opening the menu, it would pick an item.
    if (e.repeat && (e.key === "Enter" || e.key === " ")) e.preventDefault();
    const n = items.length, to = { ArrowDown: (i + 1) % n, ArrowUp: (i + n - 1) % n, Home: 0, End: n - 1 }[e.key];
    if (to !== undefined) {
      e.preventDefault();
      items[to]?.focus();
    } else if (e.key === "Escape" || e.key === "Tab") {
      e.preventDefault(); // Tab goes on from the control the menu belongs to
      closeMenu(-1);
    }
  });
}
