---
title: Screens
description: The four tabs, where every screen lives, the states each screen shows, and how to add one.
order: 12
---

# Screens

Where things live in the app, and how to add a screen. This page is folded from `server/docs/16-app-design.md`; this page wins.

It covers the page `server/examples/dummy-client/index.html` and the native Android screens: the voice screen (`AssistActivity`, `VoiceGlow`), the ringing screen (`RingActivity`), quick tiles (`Tiles.kt`), notifications (`Notices.kt`, `RingService.kt`) and the rescue dialog (`MainActivity.showRescue`). It does not cover `examples/panel/`. The backend never depends on any of it.

## Rules

1. **One home per thing.** Each feature lives in one place. Other places may link to it; they never copy its screen.
2. **Four tabs, no more.** A new feature joins one of them.
3. **Tokens, not values.** No hand-typed `#hex` or `px` in screen code. See [Tokens](tokens.md).
4. **Same parts everywhere.** Build from the parts in [Components](components.md#parts-and-class-names). A new part needs a row there first.
5. **Every screen shows every state** (below).
6. **No inline style.** Screen code does not set colours, sizes, gaps or corners in `style`. Use a class. Values known only at run time are fine (a progress width, the app's inset values).

## The four tabs

| Tab | View id (frozen) | What it is for | Segments |
|---|---|---|---|
| Today | `home` | What matters now: next things, what needs a yes, what was noticed, what is broken | — |
| Plan | `plan` | Things with a time or a list | Calendar · Alarms · Lists · Tasks |
| Chat | `chat` | Talking to the assistant, past chats | — |
| You | `settings` | How the assistant works, what it knows, this phone, the app | — |

View ids stay as they are: they are stored (`startView`) and opened by the app. Only labels change.

Below a tab, a detail opens as a **sheet**: full screen, back button, title. Sheets may open sheets. Nothing else floats over a screen except the approval card and confirm dialogs.

## Where every screen goes

"Links from" means another place may point to the home, never copy it.

| Now (where) | New home | Links from |
|---|---|---|
| Home tab (`index.html` `#v-home`) | Today | — |
| "Needs your attention" (bell, `subInsights`) | Today, card "Needs you" (open sheet for all) | Today header bell |
| Update bar (`renderUpdBar`) | Today, top banner | — |
| Plan tab: Calendar segment | Plan · Calendar | Today "Upcoming" |
| Plan tab: Alarms segment | Plan · Alarms | Today "Upcoming" |
| Plan tab: Lists segment | Plan · Lists | Today (lists with open items, count) |
| Assistant tab (`#v-chat`) | Chat | Tile "Chat", shortcut `new-chat` |
| Chats history (`#hist`, `subHistory`) | Chat, header button → sheet "Chats" | — |
| Chat menu: model for this chat, Send log | Chat, menu | — |
| Connect / account (`#connect`, `showConnect`, `showAccount`, `showKey`, `showForgot`) | Full-screen "Choose your server", then "Sign in" / "Create account" (before any tab), and You · App · Account | — |
| Settings: power card | You, top card (on/off for everything) | — |
| Settings: Set up (checklist) | You · App · Set up | Today card until done |
| Settings: General | You · App · Appearance, Connection and Account (split by what it holds; done Dec 2026) | — |
| Settings: Import schedule | Plan, "+" menu → "Import schedule" | — |
| Settings: Status | You · App · Status | Today banner when something is down |
| Settings: Voice | You · Assistant · Voice | — |
| Settings: Skills | You · Assistant · Skills (segment "Plugins") | — |
| Settings: Recipes | You · Assistant · Skills (segment "Recipes") | Chat (after a recipe card) |
| Settings: Intelligence | You · Assistant · Models | Chat menu ("model for this chat" stays per chat) |
| Settings: Memory | You · Memory (segment "Folders") | Today "Needs you" (unsure facts) |
| Settings: Mind map | You · Memory (segment "Map") | — |
| Settings: Automation (reminders) | Plan · Tasks | Today "Upcoming" rows |
| Settings: Automation (recent actions, undo) | Today, card "Done lately" → sheet "Activity" | Chat (a tool step's undo) |
| Settings: Alarms (jump to Plan) | **removed**: Plan · Alarms is its home | — |
| Settings: Calendar (jump to Plan) | **removed**: Plan · Calendar is its home | — |
| Settings: Lists (jump to Plan) | **removed**: Plan · Lists is its home | — |
| Settings: Location | You · Devices · Location | — |
| Settings: Noticing | You · App · Developer (only with developer mode on) | — |
| Settings: Health | You · Devices · Health | — |
| Settings: Morning | **removed** (Nov 2026): a brief is an automation, made in Plan · Tasks | Today (brief card) |
| Time to leave (was on Morning) | Plan · Tasks, "Built in" | — |
| Settings: Computers | You · Devices · Computers  | — |
| Settings: Speakers (wake music, the brief out loud) | You · Devices · Speakers | — |
| Settings: Devices (phones, tokens) | You · App · Access. Today, card "Your devices" shows the same devices and signs one out | — |
| Settings: Privacy (phone capture) | You · Devices · Privacy | Today (capture paused/on) |
| Sounds (from Alarms) | Plan · Alarms, "Sounds" row | — |
| Accounts (admin) | You · App · Account | — |
| Usage panel (`examples/panel/`) | not in the app (separate page) | — |

You is one list in four groups, in this order. Search stays at the top.

| Group | Rows |
|---|---|
| Assistant | Models, Voice, Skills |
| Memory | Memory (Folders · Map) |
| Devices | Privacy, Location, Health, Computers, Speakers |
| App | Set up, Appearance, Connection, Status, Access, Account, Developer (hidden until on) |

Check before the redesign ships: the old Settings rows, 3 Plan segments, Chats, Connect, Account, "Needs your attention" and the update bar all appear above. Four rows are removed on purpose: three were second doors, and Morning became an automation.

### Settings today

Settings is one list in four groups (`GROUPS` in the page), with search always on top. Above the groups: an account row (opens Account) and the power switch ("The assistant is on"). Every row has its own icon, a title and a short hint line. On a wide screen the list stays on the left and the open page shows on the right.

| Group | Rows |
|---|---|
| Assistant | Chats, Models, Voice, Skills, Recipes, Automation |
| Memory | Memory, Mind map |
| Devices | Privacy, Location, Health, Computers, Speakers |
| App | Set up, Appearance, Connection, Status, Access, Account, Noticing and Developer: only with developer mode on (tap Version 7 times in Connection) |

Alarms, Calendar and Lists have no row but are still found by search (`HIDDEN`); they open Plan. Chats is a row here (a page test keeps it) until the Chat header button exists. Recipes and Automation stay rows until they move into Skills and Plan · Tasks.

**Developer mode.** Simple pages first. Numbers, counts and manual buttons show only with developer mode on. Use `devOn()` for anything technical. In practice: Chat shows "Done" and no seconds or token counts; Skills show no tool count or version; Access shows no ids or request counts.

**Search.** Each page has a word list of what is on it (`TAGS`). Search also checks plugin names, summaries and tool names; a plugin hit opens Skills. Small typos match ("calander" finds Calendar), but only when an exact search finds nothing. Each result says why it matched. No match offers "Ask the assistant". A new page needs a `TAGS` entry.

### What the main pages hold

| Page | Normal | Developer mode adds |
|---|---|---|
| Intelligence | Model and cloud choice at top; keys and per-job models fold away | Memory runs, stats, manual sort |
| Privacy | One Listening switch, places to listen at (`listen_places`), keep-for menu and delete, in one card | Counts, manual processing |
| Health | Today in three tiles, a short week with a steps bar | Every metric |
| Memory | Search (asks the server, so it reaches every fact), Filters (folder, kind, who said it, status, order), a "What it remembers" card with chips and the people kept, an "About you" card, a folder tree that loads each folder when opened; every row shows kind, who said it, how sure and date; tap a fact to move, forget it or see where it came from; doubtful facts get a "Not sure" tag | — |
| Mind map | "You" in the middle; branches People, Groups, Places, Things; dashed lines for links memory found. Tap a name to fly to it and light its links; tap a branch to fold it. Drag, pinch or scroll; +, − and fit buttons. | — |
| Automation | Your automations, then "Built in" (Time to leave) | — |

### Plan · Alarms

- Top card: when the next alarm rings ("in 8 h"), then quick alarms.
- A ringing alarm shows first, with a shaking bell and big Snooze and Stop.
- Every alarm in one grouped card: big time, label, days, a switch each. "New alarm" is the last row.
- Phone settings that break alarms are rows with "Fix". Sounds is a row; its page splits Yours and Built in.
- Edit alarm: round day buttons, plus Once, Weekdays, Weekends, Every day. A live "Rings in 9 h 52 min · Tomorrow" under the time. Delete is the last row.

### Plan · Lists

- One grouped card: each list with a progress bar and its open count. "To-do" and "New list" are rows at the bottom.
- A list: one add box with a round + button. "2 milk" or "milk x2" fills How many.
- Round checks: a tick fills the circle, crosses the text out, then the row slides to Done.
- A progress line ("2 of 5 done"). Done folds away; Clear empties it. Share, Rename and Delete are rows in a "List" card.

### Changes show at once

Switches, ticks and similar small changes update the screen first. The server is told in the background. On failure the change flips back and a toast says so.

## Connect and sign in

Three steps, shown by a step bar: **1 Server**, **2 Account**, **3 Permissions** (the app only). There is no Server Access Code.

| Screen | What it shows |
|---|---|
| Choose your server | **Recent** servers (addresses only, up to 5; the x forgets one). **Found nearby** (the device's scan, `window.__lanFound`): name, address, version and a badge, "Wi-Fi" or "Tailscale". The scan runs in the phone app and in the desktop app, and can take up to 20 s, so it shows a still radar and says so; "Scan again" restarts it. A scan that finds nothing says "Nothing found nearby." once; the line under the address field says how to type a Tailscale name or address. A found server row shows name, address, then the badge and version under them. **Another address:** one field for an IP, a host name, a MagicDNS name or a full URL, and Connect. A status line says what is being checked ("Checking 192.0.2.10…"); an error says what to do. |
| Sign in | A chip with the chosen server and "Change" (on the right; a long address wraps). Heading "Welcome back", tabs Sign in · Create account, username, password with Show, the Sign in button, "I forgot my password". The heading never repeats the tab or the button. |
| Create account | Heading "Create your account". Username, invite code, password twice. Then the recovery key screen (shown once; not skippable; its card is the `.rkcard` class). |
| Recover | The server chip, username, recovery key, new password with Show (10 or more characters, checked before the request). Placeholders never repeat a label. |
| Permissions | Phone only. Skippable. |

- The sign-in calls (`/v1/server/login`, `signup`, `signup/confirm`, `recover`) send no Authorization header. A bearer goes out only if the page already holds one, for older servers. An older server answers 401 "Missing or wrong server token": the page says "This server is on an older version that still asks for an access code. Update the server, then try again."
- Login, signup and confirm send `kind` (`desktop` when `window.__desktopShell`, else `android` when `NativeApp` exists, else `browser`) and a readable `label` ("Pixel 8 (app)", "Chrome on Mac"), so the Access list and Today's "Your devices" read well.
- A server with no accounts (an older one-owner server) asks for its access token instead.
- **Plain http only inside a private network.** The page never sends a request to an `http://` address outside one (home Wi-Fi, Tailscale, this device). It says "That address is on the open internet. Use https:// there" at once. A bare name is tried over https only.
- **The app behind is out of reach.** While any connect screen shows, `#views`, `#tabs`, `#subpage` and the sidebar footer are `inert` and `aria-hidden`; Tab never leaves the screen.
- **Errors sit under their field** (the password error under the password, the recovery key switch error under the switch, a server error under the list or the address). No inline style on these screens.
- An expired sign-in on a known server goes straight to Sign in, not back to the list.
- Keys kept in `localStorage`: `servers` (recent server addresses). No token or password is ever kept there.

## Today: your devices

The card "Your devices" calls `GET /v1/devices` (`{"items":[{"id","label","kind","last_seen","current"}]}`). Each row (`deviceRow`, shared with Settings · Access): an icon for `android` (phone), `desktop` (monitor), `browser` (globe) or, for any other kind, the neutral `device`, the label, a "This device" tag on the current one, and "Last active 5 min ago". Another device has "Sign out", which asks first and then calls `DELETE /v1/devices/{id}`. If the server has no such route (404) or answers an error, the card is not drawn.

**Built-in jobs stay out.** The server's own jobs (Mind, the daily and nightly reports, dreaming: `created_by` is `core` or kind `system`) are not in Upcoming, the tasks ring or the calendar dots. They stay in Settings · Automation. Plan · Calendar lists a day's events, alarms and your own automations together in time order; a repeating one has "Skip this day" under its row, and every row keeps its chevron and divider.

## Settings · Access

Signed-in devices come first, with the same rows and the same word as Today ("Sign out", which asks first). With accounts the list is `GET /v1/devices`; on a one-owner server it is the token list, shown the same way. "Revoke" is only for keys made for scripts or recorders, and those show only with developer mode when accounts are on. Token ids, request counts and added dates show only with developer mode. "Add a device" says to sign in on the new device; the token form is for one-owner servers and developer mode.

## Settings · Skills

Each card shows the skill's name, a state badge and one sentence for people (`SKILL_BLURBS` in the page; a page test requires one for every shipped skill). The plugin's own `summary` is written for the model and is not shown. A third-party skill gets its first sentence, in "you" words. Tool count and version show only with developer mode.

Today's order: date and greeting, banners (off, update), Needs you, **Upcoming** (the main card), Overview (tasks), Your devices, Quick actions, Set up.

## First-run tour

Five full-screen cards at most, each with a small drawing, one line and the way out: Today, Talk to the assistant, Plan, It remembers, Make it yours. The drawing is a picture of the idea (fixed example text), never a spotlight on live rows, so the tour cannot cover what it describes; the tour does not switch the tab behind it. "Skip" is on every card but the last; Esc and Back also close it. It is offered once after sign-in ("Want a quick tour?") and can be run again from Settings · Appearance · Quick tour. To teach a new feature, replace a step; do not pass five.

## Desktop

When the window is 1024 px wide or more (720 px in the desktop app, `window.__desktopShell`), the page gets `html.desk`. Nothing else changes for phones.

- A left **sidebar** (236 px) replaces the tab bar: the four tabs, and the account at the bottom.
- The page title is the selected sidebar item, so the header keeps only its buttons (no duplicate titles).
- **Today** is two columns: Upcoming on the left, Overview and Your devices on the right; Quick actions are four across.
- **Plan · Calendar:** the month on the left, the open day on the right.
- **Chat:** one column up to 760 px; the composer lines up with it.
- **Settings:** the list (400 px) stays on the left; the open page fills the right. Until one is chosen the right side says "Choose a setting".
- Other sheets cover the content area (not the sidebar), with a readable width of 800 px.

## States every screen shows

| State | When | Looks like |
|---|---|---|
| Loading | Waiting for the API | The card's own skeleton lines. Never a blank screen over 300 ms. |
| Empty | Nothing to show | An `.empty` line that says what will appear, and one action ("Nothing coming up." + "Add event") |
| Error | The call failed | The server's plain message + "Try again" |
| Offline | Server not reachable | `#net` banner on top. Messages wait in `outbox` and send later. |
| Signed out | No token, or 401 | The Connect screen, before any tab |
| Off | Power is off (`GET /v1/power`) | Today shows one card, "Everything is stopped", with the switch |

## Voice, approvals and notices

- **Voice screen** (`AssistActivity`): see-through for half a second, then a dark veil, the edge glow and the words fade in; no slide, no panel or buttons. Shows what you said and the answer. Developer settings add a line for whose turn it is. Tap to talk or interrupt, Back to close. Settings > Voice turns spoken answers off.
- **Live mode in Chat:** the send button turns `bad` and pulses while listening.
- **Approval card:** above the composer. The core's `question` and `details` first; the model's reason under them, labelled "Why". High risk shows the exact command in a code box.
- **Notices:** in the app, a notice is a row in Today "Needs you", never a pop-up. On the phone, three channels: normal, quiet, urgent. Tap opens its chat.
- **Alarms** ring in `RingActivity`: big time, label, Snooze and Stop, dark.
- **Rescue dialog:** "The app did not start", with "Update now" and "Reload". Native Android style.

## Layout and safe areas

- The app passes bar sizes as `--sat`, `--sab`, `--sal`, `--sar`. Views keep clear of them.
- Page header: page title (`type-display`) on the left, up to two icon buttons on the right.
- Tab bar: floating, bottom, `radius-2xl`.
- Chat: messages scroll. Approval cards, the offline banner and the composer stay at the bottom.
- Widths: see [Spacing and layout](spacing-and-layout.md#breakpoints).

## Words

- Short sentences. Common words. Say what happens: "Turn off to stop everything."
- Titles: one or two words, sentence case ("Needs you").
- Buttons: a verb ("Add event", "Try again", "Snooze").
- Errors: what went wrong and what to do. No codes on screen.
- Talk to the user as "you". The assistant says "I".
- No product name on screen. Use the display name ([Principles](principles.md) rule 11): the page reads it from `botName()` (default "Assistant"), including the splash and the permissions screen. A person with no known username is "You", never "owner".

## Add a screen or a feature

1. **Pick its one home** from the table above, and add a row. If it fits nowhere, it goes in You.
2. **Name the routes** it calls ([API](../architecture/api.md)).
3. **Build it from parts.** No new colour, size or corner.
4. **Show every state.**
5. **Phone features:** add the bridge method on both sides and to the frozen list in [App structure](../android/app-structure.md#bridge-contract-frozen). Safety: [Safety rules](../security/safety-rules.md#android).
6. **Words:** title one or two words; one short hint line.
7. **Test** (below), and update this page in the same change.

## Test a page change

`cargo test -j1 --test page` (in `server/`) checks the page and the Android copy, the safety rules, the bridge list, and the structure of the connect flow, Settings, Skills icons, the tour and the desktop layout. Then by hand:

1. **Bridge kept.** No name in the frozen lists may disappear (the page test checks this).
2. **In a browser** against a test server: every tab and sheet opens with no console error. At 390 px and at 1280 px, light and dark.
3. **On the phone:** no rescue dialog; tabs, a sheet, a chat with a tool call and an approval, a shortcut and a tile all work. Scan finds a server and shows its badge.
4. **Screenshots,** light and dark, each tab at phone width and at desktop width, before and after.
5. **Reduced motion** on: nothing slides.
6. **TalkBack:** every button reads a name.
7. **Safety grep:** the diff has no `innerHTML` with data, `eval`, `new Function`, `<iframe` or `<script src`.
8. Copy the page into `android/app/src/main/assets/index.html` (the page test fails if they differ).

## Not decided

- Whether Mind map stays its own row or becomes a segment of Memory.
- A skeleton style for loading cards.
- Whether `examples/panel/` folds into You · App · Status later.

## Gaps

- The tabs are still named Today, Plan, Assistant, Settings in the page (the docs say You).
- Chats is a Settings row, not a Chat header button; Recipes and Automation are still their own rows.
- Some inline `style` uses remain in older screens (Memory, Health, Mind map). New code uses classes.
- The desktop layout is checked in a browser at 1280 px, not in the Tauri app.
- Sign-in on a real phone (keyboard, TalkBack, the scan) has not been tested by a person.
