---
title: Imported skills (local install slice)
description: Local install of outside skills: quarantine, hash pin, owner approval, outside wrapping.
order: 1
---

# Imported skills (local install slice)

Status: built (local only). Design: `reviews/local-skill-marketplace-design-2026-12-02.md`.
Code: `server/src/skills.rs`, `skill_pack.rs`, `skill_fetch.rs`. Tests: `server/tests/skills.rs` and unit tests in those files.

A skill is a folder with `SKILL.md` (frontmatter `name`, `description`) and optional files. An imported skill is **text**. It never runs, and it never grants a tool, a network host, a file path or a rule.

## Bundle hash

The pin is the **bundle hash**, not `sha256sum SKILL.md`. It is the SHA-256 of the bytes `SKILL.md`, a zero byte, the file's own SHA-256 hex, and a newline (one line per file, sorted by path). The preview shows it. Pass it as `sha256` on import-url and again on approve. A plain file hash never matches.

There is no app screen and no web install. Install is an owner-token API call.

## The market folder (GitHub)

The repo folder `market/` is the source of truth for the skill market. It holds `catalog.json` (format 1) and one folder per skill, `market/skills/<id>/SKILL.md`. The market page in the docs site and the apps read it. The three skills in it now are samples, marked `sample` and described with `SAMPLE`.

**Add a skill.** Open a pull request that adds `market/skills/<id>/SKILL.md` and one entry in `market/catalog.json`. Only one `SKILL.md` per skill is supported. `market/README.md` has the entry fields. The docs-site `check` and `build` fail when an entry does not match its file (name, description, size, bundle hash) or a folder is not listed.

**How an app pulls a skill.**

1. Read `https://raw.githubusercontent.com/Zack-XS/AssistX/production/market/catalog.json`.
2. For a chosen entry, the address is `https://raw.githubusercontent.com/Zack-XS/AssistX/production/market/<path>`, for example `skills/meal-planner/SKILL.md`.
3. Send that address and the entry's `sha256` to `POST /v1/skills/import-url` as two separate fields. The server fetches the one file and checks the bundle hash. A mismatch keeps nothing.
4. The skill waits in quarantine. Quarantine, the preview, owner approval with the hash, the pin check and outside wrapping all apply as before. Being in the market folder grants nothing.

**Check the hash yourself.** `sha256` is the bundle hash described above: `printf 'SKILL.md\0%s\n' "$(shasum -a 256 SKILL.md | cut -d' ' -f1)" | shasum -a 256`.

**The page.** The docs-site build copies `market/` to `out/market/data/`. At run time the page tries the GitHub raw catalog first (the `RAW_BASE` constant at the top of `docs-site/market/market.js`), then falls back to `data/catalog.json`, and shows which one loaded. Names in the catalog are claims, not verified. The page cannot install anything.

## Flow

1. **Import** a `SKILL.md`, a folder (files sent as text), or one HTTPS URL. The core writes it to `data/skills/.quarantine/<id>/` (dirs 0700, files 0600). `data/` is already empty to tool runs (docs/security). No model call, no run.
2. **Preview** (`GET /v1/skills/{id}`): files with sizes and SHA-256, the bundle hash, the full `SKILL.md` text as data, scan hints (scripts, web addresses, hidden characters, `allowed-tools` text). "Names are labels. Who wrote this is not verified."
3. **Approve** (`POST /v1/skills/{id}/approve {sha256}`): the owner sends the bundle hash they saw. A wrong hash or a changed quarantine copy refuses. The folder moves to `data/skills/<id>/` and the hash is the pin.
4. **Use**: the prompt index lists `name: description (load: skill:<name>)`, wrapped as `<outside>`. `load skill:<name>` puts the body in the prompt, wrapped as `<outside>` with any `<outside>` tag inside broken. The load result is outside trust, so the turn counts as holding outside content (jobs made are outside, no urgent notices, no note edits). Other files in the skill are listed by name and not readable.
5. **Pin check**: every load and every index build re-hashes the folder. A change, extra file or link disables the skill and logs `mismatch`. `enable` re-checks.

## Routes (owner token only; client, device, trigger and node tokens get 403)

| Route | Does |
|---|---|
| `GET /v1/skills` | list (no bodies) |
| `POST /v1/skills/import` | `{skill_md}` or `{files:[{path,content}]}` -> quarantine, 201 with preview |
| `POST /v1/skills/import-url` | `{url, sha256?}` (two separate fields; no `#sha256=` fragment) -> fetch one `SKILL.md` (not a zip) -> quarantine |
| `GET /v1/skills/{id}` | preview |
| `POST /v1/skills/{id}/approve` | `{sha256}` |
| `POST /v1/skills/{id}/reject` | delete the quarantine copy |
| `POST /v1/skills/{id}/disable`, `/enable` | reversible |
| `DELETE /v1/skills/{id}` | delete files; the row stays as a `removed` record |

## Limits

Names `a-z 0-9 -`, 1 to 64, no edge or double hyphen. Description 1 to 1024, no control or hidden characters. Paths relative, no `..`, no hidden parts, no backslash, no duplicates when case is ignored. At most 200 files, 1 MiB per file, 5 MiB total, text only. 20 waiting, 100 installed. Quarantine over 24 hours is deleted at start.

## URL install

HTTPS only, no user info, 500 characters. One `SKILL.md`, at most 1 MiB, 15 s. It goes through the per-run allowlist proxy (own DNS, private addresses refused, GET only, port 443). Redirects are refused. An optional `sha256` is the bundle hash of the one file; a mismatch keeps nothing. 6 fetches a minute.

## Scripts

Files such as `scripts/*`, `#!` files and common script extensions are stored and labelled. Scripts never run in this version. There is no switch to allow them. No tool is made for them and nothing reads them.

## Logs

`skill_events` and the audit feed hold the id, name, short hash and event kind. Never a skill body or description.

## Not built yet

Zip bundles, signatures, a catalog or index service, update checks and diffs, the deny list, a 7-day undo for remove, a risk-gated approval card, the app screen, install by the model, turning a script into a draft plugin.

## Asking for a skill (in the app)

An account on a multi-account server is never the admin, so it cannot install a skill itself (`/v1/skills/import*` and approve answer 403). Settings, Skill market shows the catalog (GitHub `production` branch, last good copy kept on the phone). "Request download" sends the skill's URL and hash.

1. Account: `POST /v1/skills/requests {url, sha256, name?, note?}` makes a `pending` request (one open request per URL). `GET /v1/skills/requests` lists its own with status `pending`, `approved`, `rejected` or `failed` and a reason.
2. Admin dashboard (`/admin`, Skills): lists pending requests from unlocked accounts. Approve (`POST /v1/server/admin/skill-requests/approve {account, id}`) fetches the URL through the guarded fetch, quarantines it, checks the hash pin, then installs and enables it in that account. A wrong hash or failed download marks the request `failed` with the reason. Reject (`.../reject {account, id, reason}`) needs a reason.
3. Single-user server: the owner token is the admin. `POST /v1/skills/requests/{id}/approve` and `.../reject {reason}`; the app shows "Waiting for you" in the Skill market.

Requests of a locked account wait until it signs in. Approvals and rejections are written to the admin log.
