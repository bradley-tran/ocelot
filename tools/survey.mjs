// node survey.mjs <before> <after> <folder> <workers> [chrome|nochrome] [names…]: shows the sites with both programs and
// counts the words that Chromium shows too. The folder "lists" beside this file can have the lists of ads.
import { spawn } from "node:child_process";
import fs from "node:fs"; import os from "node:os"; import path from "node:path";
const [before, after, out, workers, chrome, ...names] = process.argv.slice(2);
const here = import.meta.dirname;
const CHROME = os.homedir() + "/.cache/ms-playwright/chromium_headless_shell-1243/" + fs.readdirSync(os.homedir() + "/.cache/ms-playwright/chromium_headless_shell-1243").find((n) => n.startsWith("chrome")) + "/chrome-headless-shell";
fs.mkdirSync(out, { recursive: true });
const sites = fs.readFileSync(here + "/sites.txt", "utf8").trim().split("\n").map((l) => l.split(" ")).filter(([n]) => !names.length || names.includes(n));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const lists = here + "/lists";
function run(cmd, args, env, limit) {
  return new Promise((done) => {
    const start = Date.now(), child = spawn(cmd, args, { env, stdio: ["ignore", "pipe", "pipe"] });
    let so = "", se = "", late = false;
    child.stdout.on("data", (d) => so += d); child.stderr.on("data", (d) => { if (se.length < 4e6) se += d; });
    const t = setTimeout(() => { late = true; child.kill("SIGKILL"); }, limit);
    child.on("close", (code) => { clearTimeout(t); done({ so, se, code, late, ms: Date.now() - start }); });
  });
}
async function ocelot(bin, name, url, js) {
  const home = fs.mkdtempSync(os.tmpdir() + "/survey-");
  const cache = home + "/cache/ocelot"; fs.mkdirSync(cache, { recursive: true });
  if (fs.existsSync(lists)) fs.cpSync(lists, cache + "/lists", { recursive: true });
  const env = { PATH: "/usr/bin", LANG: "C.UTF-8", HOME: home, XDG_DATA_HOME: home + "/data", XDG_CACHE_HOME: home + "/cache", XDG_CONFIG_HOME: home + "/config", XDG_RUNTIME_DIR: home };
  const r = await run(bin, ["--dump", "--stats", "--cols", "160", ...(js ? ["--js"] : []), url], env, 60000);
  if (!fs.existsSync(lists) && fs.existsSync(cache + "/lists")) fs.cpSync(cache + "/lists", lists, { recursive: true });
  fs.rmSync(home, { recursive: true, force: true });
  const k = `${out}/${name}.${bin === before ? "before" : "after"}.${js ? "js" : "plain"}`;
  fs.writeFileSync(k + ".txt", r.so); fs.writeFileSync(k + ".err", r.se);
  return { ms: r.ms, code: r.code, late: r.late, text: r.so, err: r.se };
}
const LOOK = `(() => {
  // In sight: nothing that hides what sticks out cuts all of it off, and it is not shrunk to a dot for screen readers.
  const sight = [], reach = (n) => { const range = document.createRange(); range.selectNodeContents(n);
    let rects = [...range.getClientRects()].filter((r) => r.width > 2 && r.height > 2); const flow = n.parentElement;
    if (!flow || !rects.length) return false; const own = getComputedStyle(flow);
    if (parseFloat(own.fontSize) < 2 || /, 0[)]$/.test(own.color) && own.color.startsWith("rgba") && own.webkitBackgroundClip !== "text") return false;
    let free = own.position; // what is placed freely is only cut off by boxes that are placed themselves
    for (let el = flow; el && el !== document.body && el !== document.documentElement; el = el.parentElement ?? el.getRootNode().host) {
      const s = getComputedStyle(el), r = el.getBoundingClientRect();
      if (el !== flow && free === "fixed") break;
      const holds = el === flow || free !== "absolute" || s.position !== "static" || s.transform !== "none";
      if (holds) {
        if (/hidden|clip/.test(s.overflowX)) rects = rects.filter((t) => t.right > r.left + 3 && t.left < r.right - 3);
        if (/hidden|clip/.test(s.overflowY)) rects = rects.filter((t) => t.bottom > r.top + 3 && t.top < r.bottom - 3);
        if (/rect[(]0|inset[(](50|100)%/.test(s.clip + s.clipPath)) return false;
        if (!rects.length) return false;
        if (el !== flow) free = s.position; } }
    return rects.some((t) => t.right > 0 && t.bottom + scrollY > 0); };
  const words = [], seen = (el) => el.checkVisibility({ opacityProperty: true, visibilityProperty: true });
  const walk = (n) => { if (n.nodeType === 3) { if (n.data.trim()) { words.push(n.data); if (reach(n)) sight.push(n.data); } return; }
    if (n.nodeType === 1) { if (/^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE|IFRAME|SVG)$/i.test(n.tagName)) return;
      if (n.tagName !== "SLOT" && getComputedStyle(n).display !== "contents" && !seen(n)) return; }
    if (n.tagName === "SLOT" && n.assignedNodes().length) return n.assignedNodes().forEach(walk);
    (n.shadowRoot ?? n).childNodes.forEach(walk); };
  walk(document.body);
  let scroll = 0, sideways = 0, sticky = 0, fixed = 0, tall = 0; const big = [];
  for (const el of document.querySelectorAll("body *")) { const s = getComputedStyle(el), r = el.getBoundingClientRect();
    if (!r.width || !r.height || !seen(el)) continue;
    if (/auto|scroll/.test(s.overflowY) && el.scrollHeight > el.clientHeight + 8) { scroll++; if (el.clientHeight > innerHeight / 2 && el.clientWidth > innerWidth / 2) tall++; big.push([el.tagName + "." + String(el.className).slice(0, 40), Math.round(r.width), el.clientHeight, el.scrollHeight]); }
    if (/auto|scroll/.test(s.overflowX) && el.scrollWidth > el.clientWidth + 8) sideways++;
    if (s.position === "sticky") sticky++; if (s.position === "fixed") fixed++; }
  return { title: document.title, text: words.join(" "), sight: sight.join(" "), scroll, sideways, sticky, fixed, main: tall, big: big.slice(0, 8), height: document.documentElement.scrollHeight };
})()`;
async function reference(name, url) {
  const home = fs.mkdtempSync(os.tmpdir() + "/survey-");
  const child = spawn(CHROME, ["--remote-debugging-port=0", "--user-data-dir=" + home, "--window-size=1280,800", "--mute-audio", "--no-first-run", "--disable-gpu", "about:blank"], { stdio: ["ignore", "ignore", "pipe"], env: { PATH: "/usr/bin", HOME: home, LANG: "en_US.UTF-8" } });
  try {
    const ws = await new Promise((ok, no) => { let t = ""; child.stderr.on("data", (d) => { t += d; const m = /listening on (ws:\S+)/.exec(t); if (m) ok(m[1]); }); child.on("close", () => no(new Error("chrome ended " + t.slice(-300)))); setTimeout(() => no(new Error("no port")), 15000); });
    const port = new URL(ws).port, list = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
    const sock = new WebSocket(list.find((p) => p.type === "page").webSocketDebuggerUrl); await new Promise((r) => sock.onopen = r);
    let id = 0; const wait = new Map(), events = [];
    sock.onmessage = (m) => { const d = JSON.parse(m.data); if (d.id) { wait.get(d.id)?.(d); } else events.push(d.method); };
    const send = (method, params = {}) => new Promise((r) => { wait.set(++id, r); sock.send(JSON.stringify({ id, method, params })); });
    await send("Page.enable"); const start = Date.now(); const nav = await send("Page.navigate", { url });
    if (nav.result?.errorText) throw new Error(nav.result.errorText);
    while (!events.includes("Page.loadEventFired") && Date.now() - start < 20000) await sleep(100);
    const load = Date.now() - start; await sleep(3000);
    const r = await Promise.race([send("Runtime.evaluate", { expression: LOOK, returnByValue: true }), sleep(10000).then(() => ({}))]);
    if (!r.result?.result?.value) throw new Error("no answer " + JSON.stringify(r).slice(0, 300));
    return { ...r.result.result.value, load };
  } catch (e) { return { error: String(e.message), text: "" }; }
  finally { child.kill("SIGKILL"); await sleep(200); fs.rmSync(home, { recursive: true, force: true, maxRetries: 5 }); }
}
const wordsOf = (t) => new Set((t.toLowerCase().match(/[\p{L}\p{N}]{3,}/gu) ?? []));
const share = (ref, got) => { let n = 0; for (const w of ref) if (got.has(w)) n++; return ref.size ? Math.round(100 * n / ref.size) : null; };
async function site([name, url]) {
  const res = { name, url };
  if (chrome === "chrome") { const a = await reference(name, url), b = await reference(name, url); fs.writeFileSync(`${out}/${name}.chrome.json`, JSON.stringify([a, b], null, 1)); }
  const file = [`${out}/${name}.chrome.json`, `${here}/before/${name}.chrome.json`].find((f) => fs.existsSync(f));
  const [a, b] = file ? JSON.parse(fs.readFileSync(file)) : [{ text: "" }, { text: "" }];
  // Words that both loads have: what changes between two loads says nothing.
  const wa = wordsOf(a.sight ?? a.text), wb = wordsOf(b.sight ?? b.text), both = new Set([...wa].filter((w) => wb.has(w)));
  Object.assign(res, { ref: both.size, noise: share(wa, wb), error: a.error ?? b.error, areas: [a.scroll, a.main, a.sideways, a.sticky, a.fixed], load: a.load });
  const pair = sites.findIndex((s) => s[0] === name) % 2 ? [["before", before], ["after", after]] : [["after", after], ["before", before]];
  for (const js of [false, true]) for (const [when, bin] of pair) {
    const r = await ocelot(bin, name, url, js);
    res[when + (js ? "Js" : "")] = { share: share(both, wordsOf(r.text)), words: wordsOf(r.text).size, ms: r.ms, late: r.late, code: r.code, mem: +(/process used (\d+) MB/.exec(r.err)?.[1] ?? 0) };
  }
  fs.writeFileSync(`${out}/${name}.json`, JSON.stringify(res));
  return res;
}
if (!fs.existsSync(lists)) await ocelot(after, "lists", "https://example.com/", false).then(() => sleep(500));
const queue = [...sites], all = [];
await Promise.all(Array.from({ length: +workers }, async () => { while (queue.length) all.push(await site(queue.shift())); }));
all.sort((x, y) => sites.findIndex((s) => s[0] === x.name) - sites.findIndex((s) => s[0] === y.name));
const p = (v, n) => String(v ?? "-").padStart(n);
const t = (r) => p((r.ms / 1000).toFixed(1), 6) + (r.late ? "!" : r.code ? "x" : " ");
const row = (r) => r.name.padEnd(12) + p(r.ref, 6) + p(r.noise, 5) + " |" + p(r.before.share, 5) + p(r.after.share, 5) + " |" + p(r.beforeJs.share, 5) + p(r.afterJs.share, 5) + " |" + t(r.before) + t(r.after) + "|" + t(r.beforeJs) + t(r.afterJs) + "|" + p(r.beforeJs.mem, 5) + p(r.afterJs.mem, 5) + "  " + (r.error ?? "");
fs.writeFileSync(out + "/table.txt", "name           ref noise |plain: %  |js: %      |plain: s     |js: s         |js: MB\n" + all.map(row).join("\n") + "\n");
console.log(fs.readFileSync(out + "/table.txt", "utf8"));
