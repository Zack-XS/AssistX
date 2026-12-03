---
title: App polish
description: The roomier Home, Chat and Plan spacing pass, and what it changes for taps and focus.
order: 13
---

# App polish

Status: built and merged into the integration branch `conductor/assistx-2026-12-02`. Not pushed, not deployed. It touches only CSS in the app page, so no server code changes.

The pass makes Home, Chat and Plan roomier and easier to tap. It uses the existing [tokens](tokens.md) and follows [Spacing and layout](spacing-and-layout.md) and [Accessibility](accessibility.md).

## What changes

| Area | Change |
|---|---|
| Long text | Titles, card text and list rows wrap instead of running off the edge. |
| Tap size | Links, the Plan switch, tab buttons, chat action buttons and the round send button are at least 44 px. |
| Spacing | More padding on the top bar, the page, cards, alarm cards, chat and the message box. |
| Focus | The message box shows a clear ring when it has focus. |
| Chat text | Bubbles use a looser line height. |
| Small phones | Under 360 px wide, headings and cards shrink a little and keep their room. |

## How it was checked

Screenshots of Home, Chat, Plan and Lists at 390 px and 320 px, in light and dark. They are saved in `reviews/ui-polish-2026-12-02/`.

## Not checked

A real phone, a screen reader and landscape mode.
