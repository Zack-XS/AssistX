---
title: Memory fixes
description: Five memory bugs found in an audit, and the fix and test for each.
order: 32
---

# Memory fixes

Status: built on the local branch `conductor/memory-fixes` (tip `089c27f`). Not merged, not deployed. Each fix has a regression test written first and its own commit.

| Bug | Fix |
|---|---|
| `dream_update` could write with no source, and a lower-trust source could change a higher-trust entry. | It needs a source. A lower-trust source cannot change any field of a higher-trust entry. |
| `remember` replaced the people links of an entry. | It merges the links. |
| An outside source could demote a user profile through `remember`. | `remember` cannot lower the trust of a higher-trust profile. |
| `since` and `until` used UTC days. | They are days in the user's time zone. |
| A filtered word search took the top results first and filtered after, so matches were lost. | It ranks the whole store first, then filters. |

Tests: `server/tests/memory_fixes.rs`, plus five scenarios in `server/evals/memory/`. The scenario table is in [Memory test](../agents/memory-test.md). Background: [Memory](../architecture/memory.md) and [Memory queries](../architecture/memory-queries.md).

Not checked: the model-based scenarios need a real model and were not run.
