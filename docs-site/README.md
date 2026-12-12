# docs-site

A small Rust program that turns `../docs/` into a static docs website with a
design showcase. Local only.

## Use

Run from this crate (single job keeps memory low on this Mac):

- `cargo run -j1 -- check` — check the docs: front matter, title vs heading,
  page listed in its folder README, broken links, likely secrets.
- `cargo run -j1 -- build` — render `../docs/` to `out/`.
- `cargo run -j1 -- serve [PORT]` — serve `out/` on `http://127.0.0.1` (default 3000).

## How it works

It reads `../docs/` in place; nothing is copied. Each folder's `README.md`
becomes a section `index.html`; the root `README.md` is the home page.
Relative `.md` links inside `docs/` are rewritten to `.html`. Links that escape
`docs/` (runtime files like `server/plugins/.../guide.md`) are left as-is.

The theme uses the design tokens from `../docs/design/tokens.md`: light/dark
(follows the system, with a manual switch), compact spacing, phone layout.
Inter and Lucide icons are bundled, so there are no web requests at runtime. The build enforces it: it scans every built page and style sheet and fails if one loads a script, image, font, style sheet or `url()` from another host (plain links to GitHub are fine). Contributors show as a letter, not a GitHub avatar.

Each `docs/design/` page gets a live showcase appended by the builder: colour
swatches in light and dark, the type scale, spacing and corners, motion demos
(with a play button, and still under reduced motion), the icon grid, and live
buttons, bubbles, cards, a sheet and a toast. The `.md` pages stay plain.

## The reader

- **Sidebar.** Sections fold; the one holding the current page starts open. Without scripts every section is open. Press `/` to search.
- **Page furniture.** A breadcrumb above the title, "On this page" at the right on wide screens (h2 and h3), and previous/next links at the bottom, in section order.
- **Code.** Every block has a copy button (always visible on touch). Wide code scrolls and can be focused by keyboard.
- **Tables.** On a phone, tables with four or more columns turn into stacked rows (the first cell is the title, the others carry their column name).
- **Docs home.** Each folder is a block with an icon. On a phone its page list folds.
- **Home page.** Its own style sheet and script (`docs-site/home/home.css` and `home.js`, written to `out/assets/`), so the docs pages do not change with it. It sets type in the system font on Apple devices, like the app, and in the bundled Inter elsewhere. Top to bottom:
  - **Hero.** The headline, the download button, and a phone that plays four sample requests (plan the day, a shopping list, a reminder by place, an email that waits for your yes) beside the server's event stream, using the real event names. Without scripts or under reduced motion the phone shows where the first chat ends.
  - **Your day.** A sample day on a 24-hour dial that follows the scroll: the morning brief, a leave-now alert, the quiet 30-minute check, a place reminder, quiet hours and dreaming. Without scripts it is a plain list.
  - **Memory, safety, plugins.** The four memory layers, the risk levels with a sample approval card and action log you can click, and rows of real tool names. The plugin list, its tool names and which tools ask first are read from `server/plugins/*/plugin.yaml` at build time.
  - **One account on every device, the app, run it yourself, built in the open.** The devices story, the eight screenshots in phone frames, the commands, and GitHub activity.

  Every claim on it is in the docs, and sample data says so.

The "One account on every device" section says only what exists: sign-in with a server address, then username and password (or an invite code to make an account), `GET /v1/devices`, and `agent-node` computers. The Server Access Code is for the admin dashboard and never appears as a sign-in step.
## Skill browser

`build` also writes `out/market/` (`index.html`, `market.css`, `market.js`) from `docs-site/market/`, plus `out/market/data/`, a copy of the repo-root `market/` folder (the source of truth: `catalog.json` and `skills/<id>/SKILL.md`). `check` and `build` refuse a catalog that fails validation or whose hashes do not match the files. The page tries the GitHub raw catalog first (one constant in `market.js`), then `data/catalog.json`, and shows which one loaded. It has no form and cannot install anything. Usernames are claims, not verified. See `market/README.md` and `docs/skills/marketplace.md`.

## Tests

`cargo test -j1` runs golden tests for each check, plus the front matter and
secret scanners, and a test that the home page loads nothing from another
host (the build runs the same scan over every page).

## Screenshots

The home page and the design pages show real screenshots of the app page
(`server/examples/dummy-client/index.html`, the same file the Android app
ships). They live in `assets/screens/light/` and `assets/screens/dark/` with
the same names, 390×844 at 2x (780×1688):

| File | Screen |
|---|---|
| `server.png` | Choose your server (a recent server and two found nearby) |
| `home.png` | Today |
| `devices.png` | Today, scrolled to the Your devices card |
| `calendar.png`, `alarms.png`, `list.png` | Plan: Calendar, Alarms, and the Shopping list |
| `chat.png` | Assistant |
| `settings.png` | Settings |

A missing file is skipped, so the page never shows a broken image.

To retake them (sample data only, never real chats):

1. Start the mock server on a spare port with a clean data folder, as in the
   README quick start: `AGENT_MODEL_KIND=mock AGENT_SINGLE_USER=1 AGENT_PORT=8850
   AGENT_DATA_DIR=/tmp/ax-docs-shots/data AGENT_MOCK_SCRIPT=script.json
   AGENT_ALLOWED_ORIGINS=http://127.0.0.1:8851 cargo run -j1`.
2. Add the sample events, alarms, lists and notes with
   `reviews/design-audit-2026-12-06/docs-site/seed-screens.sh`.
3. Run `node reviews/design-audit-2026-12-06/docs-site/retake-screens.mjs`
   (headless Chromium through `playwright-core`). It serves the page itself,
   answers `GET /v1/devices` with three sample devices, shows the server as
   `192.168.1.20:8790`, and writes all sixteen files. The mock script it
   expects is `screens-script.json` in the same folder. Use a fresh server
   each time; the mock plays each script step once.
4. Stop the server, then `cargo run -j1 -- build`.
