// Screenshots the app page with a mocked API. Usage: node tools/ui-shots.mjs <outDir> [reduced]
// Runs one browser, one page at a time (low-memory host).
import { createRequire } from "module";
import fs from "fs";
const require = createRequire("/Users/main/node_modules/");
const { chromium } = require("playwright");
const out = process.argv[2], reduced = process.argv[3] === "reduced", docs = process.argv[3] === "docs";
fs.mkdirSync(out + "/light", { recursive: true }); fs.mkdirSync(out + "/dark", { recursive: true });
const file = new URL("../android/app/src/main/assets/index.html", import.meta.url).pathname;
const BASE = "http://mock.test";
const now = Date.now() / 1000, iso = d => new Date(Date.now() + d * 864e5).toISOString();
const J = {
  "/v1/health": { ok: true, accounts: true },
  "/v1/threads": [{ id: "t1", title: "Plan my week", updated_at: now, archived: false }, { id: "t2", title: "Gift ideas for Mia", updated_at: now - 9e4, archived: false }],
  "/v1/lists": { lists: [{ id: "l1", name: "Shopping", open: 2, done: 1 }, { id: "l2", name: "To-do", open: 3, done: 3 }, { id: "l3", name: "Trip packing", open: 1, done: 1 }] },
  "/v1/calendar/events": { events: [{ id: "e1", title: "Dentist", start: iso(0).slice(0, 10) + "T15:00:00", end: iso(0).slice(0, 10) + "T16:00:00" }, { id: "e2", title: "Call Mia", start: iso(1).slice(0, 10) + "T09:30:00", end: iso(1).slice(0, 10) + "T10:00:00" }, { id: "e3", title: "Team lunch", start: iso(3).slice(0, 10) + "T12:00:00", end: iso(3).slice(0, 10) + "T13:00:00" }] },
  "/v1/alarms/ringing": { items: [] },
  "/v1/jobs": { items: [{ id: "j1", kind: "alarm", status: "active", text: "Wake up", next_run: iso(1).slice(0, 10) + "T07:00:00", next_run_local: iso(1).slice(0, 10) + "T07:00:00", schedule: { at: "07:00", days: [1, 2, 3, 4, 5] } }, { id: "j2", kind: "reminder", status: "active", text: "Call Mia", next_run: iso(1).slice(0, 10) + "T09:00:00" }] },
  "/v1/threads/t1/messages": { items: [{ id: "m1", role: "user", turn_id: "a", created: iso(0), body: { content: "What is on my plate today?" } }, { id: "m2", role: "assistant", turn_id: "a", created: iso(0), body: { content: "You have the dentist at 3 pm. Eggs and coffee beans are still on your Shopping list." } }, { id: "m3", role: "user", turn_id: "b", created: iso(0), body: { content: "Remind me to call Mia tomorrow at 9." } }, { id: "m4", role: "assistant", turn_id: "b", created: iso(0), body: { content: "Done. I will remind you tomorrow at 9:00." } }] },
  "/v1/models": { models: [], current: "mock" }, "/v1/status": { ok: true }, "/v1/config": {},
};
const routes = docs ? { home: { view: "home" }, chat: { view: "chat", thread: 1 }, calendar: { view: "plan" }, list: { view: "plan", plan: "list" }, alarms: { view: "plan", plan: "alarm" } } : {
  home: { view: "home" }, plan: { view: "plan" }, "plan-alarms": { view: "plan", plan: "alarm" }, "plan-lists": { view: "plan", plan: "list" },
  chat: { view: "chat" }, settings: { view: "settings" },
  "sub-appearance": { view: "settings", row: "Appearance" }, "sub-memory": { view: "settings", row: "Memory" }, "sub-automation": { view: "settings", row: "Automation" },
  connect: { view: "home", signedOut: true },
};
const sizes = docs ? { phone: [390, 844] } : { phone: [390, 844], narrow: [320, 640], desktop: [1280, 800] };
const only = process.env.ONLY ? process.env.ONLY.split(",") : null;
const browser = await chromium.launch();
for (const scheme of ["light", "dark"]) for (const [sn, [w, hgt]] of Object.entries(sizes)) {
  const ctx = await browser.newContext({ viewport: { width: w, height: hgt }, deviceScaleFactor: docs ? 2 : 1, colorScheme: scheme, reducedMotion: reduced ? "reduce" : "no-preference" });
  await ctx.route(BASE + "/**", r => {
    const u = new URL(r.request().url()), p = u.pathname;
    let b = J[p]; if (b === undefined) b = p.startsWith("/v1/threads/") ? { id: "t1", messages: [{ role: "user", content: "What is on today?" }, { role: "assistant", content: "You have the dentist at 3 pm. Eggs and coffee are still on your list." }] } : (p.endsWith("s") || p.includes("list") ? [] : {});
    r.fulfill({ status: 200, contentType: "application/json", headers: { "access-control-allow-origin": "*", "access-control-allow-headers": "*" }, body: JSON.stringify(b) });
  });
  for (const [name, o] of Object.entries(routes)) {
    if (only && !only.includes(name)) continue;
    const page = await ctx.newPage(); page.on("pageerror", e => console.log("PAGEERROR", name, e.message));
    await page.addInitScript(([o, base]) => {
      localStorage.setItem("tourAsked", "1"); localStorage.setItem("lastUser", "zack");
      if (!o.signedOut) { sessionStorage.setItem("base", base); sessionStorage.setItem("tok", "t"); }
      localStorage.setItem("startView", o.view); if (o.thread) localStorage.setItem("thread", "t1"); if (o.plan) localStorage.setItem("planTab", o.plan);
    }, [o, BASE]);
    await page.goto("file://" + file); await page.waitForTimeout(o.signedOut ? 3200 : 1400);
    if (o.row) { await page.evaluate(n => [...document.querySelectorAll("#setBody .setrow")].find(x => x.textContent.includes(n))?.click(), o.row); await page.waitForTimeout(900); }
    await page.screenshot({ path: docs ? `${out}/${scheme}/${name}.png` : `${out}/${name}-${sn}-${scheme}.png` });
    await page.close();
  }
  await ctx.close();
}
await browser.close();
console.log("done");
