---
title: Icons
description: One soft, round icon set, sizes, states and animated icons.
order: 7
---

# Icons

## The set: Lucide

Use **[Lucide](https://lucide.dev)** for every icon. It is open (ISC licence), large, and drawn on a 24 grid with round ends and round joins. It matches our soft corners. The page already draws Lucide shapes in `ICONS` in `server/examples/dummy-client/index.html`, so nothing changes in look.

Do not mix sets. If Lucide lacks an icon, draw one on the same grid with the same stroke, and keep it with the others.

## Style

| Rule | Value |
|---|---|
| Grid | 24 × 24, 2 px safe edge |
| Stroke | 1.9 (2.4 when active) |
| Ends and joins | round |
| Fill | none, `currentColor` stroke; small dots may be filled |
| Colour | inherits text colour: `text`, `mute` or `ink` |

## Sizes

| Token | Size | Use |
|---|---|---|
| `icon-xs` | 16 | Inside chips and meta lines |
| `icon-sm` | 20 | Inside buttons and inputs |
| `icon-md` | 22 | Tab bar, list rows (the default) |
| `icon-lg` | 28 | Empty states, big actions |

The stroke stays 1.9 at every size, so small icons do not look thin.

## States

- Active tab: stroke 2.4, lifts 2 px and grows to 1.15 with `ease-spring`.
- Disabled: `mute` at 50%.
- An icon alone in a button always has a text label for screen readers.

## Meanings

One meaning per icon. One icon per meaning. No two Settings rows share an icon, and no two skills do (a page test checks both).

| Icon | Means | Icon | Means |
|---|---|---|---|
| `home` | Today; a place called Home (skill) | `calendar` | Plan; Calendar skill |
| `chat` | Assistant, Chats | `gear` | Settings |
| `bell` | Needs you, notices | `bulb` | Noticing |
| `sparkles` | Models | `mic` | Voice |
| `puzzle` | Skills (a puzzle piece) | `book` | Recipes |
| `repeat` | Automation | `bolt` | Tasks, "off" banner |
| `folder` | Memory | `network` | Mind map |
| `shield` | Privacy, approvals | `pin` | Location |
| `heart` | Health | `monitor` | Computers (also a desktop device) |
| `checkcircle` | Set up (an outlined circle with a tick) | `sliders` | Appearance |
| `server` | Connection, a server | `pulse` | Status |
| `key` | Access (tokens, devices) | `user` | Account |
| `code` | Developer | `clock` | Alarms, time |
| `list` | Lists | `phone` | Phone (skill, an Android device) |
| `globe` | Web (skill, a browser device) | `tailnet` | Tailscale (badge) |
| `wifi` | Wi-Fi (badge) | `logout` | Sign out |
| `compass` | The tour | `check` | Done (a filled circle with a tick; states, never a Settings row) |
| `device` | A device of unknown kind (Access, Today) | `speaker` | Speakers (a Cast speaker at home) |

Skills (`SKILL_ICONS`), one each: `calendar` Calendar, `monitor` Computers, `mail` Email, `file` Files, `watch` Google Health, `heart` Health, `dumbbell` Hevy, `home` Home Assistant, `list` Lists, `pin` Location, `archive` Memory, `phone` Phone, `wrench` Skill maker, `clock` Scheduler, `music` Spotify, `terminal` Terminal, `cloudsun` Weather, `globe` Web. A skill with no drawn icon (a third-party one) gets a tile with its first letter (`skillMark`), never a shared icon. Add the icon to `ICONS` and to `SKILL_ICONS` together, in the same stroke.

Action icons (`plus`, `trash`, `share`, `search`, `more`, `chev`, `back`, `x`, `camera`) mean the action they show. Icons live only in `ICONS`.

## Animated icons

Small, short, and only to show a change.

| Change | Motion |
|---|---|
| Mic → stop | morph shape, `dur-base` |
| Send appears | scale from 0.8 with `ease-spring` |
| Done | the check draws itself (stroke dash), `dur-slow` |
| Bell with a new notice | one small swing, then still |
| Menu → close | lines turn into an X |
| GitHub link on the site, hovered or focused | the cat's tail flicks down, up, and settles (1.1 s) |

How: on the web, animate the SVG `stroke-dashoffset`, `transform` or swap paths with a cross-fade. On Android, turn the same Lucide SVG into an `AnimatedVectorDrawable`. All icon motion stops under reduced motion.

## Gaps

- Icons are inline strings in the page. They are not shared with native screens; native buttons use text only.
- No animated icons yet, apart from the tab icon lift.
- `share` (nodes) is kept for the Share action only; `box` has no row left and can go.
- App icon and notification icons are not checked against this style.
