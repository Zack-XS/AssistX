---
title: Skill guides
description: The clearer guides for email, home-assistant, calendar and lists, written so small models use the tools well.
order: 31
---

# Skill guides

Status: built on the local branch `conductor/skills-polish` (commit `c4e5de8`). Not merged, not deployed.

A guide is the text the model reads when it loads a plugin. These four were rewritten with short flows and an error table, so a small model picks the right tool and does the right thing when a tool fails.

| Plugin | What the guide adds |
|---|---|
| [email](email.md) | Flows for triage, find, summarize one mail, draft a reply and write new mail. A reply is saved first; only a clear "send it" sends. What to do when email is not connected. |
| [home-assistant](home-assistant.md) | A question is always `status`. Check `status` before locks, doors, garage and alarms. One `control` call per device. Never guess for "everything"; list the devices and ask. |
| [calendar](calendar.md) | Short added rules for common requests. |
| [lists](lists.md) | Short added rules for common requests. |

The guides are runtime files in `server/plugins/<id>/guide.md`. Tests are in `server/tests/skill_guides.rs` and `server/tests/lists.rs`. These pages sum them up; change the guide files, not these pages, to change what the model does.

Not checked: live runs against the smallest local model.
