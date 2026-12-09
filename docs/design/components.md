---
title: Components
description: Buttons, cards, chat bubbles, lists, sheets, inputs and notices.
order: 8
---

# Components

Each part uses only [tokens](tokens.md). Class names in brackets are the page's names today.

## Buttons

| Kind | Look | Use |
|---|---|---|
| Primary | `ink` fill, `on-ink` text, `radius-full` | The one main action |
| Secondary (`.pill`) | `field` fill, `line` edge | Other actions |
| Ghost | no fill, `text` or `mute` | Low actions in menus and bars |
| Danger | `bad` text; `bad` fill only to confirm | Delete, stop |
| Icon | 40 round, icon `icon-sm`, hit area `touch-min` | Send, mic, more |

States: press scales to 0.98 (`dur-instant`). Disabled is 40% opacity. Focus shows a 2 px `ink` ring, 2 px away. Loading keeps the label and adds a small spinner, so the width does not jump.

## Cards (`.card`)

`card` fill, `radius-xl`, `space-7` padding (20 top and bottom, 22 sides), `shadow` (edge `line` in dark). A card holds one topic: next event, weather, a brief. Tapping the card opens it; small actions go on the right.

## Chat bubbles (`.me`, `.bot`)

| | You | Assistant |
|---|---|---|
| Fill | `ink` | `bubble` |
| Text | `on-ink` | `text` |
| Side | right | left |
| Corners | `radius-lg`, small tail corner bottom-right | `radius-lg`, tail bottom-left |
| Max width | 82% | 88% (full width for tables and code) |

- Bubbles sit `space-6` (16) apart, 12 × 16 inside.
- Tool steps (`.turn`) fold into a quiet one-line box with mono text. Open to see steps.
- Message actions (copy, retry) show on hover or long-press, in `mute`.

## Approval card

The assistant asks for a yes. `card` with `line` edge, a short title, what will happen, the risk in words, and two buttons: Primary "Yes" and Secondary "No". Plays the approval sound. Never auto-closes. See [Approvals](../agents/approvals.md).

## Lists (`.item`, `.setrow`)

- Row: `row-h` tall, icon `icon-md`, title `type-headline`, second line `type-small` in `mute`, chevron or value on the right.
- Grouped rows sit in one card (`.group`) with `line` dividers. Settings, Lists, Alarms and Sounds all use it. An "add" row ("New list", "New alarm") is the last row. In dark mode rows inside a group have no border of their own.
- Swipe left for the main row action (delete, done), with a button for the same action.

## Sheets

From the bottom on compact screens, a centred dialog from medium up. `raised` fill, `radius-2xl` top corners, a small grab handle, `scrim` behind, `shadow-raised`. Drag down or tap the scrim to close. Use sheets for short tasks (new alarm, pick a model), not for full pages.

## Inputs

- Field: `field` fill, `radius-md`, `control-h` tall, label above in `type-caption`.
- Composer: a round field that grows to 6 lines; mic on the left, send on the right. Send turns `bad` and pulses while live.
- Switch (`.switch`): 50 × 30, on is `ink`. Segmented (`.seg`): `field` track, selected part is `card` with a thin edge and a bolder label. Never an `ink` fill: a view has one solid control, the main action.
- Errors: text in `bad` directly under the field they are about (the page moves the message there), plus an icon. Never only a red edge. A message about a switch sits under that switch; one about the server list sits under the list.

## Notices

| Kind | Where | Look |
|---|---|---|
| Toast | Above the tab bar, 3-4 s | `ink` fill, one line, optional Undo |
| Banner | Top of a screen, until fixed | `card`, state icon, one action (update, offline) |
| Badge | On a tab icon | 9 px `bad` dot with `page` ring |
| Phone notification | System tray | Channels: normal, quiet, urgent. Monochrome small icon. See [App structure](../android/app-structure.md). |
| Ringing card | Full screen over the lock screen | Big time, two big buttons: Stop and Snooze |

## Tab bar and rail (`#tabs`)

Compact: a floating `card` pill, `radius-2xl`, four tabs (Today, Plan, Chat, You; view ids stay `home`, `plan`, `chat`, `settings`) with icon and caption. Medium and up: the same tabs as a left rail. See [Spacing and layout](spacing-and-layout.md).

## Parts and class names

One name per part. Code uses the class; docs and talk use the same name.

| Part | Class | Use for | States | Access |
|---|---|---|---|---|
| card | `.card` (+ `.cardhead`) | A group of related things | normal, loading, empty (`.empty`), error | `h3` heading inside |
| setrow | `.setrow` | A row that opens a sheet (You list) | normal, pressed | `button`; title, hint, chevron |
| item | `.item` | A row in a card (event, alarm, chat) | normal, pressed, done, off | `button` if it opens |
| pill | `.pill`, `.pill.solid`, `.pill.bad` | Actions; one `solid` per view | normal, pressed, disabled, busy | `button` with text |
| seg | `.seg` | 2-4 views of one thing | one `aria-pressed=true` | `role=group` + `aria-label` |
| toggle | `.tog` + `.switch` | On/off settings | on, off, disabled, saving | real checkbox with a label |
| field | `.field` | Text, number, time, select | normal, focus, error | `label` wraps the input |
| iconbtn | `.iconbtn` | Header actions | normal, pressed, badge | `aria-label` required |
| chip | `.chip` | Icon square before an item | — | `aria-hidden` |
| sheet | `#subpage` | Details, editors | opening, open, closing | Back has `aria-label="Back"`; title `h2` gets focus |
| approval card | `.apr`, `.apr.danger` | A yes the assistant needs | waiting, answering, done, void | `role=group` (`alertdialog` for danger) |
| bubble | `.me`, `.bot` | Chat messages | streaming, done, failed | `#log` is `role=log aria-live=polite` |
| composer | `#composer` | Write and send | idle, sending, live, offline | textarea has `aria-label` |
| banner | `#net`, `#updbar` | One line about the whole app | info, warn, bad | `role=status` |
| group | `.group` | One card of rows with thin lines between (Settings, Lists, Alarms, Sounds) | — | rows are `button`s |
| list row | `.litem` + round check | One item in a list | open, ticking, done | check is a `button` with the item name |
| add box | `.laddbar` | One field with a round + to add an item | normal, focus | input has `aria-label` |
| alarm row | `.arow` | One alarm: big time, label, days, switch | on, off, ringing | switch is a real checkbox |
| tiles | `.hgrid` + `.htile` | Up to three numbers side by side (Health today) | — | each tile reads label and value |
| tag | `.tag` | A small round label ("Not sure", picked places) | normal, removable | remove button has `aria-label` |
| toast | `.toast`, `.toast.bad` in `#toasts` | A short note after an action | in, out | `#toasts` is `aria-live=polite` |
| skeleton | `.card.skel` | A card still loading | shimmer | `aria-busy=true` |
| server row | `.setrow.srv` in `.srvlist` (+ `.srvrow` with a `.srv-x` forget button) | A server on the Choose your server screen: name, address, then the badge and version under them, and a chevron. Recent and found rows look the same | normal, loading | `button`; label reads name and address; x has `aria-label="Forget …"` |
| server badge | `.srv-badge` | How a server is reached (Wi-Fi, Tailscale). Both look the same; the icon and the word differ | — | text in the badge |
| server chip | `.cx-chip` | The server you are signing in to, with Change on the right. A long address wraps | — | `Change` is a button |
| avatar | `.avatar` (`.big`) | The signed-in person's first letter | — | `aria-hidden`; the name is next to it |
| device row | `.devrow` in `.card.devices` | One signed-in device, on Today and in Settings, Access. Icon by kind: `phone` (android), `monitor` (desktop), `globe` (browser), `device` for any other | current, other | row text reads label, "This device", last active; Sign out has the device name |
| password field | `.field.pwf` + `.pw-show` | A password with Show / Hide (48 px tall) | hidden, shown | button has `aria-pressed` and a changing `aria-label` |
| tour card | `#tour.full .tcard.tvis`, `.tpic`, `.tdots` | One step of the tour: a full-screen card with a small drawing (`.tpic`, fixed example text, `aria-hidden`), a title, one line, dots, Skip, Back, Next. The drawing is a picture; it points at nothing live. `.tart` (an icon tile) is only for the "Want a quick tour?" question | — | dialog with `aria-label` "title, 2 of 5"; focus on Next |

- One `pill solid` per view: the main action.
- A danger action is `pill bad`. It asks first, or gives undo after.
- Lists over 50 rows load more on scroll.
- Model text in a bubble is drawn safely: see [Safety rules](../security/safety-rules.md#page).

## Gaps

- No sheets: the page uses full subpages and native dialogs.
- Toasts sit above the tab bar for about 3 s with no Undo yet. They replace pop-up alerts in alarms, sounds and lists.
- The update bar uses a blue fallback colour, not a token.
- Approval cards, ringing card and voice card each style buttons their own way. The ringing card buttons (`RingActivity.kt`) and voice card buttons (`AssistActivity.kt`) do not use these tokens.
- Swipe actions on rows are missing.
