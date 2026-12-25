---
title: Speakers
description: Wake music on a speaker at home, and the morning brief read out after the alarm.
order: 9
---

# Speakers

A Google Cast speaker at home (a Google Nest, a Google Home, a Chromecast with audio, or a speaker group) can wake you up. When a morning alarm rings, the speaker plays your wake music. It starts soft and gets louder over 30 seconds, like the phone. When you stop the alarm, the music stops and the speaker reads your [morning brief](mind.md#morning-brief) in Google's voice.

The phone still rings as before, so an alarm works even when the speaker is off. Code: `src/cast.rs` (the Cast protocol) and `src/speakers.rs` (settings, the worker, the hooks). Page: Settings, Devices, Speakers.

## What happens

| When | What the speaker does |
|---|---|
| A morning alarm rings on the server (due 03:00 to 12:00 local, the same window as a wake) | Plays the wake music on repeat: volume at a third, then up to the chosen volume in 10 steps over 30 seconds |
| The alarm is stopped, snoozed or missed (`alarm.stopped`) | Stops the music, but only the player session it started (if you cast something else since, it is left alone) |
| The first Stop of a morning (`POST /v1/alarms/dismiss`, also an early Stop from the phone) | Reads the brief: the one sent today, or the one this Stop starts. A brief that takes more than 15 minutes to arrive is not read |
| Two alarms ring at once | One music for both; it stops when both have ended |
| Music has played longer than an alarm rings (10 minutes, plus a minute) | Stops it anyway |

Only `alarm` jobs play music, never reminders. Afternoon alarms (12:00 to 03:00) do not play on the speaker. The brief is read once a day (`speakers.read_day`), and only while the morning brief is on (`GET,PATCH /v1/brief`).

All speaker work of one account runs on one worker thread, one job at a time. A Stop never overtakes the music it stops, and the brief never starts under the music. A Stop that comes while the speaker is still starting is caught when the start finishes. What plays is saved (`speakers.playing`), so a Stop after a server restart still stops it.

## Settings

```
GET   /v1/speakers          {enabled, speaker, music, volume, read_brief, voice: "google", morning: "03:00-12:00", last}
PATCH /v1/speakers          change any of: enabled, speaker, music, volume, read_brief
GET   /v1/speakers/find     {items: [{id, name, model, host, port, group}]}: speakers on the home network (about 2.5 s)
POST  /v1/speakers/test     {what: "music" | "voice" | "stop"}: play the music (stops by itself after 2 minutes), say a test line, or stop
```

- `speaker`: `{host, port?, name?, model?, id?}`. `host` is an address on the home network (`10/8`, `172.16/12`, `192.168/16`, link-local, IPv6 ULA or loopback). A public address is refused. `port` is 8009 unless it is a group.
- `music`: `{sound: "<name>"}` (one of your uploaded sounds, up to 16 MB, see [Scheduler and notices](scheduler-and-notices.md)) or `{url: "https://..."}` (a song or a radio stream the speaker fetches by itself). Built-in sounds live on the phone, so they are refused.
- `volume`: 5 to 100 (percent; default 40). The brief is read at this volume.
- `read_brief`: default `true`. `enabled` is off by default and needs a speaker.
- `last`: what the last try did, `{at, what, ok, error?}`; the page shows it.

Owner and app tokens only (a recorder or trigger token gets 403).

## How the core talks to a speaker

**Finding.** One mDNS question for `_googlecast._tcp.local`, sent from an ordinary port, so each speaker answers this server directly ("legacy unicast", RFC 6762 section 6.7). Nothing listens on port 5353, and Avahi on the server is not touched. The server must be on the same network as the speakers. If it is not, type the speaker's address instead.

**Playing.** The Cast protocol: TLS to the speaker, then small JSON messages in protobuf frames. The core starts Google's Default Media Receiver (`CC1AD845`), loads one address, and asks it to repeat. The speaker fetches the sound itself.

**Sharing a sound.** A speaker has no token. `GET /v1/cast/media/{key}` serves one shared sound under a random 128-bit key, for as long as an alarm rings (wake music) or 10 minutes (the brief), and nothing else. It answers `Range` requests. The speaker reaches it at this server's own address toward the speaker, so:

- `AGENT_BIND` must not be `127.0.0.1`: use the server's home address or `0.0.0.0`.
- With accounts on, that address must be in `AGENT_ALLOWED_HOSTS` (the front door checks every `Host`). The settings page shows the exact fix when this is wrong.

A link (`music.url`) is fetched by the speaker straight from where it points; the server never fetches it.

**The voice.** The brief is cut into parts of at most 180 characters (Google's limit is 200), each sent to Google's speech service (the voice of Google Translate, `AGENT_SPEAKER_TTS_BASE`, default `https://translate.google.com`). The parts come back as mp3 and are joined into one sound that the speaker fetches from this server. **The brief's words leave the house to be spoken.** This is the only place the core uses a voice that is not on this computer, and only when `read_brief` is on. The page says so next to the switch.

## Safety

| Risk | Control |
|---|---|
| The core is made to connect somewhere it should not | It connects only to the one speaker address the owner saved, and only to a home network address (`cast::local_address`). The model has no speaker tool |
| A speaker's certificate cannot be checked | A Cast speaker makes its own certificate, so there is nothing to check it against. The link is encrypted, not proven. Someone on the home network could pretend to be the speaker and learn a sound's key, the same reach they have over the plain HTTP the phone already uses at home |
| A shared sound is fetched by someone else | 128-bit random key, short life, at most 16 kept, one sound per key. An unknown or expired key is 404. The key is not an account token and opens nothing else |
| The brief's words reach Google | Only with `read_brief` on, stated on the page and here. The music and its link never go to Google |
| Answers from the network are odd | mDNS and Cast messages are read with length checks and a 64 KB frame cap. Names from speakers are cut to 80 characters and shown as text only |

## Logs

Audit events: `speaker.music` (`ring`, `ok` or `skipped`, `error`, `ms`), `speaker.stop` (`why`, `stopped`, `error`), `speaker.brief` (`ok`, `parts`, `chars`, `ms`, or `skipped` with why), `speaker.test`, `speaker.find` (`found`, `ms`), `speaker.settings`.

## Not done

- Spotify on the speaker. Cast speakers show up in Spotify's device list only after a Spotify app on the same network has woken them, so an alarm cannot count on it. A link or an uploaded song works every time.
- Choosing a voice other than Google's. The local voice (`AGENT_TTS_URL`) could read the brief instead; it is not wired to speakers yet.
- Per-alarm choice. Every morning alarm plays on the speaker; there is no switch per alarm.
