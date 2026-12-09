---
title: Task descriptions
description: How a task gets a short one-line title for Upcoming and Automation lists.
order: 30
---

# Task descriptions

Status: built on the local branch `conductor/task-descriptions` (commit `0e78806`). Not merged, not deployed.

A task can hold a long prompt. Lists should not show it. Each task now has a short description, up to 90 characters, shown in Upcoming and Automation.

## Rules

- An explicit description wins. It is cleaned to one line and cut to 90 characters.
- A task without one gets the first sentence of its prompt. Markup is removed. A longer sentence is cut at a word and ends with an ellipsis.
- An empty or blank description is treated as missing.
- Reminders, alarms and other kinds get no derived description.
- The stored prompt is never changed.

## Known limit

A sentence ends at punctuation followed by a space, so "e.g. " ends a sentence early. Fix this if it shows up in real tasks.

## Where

Code: `derive_description` and `job_description` in `server/src/scheduler.rs`, with three unit tests. The page copies in `android/app/src/main/assets/index.html` and `server/examples/dummy-client/index.html` show it. See also [scheduler](scheduler.md).
