---
title: Talking to the server
description: Tokens, the live connection, uploads, and which screen calls which route.
order: 2
---

# Talking to the server

## Sign-in and tokens

- The app keeps the server address and the account token, sealed with a Keystore key (`Vault.kt`).
- After a server restart it unlocks the account with its device key (`Unlock.kt`). See [Accounts](../architecture/accounts.md). When that key needs a recent phone unlock and does not open, the page can call `confirmUnlock()`: the phone's own lock-screen check, then the unlock again, answered with `window.__unlockDone(ok)` ([App structure](app-structure.md#bridge-contract-frozen)).
- `deviceUid()` gives the page this phone's own id (32 hex), the same after signing out and in, so the server can tell it is the same phone. It is derived on the phone from ANDROID_ID and the package name (hashed) and kept apart from the sign-in data.
- Background uploads may use a `device` token, which can only upload.

## Getting news from the server

- Phone notifications (AssistantX-Android `Notices.kt`): no Google services. The app polls `GET /v1/notices` with its saved cursor on the alarm-sync timer (inexact, about every 15 minutes) and when it opens; the first run only stores the cursor.

  Channels: normal (sound), quiet (`silent`: no sound or buzz), urgent (high). Tap opens the notice's `thread_id`. Nothing pops up while the app page is on screen (it shows them itself).

  A notice with a `job_id` (a reminder, or the server's "Still to do: ..." repeat) has Snooze (`POST /v1/notices/{n}/snooze`) and Done (`POST /v1/notices/{n}/done` with `{}`). Either one that fails leaves a tap-to-retry notice.
- While the location service runs, `NoticeStream.kt` keeps `GET /v1/events` open for instant notices and `fences.changed`.
- Alarms are copied into Android's alarm clock (`Alarms.kt`); `alarm.ring` and `alarm.stopped` keep devices in step. A sync never sets a time again that already went off (the server moves the job on within 15 seconds; until then the same time would go off again at once).
- Stop and Snooze (`RingService.kt`) send `at`, the time the phone rang for, so the server keeps a Stop that came before its own ring ([Scheduler and notices](../architecture/scheduler-and-notices.md)). They go for every alarm the ring stands for: one that came while another rang took over the card. The ringing notification goes at once; the service stays until the server has answered, with one more try after 20 s for no answer, a server error or `409`.
- Phone actions are fetched with `GET /v1/phone/actions` and answered with `POST /v1/phone/actions/{id}` ([phone](../plugins/phone.md)). `screenshot` answers with `{"ok":true,"image":"<base64 JPEG>","mime":"image/jpeg","width":w,"height":h}` after the user's yes ([Look at the screen](app-structure.md#look-at-the-screen)). While the voice card waits for a turn and the event stream is not open, it fetches phone actions every 2 s.
- Battery: the events stream keep-alive is 55 s (was 15 s); the phone's 15-minute check is a re-arming `setAndAllowWhileIdle` alarm (the old inexact repeating alarm was put off for hours in Doze); location slows to 15 minutes after three points within 150 m.

## Finding the server (connect screen)

The page calls `NA.scanLan()` and gets `window.__lanFound(json)` for each server and `window.__lanDone()` at the end. The work is in `LanScan.kt`; the rules are pure functions in `ScanPlan.kt` (unit tested in `ScanPlanTest`). A server counts only if `GET /v1/health` answers JSON with `"name": "AssistX"`. The found JSON has `base`, `host`, `version`, `setup`, plus `name` (the host's short label) and `via` (`wifi` or `tailscale`).

| Path | When | What is tried | Timeouts (connect / read) |
|---|---|---|---|
| Wi-Fi or Ethernet | A non-VPN Wi-Fi or Ethernet network has a private address | The /24 around the phone, port 8790 | 0.6 s / 1.5 s |
| Tailscale | A VPN network has an address in 100.64/10 | Servers the app connected to before (the current one and up to 8 saved), then common names (`assistx`, `server`, `nas` ...) under the tailnet's own `*.ts.net` domain from the VPN's DNS search list | 4 s / 4 s (the first packets may go through a relay) |

- **Why no sweep on Tailscale.** The range holds about four million addresses, and the app has no Tailscale API key (and no Tailscale app shares its peer list). So it tries a short list. If the server has another name, type it once: the app remembers it (`LanScan.remember`, called by `saveConfig`) and tries it first next time.
- **The server must accept the Host.** The probe sends `Host: <address or name>:8790`. List that address or MagicDNS name in `AGENT_ALLOWED_HOSTS`, or the server answers 403 and the scan sees nothing. This holds on Wi-Fi too.
- **Plain http stays private.** `http` goes only to home LAN (10/8, 172.16/12, 192.168/16), link-local and Tailscale addresses. A name gets plain http only if it ends in `.ts.net` or `.local` and every address it resolves to is private (IPv4, or IPv6 unique-local and link-local). A remembered `https` address is probed over https.
- **Bounds.** One scan runs on demand (no timer), at most 24 probes at once and 20 s in total. A new `scanLan()` replaces a running scan. Leaving the screen (`onPause`) cancels it and sends `__lanDone()`, so the page shows "Scan again" instead of waiting.
- **Both at once.** With Wi-Fi and Tailscale up, both paths run in the same pool, Tailscale first. The page drops repeats by `base`.
- **Battery.** A scan is a short burst of small requests, started by the user. It starts no service and no alarm ([Android battery](../quality/android-battery.md)).

## What the phone sends

| Route | Sent by | Page |
|---|---|---|
| `POST /v1/location/points` | `LocationService` | [Location](../architecture/location.md) |
| `POST /v1/location/transitions`, `GET /v1/location/fences` | `Fences` | [Location](../architecture/location.md) |
| `POST /v1/ambient/chunks` | `CaptureService` | [Phone capture](../architecture/phone-capture.md) |
| `POST /v1/health/days` | `HealthSync` | [health](../plugins/health.md) |
| `POST /v1/detected` | `Detect` | [Location](../architecture/location.md), Noticing |
| `POST /v1/automations/notify`, `GET /v1/automations/watch` | `NotifyListener` | [Scheduler and notices](../architecture/scheduler-and-notices.md) |
| `POST /v1/signals` | `Woke` | [Mind](../architecture/mind.md) |
| `POST /v1/calendar/phone`, `DELETE /v1/calendar/phone` | `CalendarSync` | [App structure](app-structure.md) |
| `POST /v1/notices/{n}/done`, `/snooze`, `/feedback` | `NoticeAction` (in `Notices.kt`) | this page |
| `GET /v1/app/version`, `GET /v1/app/apk` | `Updater` | [Updates](updates-and-release.md) |
| `POST /v1/threads/{id}/messages {live}`, `GET,POST /v1/speech` | `AssistActivity` | [Voice](../architecture/voice.md) |

## Which screen calls which route

`examples/dummy-client/index.html` is an optional reference client: the app's screens, shown by the Android app. It only calls the API; delete it and the backend still works. Layout rules are in [Screens](../design/screens.md). Use it to see which API call each screen needs:

| Screen | Calls |
|---|---|
| Home: today's overview and upcoming | `GET /v1/jobs` (reminders; done today vs due today, next three) |
| Home: noticed | `GET /v1/ambient/picks?status=pending`, `GET /v1/approvals?status=pending`, `GET /v1/memory` (entries under 0.5 confidence) |
| Home: phone capture | `GET /v1/ambient/status`, `POST /v1/ambient/pause`, `/resume` |
| Assistant | `POST /v1/threads`, `POST /v1/threads/{id}/messages`, `GET /v1/threads/{id}/events` (SSE: `message.delta`, `message.done`, `tool.*`, `turn.*`), `POST /v1/threads/{id}/cancel`, `GET /v1/threads/{id}/messages` |
| Settings: Privacy | `GET/PATCH /v1/ambient/settings`, `DELETE /v1/ambient/chunks`, `POST /v1/ambient/process` |
| Settings: Memory | `GET /v1/memory/folders`, `GET /v1/memory`, `PATCH/DELETE /v1/memory/{id}`, `POST /v1/memory/folders` |
| Settings: Skills | `GET /v1/plugins`, `PATCH /v1/config` (per-tool `auto`, `ask`, `never`) |
| Settings: Intelligence | `GET /v1/config`, `POST /v1/dreaming/run`, `GET /v1/dreaming/runs` |
| Settings: Automation | `GET /v1/jobs`, `DELETE /v1/jobs/{id}`, `GET /v1/actions`, `POST /v1/actions/{id}/undo` |
| Settings: Devices | `GET/POST /v1/tokens`, `DELETE /v1/tokens/{id}` |

> Code check: the page now has four tabs (Home, Plan, Assistant, Settings), not three.
