---
title: Next
description: Known gaps and work not built yet.
order: 2
---

# Next

## Planned milestones

In order. The roadmap page draws these as the road ahead.

| # | Milestone | What it means |
|---|---|---|
| 1 | Account system fixes | Close the known gaps in [Accounts](../architecture/accounts.md): sign-in, keys, remembered phones. Started 2026-11-25: invite codes, switch off/on, per-phone removal, admin log and the admin dashboard (a web page on the server at `/admin`) are built. |
| 2 | Improved skill data | Richer, better-sorted data behind each skill, so the assistant picks and uses skills well. |
| 3 | Multi-computer support | One owner, many computers, per the [Multi-device plan](../architecture/multi-device.md). |
| 4 | Skill rewrites and more skills | Rewrite older plugins to today's rules, and add new ones. |
| 5 | Design language rework | Bring the app onto the [design language](../design/README.md), per the [rollout plan](../plans/design-language-rollout.md). |
| 6 | AssistX website | A public home page: docs, downloads, recent pushes, contributors, info. See below. |
| 7 | Phone screen data capture | Read what is on the phone screen into memory, only with a yes. Started 2026-12-14: the `screen` skill looks at the screen when asked (one picture, Android's share prompt each time); keeping what it saw in memory is still open. |
| 8 | Notification capture | Read phone notifications into memory, only with a yes. |
| 9 | Email bridges | Proton Mail through Bridge is done (Settings, Skills, Email). Still open: other providers and plain IMAP. |
| 10 | PC control support | Run commands and drive apps on your own computers, with approvals ([Computers](../architecture/computers.md)). |
| 11 | Improved secret storage | Secrets in the OS keychain, not only inside the database. |
| 12 | Better storage reading | Faster, smarter reading of files and stored data. |
| 13 | Memory follow-ups | The open items under "Memory follow-ups" below. |
| 14 | Skill market | A way to share and install skills from a link, with preview and approval. A static sample browser exists in the docs site. The server side (import, install by URL, quarantine, hash pins) is a design only. Usernames stay claims until a signing key or a registry exists. No hosted registry is planned yet. |

## Gaps against the design

- **Linux sandbox** is bubblewrap only: files, and network only through the socket proxy (untested on a real Linux box yet: run web and weather there once). CPU, memory and process-count limits are not set; only wall time and output size are.
- **macOS profile not verified on a real login session** in this build: the dev machine ran the server inside another sandbox, so tests ran tools unsandboxed. Run `cargo test` from a normal Terminal to exercise it, especially Spotify's Apple Events rules.
- **HTTPS through the proxy** is checked by host only (CONNECT), so build-mode "GET only" holds for plain HTTP, not inside TLS.
- **The DB is encrypted** with SQLCipher (`src/db.rs`). Key: `AGENT_DB_KEY` (a passphrase) or else `data/db.key` (made on first run, 0600).

  A plain DB from an older version is encrypted at start; the plain copy is removed once the encrypted one reads back. Back up with `agent-core backup <file>` (see docs/getting-started/backup-restore.md).

  The key file sits next to the DB, so this guards copies, backups and exports of the DB file, not a full copy of `data/`; set `AGENT_DB_KEY` from elsewhere for that. Secrets live inside the encrypted DB; the OS keychain (`keyring`) is still not used.
- **OAuth** only for Spotify (`src/oauth.rs`, PKCE); **no install by URL** (designed, not built), **no signing**, **no MCP-wrapped plugins**.
- **Forget** removes other entries built only from the forgotten messages; an entry with other sources stays, loses the forgotten ones and is marked `disputed` + `review-after-forget` for a person to check. No model rewrite yet.
- Long chats are summed up (`src/summary.rs`, [Prompt system](../architecture/prompt-system.md)): past `AGENT_SUMMARY_AT_TOKENS` (default 12000) or 40 messages, the older part is folded into one stored summary by the turn's model; the newest 12 stay word for word.
- Vectors are plain BLOBs scanned in Rust (no `sqlite-vec`). They are loaded once and cached until memory changes, and an entry is embedded again only when its version moves. Fine for tens of thousands of entries; see Memory follow-ups.
- **No batches** of `low` approvals.
- **No OpenAPI file** (`utoipa`).
- **Multi-device** ([Multi-device](../architecture/multi-device.md)) is not started.
- `AGENT_MAX_TOKENS_PER_DAY` (default 2000000, 0 = no cap) caps cloud model tokens per day (column `turns.cloud_tokens`). Local models never count and keep working when the cap is hit.
- Live config: only per-tool autonomy can be changed with `PATCH /v1/config`; the rest is env vars.
- `serde_yaml` is archived upstream.
- **Android build in CI:** the APK still builds from the Mac with `assistantx-app-release`. Moving it to the `production` release needs the signing key as a CI secret ([Branches](../contributing/branches.md)).
- **No license file** yet. Pick one before asking outside people to contribute.

## Built on branches, waiting for review

These are done on local branches and are not merged or deployed: [App polish](../design/app-polish.md), [Task descriptions](../plugins/task-descriptions.md), [Skill guides](../plugins/skill-guides.md) and [Memory fixes](../plugins/memory-fixes.md).

## Memory follow-ups

Memory is never pruned or capped. What is left is about speed at a very large size, and a few smarter queries. Built so far: [Memory queries](../architecture/memory-queries.md).

- **Run the 26 `mem-*` model tests** (`agent-core eval`) on each model and keep the scores, so changes to the tools and cue words can be judged by numbers.
- **Still reads everything:** the mind map graph (`links::graph`), export, dreaming's "not linked" list, and the index build (cached a few minutes). Make them incremental or SQL.
- **`sqlite-vec`** for vectors, when memory is far past tens of thousands of entries.
- **Forget** keeps entries with other sources and marks them for review; a model could rewrite them without the fact.
- **Smarter words:** "Mia's mom" (a relation to someone else), time words like "last week" as date filters, nicknames stored on profiles.
- **Merge near-duplicates:** propose a merge when two vectors are almost the same.
- **Tap a person in the app** to open their `about` view.
- **Smoke test for accounts mode:** `assistantx-smoke` needs an owner token file; the main server runs with accounts, so it cannot read one.

## Project home page: not built yet

One public page for AssistX, for users and helpers. It is built by the Rust docs site tool (all-Rust rule) and shares the [design language](../design/README.md).

- **About:** what AssistX is, why use it, why help. Short version of the repo `README.md`.
- **Docs:** links into the docs site, with search.
- **Downloads:** the newest Android APK and its changelog, from the `production` releases.
- **Recent pushes:** the last commits and releases on `production`.
- **Contributors:** everyone who has helped, with their GitHub picture and name.
- **Info:** the roadmap picture, the rules, and how to report a security problem.

Status 2026-11-25: a first version is built into the docs site as its home page (`docs-site/src/home.rs`). It has the nav (Home, Docs, GitHub), a download button, real app screenshots, a feature list, how to run it, contributors, and release, pull request and commit logs. Refresh GitHub data with `cargo run -j1 -- fetch` in `docs-site/`, then `build`. Screenshots are in `docs-site/assets/screens/light/` and `dark/` (see `docs-site/README.md`). Still to do: hosting.

Open choices: where it is hosted (it is local only today, see [Docs site](../plans/docs-site.md)), and whether pushes and contributors are read at build time or live from GitHub. Build time is the safe default: no tokens on the page.

## Phone capture: not built yet

- Pairing by QR code, and listing devices with their last upload.
- Turning a kept appointment into a reminder automatically.
- Speaker-labelled summaries of a whole conversation.
- Encrypting the capture log at rest (same gap as the rest of the database).

## Computers: not yet

- Running commands on a computer (would be an `unrestricted` tool, like the terminal's `shell`).
- Sending a file from one computer to another, or to the phone.
- Signed builds; macOS may ask to allow an unsigned program the first time.

## Multi-device build order

1. Schema and parser: `devices.toml` + env merge + validation + `devices` table.
2. Read-only API and tools: `GET /v1/devices`, `list_devices`, `device_info`, device index in the prompt.
3. Per-device tokens, `origin_device` on every turn, `last_seen` and status.
4. Pairing and revoke (CLI + API) with action-log entries.
5. Safety Gate device checks and `can_approve` on approvals.
6. Notice routing and the short offline queue.
7. Nodes: tools that run on another device.

## Accounts: build order (done) and known gaps

1. Per-account home: data folder, database, settings, models, jobs. Account store and admin routes. 2. Key wrapping, passphrase and recovery key flow, unlock and lock. 3. Per-account tokens and route isolation, with cross-account tests on every route. 4.

   Phone: server pick, server token, account sign-in, create-account screens with the recovery-key ceremony. 5. Admin page. 6. Migration of today's data into the first account.

Known gaps are listed in [Accounts](../architecture/accounts.md), As built.

## App reshape plan (R1 review)

A review on 2026-11-22 planned a design doc and a safe-code doc for the app. Both are written: [Screens](../design/screens.md), [Tokens](../design/tokens.md) and [Safety rules](../security/safety-rules.md). Round 2 risks and acceptance:

What can break:
- **`NativeApp.pageReady()`** (`index.html`, 2 calls; `MainActivity.kt:765`). If a reshape throws before it runs, the app shows the rescue dialog after 8 s (`:151`) for every user. The page calls it last, after `init()` begins; keep it guarded.
- **Native -> page callbacks:** the app calls `window.__open`, `__captureChanged`, `__updateChanged`, `__locationChanged`, `__voiceChanged`, `__healthChanged`, `__dictation`, `__dictationState`, `__oauthCheck`, `__shared`, `__photoText`, `__setupChanged` (`MainActivity.kt:74-729`).

  Renaming or dropping any = silent breakage. Done: it is the [bridge contract](../android/app-structure.md#bridge-contract-frozen).
- **Deep links by name:** `openPendingView` and `goPlan("calendar"|"new-event"|"alarms"|"new-alarm"|"lists")` (`index.html:1188-1190`) are hit by home-screen shortcuts (`android/app/src/main/res/xml/shortcuts.xml`, extra `open`), allowed by `OPEN_VIEWS = calendar, alarms, new-event, new-alarm, new-chat` (`MainActivity.kt:1025`). Keep names, or change both sides.
- **`localStorage` keys** (`planTab` `:1180`, others): renamed keys reset users' choices.
- **Release script:** `~/bin/assistantx-app-release` copies one file and checks the main `<script>` block parses with jsc (the small `theme-boot` block is skipped). Keep one self-contained HTML file, or update the script and `build.gradle.kts` together.
- **Native screens** (`AssistActivity`, `RingActivity`) will look old next to a new page unless colors are mirrored.
- **Server-side:** `AGENT_ALLOWED_ORIGINS` must still include `https://appassets.androidplatform.net` (`server/docs/09-deploy.md:46`); don't change the host.
- **Memory:** the Mac is low on RAM; the APK builds on the server (`assistantx-app-release`), so round 2 must not need a local Gradle build.

Acceptance for round 2 (suggest):
1. jsc parse check passes (`assistantx-app-release` step) and the page calls `pageReady` on load.
2. A checklist in the PR: each Settings row (the 21 old ones, minus Morning) + 3 Plan segments + chat history + connect/account reachable in the new map (from the [Screens](../design/screens.md#where-every-screen-goes) table).
3. Every `NA.*` call and `window.__*` callback above still present (grep diff = 0 removed, or both sides changed).
4. Screenshots light + dark of each top place, phone width, from a real install (or the Mac test page) — before and after.
5. No new `innerHTML` with data, no inline `style:` added; tokens only.
6. `build.gradle.kts:59` path fixed; `cargo test -j1` untouched (page change must not touch `src/`).
7. Owner approves screenshots before release; ship with `assistantx-app-release`, roll back = re-publish previous APK.
