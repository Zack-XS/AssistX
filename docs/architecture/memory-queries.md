---
title: Memory queries
description: How to reach any fact in a very large memory: labels, filters, paging, the overview, the about tool and the API.
order: 6
---

# Memory queries

Status: built (Dec 2026). Code: `server/src/memory_query.rs`.

Goal: memory may grow very large and is never pruned, capped or archived to make it smaller. Every fact is clearly labelled, and a model or a person can reach it with a short, exact query. For the stores and trust rules see [Memory](memory.md).

## Labels on every entry

Each entry carries plain labels. A result shows them first, then the summary.

| Label | Values | Comes from |
|---|---|---|
| `kind` | `profile`, `timeline`, `group`, `question`, `fact` | The title ending (`Mia profile`, `Mia timeline`, `Book club group`) and the `Questions` folder |
| `folder` | `People/mia`, `Things`, ... | `topic_path` |
| `about` | names | The entry's `people` list |
| `said_by` | `you said it`, `the assistant worked it out`, `an outside source said it` | `source_trust` (`user`, `inferred`, `outside`) |
| `sure` | `sure` (0.8 and up), `likely` (0.5 and up), `not sure` | `confidence` |
| `status` | `current`, `disputed`, `outdated` | `status` |
| `updated` | `2026-11-15` | `updated` |

The older keys `topic` and `trust` stay in each result, so nothing that read them breaks. Sensitive entries show "personal notes (sensitive)" instead of their summary.

## The tools

All three are core tools, so a model always has them.

### `search_memory`

Words, labels, or both. Words are up to 3 searches in one call (`query` or `queries`). Search by meaning finds the candidates, then the labels narrow them.

| Argument | Meaning |
|---|---|
| `query`, `queries` | What to look for. Left out: browse. |
| `folder` | A folder and everything under it (`People`, `People/mia`). |
| `person` | Entries about this name (title, `people` list or folder). |
| `kind` | `profile`, `timeline`, `group`, `question`, `fact`. |
| `source` | `you`, `assistant`, `outside`. |
| `status` | `current` (default: current and disputed), `disputed`, `outdated`, `any`. |
| `since`, `until` | `YYYY-MM-DD`, on the day an entry changed. `until` includes its day. |
| `min_confidence` | 0 to 1. |
| `sort` | `relevance` (default with words), `newest` (default without), `oldest`, `importance`, `doubtful` (least sure first). |
| `limit`, `offset` | Page size 1 to 50 (default 15), and where to start. |

The answer starts with `total`, `showing` (`1-15`) and `next_offset`. A number there means more results: call again with the same filters and that `offset`. A bad value gets a plain message ("`kind` must be one of: ..."), so a small model can fix its call.

With no words, the query runs in SQL (`WHERE`, `ORDER BY`, `LIMIT`, `OFFSET`), so a store of any size is never loaded whole. With words, the candidates (60 per search) get the same filters in SQL.

`status: outdated` and `any` skip search by meaning, which leaves outdated entries out on purpose, and match the words as plain text instead.

### `memory_overview`

The table of contents. It returns the total, counts by folder (two levels), kind, source and status, the people kept, how many facts are not sure, and the five newest entries. Each count names the exact `search_memory` call that reaches it.

### `about {name}`

Everything about one person, place or thing in a single answer:

- the profile facts and the newest 25 timeline lines;
- other files in the folder;
- what it links to ([Links](memory.md#links));
- dates coming up (`upcoming` and `today` lines);
- entries elsewhere that only mention the name.

A name with no folder returns `did_you_mean` and says what to try next. Content from an outside source is wrapped as outside content, like in `search_memory`.

## "My mom" means a name

`my mom`, `my mum` and `my mother` mean one person. `resolve_relations` looks for the profile whose `Relation:` line says that relation to the user (`Relation: mom`).

- A relation to someone else (`mother of Mia`) does not count.
- `about("my mom")` finds the folder. `search_memory` also searches the name, and says what it swapped in `resolved` (`{"my mom": ["Anna"]}`).
- Groups of words for the same relation are in `RELATIONS` in `memory_query.rs`.

## API

| Route | What |
|---|---|
| `GET /v1/memory` | `q`, `folder`, `direct`, `person`, `kind`, `source`, `status`, `since`, `until`, `min_confidence`, `sort`, `limit` (1 to 200, default 50), `offset`. Answers `items`, `labels`, `total`, `next_offset`, `filters`. |
| `GET /v1/memory/overview` | The same table of contents the tool gives. |
| `GET /v1/memory/folders` | The folder tree with counts, one grouped query. |

`direct=1` returns only the files directly in `folder`, not its subfolders. The page uses it to open one folder at a time.

## On the page and in the app

The Memory screen (the app shows the same page) has:

- a search box that asks the server, so it reaches every entry, not only the newest;
- Filters: folder, kind, who said it, status, order;
- a "What it remembers" card with the total and chips for each kind and source, "Not sure", and the people kept;
- the folders, each loading its own files 40 at a time when opened;
- on every row: `kind · who said it · how sure · date`, and when opened, "Where this came from" (the source messages and their dates).

## Why it holds up at size

These paths read only what they need:

| Path | Reads |
|---|---|
| Hint on every chat message | Entries in a person, place or thing folder, not from outside (`memory::known_name_entries`) |
| Dates in the prompt | Entries with a birthday or an `upcoming` line (`memory::dated_entries`) |
| Folder list | One `GROUP BY` (`memory::folder_stats`) |
| Weakest facts | `ORDER BY confidence LIMIT` (`memory::weakest`) |
| Links shown on hits | A cached map, rebuilt when memory changes or after 5 minutes (`App::link_labels`) |
| Browsing and filters | SQL with `LIMIT` and `OFFSET` |

Still reading everything: the mind map graph, the export, dreaming's "not linked" list, and building the index (cached for a few minutes). See [Next](../roadmap/next.md).

## Tests

- `memory_query.rs`: labels, every filter, paging, dates, status, bad arguments, sort, overview, relations.
- `tests/golden.rs`: the tools through a chat, the API, `about` with "my mom".
- `evals/cases.json`: 26 `mem-*` cases check that a model picks `search_memory`, `about` or `memory_overview` for memory questions, and no tool for math and thanks. Run them with `agent-core eval`.
