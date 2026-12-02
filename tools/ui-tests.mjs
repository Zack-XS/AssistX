// UI checks on the app page with a mocked API. Usage: node tools/ui-tests.mjs  (one browser, one page at a time)
import { createRequire } from "module";
const require = createRequire("/Users/main/node_modules/");
const { chromium } = require("playwright");
import fs from "fs";
import { fileURLToPath } from "url";
const file = fileURLToPath(new URL("../server/examples/dummy-client/index.html", import.meta.url));
const BASE = "http://mock.test";
const results = []; const ok = (n, c, d = "") => { results.push([c, n, d]); console.log((c ? "PASS " : "FAIL ") + n + (d ? " - " + d : "")); };
const browser = await chromium.launch();
async function open(opts, tweak) {
  const ctx = await browser.newContext({ viewport: opts.vp, colorScheme: opts.scheme || "light", reducedMotion: opts.reduced ? "reduce" : "no-preference" });
  await ctx.route(BASE + "/**", r => { const p = new URL(r.request().url()).pathname; r.fulfill({ status: 200, contentType: "application/json", headers: { "access-control-allow-origin": "*" }, body: JSON.stringify(p === "/v1/health" ? { ok: true, accounts: true } : p.endsWith("s") ? [] : {}) }); });
  const page = await ctx.newPage(); const errs = []; page.on("pageerror", e => errs.push(e.message));
  await page.addInitScript(([b, sat, sab]) => {
    localStorage.setItem("tourAsked", "1"); sessionStorage.setItem("base", b); sessionStorage.setItem("tok", "t");
    window.__ready_calls = 0; window.NativeApp = { getConfig: () => JSON.stringify({ base: b, tok: "t" }), pageReady() { window.__ready_calls++; }, saveConfig() {}, clearConfig() {} };
    document.addEventListener("DOMContentLoaded", () => { document.documentElement.style.setProperty("--sat", sat); document.documentElement.style.setProperty("--sab", sab); });
  }, [BASE, opts.sat || "0px", opts.sab || "0px"]);
  let html = fs.readFileSync(file, "utf8"); if (tweak) html = tweak(html);
  fs.writeFileSync("/tmp/ui-test-page.html", html);
  await page.goto("file:///tmp/ui-test-page.html"); await page.waitForTimeout(1300);
  return { ctx, page, errs };
}
// 1. normal start: pageReady is sent once, no script errors
{ const t = await open({ vp: { width: 390, height: 844 } }); const n = await t.page.evaluate(() => window.__ready_calls);
  ok("pageReady sent once on a healthy start", n === 1 && t.errs.length === 0, `calls=${n} errors=${t.errs.length}`); await t.ctx.close(); }
// 2. deliberate script error in init: pageReady must NOT be sent (the app's safety net then offers an update)
{ const t = await open({ vp: { width: 390, height: 844 } }, h => h.replace("(function init() {", "(function init() { throw new Error('deliberate');"));
  const n = await t.page.evaluate(() => window.__ready_calls);
  ok("script error in init leaves pageReady unsent", n === 0 && t.errs.some(e => /deliberate/.test(e)), `calls=${n}`); await t.ctx.close(); }
// 3. every main view at 320px: no sideways scroll; light + dark
for (const scheme of ["light", "dark"]) for (const v of ["home", "plan", "chat", "settings"]) {
  const t = await open({ vp: { width: 320, height: 640 }, scheme }); await t.page.evaluate(v => document.querySelector(`#tabs [data-view=${v}]`).click(), v); await t.page.waitForTimeout(600);
  const r = await t.page.evaluate(() => { const s = [...document.querySelectorAll(".view.on .scroll, .view.on")].map(e => e.scrollWidth - e.clientWidth); return Math.max(0, ...s, document.documentElement.scrollWidth - innerWidth); });
  ok(`320px ${scheme} ${v}: no sideways scroll`, r <= 1, `overflow=${r}px`); await t.ctx.close(); }
// 4. safe areas: top bar sits below the status bar, tab bar above the gesture bar
{ const t = await open({ vp: { width: 390, height: 844 }, sat: "47px", sab: "34px" });
  const g = await t.page.evaluate(() => ({ h1: document.querySelector(".view.on .top h1").getBoundingClientRect().top, tabs: document.querySelector("#tabs").getBoundingClientRect().bottom, vh: innerHeight }));
  ok("safe area: title below 47px status bar", g.h1 >= 47, `title top=${Math.round(g.h1)}`); ok("safe area: tab bar above 34px gesture bar", g.tabs <= g.vh - 34 + 1, `tabs bottom=${Math.round(g.tabs)}`); await t.ctx.close(); }
// 5. reduced motion: press feedback and transitions are off
{ const t = await open({ vp: { width: 390, height: 844 }, reduced: true });
  const d = await t.page.evaluate(() => { const c = getComputedStyle(document.querySelector("#tabs button")); return { rm: matchMedia("(prefers-reduced-motion: reduce)").matches, dur: c.transitionDuration, anim: [...document.querySelectorAll("*")].filter(e => { const a = getComputedStyle(e).animationName; return a !== "none" && parseFloat(getComputedStyle(e).animationDuration) > 0.05; }).length }; });
  ok("reduced motion: no running animations over 50ms", d.rm && d.anim === 0, `rm=${d.rm} animating=${d.anim} tabTransition=${d.dur}`); await t.ctx.close(); }
// 6. touch targets: buttons are at least 40px tall on the main views
{ const t = await open({ vp: { width: 390, height: 844 } }); const small = await t.page.evaluate(() => [...document.querySelectorAll(".view.on button, #tabs button")].filter(b => b.offsetParent && (b.getBoundingClientRect().height < 40 || b.getBoundingClientRect().width < 40)).map(b => (b.textContent || b.id || b.className).trim().slice(0, 20)));
  ok("touch targets >= 40px on home", small.length === 0, small.join(", ")); await t.ctx.close(); }
await browser.close();
const f = results.filter(r => !r[0]).length; console.log(`${results.length - f}/${results.length} passed`); process.exit(f ? 1 : 0);
