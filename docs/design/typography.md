---
title: Typography
description: The font, the type scale and how text is set.
order: 3
---

# Typography

No web font is loaded. The page uses the phone's own system font, so it looks native on each phone. Code and machine text use a system monospace. Times and counts use tabular numbers.

| Role | Family |
|---|---|
| Sans (set on `body`) | `ui-sans-serif, system-ui, -apple-system, "Roboto", "Segoe UI", sans-serif` |
| Mono (`--font-mono`) | `ui-monospace, SFMono-Regular, Menlo, Consolas, "Roboto Mono", monospace` |

## Scale

Eight sizes, all tokens in `server/examples/dummy-client/index.html` (line 588). Sizes are px on the web and sp on Android (they grow with the phone's text size). The page draws only 12, 14, 16, 17, 22 and 34 px in the normal screens.

| Token | Size | Use |
|---|---|---|
| `--fs-display` | 34 | Screen title (Today, Plan, Assistant, Settings) |
| `--fs-num` | 32 | Big numbers in cards |
| `--fs-head` | 22 | Card title, sheet title |
| `--fs-title` | 17 | Row title, section title |
| `--fs-body` | 16 | Chat text, normal text |
| `--fs-sm` | 14 | Second line of a row, chips, buttons in tight places, mono text |
| `--fs-cap` | 12 | Tab labels, times, meta |
| `--fs-hero` | 44 | Clock face and the largest numbers (a clamp keeps it on small screens) |

Line height has three tokens: `--lh-tight` 1.15 (titles), `--lh-snug` 1.4 (short text), `--lh-body` 1.5 (reading text and `body`).

Weights in use: 400 normal, 500 captions and some row titles, 600 headings, buttons and the pressed segment, 700 the few screen-title and active-tab cases.

## Rules

- **Tight titles.** Screen titles use letter spacing `-0.02em` (the most used value). A few small labels use `+0.01em`. Body uses `0`.
- **Numbers line up.** Times, counts and money use tabular numbers (`font-variant-numeric: tabular-nums`).
- **Short lines.** Reading text stays under about 68 characters wide, even on desktop.
- **Weight before size.** To stand out, change weight or colour (`mute`) first. Add a new size last.
- **Sentence case** for every label and button. No all-caps blocks.
- **Large text.** Layouts must work at 200% text size: text wraps, nothing is cut. See [Accessibility](accessibility.md).
- Use the size tokens. Do not type a raw `font-size` in a rule or an inline style.

## Gaps

- The page has two raw sizes in JavaScript-built views: `20px` (not on the scale) and `17px` (same as `--fs-title`). Use the tokens.
- Native screens set sizes by hand (`AssistActivity.kt`: 28 and 18).
