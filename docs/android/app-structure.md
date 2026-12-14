---
title: App structure
description: The files, screens, permissions and sounds of the Android app.
order: 1
---

# App structure

Code is in `android/app/src/main/java/app/assistant/`. The app is two things: the WebView page (most screens) and native Kotlin screens and services. It uses no Google services.

## Files

| File | Job |
|---|---|
| `MainActivity.kt` | Hosts the page (`assets/index.html`) in a full-screen WebView. Gives it native things through `NativeApp` (57 bridge methods): server address and token, microphone, dictation, listening, vibration, dialogs, Back, the lock-screen unlock check. Shows a rescue dialog if the page does not call `pageReady()` within 8 s. |
| `AssistActivity.kt` | The voice card (hold home or power, wake word, or from the app). Buzzes with `Haptics`; hides itself while a screenshot is taken. |
| `Haptics.kt` | The app's buzzes and their rules (the Vibration switch, screen on, no call, touch feedback, Do Not Disturb, 100 ms between weak ones). Used by the page (`haptic`) and the voice card. |
| `DeviceId.kt` | This phone's own id (`deviceUid`): 32 hex, kept in its own `install` prefs, so signing out never changes it. |
| `CalendarSync.kt / CalendarPayload.kt` | Reads the phone's own calendars and sends the next two weeks to the server. The cutting and send rules are pure (`CalendarPayloadTest`). |
| `ScreenShot.kt / ScreenCaptureActivity.kt / ScreenCaptureService.kt` | The `screenshot` phone action: Android's screen-share prompt, then one frame as JPEG. |
| `ImageFit.kt` | Pure picture math: size caps and the row padding of screen frames (`ImageFitTest`). |
| `SharedImage.kt` | A photo shared to the app, made into a small JPEG for the page. |
| `RingActivity.kt / RingService.kt` | Full-screen ringing card over the lock screen; the ring sound, louder over time, with vibration. |
| `Alarms.kt` | Copies coming alarms and reminders into Android's alarm clock, so they ring with the app closed or offline. Syncs on open, after each turn, every 15 minutes, after a restart, and when one fires. |
| `Notices.kt` | Assistant notices as phone notifications (normal, quiet, urgent channels). |
| `NoticeStream.kt` | One held-open `GET /v1/events` connection while location runs, for instant notices and fence changes. |
| `CaptureService.kt` | Listening: speech to text on the phone, uploads text chunks. See [Phone capture](../architecture/phone-capture.md). |
| `PlaceWatch.kt` | Listening is place by place: asks the server where the phone is after each location upload. |
| `WakeService.kt` | Listens for the wake word; opens the voice card. |
| `Speech.kt` | Speech to text on the phone. Audio never leaves the phone. |
| `LocationService.kt` | Location points every ~5 minutes. See [Location](../architecture/location.md). |
| `Fences.kt` | Android's own proximity alerts for place reminders (no Google services). |
| `HealthSync.kt` | Daily totals from Health Connect, one row per day to the server. |
| `Detect.kt` | Finds parcels, bills and plans in notifications on the phone; sends only small items. |
| `NotifyListener.kt` | Forwards notifications of watched apps so automations can start on them. |
| `PhoneActions.kt` | Runs the `phone` plugin's actions: dialer, text, open app, timer, alarm, directions. Hands `screenshot` to `ScreenShot`. |
| `PhotoText.kt` | Reads text in photos on the phone (bundled ML Kit). |
| `Woke.kt` | Tells the server the user woke up, once a day, for the morning brief. |
| `Unlock.kt` | Remembered phone: unlocks the account after a server restart. `ensure(force = true)` skips its 4 s share right after the lock-screen check. |
| `Vault.kt` | Keeps the token encrypted with a Keystore key. |
| `Updater.kt / InstallResult.kt / Replaced.kt` | Self-update from your server. |
| `Sfx.kt` | Short sound effects. |
| `Tiles.kt` | Quick settings tiles (Chat, Talk). |
| `VoiceGlow.kt` | The edge glow of the voice screen. |

## The page

The page is one self-contained HTML file: `server/examples/dummy-client/index.html`, copied into `android/app/src/main/assets/index.html`. Today it has four tabs:

Today (`home`), Plan (Calendar, Alarms, Lists), Assistant (chat) and Settings (four groups of rows, plus Noticing and Developer with developer mode on; the rest are found by search). The docs call the last two Chat and You; the view ids are the same ([Screens](../design/screens.md)).

**First run, in order.** Choose your server (recent, found nearby with a Wi-Fi or Tailscale badge, or type an address; the app and the desktop app both scan) → Sign in ("Welcome back") or Create your account → the recovery key (new accounts only, shown once) → Permissions (the app only, skippable). The step bar has three marks: Server, Account, Permissions. There is no Server Access Code step. While these screens show, the page behind them is `inert` and `aria-hidden`. After the first sign-in the tour is offered once: five full-screen picture cards (Today, Talk to the assistant, Plan, It remembers, Make it yours), skippable on every card but the last, and run again from Settings, Appearance. Plain `http://` is only requested inside a private network (home Wi-Fi, Tailscale, this phone); anywhere else the page asks for `https://` before it sends anything. The page shows one display name (`botName`, default "Assistant"), not the product name.

The server's rules call it a reference client: the backend never depends on it.

## Bridge contract (frozen)

The page and the app talk through these names. Renaming one breaks the app silently. Change both sides in the same release. Safety for each call: [Safety rules](../security/safety-rules.md#android).

**Page to app** (`NativeApp.*`, also `NA.*`): 57 methods in `MainActivity.Bridge`.

`alarmStatus` `calendarState` `calendarSync` `captureState` `checkUpdate` `clearConfig` `confirmUnlock` `deviceUid` `forgetDevice` `getConfig` `googleHomeConnect` `googleHomeState` `googleHomeSync` `haptic` `hasDictation` `healthState` `holdEnd` `holdStart` `installUpdate`
`locationState` `notifyApps` `notifyState` `openAlarmSettings` `openAssistantSettings` `openNotifySettings` `openOverlaySettings` `openUrl` `pageReady` `phoneActions` `postNotice` `readPhoto`
`saveConfig` `saveDevice` `scanLan` `setAutoUpdate` `setCapture` `setDevMode` `setHaptics` `setHealth` `setLocation` `setSfx` `setSpeech` `setTheme` `setWake` `setupFix` `setupState` `sfx`
`sfxEnabled` `shareText` `syncAlarms` `syncHealth` `syncNotify` `takeOauth` `talk` `unlockNow` `updateInfo` `voiceState`

The page must also work in a plain browser with no `NativeApp`. Check a method exists before calling it.

Added in this release (the page side must check each one exists first):

| Method | Returns | What it does |
|---|---|---|
| `deviceUid(): String` | 32 lowercase hex | This phone's id: the first 32 hex of SHA-256(`assistx-device-uid:v1:` + ANDROID_ID + `:` + package), or 16 random bytes when ANDROID_ID is missing or `9774d56d682e549c`. Kept in the `install` prefs file, so `clearConfig` and `forgetDevice` never clear it. Not a secret. |
| `confirmUnlock(): Boolean` | `true` when the check is shown | For when `unlockNow()` fails because the remembered key needs a recent phone unlock. Shows the phone's own check (strong fingerprint or face, or the screen lock; no CryptoObject, so a pass refreshes the time-bound keystore key), then runs `Unlock.ensure(force = true)` and calls `window.__unlockDone(ok)`. `false`, and no callback, when there is no remembered key, no secure screen lock, or the app is not in front: then the page asks for sign-in as before. |
| `calendarSync(on: Boolean)` | | The Calendar switch. On asks for `READ_CALENDAR` if needed (refused: off again, with `error` set) and sends at once. Off sends one `DELETE /v1/calendar/phone`. Stored as the `cal_sync` pref. Calls `__calendarChanged` when done. |
| `calendarState(): String` | JSON text | `{"on":bool,"granted":bool,"count":int,"last_sync":"ISO or empty","error":"text or empty"}`. `count` is what the server said it stored. |

**`pageReady`:** the page calls it at the end, after `init()` has started. If it does not come within 8 s, the app shows the rescue dialog. `__ready` is different: the page sets it, and the app reads it.

**App to page** (`window.__*`, called by `MainActivity`): `__open` `__ready` `__captureChanged` `__updateChanged` `__locationChanged` `__voiceChanged` `__healthChanged` `__googleHomeChanged` `__dictation` `__dictationState` `__oauthCheck` `__shared` `__photoText` `__setupChanged` `__unlockDone` `__calendarChanged` `__sharedImage`. Page-only, free to change: `__acct` `__lost`.

- `__unlockDone(ok)`: `ok` is a boolean, the answer to `confirmUnlock()`. `false` on cancel, a failed check, or a server that still says no.
- `__calendarChanged(json)`: one string argument, the same JSON text `calendarState()` returns (parse it with `JSON.parse`). Called after the switch changes and after a sync that sent, removed or failed.
- `__sharedImage(json)`: for a photo shared to the app, called only when the page defines it as a function (checked with `typeof window.__sharedImage === 'function'`), and once `cfg.tok` is set. One string argument, JSON text: `{"data":"<base64 JPEG, no data: prefix, long side <= 1600 px, quality 85>","mime":"image/jpeg","text":"<text read on the phone, or empty>","name":"<file name, or empty>"}`. Without it, the old `__shared("photo", text)` runs. The camera button still uses `__photoText(text)`.

**Open names** (`window.__open(name)`, allowed list `OPEN_VIEWS` in `MainActivity`, shortcuts in `res/xml/shortcuts.xml`): `calendar` `alarms` `new-event` `new-alarm` `new-chat`. `lists` works in the page only; add it to `OPEN_VIEWS` before a shortcut uses it.

**Memory and updates** (`localStorage`). Renaming one resets a choice or loses data: `botName` `lang` `lastUser` `noticeCursor` `oauth.provider` `opt.*` `outbox` `planTab` `servers` (recent server addresses only, never a token) `setupSkipped` `startView` `theme` `thread` `titles` `weakUntil` `tourAsked` `tourDone` `seenCode`. Chat titles are also saved on the server so they match on every device; the local copy keeps the list fast. `planTab` gains `task`; `cal`, `alarm`, `list` stay valid.

**One file.** The page is one HTML file with one main `<script>` block and a tiny theme boot script in the head. The release script copies that one file and checks the main block parses. Splitting it breaks both.

**Tests.** `server/tests/page.rs` checks the page and the Android copy stay identical, the script has no dynamic code or unsafe links, the token stays out of `localStorage`, and every bridge call is in the frozen list. `android/app/src/test/` has the Kotlin tests for `Safety`, `ScanPlan`, `DeviceIdMath`, `CalendarPayload` and `ImageFit` (pure functions only, no Android classes). The page test runs with `cargo test -j1 --test page` on the server; the Android tests run with `./gradlew testDebugUnitTest` in an Android build checkout.

## Native colours

Native screens use the [token](../design/tokens.md) names in `res/values/colors.xml` and `res/values-night/colors.xml`: `page`, `card`, `line`, `text`, `mute`, `ink`, `on_ink`, `ok`, `warn`, `bad` (today only `page` and `icon_bg` exist). `MainActivity` takes the window colour from `page`. The ringing and voice screens stay dark on purpose, but take `bad`, `text` and `mute` from the dark set.

Design rules for the page and native screens belong to [Design](../design/README.md).

## What the app does on the phone

- **Full screen:** the status and navigation bars are hidden (swipe from the edge to show them). The page keeps clear of the camera cutout and the keyboard.
- **Microphone:** the first launch explains and asks for the microphone (and notifications, which Android needs for the listening notice). Dictation turns speech into text in the message box. Speech is recognised on the phone when the phone has an on-device model; otherwise the phone's own speech service is used, and that may use the network. The server only ever gets text.
- **Listen on this phone** (Settings, Privacy; also on Home): a foreground service (`CaptureService`) listens, turns speech into text, and uploads chunks to `POST /v1/ambient/chunks` every 15 seconds. It shows a notification with a Stop button.

  Turning it on shows a plain warning about recording laws once. It cannot yet tell whose voice it hears, so every chunk is sent as speaker `unknown` (outside trust) and nothing becomes memory until you keep it.
- **Vibration:** taps, tab changes, sending, and the assistant's answer as it arrives (a light tick while text streams, a double buzz when it finishes, a long one on an error). Off under Settings, General.

  The voice card uses the same switch and rules (`Haptics.kt`): a short confirm when the wake word opens it, a tick when the microphone opens, a click when your words are sent, a soft low tick about every 1.4 s while it thinks (it stops on the answer, an error, closing, or after 45 s), attention when it asks for a yes or a tap, confirm when the answer comes, reject on an error. The heartbeat rides on the existing thinking loop: no wake lock, no service, and no timer at all when Vibration is off.
- **Unlock after a server restart:** if the remembered key cannot open (the phone was last unlocked with Smart Lock or a weak face unlock, or long ago), the page can call `confirmUnlock()` instead of signing you out. The phone's own check opens the key again for 15 minutes.
- **Calendars on the phone** (`CalendarSync`, off by default): reads `CalendarContract.Instances` from visible calendars, a day back to two weeks ahead, without cancelled or declined entries. Each entry sends only `uid` (`<EVENT_ID>:<BEGIN>`), `title` (200 chars), `begin`, `end`, `all_day`, `location` (200), `calendar` (the calendar's name, 60); never descriptions, attendees or account emails. At most 600, soonest first. It runs when the app comes to the front and on the existing 15-minute alarm sync, and sends only when the entries' hash changed or 6 hours passed (15 minutes' wait after a failure). Battery: no alarm, wake lock or service of its own.
- **Look at the screen** (the `screenshot` phone action): Android's screen-share prompt every time, then one frame. See below.
- **Shared photos:** text in the photo is read on the phone as before. A page that defines `__sharedImage` also gets the photo as a small JPEG.
- **Reminder notices:** Done sends `POST /v1/notices/{n}/done`, so the server stops its "Still to do: ..." repeats; a failed send leaves a tap-to-retry notice. Repeats carry a `job_id`, so they get the same Snooze and Done buttons.

## Look at the screen

The server queues the phone action `screenshot` (args `{"reason": "..."}`). `PhoneActions` hands it to `ScreenShot` and goes on, so a prompt that waits for the user never holds up a timer or a call.

1. The voice card is in front: it hides its content (the window is see-through, the activity stays) and opens `ScreenCaptureActivity` in its own task. Another screen of ours is in front: the same activity opens in a new task. Nothing of ours is in front: a high-priority notification, "Your assistant wants to see your screen. Tap to share it.", opens it on tap.
2. `ScreenCaptureActivity` (see-through, no animation, not in Recents) shows `createScreenCaptureIntent()` (the whole screen, `createConfigForDefaultDisplay()` on Android 14 and up). A no closes it with `{"ok":false,"error":"The screen was not shared."}`.
3. A yes starts `ScreenCaptureService` (foreground, type `mediaProjection`, a silent notice). It registers the projection callback before `createVirtualDisplay`, mirrors into an RGBA `ImageReader` at most 1280 px on the long side, waits 400 ms (the prompt is gone), takes the newest frame, stops the share and itself, and encodes a JPEG at quality 80. Row padding is cut off (`ImageFit.crop`).
4. The answer goes to `POST /v1/phone/actions/{id}`: `{"ok":true,"image":"<base64>","mime":"image/jpeg","width":w,"height":h}` or `{"ok":false,"error":"..."}`. The voice card comes back in its thinking state. After 55 s without a share it answers no (the server waits 60 s).

While the voice card waits for a turn and the event stream (`NoticeStream`) is not open, it fetches waiting phone actions every 2 s, so the request reaches the phone quickly.

**Why this service is allowed under the [battery rules](../quality/android-battery.md).** Rule 1 says no new services. This one is required by Android: a screen share must be held by a foreground service of type `mediaProjection`. It starts only after the user said yes in Android's prompt, takes one frame, and stops itself within about a second (a hard stop after 10 s). It holds no wake lock, sets no alarm and leaves nothing running; with no request it never starts.

## Permissions

From `AndroidManifest.xml`:

- Internet, notifications, microphone, camera, vibration.
- Contacts (names to numbers for calls and texts).
- Calendar, read only (`READ_CALENDAR`, asked when the Calendar switch is turned on).
- Fine, coarse and background location.
- Foreground services (location, microphone, media, media projection for the one-frame screenshot).
- Exact alarms and full-screen alarms, boot completed.
- Install packages (self-update), battery optimisation opt-out, draw over apps.
- Health Connect reads: steps, sleep, heart rate, resting heart rate, weight, exercise, distance, calories, floors, hydration.

It is a share target (text and images) and can be the phone's assistant app.

## Sound effects

The mp3 files in `SOUND EFFECTS/` are copied into the Android app (`res/raw`, lower-case names) and played by the phone:

| File | Where it plays |
|---|---|
| `Response:send.mp3` | You send a message in the chat |
| `Error.mp3` | A turn fails, or a message could not be sent |
| `aproval check.mp3` | The assistant asks for a yes (an approval card appears) |
| `LiveModeStart.mp3` / `LiveModeEnd.mp3` | The voice screen opens / closes |
| `Live Loop.mp3` | A soft loop on the voice screen while it works on the answer (never while listening, so the microphone does not hear it) |
| `Notifcation Freindly.mp3` | The sound of normal notices and quiet reminders (a new notification channel, because Android fixes a channel's sound when it is made) |
| `ALARM REPEAT.mp3` | The ring sound of an alarm whose sound is `default` (it loops until stopped) |

They are silent when the phone is on silent or vibrate. One switch, Settings > General > Sound effects. To change a sound, replace the file in the folder and run `assistantx-app-release` (copy it to the same name under `android/app/src/main/res/raw/`).
