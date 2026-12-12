---
title: google-home
description: Supported lights, outlets and sensors from Google Home, through the Android Home APIs connector.
order: 6
---

# google-home

The `google-home` skill lists and reads supported devices in a Google Home and controls on/off and brightness. Google credentials and permission stay in Google Play services on the Android phone. The server stores only a checked device snapshot and exact queued actions.

## Why the phone is required

Google's general [Home APIs](https://developers.home.google.com/apis/android/device) are an Android/iOS SDK, not a server REST API. The Android SDK is currently an open beta distributed through a signed-in download and Maven Local rather than Google's public Maven repository. The app therefore builds normally without it and reports **SDK not installed**. A Google Home-enabled release adds the downloaded SDK with `-PgoogleHomeSdk=true`.

Google documents that commands complete after the API returns a device response and may throw actionable errors; AssistX reports those errors rather than assuming a command worked. See [control devices](https://developers.home.google.com/apis/android/device/control).

Content from Google documentation was rephrased for licensing compliance.

## Supported in this release

- Device discovery and cached status for supported lights, outlets, switches, contact/occupancy/on-off sensors.
- On, off, toggle, and brightness from 0 to 100.
- Device and action allow/block lists, enforced in the Rust core.
- Multiple homes and room names in the device snapshot.
- Offline state is kept separate from off.

Locks, cameras, doorbells, thermostats and security devices are intentionally read-only or omitted from control. Google Home automations and device commissioning are not part of this release.

## Build setup

1. Sign in to Google Home Developers and follow Google's [Android SDK setup](https://developers.home.google.com/apis/android/sdk). Download/install `play-services-home` and `play-services-home-types` version `17.12.0` into Maven Local (`~/.m2/repository`). The artifacts are proprietary and are never committed. The Gradle build detects that exact Maven Local directory automatically; `-PgoogleHomeSdk=true` can also enable it explicitly.
2. In Google Cloud, create an Android OAuth client for package `app.assistant` and add the SHA-1 of the signing certificate used for the APK. Add the Google account as a test user. Google's [OAuth guide](https://developers.home.google.com/apis/android/oauth) explains the certificate and consent-screen steps.
3. Use the standard `home.platform.selected.devices` permission. The connector sets `HOME_PLATFORM_SCOPE_VERSION_1`; it does not request the partner-only v2 scope.
4. Build with `./gradlew -PgoogleHomeSdk=true assembleRelease`. For the server release helper, add that property after installing the SDK in the build user's Maven Local repository.
5. Open Settings, Skills, Google Home in the Android app. Tap **Connect Google Home**, choose a home, then **Sync devices**.

An unverified OAuth app is limited by Google to test users (currently up to 100). Google's docs also state that production registration is not yet available. This is suitable for this self-hosted installation but should not be presented as a generally published Google Home integration.

## Tools

| Tool | Safety | What it does |
|---|---|---|
| `devices` | auto/read | Lists the checked server cache. |
| `status` | auto/read | Resolves one device by id, exact room/name or unambiguous name. |
| `sync` | auto/read | Asks the connected Android phone for a fresh snapshot. |
| `control` | asks | Sends an exact id/action to the phone and waits for Google Home's result. |

## Access rules

Owner routes:

- `GET /v1/google-home`: connection/cache status and access rules.
- `PATCH /v1/google-home`: `device_mode` / `action_mode` (`off`, `allow`, `block`) and selected ids/actions.
- `GET /v1/google-home/devices`: filtered cached devices (owner or client).
- `POST /v1/google-home/devices`: replace the checked snapshot (owner or client).

The phone result is checked again in Rust: at most 500 devices, safe ids, capped names, known capability names and booleans. A phone cannot return arbitrary JSON into a model prompt or database.
