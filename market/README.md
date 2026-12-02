# Skill market

This folder is the source of truth for the skill market. The market page in the docs site reads it. Apps read it too.

```
market/
  README.md            this file
  catalog.json         the list of skills (format 1)
  skills/<id>/SKILL.md one folder per skill, one file per skill
```

The three skills here are **samples**. They are marked `"sample": true` and their description starts with `SAMPLE`.

## Names are claims

The `author` field is a name the author typed. It is **not verified**. Anyone can use any name. Installing always needs the owner of the assistant to read the preview and approve.

## Add a skill (pull request)

1. Make the folder `market/skills/<id>/` with one file, `SKILL.md`. The id uses `a-z`, `0-9` and `-`, 1 to 64 characters.
2. `SKILL.md` starts with front matter that has `name` (the same as the folder name) and `description` (1 to 1024 characters), then the instructions in plain text.
3. Compute the bundle hash (below) and add an entry to `catalog.json`.
4. Open a pull request. The docs-site build checks every entry against its file and fails if anything does not match.

Only a single `SKILL.md` is supported. Apps fetch that one file by its address.

## Catalog entry

| Field | Meaning |
|---|---|
| `id`, `name` | the folder name; both are the same |
| `description` | the same text as in `SKILL.md` |
| `tags` | words used by the page filter |
| `version`, `released` | version text and a `YYYY-MM-DD` date |
| `author` | the username claim |
| `sample` | `true` for sample entries |
| `license` | license name, or leave it out |
| `path` | `skills/<id>/SKILL.md`, relative to this folder |
| `sha256` | the bundle hash |
| `size` | size of `SKILL.md` in bytes |
| `has_scripts` | `false` for a text-only skill |
| `requests` | `tools`, `hosts`, `paths` the skill asks for. Asking grants nothing |
| `changelog` | one line on what changed |

## Bundle hash

The bundle hash is **not** the output of `sha256sum SKILL.md`. It is the SHA-256 of the bytes `SKILL.md`, a zero byte, the SHA-256 hex of the file, and a newline.

```sh
h=$(shasum -a 256 market/skills/<id>/SKILL.md | cut -d' ' -f1)
printf 'SKILL.md\0%s\n' "$h" | shasum -a 256
```

## Raw address

An app fetches the file at

```
https://raw.githubusercontent.com/Zack-XS/AssistX/production/market/skills/<id>/SKILL.md
```

and passes it with the bundle hash to its own server. The server keeps it in quarantine until the owner approves.
