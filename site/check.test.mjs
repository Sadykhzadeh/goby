// Tests for site/check.mjs: each case breaks one rule on a small two-language site and
// expects the check to name it. Run with `node --test site/`.
import { spawnSync } from "node:child_process";
import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import vm from "node:vm";
import { fileURLToPath } from "node:url";
import { anchorsOf, cargoCommandsIn, checkLanguages, checkMarkdown, checkSite, linksIn, namesIn, parse, parseLang, proseLines, repoPathsIn, slug } from "./check.mjs";

const page = ({ lang = "en", body = "", head = "" } = {}) => {
  const root = lang === "ru" ? "../" : "";
  return `<!doctype html>
<html lang="${lang}">
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'self'">
<title>Goby</title>
<meta name="description" content="A voice changer.">
<link rel="canonical" href="https://goby.azer.one/${lang === "ru" ? "ru/" : ""}">
<link rel="alternate" hreflang="en" href="https://goby.azer.one/">
<link rel="alternate" hreflang="ru" href="https://goby.azer.one/ru/">
<link rel="alternate" hreflang="x-default" href="https://goby.azer.one/">
<link rel="stylesheet" href="${root}site.css">
${head}
</head>
<body>
<h1>Goby</h1>
<h2>Voices</h2>
<img src="${root}images/logo.svg" alt="" width="26" height="26">
<a href="#voices">Voices</a>
<section id="voices"></section>
<button type="button">Try</button>
${body}
</body>
</html>
`;
};

const base = () => ({
  "index.html": page(),
  "ru/index.html": page({ lang: "ru" }),
  "site.css": "body { color: red; }",
  "images/logo.svg": "<svg/>",
});

function site(files) {
  const dir = mkdtempSync(join(tmpdir(), "goby-site-check-"));
  try {
    for (const [name, text] of Object.entries(files)) {
      mkdirSync(dirname(join(dir, name)), { recursive: true });
      writeFileSync(join(dir, name), text);
    }
    return checkSite(dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

test("a clean two-language site passes", () => {
  assert.deepEqual(site(base()), []);
});

test("the parser keeps attribute values and drops comments", () => {
  const [html] = parse('<!-- <a href="x"> --><p class=a title=\'b c\'>t</p>').children.filter(c => typeof c !== "string");
  assert.equal(html.tag, "p");
  assert.equal(html.attrs.class, "a");
  assert.equal(html.attrs.title, "b c");
});

// Each case edits the clean site and must be named by the check.
const cases = [
  ["a link to a missing page", f => { f["index.html"] = page({ body: '<a href="nope.html">x</a>' }); }, /names a missing file/],
  ["an anchor that is not on the page", f => { f["index.html"] = page({ body: '<a href="#nowhere">x</a>' }); }, /anchor that does not exist/],
  ["a link to a missing page of this site", f => { f["index.html"] = page({ body: '<a href="https://goby.azer.one/gone/">x</a>' }); }, /names a missing file/],
  ["an image file that is missing", f => { f["index.html"] = page({ body: '<img src="images/none.webp" alt="" width="1" height="1">' }); }, /names a missing file/],
  ["a srcset candidate that is missing", f => { f["index.html"] = page({ body: '<img src="images/logo.svg" srcset="images/x.webp 2x" alt="" width="1" height="1">' }); }, /names a missing file/],
  ["a stylesheet that is missing", f => { f["index.html"] = page({ head: '<link rel="stylesheet" href="none.css">' }); }, /names a missing file/],
  ["a url() in a stylesheet that is missing", f => { f["site.css"] = "a{background:url(gone.png)}"; }, /url\(gone\.png\) names a missing file/],
  ["a url() in a style element that is missing", f => { f["index.html"] = page({ head: "<style>a{background:url('gone.png')}</style>" }); }, /names a missing file/],
  ["an image without alt", f => { f["index.html"] = page({ body: '<img src="images/logo.svg" width="26" height="26">' }); }, /has no alt/],
  ["an image without size", f => { f["index.html"] = page({ body: '<img src="images/logo.svg" alt="">' }); }, /no width and height/],
  ["a duplicate id", f => { f["index.html"] = page({ body: '<p id="voices">x</p>' }); }, /duplicate id "voices"/],
  ["a second h1", f => { f["index.html"] = page({ body: "<h1>Again</h1>" }); }, /expected one <h1>, found 2/],
  ["a skipped heading level", f => { f["index.html"] = page({ body: "<h4>Deep</h4>" }); }, /<h4> follows a level 2/],
  ["no lang on the html element", f => { f["index.html"] = page().replace('lang="en"', ""); }, /<html> has no lang/],
  ["no title", f => { f["index.html"] = page().replace("<title>Goby</title>", ""); }, /expected one non-empty <title>, found 0/],
  ["two titles", f => { f["index.html"] = page({ head: "<title>Again</title>" }); }, /expected one non-empty <title>, found 2/],
  ["no meta description", f => { f["index.html"] = page().replace(/<meta name="description"[^>]*>/, ""); }, /meta description, found 0/],
  ["no canonical link", f => { f["index.html"] = page().replace(/<link rel="canonical"[^>]*>/, ""); }, /canonical link, found 0/],
  ["a canonical that names another page", f => { f["index.html"] = page().replace('href="https://goby.azer.one/"', 'href="https://goby.azer.one/ru/"'); }, /canonical .* is not this page/],
  ["no Russian alternate", f => { f["index.html"] = page().replace(/<link rel="alternate" hreflang="ru"[^>]*>/, ""); }, /no hreflang="ru" alternate/],
  ["an alternate that does not point back", f => { f["ru/index.html"] = page({ lang: "ru" }).replace('hreflang="en" href="https://goby.azer.one/"', 'hreflang="en" href="https://goby.azer.one/ru/"'); }, /does not point back/],
  ["an alternate that names a page in the wrong language", f => { f["index.html"] = page().replace('hreflang="ru" href="https://goby.azer.one/ru/"', 'hreflang="ru" href="https://goby.azer.one/"'); }, /names a page in lang="en"/],
  ["a button without a name", f => { f["index.html"] = page({ body: '<button type="button"><svg></svg></button>' }); }, /has no accessible name/],
  ["an input without a label", f => { f["index.html"] = page({ body: '<input id="q" type="text">' }); }, /has no label/],
  ["a viewport that caps zoom", f => { f["index.html"] = page({ head: '<meta name="viewport" content="width=device-width, maximum-scale=1">' }); }, /viewport stops pinch zoom/],
  ["a viewport that turns zoom off", f => { f["index.html"] = page({ head: '<meta name="viewport" content="width=device-width, user-scalable=no">' }); }, /viewport stops pinch zoom/],
  ["no Content-Security-Policy", f => { f["index.html"] = page().replace(/<meta http-equiv="Content-Security-Policy"[^>]*>/, ""); }, /no Content-Security-Policy meta/],
  ["a policy that allows inline script", f => { f["index.html"] = page().replace("default-src 'none'", "default-src 'none'; script-src 'self' 'unsafe-inline'"); }, /allows unsafe inline/],
  ["an inline style the policy does not hash", f => { f["index.html"] = page({ head: "<style>p{color:red}</style>" }); }, /inline <style> is not allowed/],
  ["a blank-target link without noopener", f => { f["index.html"] = page({ body: '<a href="https://example.com/" target="_blank">x</a>' }); }, /lacks rel="noopener"/],
];

for (const [name, edit, expected] of cases) {
  test(`the check names ${name}`, () => {
    const files = base();
    edit(files);
    const found = site(files);
    assert.ok(found.some(f => expected.test(f)), `expected ${expected}, got:\n${found.join("\n")}`);
  });
}

test("the built site in docs/ passes", () => {
  const found = checkSite(fileURLToPath(new URL("../docs", import.meta.url)));
  assert.deepEqual(found, []);
});

// The two pages are one template in two languages: they must carry the same figures in the same
// order, and every figure with a unit must also be in the README, which the numbers come from.
const docs = fileURLToPath(new URL("../docs", import.meta.url));
const visibleText = html => {
  const root = parse(html);
  const out = [];
  const walk = node => {
    for (const c of node.children) {
      if (typeof c === "string") out.push(c);
      else if (c.tag !== "script" && c.tag !== "style") {
        if (c.tag === "meta" && c.attrs.name === "description") out.push(c.attrs.content);
        if (c.tag === "img" && c.attrs.alt) out.push(c.attrs.alt);
        walk(c);
      }
    }
  };
  walk(root);
  return out.join(" ");
};

test("the English and Russian pages carry the same figures in the same order", () => {
  const en = visibleText(readFileSync(join(docs, "index.html"), "utf8")).match(/\d+(?:[.,]\d+)?/g);
  const ru = visibleText(readFileSync(join(docs, "ru", "index.html"), "utf8")).match(/\d+(?:[.,]\d+)?/g);
  assert.ok(en.length > 0);
  assert.deepEqual(ru, en);
});

test("every figure with a unit on the English page is also in the README", () => {
  const readme = readFileSync(join(docs, "..", "README.md"), "utf8");
  const figures = visibleText(readFileSync(join(docs, "index.html"), "utf8")).match(/\d[\d.,]*\s?(?:%|ms|KB|voices)/g);
  assert.ok(figures.length > 0);
  for (const f of new Set(figures)) assert.ok(readme.includes(f), `${f} is not in the README`);
});

test("the hero's waveforms are 74 voices of 60 points, in whole hundredths", () => {
  const html = readFileSync(join(docs, "index.html"), "utf8");
  const voices = JSON.parse(html.match(/id="hero-voices">([\s\S]*?)<\/script>/)[1]);
  assert.equal(voices.length, 74);
  for (const [name, points] of voices) {
    assert.ok(name);
    assert.equal(points.length, 60, name);
    for (const p of points) assert.ok(Number.isInteger(p) && p >= -100 && p <= 100, `${name}: ${p}`);
  }
});

// The page's script, run against a stub of the few DOM calls it makes at load. It shows the hero's
// voices and easing, and that the window (goby.wasm) is asked for only when it nears the screen.
function runSiteScript(html, { reduced = false, hovered = false, clock = 0 } = {}) {
  const doc = fileURLToPath(new URL("../docs/index.html", import.meta.url));
  const page = readFileSync(doc, "utf8");
  const listeners = {};
  const el = id => ({
    id,
    textContent: "",
    setAttribute() {},
    addEventListener: (type, fn) => (listeners[`${id} ${type}`] ??= []).push(fn),
    querySelector: () => el("x"),
    matches: () => false,
  });
  const elements = {
    texts: { textContent: page.match(/id="texts">([\s\S]*?)<\/script>/)[1] },
    "hero-voices": { textContent: page.match(/id="hero-voices">([\s\S]*?)<\/script>/)[1] },
    name: Object.assign(el("name"), { textContent: "Minion" }),
    rotate: Object.assign(el("rotate"), { hidden: false }),
  };
  const observed = [];
  const fetches = [];
  const fetchOptions = [];
  const intervals = [];
  const ctx = {
    document: {
      currentScript: { src: "https://goby.azer.one/site.js" },
      getElementById: id => elements[id] ?? el(id),
      querySelector: () => Object.assign(el("hero"), { matches: sel => hovered && sel === ":hover, :focus-within" }),
    },
    matchMedia: () => ({ matches: reduced }),
    IntersectionObserver: class {
      constructor(cb) {
        this.cb = cb;
      }
      observe(target) {
        observed.push({ target, cb: this.cb, io: this });
      }
      disconnect() {}
    },
    requestAnimationFrame: () => 0,
    setInterval: fn => intervals.push(fn),
    performance: { now: () => clock },
    fetch: (url, options) => {
      fetches.push(String(url));
      fetchOptions.push(options);
      return Promise.resolve({ ok: false, status: 404 });
    },
    AbortSignal,
    URL,
    console,
  };
  vm.createContext(ctx);
  vm.runInContext(html, ctx, { filename: "site.js" });
  return { ctx, observed, fetches, fetchOptions, intervals, listeners, elements };
}

test("the page's script shows the 74 voices in hundredths decoded and eases between them", () => {
  const siteJs = readFileSync(join(docs, "site.js"), "utf8");
  const { ctx } = runSiteScript(siteJs);
  const voices = vm.runInContext("VOICES", ctx);
  assert.equal(voices.length, 74);
  assert.equal(voices[1].name, "Minion");
  assert.equal(voices[1].pts[0], -0.68);
  assert.equal(vm.runInContext("ease(0)", ctx), 0);
  assert.equal(vm.runInContext("ease(1)", ctx), 1);
  assert.equal(vm.runInContext("ease(0.5)", ctx), 0.875);
  assert.equal(vm.runInContext("ease(2)", ctx), 1);
  assert.equal(vm.runInContext("smooth([0, 0], 100, 50, 10)", ctx), "M0 25.0C50.0 25.0 50.0 25.0 100.0 25.0");
});

test("the window and its wasm are not requested until the window nears the screen", () => {
  const siteJs = readFileSync(join(docs, "site.js"), "utf8");
  const { observed, fetches, fetchOptions } = runSiteScript(siteJs);
  assert.equal(fetches.length, 0);
  const win = observed.find(o => o.target.id === "win");
  assert.ok(win, "the window is observed");
  win.cb([{ isIntersecting: false }], win.io);
  assert.equal(fetches.length, 0);
  win.cb([{ isIntersecting: true }], win.io);
  assert.equal(fetches.length, 1);
  assert.match(fetches[0], /goby\.wasm$/);
  assert.ok(fetchOptions[0].signal instanceof AbortSignal, "the request gives up after a while");
});

test("a window that failed to load is asked for again on the next try", async () => {
  const siteJs = readFileSync(join(docs, "site.js"), "utf8");
  const { observed, fetches, listeners } = runSiteScript(siteJs);
  const win = observed.find(o => o.target.id === "win");
  win.cb([{ isIntersecting: true }], win.io);
  await new Promise(done => setImmediate(done));
  assert.equal(fetches.length, 1);
  for (const fn of listeners["try click"]) fn();
  assert.equal(fetches.length, 2, "the failed load stays cached and the click never asks again");
});

// The window's script is a module; its exports are stripped so it runs as a plain script against
// stubs of the few elements it reads when it loads.
test("a sample that failed to load is asked for again on the next press", async () => {
  const source = readFileSync(join(docs, "window.js"), "utf8")
    .replace(/^export /gm, "")
    .replaceAll("import.meta.url", '"https://goby.azer.one/window.js"');
  const fetches = [];
  const element = id => ({
    id,
    textContent: "",
    innerHTML: "",
    disabled: false,
    classList: { toggle() {} },
    setAttribute() {},
    addEventListener() {},
  });
  const elements = { texts: { textContent: '{"sample.none":"Sample unavailable"}' } };
  const ctx = {
    document: { getElementById: id => (elements[id] ??= element(id)), documentElement: { lang: "en" } },
    fetch: url => {
      fetches.push(String(url));
      return Promise.resolve({ ok: false, status: 503 });
    },
    AbortSignal,
    URL,
    TextDecoder,
    TextEncoder,
    console,
  };
  vm.createContext(ctx);
  vm.runInContext(source, ctx, { filename: "window.js" });
  await vm.runInContext("sample()", ctx);
  assert.equal(fetches.length, 1);
  assert.equal(elements["sample"].disabled, false, "a failed press leaves the button enabled");
  assert.equal(elements["sample-label"].textContent, "Sample unavailable");
  await vm.runInContext("sample()", ctx);
  assert.equal(fetches.length, 2, "the next press asks for the sample again");
  assert.match(fetches[1], /sample\.mp3$/);
  assert.equal(elements["sample"].disabled, false);
});

test("a sample that never answers is given up on, and the next press asks again", async () => {
  const source = readFileSync(join(docs, "window.js"), "utf8")
    .replace(/^export /gm, "")
    .replaceAll("import.meta.url", '"https://goby.azer.one/window.js"');
  const fetches = [];
  const timers = [];
  const element = id => ({
    id,
    textContent: "",
    innerHTML: "",
    disabled: false,
    classList: { toggle() {} },
    setAttribute() {},
    addEventListener() {},
  });
  const elements = { texts: { textContent: '{"sample.none":"Sample unavailable"}' } };
  const ctx = {
    document: { getElementById: id => (elements[id] ??= element(id)), documentElement: { lang: "en" } },
    fetch: (url, options) => {
      fetches.push(String(url));
      return new Promise((_, reject) => options.signal.addEventListener("abort", () => reject(new Error("aborted"))));
    },
    AbortSignal: {
      timeout: ms => {
        const controller = new AbortController();
        timers.push({ ms, abort: () => controller.abort() });
        return controller.signal;
      },
    },
    URL,
    TextDecoder,
    TextEncoder,
    console,
  };
  vm.createContext(ctx);
  vm.runInContext(source, ctx, { filename: "window.js" });
  const first = vm.runInContext("sample()", ctx);
  assert.deepEqual(timers.map(t => t.ms), [60_000]);
  timers[0].abort();
  await first;
  assert.equal(elements["sample-label"].textContent, "Sample unavailable");
  assert.equal(elements["sample"].disabled, false);
  vm.runInContext("sample()", ctx);
  assert.equal(fetches.length, 2, "the next press asks for the sample again");
});

// Starts live.js on stand-ins for the browser's audio, and gives back what it returns, the
// microphone's track, the worklet's node, and what the page was told of an end.
async function startLive({ sample = null } = {}) {
  const source = readFileSync(join(docs, "live.js"), "utf8")
    .replace(/^export /gm, "")
    .replaceAll("import.meta.url", '"https://goby.azer.one/live.js"');
  const param = { setValueAtTime() {}, linearRampToValueAtTime() {}, cancelScheduledValues() {} };
  const audioNode = () => ({ connect: to => to, start() {}, gain: param });
  const audio = {
    audioWorklet: { addModule: async () => {} },
    resume: async () => {},
    close: async () => {},
    createMediaStreamSource: audioNode,
    createBufferSource: audioNode,
    createGain: audioNode,
    createAnalyser: audioNode,
  };
  const track = { stop: () => (track.stopped = true), getSettings: () => ({}) };
  const ended = [];
  let node;
  const ctx = {
    AudioWorkletNode: class {
      constructor() {
        node = Object.assign(this, audioNode(), { port: { postMessage() {} } });
        setImmediate(() => this.port.onmessage({ data: { ready: true } }));
      }
    },
    navigator: { mediaDevices: { getUserMedia: async () => ({ getAudioTracks: () => [track], getTracks: () => [track] }) } },
    setTimeout: () => 0,
    URL,
  };
  vm.createContext(ctx);
  vm.runInContext(source, ctx, { filename: "live.js" });
  const live = await ctx.start(audio, new ArrayBuffer(0), sample, why => ended.push(why));
  return { live, track, node, ended };
}

test("a microphone that goes away under the voice is reported", async () => {
  const { live, track, ended } = await startLive();
  assert.deepEqual(ended, []);
  track.onended();
  assert.deepEqual(ended, ["lost"]);
  live.stop();
  assert.equal(track.stopped, true);
});

test("a worklet that fails while it plays is reported, for a sample too", async () => {
  for (const sample of [null, {}]) {
    const { node, ended } = await startLive({ sample });
    node.onprocessorerror();
    assert.deepEqual(ended, ["stopped"]);
  }
});

// Builds the audio thread's side on a stand-in for goby.wasm that doubles every sample, and
// gives back its processor and what it told the page.
function startWorklet({ broken = false } = {}) {
  const posted = [];
  const wasm = { memory: { buffer: new ArrayBuffer(8192) }, calls: [] };
  const block = () => new Float32Array(wasm.memory.buffer, 64, 1024);
  const exports = {
    memory: wasm.memory,
    init: rate => (wasm.calls.push(["init", rate]), 64),
    process: n => block().subarray(0, n).forEach((v, i, all) => (all[i] = v * 2)),
    delay: () => 226,
    set_voice: (...args) => wasm.calls.push(["set_voice", ...args]),
    set_mic: (...args) => wasm.calls.push(["set_mic", ...args]),
  };
  let Processor;
  const ctx = {
    AudioWorkletProcessor: class {
      port = { postMessage: data => posted.push({ ...data }) };
    },
    registerProcessor: (_, given) => (Processor = given),
    sampleRate: 44100,
    WebAssembly: {
      Module: class {
        static imports = () => [{ module: "env", name: "fill" }];
        constructor() {
          if (broken) throw new Error("not a wasm");
        }
      },
      Instance: class {
        exports = exports;
      },
    },
    Float32Array,
  };
  vm.createContext(ctx);
  vm.runInContext(readFileSync(join(docs, "worklet.js"), "utf8"), ctx, { filename: "worklet.js" });
  const worklet = new Processor({ processorOptions: { bytes: new ArrayBuffer(0) } });
  // One quantum of `level` in, or of a source that has ended, and what comes out of two channels.
  const run = level => {
    const out = [new Float32Array(128).fill(9), new Float32Array(128).fill(9)];
    const input = level === undefined ? [] : [new Float32Array(128).fill(level)];
    return { goes: worklet.process([input], [out]), heard: out.map(channel => [...new Set(channel)]) };
  };
  return { worklet, wasm, posted, run };
}

test("the worklet runs the voice from the microphone to both ears", () => {
  const { worklet, wasm, posted, run } = startWorklet();
  assert.deepEqual(wasm.calls, [["init", 44100]]);
  assert.deepEqual(posted, [{ ready: true }]);
  worklet.port.onmessage({ data: { voice: 3, tone: -2, volume: 0.5, gain: 6, gate: NaN, mix: 0.25, enabled: 0 } });
  assert.deepEqual(wasm.calls.slice(1), [["set_voice", 3, -2, 0.5], ["set_mic", 6, NaN, 0.25, 0]]);
  assert.deepEqual(run(0.25), { goes: true, heard: [[0.5], [0.5]] });
  // The wasm's memory grew, which leaves every view of it empty.
  wasm.memory.buffer = structuredClone(wasm.memory.buffer, { transfer: [wasm.memory.buffer] });
  assert.deepEqual(run(0.125).heard, [[0.25], [0.25]]);
  assert.deepEqual(run().heard, [[0], [0]], "the last block goes on after the microphone ended");
  for (let i = 3; i < 64; i++) run(0);
  assert.deepEqual(posted.slice(1), [{ delay: 226 }], "the page is told how far the voice runs behind");
});

test("a worklet that cannot run the wasm says so and stops", () => {
  const { posted, run } = startWorklet({ broken: true });
  assert.deepEqual(posted, [{ error: "not a wasm" }]);
  assert.equal(run(0.5).goes, false);
});

// Opens the window with a stand-in for goby.wasm whose exports note their calls, and gives back
// the canvas's listeners. `answers` says what an export returns. `fire` sends an event and says
// which calls it made and whether the page was kept from acting on it.
// `audio` stands in for live.js, whose start gives back what it returns; `screen` for the
// browser's own values.
async function openWindow(answers = {}, audio, screen = {}) {
  const source = readFileSync(join(docs, "window.js"), "utf8")
    .replace(/^export /gm, "")
    .replace('import("./live.js")', "liveModule")
    .replaceAll("import.meta.url", '"https://goby.azer.one/window.js"');
  const calls = [];
  let imports;
  const element = () => {
    const listeners = {};
    const children = [];
    return {
      listeners,
      children,
      get firstChild() {
        return children[0];
      },
      focus() {
        document.activeElement = this;
      },
      setPointerCapture() {},
      style: {},
      hidden: true,
      disabled: false,
      clientWidth: 1000,
      clientHeight: 680,
      classList: { toggle() {} },
      setAttribute() {},
      addEventListener: (type, fn) => (listeners[type] ??= []).push(fn),
      append: child => children.push(child),
      contains: () => false,
      getContext: () => ({}),
      querySelector: () => ({ replaceWith() {} }),
      getBoundingClientRect: () => ({ left: 0, top: 0, width: 1000 }),
    };
  };
  const elements = { texts: { textContent: readFileSync(join(docs, "index.html"), "utf8").match(/id="texts">([\s\S]*?)<\/script>/)[1] } };
  const canvas = element();
  const document = {
    ...element(),
    documentElement: { lang: "en" },
    getElementById: id => (elements[id] ??= element()),
    createElement: tag => (tag === "canvas" ? canvas : element()),
    activeElement: canvas,
  };
  const memory = { buffer: new ArrayBuffer(4096) };
  const exports = new Proxy({ memory }, {
    get: (known, name) => known[name] ?? ((...args) => {
      calls.push([name, ...args]);
      const answer = answers[name] ?? 0;
      return typeof answer === "function" ? answer(...args) : answer;
    }),
  });
  const ctx = {
    document,
    WebAssembly: { instantiate: (_, given) => ((imports = given), Promise.resolve({ instance: { exports } })) },
    ResizeObserver: class { observe() {} },
    matchMedia: () => ({ matches: false }),
    requestAnimationFrame() {},
    fetch: () => Promise.resolve({ ok: false, status: 404 }),
    visualViewport: undefined,
    devicePixelRatio: 1,
    liveModule: { start: audio },
    AudioWorkletNode: class {},
    AudioContext: class { close() {} },
    navigator: { mediaDevices: { getUserMedia() {} } },
    AbortSignal,
    URL,
    TextDecoder,
    TextEncoder,
    console,
    ...screen,
  };
  ctx.window = ctx;
  vm.createContext(ctx);
  vm.runInContext(source, ctx, { filename: "window.js" });
  await vm.runInContext("open(new ArrayBuffer(0))", ctx);
  const fire = (target, type, event = {}) => {
    let prevented = false;
    calls.length = 0;
    for (const fn of target.listeners[type]) fn({ ...event, preventDefault: () => (prevented = true) });
    return { calls: [...calls], made: name => calls.filter(c => c[0] === name).map(c => c.slice(1)), prevented };
  };
  const press = (key, modifiers = {}) => {
    const e = { key, ctrlKey: false, altKey: false, metaKey: false, shiftKey: false, ...modifiers };
    const { made, prevented } = fire(canvas, "keydown", e);
    return { key: made("ui_key")[0]?.[0], prevented };
  };
  // Opens a menu as the wasm does, and gives back its element.
  const menu = (labels, checked) => {
    const { written } = new TextEncoder().encodeInto(labels.join("\n"), new Uint8Array(memory.buffer));
    imports.env.menu(0, written, checked, 0, 0);
    return elements.menu;
  };
  // Has the wasm say these lines the next time it is asked for them.
  const tells = lines => {
    answers.ui_tell = () => {
      const { written } = new TextEncoder().encodeInto(lines.join("\n"), new Uint8Array(memory.buffer));
      imports.env.tell(0, written);
    };
  };
  return { calls, canvas, ctx, document, elements, fire, menu, press, tells };
}

test("the window's keys are numbered alike in window.js and in the wasm", async () => {
  const rust = readFileSync(join(docs, "..", "site", "dsp-wasm", "src", "window.rs"), "utf8");
  const list = rust.match(/fn ui_key[\s\S]*?let keys = \[([\s\S]*?)\];/)[1].match(/Key::\w+/g).map(k => k.slice(5));
  const pressed = {
    Left: ["ArrowLeft"], Right: ["ArrowRight"], Up: ["ArrowUp"], Down: ["ArrowDown"], Home: ["Home"], End: ["End"],
    Escape: ["Escape"], Back: ["Backspace"], Star: ["s"], Tab: ["Tab"], BackTab: ["Tab", { shiftKey: true }],
    Enter: ["Enter"], Space: [" "],
  };
  assert.deepEqual([...list].sort(), Object.keys(pressed).sort());
  const { press } = await openWindow({ ui_key: 1 });
  for (const [name, args] of Object.entries(pressed)) {
    assert.deepEqual(press(...args), { key: list.indexOf(name), prevented: true }, name);
  }
});

test("S stars a voice on a Russian keyboard too, and stays a letter where Latin ones moved", async () => {
  const { press } = await openWindow({ ui_key: 1 });
  const star = press("s", { code: "KeyS" }).key;
  assert.equal(press("S", { code: "KeyS", shiftKey: true }).key, star);
  assert.equal(press("ы", { code: "KeyS" }).key, star);
  assert.equal(press("і", { code: "KeyS" }).key, star, "a Ukrainian keyboard");
  assert.equal(press("ф", { code: "KeyA" }).key, undefined);
  // Dvorak: O is where S is on the others, and S where the semicolon is.
  assert.equal(press("o", { code: "KeyS" }).key, undefined);
  assert.equal(press("s", { code: "Semicolon" }).key, star);
});

test("a key the window has no use for goes on to the page", async () => {
  const { press } = await openWindow({ ui_key: 0 });
  // Tab past the last control has to reach the next link, not stay in the canvas for ever.
  assert.equal(press("Tab").prevented, false);
  assert.equal(press(" ").prevented, false);
  assert.deepEqual(press("Tab", { ctrlKey: true }), { key: undefined, prevented: false });
});

test("a browser shortcut with Ctrl, Alt or Cmd is not taken for a key of the window", async () => {
  const { press } = await openWindow({ ui_key: 1 });
  for (const held of ["ctrlKey", "altKey", "metaKey"]) {
    for (const key of ["s", "ArrowLeft"]) {
      assert.deepEqual(press(key, { [held]: true }), { key: undefined, prevented: false }, `${held} ${key}`);
    }
  }
});

test("a held key presses once, and only arrows and Tab go on", async () => {
  const { press, document, fire } = await openWindow({ ui_key: 1, ui_hotkey: 1 });
  for (const key of ["Enter", " ", "s"]) {
    assert.notEqual(press(key).key, undefined, key);
    assert.deepEqual(press(key, { repeat: true }), { key: undefined, prevented: true }, `${key} held`);
  }
  for (const key of ["ArrowRight", "ArrowDown", "Tab"]) {
    const first = press(key);
    assert.deepEqual(press(key, { repeat: true }), first, `${key} held`);
  }
  const toggle = { key: "g", code: "KeyG", ctrlKey: true, altKey: true };
  assert.deepEqual(fire(document, "keydown", toggle).made("ui_hotkey"), [[0]]);
  const held = fire(document, "keydown", { ...toggle, repeat: true });
  assert.deepEqual(held.made("ui_hotkey"), []);
  assert.equal(held.prevented, true);
  // Enter opened the menu, which has the focus now, and is still down.
  assert.equal(fire(document.getElementById("menu"), "keydown", { key: "Enter", repeat: true }).prevented, true);
});

test("a held key the window had no use for scrolls the page all the way", async () => {
  const { press } = await openWindow({ ui_key: 0 });
  assert.equal(press(" ").prevented, false);
  assert.equal(press(" ", { repeat: true }).prevented, false);
});

test("a menu starts on the chosen item, and Home, End and the arrows move in it", async () => {
  const { document, fire, menu } = await openWindow();
  const el = menu(["Microphone", "Headset", "Webcam"], 1);
  const at = () => el.children.indexOf(document.activeElement);
  assert.equal(at(), 1);
  for (const [key, to] of [["End", 2], ["ArrowDown", 0], ["ArrowUp", 2], ["Home", 0], ["ArrowDown", 1]]) {
    assert.equal(fire(el, "keydown", { key }).prevented, true, key);
    assert.equal(at(), to, key);
  }
});

test("a menu of nothing chosen starts on its first item", async () => {
  const { document, menu } = await openWindow();
  const el = menu(["Telegram", "Other program"], -1);
  assert.equal(document.activeElement, el.children[0]);
});

test("Tab and Escape close a menu and go back to the control it belongs to", async () => {
  for (const key of ["Tab", "Escape"]) {
    const { canvas, document, fire, menu } = await openWindow();
    const el = menu(["Microphone", "Headset"], 0);
    const { made, prevented } = fire(el, "keydown", { key });
    assert.deepEqual(made("ui_menu"), [[-1]], key);
    assert.equal(el.hidden, true, key);
    assert.equal(document.activeElement, canvas, key);
    assert.equal(prevented, true, `${key} moves on from there`);
  }
});

test("a screen reader is told what a key changed in the window, and nothing else", async () => {
  const lines = (voice, pitch) => [voice, pitch, "Volume 100 %", ""];
  const { document, fire, press, tells } = await openWindow({ ui_key: 1, ui_hotkey: 1 });
  const said = () => document.getElementById("said").textContent;
  tells(lines("Minion", "Pitch 0 st"));
  press("Tab");
  assert.equal(said() ?? "", "", "the first look is no news");
  tells(lines("Robot", "Pitch 0 st"));
  press("ArrowRight");
  assert.equal(said(), "Robot");
  tells(lines("Demon", "Pitch +3 st"));
  fire(document, "keydown", { key: "PageDown", code: "PageDown", ctrlKey: true, altKey: true });
  assert.equal(said(), "Demon. Pitch +3 st");
  press("Tab");
  assert.equal(said(), "Demon. Pitch +3 st", "nothing changed");
  for (const page of ["index.html", "ru/index.html"]) {
    assert.match(readFileSync(join(docs, page), "utf8"), /<p class="said" id="said" aria-live="polite"><\/p>/, page);
  }
});

const wheel = { clientX: 400, clientY: 500, deltaY: 100, deltaMode: 0, ctrlKey: false };

test("the wheel scrolls the window while it can, and Ctrl with it zooms the page", async () => {
  const { canvas, fire } = await openWindow({ ui_drag_scroll: true });
  const plain = fire(canvas, "wheel", wheel);
  assert.deepEqual(plain.made("ui_drag_scroll"), [[400, 500, -100]]);
  assert.equal(plain.prevented, true);
  const zoom = fire(canvas, "wheel", { ...wheel, ctrlKey: true });
  assert.deepEqual(zoom.made("ui_drag_scroll"), []);
  assert.equal(zoom.prevented, false, "the browser never gets to zoom");
});

test("a wheel set to turn whole pages moves the window by more than a line", async () => {
  const { canvas, fire } = await openWindow();
  const moved = deltaMode => fire(canvas, "wheel", { ...wheel, deltaY: 1, deltaMode }).made("ui_drag_scroll")[0][2];
  assert.equal(moved(1), -40);
  assert.equal(moved(2), -340);
});

// A finger at each of `points`, in the window's DIPs. The browser sends pointer events first.
const finger = (x, y, more = {}) => ({ clientX: x, clientY: y, button: 0, pointerType: "touch", isPrimary: true, ...more });
const touches = (...points) => ({ touches: points.map(([x, y]) => finger(x, y)), cancelable: true });

test("a finger on a slider keeps it, and the page does not pan it away", async () => {
  const { canvas, fire } = await openWindow({ ui_draggable: true });
  assert.equal(fire(canvas, "pointerdown", finger(100, 200)).made("ui_down").length, 1);
  fire(canvas, "touchstart", touches([100, 200]));
  const move = fire(canvas, "touchmove", touches([110, 200]));
  assert.equal(move.prevented, true, "the browser pans, and cancels the drag");
  assert.deepEqual(move.made("ui_drag_scroll"), [], "the pane scrolls under the slider");
});

test("a finger scrolls the pane under it while it can, and the page otherwise", async () => {
  for (const scrolls of [true, false]) {
    const { canvas, fire } = await openWindow({ ui_drag_scroll: scrolls });
    fire(canvas, "pointerdown", finger(400, 500));
    fire(canvas, "touchstart", touches([400, 500]));
    const move = fire(canvas, "touchmove", touches([400, 480]));
    assert.deepEqual(move.made("ui_drag_scroll"), [[400, 480, -20]]);
    assert.equal(move.prevented, scrolls);
    assert.deepEqual(fire(canvas, "pointerup", finger(400, 480)).made("ui_down"), [], "a scroll is no tap");
  }
});

test("two fingers zoom the page, and neither scrolls, taps or drags in the window", async () => {
  const { canvas, fire } = await openWindow({ ui_drag_scroll: true });
  const second = (x, y) => finger(x, y, { isPrimary: false });
  fire(canvas, "pointerdown", finger(400, 500));
  fire(canvas, "touchstart", touches([400, 500]));
  assert.deepEqual(fire(canvas, "pointerdown", second(600, 500)).calls, []);
  fire(canvas, "touchstart", touches([400, 500], [600, 500]));
  const pinch = fire(canvas, "touchmove", touches([390, 480], [610, 520]));
  assert.equal(pinch.prevented, false, "the browser never gets to zoom");
  assert.deepEqual(pinch.calls, []);
  assert.deepEqual(fire(canvas, "pointerup", second(610, 520)).calls, []);
  // One finger is left of the two, and goes on moving.
  assert.deepEqual(fire(canvas, "touchmove", touches([390, 300])).calls, []);
  assert.deepEqual(fire(canvas, "pointerup", finger(390, 300)).made("ui_down"), []);
  // Both come up again without a move.
  fire(canvas, "pointerdown", finger(400, 500));
  fire(canvas, "touchstart", touches([400, 500]));
  fire(canvas, "pointerdown", second(600, 500));
  fire(canvas, "touchstart", touches([400, 500], [600, 500]));
  assert.deepEqual(fire(canvas, "pointerup", second(600, 500)).made("ui_down"), []);
  assert.deepEqual(fire(canvas, "pointerup", finger(400, 500)).made("ui_down"), []);
});

test("the canvas has a pixel for each of the screen's, up to what a phone can show", async () => {
  const drawn = async (devicePixelRatio, scale) => {
    const visualViewport = { scale, addEventListener() {} };
    const { canvas } = await openWindow({}, undefined, { devicePixelRatio, visualViewport });
    return [canvas.width, canvas.height];
  };
  assert.deepEqual(await drawn(2, 1), [2000, 1360]);
  assert.deepEqual(await drawn(2, 1.5), [3000, 2040]);
  const [width, height] = await drawn(3, 5);
  assert.ok(width * height <= 4096 * 4096, `${width} x ${height}`);
  assert.ok(width > 4500 && Math.abs(width / height - 1000 / 680) < 0.001, `${width} x ${height}`);
});

test("the window forgets its place when the keyboard moves on, not when its tab is left or its menu opens", async () => {
  const { calls, canvas, document } = await openWindow();
  const blurred = () => {
    calls.length = 0;
    for (const fn of canvas.listeners.blur) fn({});
    return calls.some(c => c[0] === "ui_blur");
  };
  assert.equal(blurred(), false, "another tab came to the front");
  document.activeElement = {};
  assert.equal(blurred(), true, "Tab went on to the next link");
  document.getElementById("menu").hidden = false;
  assert.equal(blurred(), false, "the menu took the focus");
});

// The window with "Hear myself" in the wasm's place: what the page asks for is what it wants.
// `screen` stands in for the browser's own values, as in openWindow.
async function openLive(screen) {
  let hears = false;
  const starts = [];
  const opened = await openWindow(
    { ui_monitor: on => (hears = on), ui_wants: () => Number(hears) },
    async (_ac, _bytes, _sample, ended) => {
      const started = { ended, stopped: false, set() {}, stop: () => (started.stopped = true) };
      starts.push(started);
      return started;
    },
    screen,
  );
  const settle = () => new Promise(done => setImmediate(done));
  const toggle = async () => {
    vm.runInContext("toggle()", opened.ctx);
    await settle();
  };
  const { elements } = opened;
  const shown = () => [elements["try-label"].textContent, elements["try-note"].textContent];
  return { starts, toggle, shown, hears: () => hears };
}

test("the page says so when the microphone goes away, and the next press starts it again", async () => {
  const { starts, toggle, shown, hears } = await openLive();
  await toggle();
  assert.match(shown()[1], /^Listening/);
  starts[0].ended("lost");
  assert.deepEqual(shown(), [
    "Try it with your microphone",
    "The microphone went away: it was unplugged, or its permission was taken back.",
  ]);
  assert.equal(starts[0].stopped, true);
  assert.equal(hears(), false, "the window still shows Hear myself on");
  await toggle();
  assert.match(shown()[1], /^Listening/);
  starts[1].ended("stopped");
  assert.match(shown()[1], /^The voices stopped working/);
  assert.equal(shown()[0], "Try it with your microphone");
  await toggle();
  // The old microphone has no say over the new one.
  starts[0].ended("lost");
  assert.match(shown()[1], /^Listening/);
});

test("a browser that has no audio to give leaves the button off and says why", async () => {
  const { toggle, shown, hears } = await openLive({
    AudioContext: class {
      constructor() {
        throw new Error("no audio device");
      }
    },
  });
  await toggle();
  assert.deepEqual(shown(), ["Try it with your microphone", "The voices could not start here: no audio device"]);
  assert.equal(hears(), false);
});

test("each way a microphone fails to open has its own words", async () => {
  for (const [name, expected] of [
    ["NotAllowedError", /^The microphone was not allowed/],
    ["NotFoundError", /^No microphone was found/],
    ["NotReadableError", /^The microphone did not open\. Close other programs/],
    ["AbortError", /^The voices could not start here: hardware$/],
  ]) {
    const { toggle, shown } = await openLive({
      liveModule: { start: () => Promise.reject(Object.assign(new Error("hardware"), { name })) },
    });
    await toggle();
    assert.equal(shown()[0], "Try it with your microphone", name);
    assert.match(shown()[1], expected);
  }
});

test("the hero's pause control holds the voices, and a second press turns them again", () => {
  const siteJs = readFileSync(join(docs, "site.js"), "utf8");
  const run = runSiteScript(siteJs, { clock: 10_000 });
  const name = () => run.elements.name.textContent;
  const press = () => run.listeners["rotate click"][0]();
  assert.equal(run.elements.rotate.hidden, false);
  press();
  assert.equal(run.elements.rotate.textContent, "Resume the voices");
  const held = name();
  run.intervals[0]();
  assert.equal(name(), held, "a paused hero does not turn over");
  press();
  assert.equal(run.elements.rotate.textContent, "Pause the voices");
  run.intervals[0]();
  assert.notEqual(name(), held, "a resumed hero turns over again");
  const still = runSiteScript(siteJs, { reduced: true });
  assert.equal(still.elements.rotate.hidden, true, "with reduced motion there is nothing to pause");
});

test("the hero cycles on its own, and holds still while the pointer or the keyboard is on it", () => {
  const siteJs = readFileSync(join(docs, "site.js"), "utf8");
  const next = { name: vm.runInContext("VOICES", runSiteScript(siteJs).ctx)[2].name };
  const idle = runSiteScript(siteJs, { clock: 10_000 });
  idle.intervals[0]();
  assert.equal(idle.elements.name.textContent, next.name);
  const on = runSiteScript(siteJs, { clock: 10_000, hovered: true });
  on.intervals[0]();
  assert.equal(on.elements.name.textContent, "Minion");
});

test("the live status is announced, and the try button names its state once", () => {
  for (const page of ["index.html", "ru/index.html"]) {
    const html = readFileSync(join(docs, page), "utf8");
    assert.match(html, /<p id="try-note" aria-live="polite">/, page);
    assert.doesNotMatch(html, /aria-pressed/, page);
  }
  assert.doesNotMatch(readFileSync(join(docs, "window.js"), "utf8"), /aria-pressed/);
  assert.match(readFileSync(join(docs, "site.css"), "utf8"), /\.try-btn\.on \{/);
});

test("the pages hold every element, text and file their scripts ask for", () => {
  const scripts = ["site.js", "window.js", "live.js"].map(f => readFileSync(join(docs, f), "utf8")).join("\n");
  const asked = re => new Set([...scripts.matchAll(re)].map(m => m[1]));
  const ids = asked(/\$\("([^"]+)"\)/g);
  assert.ok(ids.size > 10);
  // T.x and T["x"], and what live.js calls `ended` with.
  const keys = new Set([...asked(/\b(?:T|TEXT)(?:\.|\[")([\w.]+)/g), ...asked(/\bended\("(\w+)"\)/g)]);
  assert.ok(keys.size > 10);
  for (const file of ["index.html", "ru/index.html"]) {
    const html = readFileSync(join(docs, file), "utf8");
    for (const id of ids) assert.ok(html.includes(`id="${id}"`), `${file} has no #${id}`);
    const texts = JSON.parse(html.match(/id="texts">([\s\S]*?)<\/script>/)[1]);
    for (const key of keys) assert.ok(texts[key], `${file} has no text ${key}`);
    for (const key of Object.keys(texts)) assert.ok(keys.has(key) || scripts.includes(`"${key}"`), `no script uses the text ${key}`);
  }
  const files = asked(/(?:new URL|import)\("(?:\.\/)?([^"]+)"/g);
  assert.ok(files.has("worklet.js") && files.has("sample.mp3"));
  // The deploy builds the wasm; it is not in the repository.
  files.delete("goby.wasm");
  for (const file of files) assert.ok(existsSync(join(docs, file)), `docs/${file} is missing`);
});

test("every rule that removes an outline has a visible focus ring on the same element", () => {
  const css = readFileSync(join(docs, "site.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const rules = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, selector, body]) => ({ selector, body }));
  const element = selector => selector.replace(/:[a-z-]+(\([^)]*\))?/g, "").trim();
  const ringed = new Set(
    rules
      .filter(r => /outline:\s*(?!none|0\b)/.test(r.body))
      .flatMap(r => r.selector.split(",").filter(s => s.includes(":focus-visible")).map(element)),
  );
  const removed = rules.filter(r => /outline:\s*(none|0)\b/.test(r.body)).flatMap(r => r.selector.split(",").map(element));
  assert.ok(removed.length > 0);
  for (const name of removed) assert.ok(ringed.has(name), `${name} removes its outline with no :focus-visible ring`);
});

test("with reduced motion the hero does not cycle on its own", () => {
  const siteJs = readFileSync(join(docs, "site.js"), "utf8");
  assert.equal(runSiteScript(siteJs).intervals.length, 1);
  assert.equal(runSiteScript(siteJs, { reduced: true }).intervals.length, 0);
});

test("the sitemap lists each page once, with its alternates and the day git last changed it", () => {
  const xml = readFileSync(join(docs, "sitemap.xml"), "utf8");
  const urls = [...xml.matchAll(/<url>([\s\S]*?)<\/url>/g)].map(([, body]) => ({
    loc: body.match(/<loc>(.*?)<\/loc>/)[1],
    lastmod: body.match(/<lastmod>(.*?)<\/lastmod>/)?.[1],
    alternates: [...body.matchAll(/hreflang="([^"]+)" href="([^"]+)"/g)].map(([, lang, href]) => `${lang} ${href}`).sort(),
  }));
  const pages = ["index.html", "ru/index.html"].map(p => readFileSync(join(docs, p), "utf8"));
  const canonicals = pages.map(p => p.match(/<link rel="canonical" href="([^"]+)"/)[1]).sort();
  assert.deepEqual(urls.map(u => u.loc).sort(), canonicals);
  for (const u of urls) {
    assert.match(u.lastmod ?? "", /^\d{4}-\d{2}-\d{2}$/, u.loc);
    assert.deepEqual(u.alternates, [
      "en https://goby.azer.one/",
      "ru https://goby.azer.one/ru/",
      "x-default https://goby.azer.one/",
    ]);
  }
});

test("robots.txt allows everything and points at the sitemap", () => {
  const robots = readFileSync(join(docs, "robots.txt"), "utf8");
  assert.match(robots, /^User-agent: \*$/m);
  assert.match(robots, /^Sitemap: https:\/\/goby\.azer\.one\/sitemap\.xml$/m);
});

test("the structured data names the app, its version and licence as the Cargo.toml and the page do", () => {
  const cargo = readFileSync(join(docs, "..", "Cargo.toml"), "utf8");
  const version = cargo.match(/^version = "(.*)"$/m)[1];
  const license = cargo.match(/^license = "(.*)"$/m)[1];
  const generator = readFileSync(join(docs, "..", "site", "dsp-wasm", "src", "bin", "site.rs"), "utf8");
  const sizeKb = generator.match(/^const SIZE_KB: &str = "(\d+)";$/m)[1];
  for (const [file, lang] of [["index.html", "en"], ["ru/index.html", "ru"]]) {
    const html = readFileSync(join(docs, file), "utf8");
    const ld = JSON.parse(html.match(/<script type="application\/ld\+json">([\s\S]*?)<\/script>/)[1]);
    const description = html.match(/<meta name="description" content="([^"]*)"/)[1];
    assert.equal(ld["@type"], "SoftwareApplication", file);
    assert.equal(ld.softwareVersion, version, file);
    assert.equal(ld.license, `https://spdx.org/licenses/${license}.html`, file);
    assert.equal(ld.fileSize, `${sizeKb} KB`, file);
    assert.equal(ld.description, description, file);
    assert.equal(ld.inLanguage, lang, file);
  }
});

test("the social tags agree with the page and describe the image that exists", () => {
  const png = readFileSync(join(docs, "images", "social.png"));
  const [width, height] = [png.readUInt32BE(16), png.readUInt32BE(20)];
  const meta = (html, prop) => html.match(new RegExp(`<meta property="${prop}" content="([^"]*)"`))?.[1];
  for (const [file, other] of [["index.html", "ru_RU"], ["ru/index.html", "en_US"]]) {
    const html = readFileSync(join(docs, file), "utf8");
    const canonical = html.match(/<link rel="canonical" href="([^"]+)"/)[1];
    assert.equal(meta(html, "og:url"), canonical, file);
    assert.equal(meta(html, "og:title"), html.match(/<title>(.*?)<\/title>/)[1], file);
    assert.equal(meta(html, "og:type"), "website", file);
    assert.equal(meta(html, "og:site_name"), "Goby", file);
    assert.equal(meta(html, "og:locale:alternate"), other, file);
    assert.equal(meta(html, "og:image:width"), String(width), file);
    assert.equal(meta(html, "og:image:height"), String(height), file);
    assert.ok(meta(html, "og:image:alt"), file);
    assert.equal(meta(html, "og:image"), "https://goby.azer.one/images/social.png", file);
  }
});

// ---- The Markdown checks ----

test("heading anchors are made the way GitHub makes them", () => {
  assert.equal(slug("How it works"), "how-it-works");
  assert.equal(slug("Size, and why LTO is off"), "size-and-why-lto-is-off");
  assert.equal(slug("The `grain` shifter"), "the-grain-shifter");
  assert.equal(slug("Read [the docs](x.md)"), "read-the-docs");
  assert.equal(slug("Ctrl+Alt+G"), "ctrlaltg");
  assert.equal(slug("A - B"), "a---b");
  assert.equal(slug("Café *now*"), "café-now");
});

test("a repeated heading gets -1, -2 like GitHub, and code blocks have no headings", () => {
  const md = "# Numbers\n## Numbers\n```\n# not a heading\n```\n### Numbers\n<a id=\"x\"></a>";
  const anchors = anchorsOf(md);
  assert.deepEqual([...anchors].sort(), ["numbers", "numbers-1", "numbers-2", "x"]);
});

test("prose lines know which ones sit inside a fence", () => {
  const lines = proseLines("a\n```sh\ncargo test\n```\nb");
  assert.deepEqual(lines.map(l => l.code), [false, true, true, true, false]);
});

test("links and images are found, and links inside code spans are not", () => {
  assert.deepEqual(linksIn("[a](docs/x.md#y) ![b](images/z.webp \"t\") `[c](no.md)`"), ["docs/x.md#y", "images/z.webp"]);
  assert.deepEqual(linksIn('<img src="docs/a.png"> <a href="LICENSE">'), ["docs/a.png", "LICENSE"]);
  assert.deepEqual(linksIn("[ref]: https://example.com/"), ["https://example.com/"]);
});

test("the path extractor takes slashed paths and source files, not artefacts or prose", () => {
  assert.deepEqual(
    repoPathsIn("in `src/voices.rs`, `dsp.rs`, `lang/en.lang`, `crates/dsp/` and `.cargo/config.toml`"),
    ["src/voices.rs", "dsp.rs", "lang/en.lang", "crates/dsp/", ".cargo/config.toml"],
  );
  assert.deepEqual(repoPathsIn("`goby.exe`, `SHA256SUMS.txt`, `lang=auto`, `cargo test` and `1.88+`"), []);
});

test("cargo lines name their packages, targets and test filters", () => {
  assert.deepEqual(namesIn("cargo test --release -p goby-dsp formant_cost -- --ignored --nocapture"), {
    packages: ["goby-dsp"], tests: [], bins: [], filters: ["formant_cost"],
  });
  assert.deepEqual(namesIn("cargo test --test resources --package=goby"), {
    packages: ["goby"], tests: ["resources"], bins: [], filters: [],
  });
  assert.deepEqual(namesIn("cargo build --release"), { packages: [], tests: [], bins: [], filters: [] });
  assert.deepEqual(cargoCommandsIn("```\ncargo test x # a comment\n```\nand `cargo build`"), ["cargo test x", "cargo build"]);
});

// A small repository: a Cargo package with one test, a README and a docs folder.
function repo(files) {
  const dir = mkdtempSync(join(tmpdir(), "goby-md-check-"));
  const base = {
    "Cargo.toml": 'name = "goby"\nversion = "1.0.0"\n',
    "src/main.rs": "fn main() {}\n#[test]\nfn sample_check() {}\n",
    "tests/resources.rs": "",
    "docs/guide.md": "# Guide\n## Part one\n",
    "images/a.webp": "",
    "README.md": "# Goby\n",
  };
  try {
    for (const [name, text] of Object.entries({ ...base, ...files })) {
      mkdirSync(dirname(join(dir, name)), { recursive: true });
      writeFileSync(join(dir, name), text);
    }
    return checkMarkdown(dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

test("a clean repository's documents pass", () => {
  assert.deepEqual(
    repo({ "README.md": "# Goby\nSee [the guide](docs/guide.md#part-one), `src/main.rs`, `goby.exe` and ![a](images/a.webp).\n\n```\ncargo test -p goby --test resources sample_check -- --ignored\n```\n" }),
    [],
  );
});

const docProblems = [
  ["a link to a missing file", "See [x](docs/nope.md).", /link docs\/nope\.md names a missing file/],
  ["an anchor that is not a heading", "See [x](docs/guide.md#nowhere).", /not a heading/],
  ["an image that is missing", '<img src="images/none.webp">', /images\/none\.webp names a missing file/],
  ["a repository path that is missing", "Edit `src/gone.rs`.", /path src\/gone\.rs is not in the repository/],
  ["a package that is not in the workspace", "```\ncargo test -p nope\n```", /names package nope/],
  ["a test target that does not exist", "```\ncargo test --test missing\n```", /names test target missing/],
  ["a test filter that is no test", "```\ncargo test not_a_test\n```", /filters on not_a_test/],
  ["an external link that is not a URL", "See [x](https://[bad).", /is not a valid URL/],
];

for (const [name, text, expected] of docProblems) {
  test(`the Markdown check names ${name}`, () => {
    const found = repo({ "README.md": `# Goby\n${text}\n` });
    assert.ok(found.some(f => expected.test(f)), `expected ${expected}, got:\n${found.join("\n")}`);
  });
}

test("the project's own Markdown passes", () => {
  assert.deepEqual(checkMarkdown(fileURLToPath(new URL("..", import.meta.url))), []);
});

// ---- The translations ----

test("a language file is read as the app reads it", () => {
  assert.deepEqual(parseLang("# a = comment\n  a = x\\ny \r\nb=2 = 3\n\nno equals sign\n"), {
    entries: [["a", "x\\ny"], ["b", "2 = 3"]],
    stray: ["no equals sign"],
  });
});

// A repository with an English file, and a German one that has every text of it.
function languages(edit) {
  const dir = mkdtempSync(join(tmpdir(), "goby-lang-check-"));
  const files = {
    "src/lang.rs": '[("en", "English", file!("en")), ("de", "Deutsch", file!("de"))]',
    "lang/en.lang": "# English\nupdate = Goby {version} is out\nrun = Run it\\nWithout installing\n",
    "lang/de.lang": "# Deutsch\nupdate = Goby {version} ist da\nrun = Starten\\nOhne Installation\n",
  };
  edit?.(files);
  try {
    for (const [name, text] of Object.entries(files)) {
      mkdirSync(dirname(join(dir, name)), { recursive: true });
      writeFileSync(join(dir, name), text);
    }
    return checkLanguages(dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

test("a complete translation passes", () => {
  assert.deepEqual(languages(), []);
});

const german = (from, to) => files => { files["lang/de.lang"] = files["lang/de.lang"].replace(from, to); };
const translationProblems = [
  ["a text that is missing", german(/^run.*\n/m, ""), /de\.lang: run is missing/],
  ["a text English does not have", german(/$/, "gone = Weg\n"), /de\.lang: gone is not in en\.lang/],
  ["a text that is there twice", german(/$/, "update = Goby {version}\n"), /de\.lang: update is there twice/],
  ["a text left empty", german(/^update.*$/m, "update ="), /de\.lang: update is empty/],
  ["a misspelt placeholder", german("{version}", "{verzion}"), /update has the placeholders "\{verzion\}", en\.lang has "\{version\}"/],
  ["a line break that was lost", german("\\n", " "), /run breaks lines differently/],
  ["a line that is not key = text", german(/$/, "Ohne Installation\n"), /"Ohne Installation" is not key = text/],
  ["a file Goby does not offer", files => { files["lang/uk.lang"] = files["lang/de.lang"]; }, /uk\.lang: not in LANGUAGES/],
];

for (const [name, edit, expected] of translationProblems) {
  test(`the translation check names ${name}`, () => {
    const found = languages(edit);
    assert.equal(found.length, 1, found.join("\n"));
    assert.match(found[0], expected);
  });
}

test("the app's own translations pass", () => {
  assert.deepEqual(checkLanguages(fileURLToPath(new URL("..", import.meta.url))), []);
});

test("the command line says what it expects instead of a stack trace", () => {
  const script = fileURLToPath(new URL("./check.mjs", import.meta.url));
  const bare = mkdtempSync(join(tmpdir(), "site-check-"));
  mkdirSync(join(bare, "site"));
  try {
    for (const arg of ["/no/such/folder", "--help", join(bare, "site")]) {
      const run = spawnSync(process.execPath, [script, arg], { encoding: "utf8" });
      assert.equal(run.status, 1, arg);
      assert.match(run.stderr, /is not the docs folder of a repository/, arg);
      assert.doesNotMatch(run.stderr, /\n\s+at /, arg);
    }
  } finally {
    rmSync(bare, { recursive: true, force: true });
  }
});

// ---- The figures the documents repeat: each must be the same wherever it is written ----
// The generated pages take the voice count from the code, so they stand for the code where the
// figure comes from the build. Each test lists the places a figure is written and fails when any
// of them disagree.

const repoRoot = fileURLToPath(new URL("..", import.meta.url));
const read = rel => readFileSync(join(repoRoot, rel), "utf8");
const figures = (text, re) => [...text.matchAll(re)].map(m => m[1]);
const same = (name, values) => {
  assert.ok(values.length > 0, `${name}: no figure found`);
  assert.equal(new Set(values).size, 1, `${name} disagrees: ${JSON.stringify(values)}`);
};

test("the voice count is the same in the README, the pages and the how-it-works page", () => {
  // how-it-works gives the count of the 0.4.0 build as history, which is not the current count.
  const howItWorks = read("docs/how-it-works.md").replace(/when the app had \d+ voices/, "");
  same("voices", [
    ...figures(read("README.md"), /(\d+) voices/g),
    ...figures(howItWorks, /(\d+) voices/g),
    ...figures(read("docs/index.html"), /(\d+) voices/g),
    ...figures(read("docs/ru/index.html"), /(\d+) голоса/g),
  ]);
});

test("the release size is the same in the README, how-it-works, both pages and the generator", () => {
  const bytes = Number(figures(read("docs/how-it-works.md"), /\((\d{1,3}(?:,\d{3})+) bytes\)/g)[0].replace(/,/g, ""));
  same("exe size in KB", [
    ...figures(read("README.md"), /(\d+) KB/g),
    ...figures(read("docs/how-it-works.md"), /\| Executable \| (\d+) KB/g),
    ...figures(read("docs/index.html"), /(\d+) KB/g),
    ...figures(read("docs/ru/index.html"), /(\d+) КБ/g),
    ...figures(read("site/dsp-wasm/src/bin/site.rs"), /SIZE_KB: &str = "(\d+)"/g),
    String(Math.round(bytes / 1024)),
  ]);
});

test("the latency figures agree: the mean, the low-latency mode and the 11 ms it saves", () => {
  const mean = [
    ...figures(read("README.md"), /about (\d+) ms from your mouth/g),
    ...figures(read("docs/how-it-works.md"), /(\d+) ms on average/g),
    ...figures(read("docs/index.html"), /About <b>(\d+) ms<\/b>/g),
    ...figures(read("docs/ru/index.html"), /Около <b>(\d+) мс<\/b>/g),
  ];
  same("mean latency", mean);
  const low = Number(figures(read("docs/how-it-works.md"), /(\d+) ms with \*Low latency\*/g)[0]);
  const saved = [
    ...figures(read("README.md"), /about (\d+) ms less delay/g),
    ...figures(read("docs/index.html"), /about (\d+) ms less delay/g),
    ...figures(read("docs/ru/index.html"), /примерно на (\d+) мс/g),
    String(Number(mean[0]) - low),
  ];
  same("latency saved by Low latency", saved);
});

test("the CPU share is under 1 % wherever the pages claim it, and every measured share is below it", () => {
  same("CPU bound", [
    ...figures(read("README.md"), /under (\d+) % of one CPU core/g),
    ...figures(read("docs/index.html"), /Under <b>(\d+) %<\/b> of one core/g),
    ...figures(read("docs/ru/index.html"), /Меньше <b>(\d+) %<\/b> одного ядра/g),
  ]);
  const measured = figures(read("docs/how-it-works.md"), /(\d+\.\d+) % of one core/g).map(Number);
  assert.ok(measured.length > 0);
  assert.ok(Math.max(...measured) < 1, `a measured share is not under 1 %: ${Math.max(...measured)}`);
});

test("the update check runs once a day in the README, install.md and the code", () => {
  assert.match(read("README.md"), /at most once a day/);
  assert.match(read("docs/install.md"), /At most once a day/);
  assert.match(read("src/settings.rs"), /once a day/);
});

test("the signature algorithm is the same in install.md and the updater", () => {
  assert.match(read("docs/install.md"), /ECDSA P-256/);
  assert.match(read("src/update.rs"), /ECDSA P-256/);
  assert.match(read("src/update.rs"), /BCRYPT_ECDSA_P256_ALGORITHM/);
});

test("the version in the download names is the crate's version", () => {
  const version = read("Cargo.toml").match(/^version = "(.*)"$/m)[1];
  same("release file version", [
    ...figures(read("README.md"), /goby-(\d+\.\d+\.\d+)-windows-x64/g),
    ...figures(read("docs/install.md"), /goby-(\d+\.\d+\.\d+)-windows-x64/g),
    ...figures(read("docs/install.md"), /goby-(\d+\.\d+\.\d+)-windows-x64\.exe --install/g),
    version,
  ]);
});

test("the Rust version needed to build is the same in the README and install.md", () => {
  same("Rust version", [
    ...figures(read("README.md"), /Rust (\d+\.\d+)/g),
    ...figures(read("docs/install.md"), /Rust (\d+\.\d+)/g),
  ]);
});

// The app's English texts and its catalog: each voice's name, group, and whether its recipe
// has an echo or a room.
const english = new Map(parseLang(read("lang/en.lang")).entries);
const catalog = [...read("src/voices.rs").matchAll(/^ {4}voice!\("(\w+)", (\w+)(.*)\),$/gm)].map(([, id, group, recipe]) => ({
  name: english.get(`voice.${id}`),
  group,
  echo: recipe.includes("echo_mix"),
  room: recipe.includes("reverb_mix"),
}));

test("the README's table of voices is the app's catalog, group by group", () => {
  const rows = [...read("README.md").matchAll(/^\| (\w+) \| (.*) \|$/gm)].slice(1);
  const listed = Object.fromEntries(rows.map(([, group, names]) => [group, names.split(", ").sort()]));
  const groups = {};
  for (const v of catalog) (groups[v.group] ??= []).push(v.name);
  for (const names of Object.values(groups)) names.sort();
  assert.deepEqual(listed, groups);
});

test("the voices the troubleshooting guide says have an echo or a room are those that do", () => {
  const guide = read("docs/troubleshooting.md").replace(/\s+/g, " ");
  const names = list => list.split(/, | and /);
  const having = effect => catalog.filter(v => v[effect]).map(v => v.name);
  const [, count, echoing] = guide.match(/(\w+) have an echo: ([^.]+)\./);
  assert.deepEqual(names(echoing).sort(), having("echo").sort());
  assert.equal(count, ["Zero", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine"][having("echo").length]);
  const [, rooms] = guide.match(/Twenty-four have a room \(reverb\), from ([^.]+)\./);
  for (const name of rooms.split(/ and | to |, /)) assert.ok(having("room").includes(name), `${name} has no room`);
  assert.equal(having("room").length, 24);
  const [, dry] = guide.match(/without either, such as ([^.]+), to hear/);
  for (const name of dry.split(/, | or /)) assert.ok(catalog.some(v => v.name === name && !v.echo && !v.room), name);
});

test("the troubleshooting guide quotes the window as it speaks", () => {
  const guide = read("docs/troubleshooting.md").replace(/\s+/g, " ");
  const texts = [...english.values()];
  // "..." in a quotation stands for a value the app fills in.
  const quoted = figures(guide, /"([^"]+)"/g).flatMap(q => q.split("...")).map(q => q.trim()).filter(Boolean);
  assert.ok(quoted.length > 5);
  for (const q of quoted) assert.ok(texts.some(t => t.includes(q)), `the app never says "${q}"`);
  const places = figures(guide, /Settings > ((?:\w+ > )*[A-Z]\w+(?: to)?)/g).flatMap(path => path.split(" > "));
  assert.ok(places.length > 5);
  for (const place of places) assert.ok(texts.includes(place), `there is no "${place}" in Settings`);
});
