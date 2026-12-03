---
title: Tokens
description: One table of design values for the app page, Android and the docs site.
order: 11
---

# Tokens

The one list of design values. This table wins over every other page and over `server/docs/16-app-design.md`. The app page, the native Android screens and the docs site all use these names. Change a value here and in the token file together.

## Naming

| Place | Pattern | Example |
|---|---|---|
| Page and docs site (CSS) | `--name` | `--page`, `--space-6`, `--dur-base` |
| Android resources (planned) | `ax_name` (dots and dashes become `_`) | `@color/ax_page` in `values/` and `values-night/`, `@dimen/ax_space_6`. Not in `res/` yet |
| Kotlin (planned) | `Ax.name` in camel case | `Ax.page`, `Ax.space6` |

Plan: one source file, `design-tokens/tokens.json` (outside `docs/`), makes the CSS file, the Android `colors.xml` / `dimens.xml`, and this table. A small Rust program does it. See [Design language rollout](../plans/design-language-rollout.md). Until then, this table is the source.

## All tokens

Colour cells are light / dark. Values are read from `server/examples/dummy-client/index.html` (`:root` blocks at lines 13-14, 587-595 and 788). Sizes are px on the web, dp on Android, sp for type on Android.

| Group | Token | Value | Use |
|---|---|---|---|
| Surface | `page` | `#FAFAFA` / `#000000` | Back of every screen |
| Surface | `card` | `#FFFFFF` / `#111111` | Cards, rows, tab bar |
| Surface | `raised` | `#FFFFFF` / `#1A1A1A` | Sheets and menus above cards |
| Surface | `field` | `#F1F1F1` / `#212121` | Inputs, segments, chips, tracks |
| Surface | `bubble` | `#EDEDED` / `#1C1C1C` | The assistant's chat bubble |
| Surface | `code` | `#F4F4F4` / `#0A0A0A` | Code blocks |
| Surface | `line` | `#E4E4E4` / `#262626` | Dividers, decoration only (1.2:1 to 1.4:1) |
| Surface | `line-strong` | `#858585` / `#707070` | Edges of inputs and controls (3:1 or more) |
| Surface | `scrim` | `rgba(10,10,10,.32)` / `rgba(0,0,0,.56)` | Behind a sheet |
| Text | `text` | `#0A0A0A` / `#EDEDED` | Main text |
| Text | `mute` | `#666666` / `#8F8F8F` | Labels, times, hints |
| Text | `ink` | `#0A0A0A` / `#EDEDED` | Main buttons, your bubble |
| Text | `on-ink` | `#FFFFFF` / `#0A0A0A` | Text on `ink` |
| State | `ok` | `#157A42` / `#43C076` | Done, good, connected |
| State | `warn` | `#8A5D00` / `#E2A826` | Needs a look soon |
| State | `bad` | `#B8291F` / `#FF6B63` | Error, danger, live, badge dot |
| State | `on-ok`, `on-bad` | `#FFFFFF` / `#0A0A0A` | Text on `ok` and `bad` fills |
| Depth | `shadow` | `0 0 0 1px var(--line)` | Card edge |
| Depth | `shadow-raised` | light: edge + `0 12px 32px rgba(0,0,0,.08)`; dark: edge only | Sheets, menus |
| Depth | `shadow-low` | `0 1px 3px rgba(0,0,0,.15)` (both themes) | Pressed segment |
| Space | `space-0`, `-1`, `-2`, `-3`, `-4`, `-5`, `-6`, `-8` | 2, 4, 8, 12, 16, 20, 24, 32 | See [Spacing](spacing-and-layout.md). There is no `space-7`, `-9` or `-10` |
| Radius | `radius-xs`, `-sm`, `-md`, `-lg`, `-xl`, `-pill` | 6, 10, 14, 20, 30, 999 | See [Corners](spacing-and-layout.md#corners). There is no `radius-2xl` |
| Size | `touch` | 48 (a few older controls still use 44) | Smallest tap area |
| Type size | `fs-cap`, `fs-sm`, `fs-body`, `fs-title`, `fs-head`, `fs-num`, `fs-display`, `fs-hero` | 12, 14, 16, 17, 22, 32, 34, 44 | See [Typography](typography.md) |
| Type line | `lh-tight`, `lh-snug`, `lh-body` | 1.15, 1.4, 1.5 | Titles, short text, reading text |
| Font | `font-mono` | `ui-monospace, SFMono-Regular, Menlo, Consolas, "Roboto Mono", monospace` | Code, tool steps |
| Font | sans | `ui-sans-serif, system-ui, -apple-system, "Roboto", "Segoe UI", sans-serif` (set on `body`; no token, no web font) | Everything else |
| Duration | `dur-instant`, `-quick`, `-base`, `-slow`, `-page`, `-brand` | 80, 150, 240, 320, 420, 600 ms | See [Motion](motion.md) |
| Easing | `ease`, `ease-in`, `ease-inout`, `ease-decel`, `ease-accel`, `spring`, `ease-shake`, `ease-ping` | `(.2,0,0,1)`, `(.4,0,1,1)`, `(.4,0,.2,1)`, `(.05,.7,.1,1)`, `(.3,0,.8,.15)`, `(.3,1.6,.5,1)`, `(.36,.07,.19,.97)`, `(0,0,.2,1)` | |
| Press | `press` | `.98` | Scale of a pressed control |
| Layer | `z-under`, `-above`, `-sub`, `-connect`, `-splash`, `-menu`, `-tour`, `-toast` | -1, 2, 5, 9, 12, 20, 60, 70 | Stacking. No raw `z-index` |
| Icon | `icon-stroke` | 1.9 (`svg` stroke width) | Line width |
| Breakpoint | page | 520 (framed phone card), 700 (wider card, 720 max) | Android: see [Breakpoints](spacing-and-layout.md#breakpoints) |
| Haptic | `tick`, `click`, `confirm`, `reject`, `heavy`, `attention` | Android compositions, see [Haptics](haptics.md#the-haptic-set) | One meaning each; page calls `hap(name)` |

Weights in use: 400, 500, 600, 700. Four, no more.

`prefers-contrast: more` raises three tokens. Light: `line` `#767676`, `mute` `#4A4A4A`, `line-strong` `#595959`. Dark: `line` `#8F8F8F`, `mute` `#B5B5B5`, `line-strong` `#A0A0A0`.

The colour set is written three times in the page (light, dark, and a no-JS dark copy under `prefers-color-scheme`). Keep them in step.

Only on Android or in the plan (the page has no matching token): `icon-xs` to `icon-lg` (16, 20, 22, 28), `spring-snappy` / `-smooth` / `-bouncy` (700/0.85, 380/1.0, 500/0.6), `control-h`, `row-h`, `read-max`. Android native motion: 260 / 160 / 90 ms and a 1400 ms pulse.

## Settled against doc 16

`server/docs/16-app-design.md` had other values. These are the ones that hold now.

| Thing | Doc 16 | Now |
|---|---|---|
| `mute`, `ok`, `warn`, `bad` (light) | `#5e5e68`, `#157a42`, `#8a5d00`, `#b8291f` | Same: 16's darker values (they fix contrast) |
| Accent | none | none: no `accent` token; `ink` is the only strong colour (monochrome) |
| Space | 4 8 12 16 20 24 32 | `space-*` (adds 2) |
| Radius | 8 12 16 22 999 | `radius-*` (6 10 14 20 30 999) |
| Type | adds 18 and 44 | 17 for titles (`fs-title`); 44 is `fs-hero`, 32 is `fs-num` |
| Icon size | 24 | 22, drawn on a 24 grid |
| Sheet motion | 300 ms in, 220 ms out | `dur-slow` in, `dur-base` out |
| Tabs | Today, Plan, Chat, You | Today, Plan, Assistant, Settings (view ids `home`, `plan`, `chat`, `settings`) |

## Gaps

- No token file exists. The page has the tokens above in three `:root` blocks; Android has only `page`, `icon_bg`, `ax_ink`, `dark_*` and `light_page` in `res/values/colors.xml`, so the `ax_*` names are a plan.
- The app has no Compose. Native screens are plain Kotlin views, so the Android side of tokens is resources first.
