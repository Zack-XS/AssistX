# R12 fix: native motion and sound

All files under `android/app/src/main/java/app/assistant/`.

## Fixed

| Finding | Where | Change |
|---|---|---|
| R11-1 glow 14 layers | `VoiceGlow.kt` (`layers`, stroke width, alpha) | 3 wider overlapping strokes instead of 14 (about 1/5 of the draw calls). Same shader, same fall-off shape. |
| R11-2 reveal per frame | `AssistActivity.kt` `reveal()` | Only words from `from` to `floor(pos)` are updated. Finished words are never touched again. No invalidate once past the last word. |
| R11-3 audio focus | `Sfx.kt` `onFocus`, `startLoop` | Focus listener: LOSS and LOSS_TRANSIENT stop the loop, CAN_DUCK lowers it to 0.08, GAIN restores 0.3. |
| Glow on focus loss | `Sfx.onFocusLost`, `VoiceGlow.ducked`, `AssistActivity` | Focus loss dims the glow to 35%. The next press to talk (`burst()`) clears it. The callback is cleared in `onDestroy`. |
| R11-4 live_start early | `AssistActivity.kt` `onReadyForSpeech` | The 160 ms timer is gone. The sound plays once, when the mic is open, next to `glow.burst()`. |
| R11-5 DND claim | `MainActivity.kt` `haptic()` | Code now matches `haptics.md:20,159`: no UI buzz when the interruption filter is priority, alarms or none. Docs unchanged. |
| R11-8 (part) | `Sfx.kt` | `ids` is a `ConcurrentHashMap`. `waiting` is noted as guarded by the lock. |

## Skipped

- R11-8 stale queued sound age: not in the asked list.
- R11-9 docs rows, R11-11 phone test: docs and device, outside this item.
- 60 fps cap on the glow: 3 layers make it cheap, and a cap would need a delayed invalidate. Upgrade if a device shows jank.
- Web items R11-6, R11-7, R11-10: the web half, not mine.

## Not regressed

R12 ring announce, answer once, status once and retry code are untouched. `status()`, `retries` and the announce paths were not edited.

## Verified (AssistX server, copy of the working tree `android/`, gradle 9.6.1 `--no-daemon --offline`, ANDROID_HOME=~/Android/Sdk)

- `testDebugUnitTest`: ran (SafetyTest), no failures.
- `assembleDebug`: built, 58,532,183 bytes.
- `lintDebug`: 0 errors, 76 warnings.
- Scratch folder deleted, no gradle process left.

## Needs a device

Glow look with 3 layers (banding?), frame cost, reveal smoothness, focus loss with a call or music app, `live_start` timing, DND buzz suppression. Not run: no emulator. No new unit tests (Android framework calls only).
