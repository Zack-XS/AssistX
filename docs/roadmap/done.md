---
title: Done
description: What is built today.
order: 1
---

# Done

## Build order status

| Step | What | State |
|---|---|---|
| 1 | Turn engine, model adapter, prompt, threads/messages/events, auth, tokens, tests | Done |
| 2 | Memory DB, `search_memory`, `save_note`, raw-log scrubbing, core-set trust | Done |
| 3 | Index + `load` / `unload` (plugins, `mem:`, `dir:` folders, 80-line cap, batched rebuild) | Done |
| 4 | Safety Gate, approvals, action log, loader, sandbox, proxy, hash check, user autonomy | Done (macOS sandbox only) |
| 5 | plugin-maker, build mode, drafts, approval cards, install, versions, rollback | Done |
| 6 | Dreaming (dry run, snapshot locks, trust rules), forget | Done |
| 7 | Scheduler, jobs, triggers, notices | Done |
| 8 | Undo, export | Done |

Also built since: phone capture, location, computers, models, audit, the mind, accounts. See the [Architecture](../architecture/README.md) pages; each opens with its status.

## A speaker at home for mornings (Dec 2026)

A Google Cast speaker (Nest, Google Home, a speaker group) can now wake you up. A morning alarm (03:00 to 12:00) plays your wake music on it, soft at first and louder over 30 seconds, on repeat. Stop the alarm and the music stops; the first Stop of a morning reads the morning brief out in Google's voice. The phone still rings as before. Settings, Devices, Speakers finds speakers on the home network (mDNS), takes a song from Sounds (now up to 16 MB) or a link, and can try the music and the voice. The core speaks the Cast protocol itself (`src/cast.rs`); nothing new is installed. Details: [Speakers](../architecture/speakers.md).

## Alarms: a Stop is never called missed (Dec 2026)

Stopping an alarm on the phone could still bring "Missed alarm" 10 minutes later. The phone rings from its own alarm clock, the server's timer opens its ring up to 15 seconds later, and a quick Stop got `409 nothing is ringing`. The one retry ran after the ring service had ended, so Android could freeze the app before it was sent. Now the phone sends the time it rang (`at`) and the server keeps an early Stop or Snooze for that time. The service stays until the server has answered. A sync no longer sets an alarm again just after it went off, which made it go off again. Stop is sent for an alarm another one took over from on the card. An alarm saved with ring flag 0 rings instead of being "missed" at once. Details: [Scheduler and notices](../architecture/scheduler-and-notices.md), [Talking to the server](../android/talking-to-server.md).

## Memory: safe writes and smart queries (Dec 2026)

Built and deployed to the main server on 2026-12-01. Memory may grow very large and is never pruned or capped, so the work made it safe to write and easy to reach. Details: [Memory](../architecture/memory.md), [Memory queries](../architecture/memory-queries.md).

| Area | What changed |
|---|---|
| Safe writes | `create`, `update` and `erase` are one transaction each. `update` reads, checks and writes under one lock, so two writers cannot overwrite each other. Refused writes are logged and returned (`UpdateError::Db`). History keeps the newest 20 versions. |
| Erase and forget | Erase also removes vectors and allow rows at once. Forget is one transaction. An entry that also has other sources is kept, loses the forgotten ones, and is marked `disputed` + `review-after-forget`. |
| Search by meaning | Work is found by entry version in one query. Long entries get up to 4 pieces. A failed batch is skipped. Vectors are cached until they change. Facts used lately add a small vote. |
| Labels | Every entry has `kind`, `folder`, `about`, `said_by`, `sure`, `status`, `updated`. |
| Tools | `search_memory` filters (`folder`, `person`, `kind`, `source`, `status`, `since`, `until`, `min_confidence`), `sort`, `limit`, `offset`; browsing with no words; `memory_overview`; `about`. |
| "My mom" | Swapped for the name from the profile's `Relation:` line, in `about` and `search_memory`. |
| Scale | Per-message hint, prompt dates, folder counts and weakest facts read only the rows they need. Links are cached. |
| Health | `GET /v1/status` has a `memory` block: entries to review, doubtful, unused, search health, and a hit rate per cue word. |
| API | `GET /v1/memory` takes the filters and pages; new `GET /v1/memory/overview`. |
| Page and app | Memory screen: server search, Filters, "What it remembers" chips, folders that load when opened, labels on every row, "Where this came from". |
| Cues | Removed weak cue words (`again`, `before`, `always`, `like to`, `plans`); repeated cues are dropped before the limit of 3. |
| Tests | 19 new unit tests, 6 new golden tests, 26 `mem-*` model test cases. Full suite on the server: 163 unit, 145 golden, 13 other, all passing. |

Checked after deploy: the service restarted and `/v1/health` answered. Not checked: the smoke script (`assistantx-smoke`) needs an owner token file, and the server runs with accounts on, so it stops at "cannot read owner token". The `mem-*` model tests and the page in a browser have not been run yet.

## App page (Nov 2026)

What changed in the page (`server/examples/dummy-client/index.html`, copied into the app). Details: [Screens](../design/screens.md), [Components](../design/components.md), [Motion](../design/motion.md).

| What | Done |
|---|---|
| Theme switch | No edges of the other colour |
| Flicker | Home, Plan and closing pages no longer flicker (`settle()`) |
| Settings search | Finds pages by what is on them, plugins and small typos |
| Lists | One grouped card, one add box, instant ticks, foldable Done |
| Alarms | Next-alarm card, one list, instant switches, round day buttons, toasts |
| Mind map | A real mind map in the monochrome theme |
| Simpler settings | Intelligence, Privacy, Health, Memory; Morning page removed; Noticing only in developer mode |
| Spacing | More room on every screen ([Spacing](../design/spacing-and-layout.md)) |
| Branches | `production` is the only branch ([Branches](../contributing/branches.md)) |

## The planned build order

Safety comes in with the first risky tool, not at the end.

1. Turn engine + model adapter + base prompt + API (threads, messages, events, auth, tokens) + the golden-conversation test harness, so every later step is tested.
2. Memory DB + `search_memory` + `save_note` + raw log with secret scrubbing and core-set trust labels (04), so poisoning defenses exist before dreaming does.
3. Index generation + `load` / `unload`.
4. **Safety Gate + approvals + action log**, then plugin loader + sandbox + proxy + one real plugin (calendar). The sandbox escape and API auth tests (see [Threat model](../security/threat-model.md)) land in this step.
5. plugin-maker + build mode + plugin approval flow.
6. Dreaming job (memory tools only) + forget.
7. Scheduler + triggers.
8. Undo for each plugin tool that supports it + export.
