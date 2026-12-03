# UI premium pass, test notes (2026-12-02)

Shots: `before/` and `after/` (phone 390x844, narrow 320x640, desktop 1280x800; light and dark; home, plan, alarms, lists, chat, settings, 3 sub pages, connect). Made by `tools/ui-shots.mjs` with a mocked API and sample data only. No real chats. The `before/` set used a thinner mock (empty lists/alarms); the `after/` set has sample data.

| Check | Result |
|---|---|
| server/tests/page.rs before (9 tests, on server) | pass (`page-tests-before.log`) |
| server/tests/page.rs after (10 tests, incl. new pageReady test; android copy parity test) | pass (`page-tests-after.log`) |
| `tools/ui-tests.mjs`: pageReady once on healthy start | pass |
| deliberate script error in init: pageReady not sent | pass |
| 320px, light and dark, home/plan/chat/settings: no sideways scroll | 8/8 pass |
| safe areas (47px top, 34px bottom): title and tab bar clear | pass |
| reduced motion: no animation over 50ms | pass |
| touch targets >= 40px on home | pass |
| docs-site cargo test (43 tests, incl. market RAW_BASE assertion) on server | pass (`docs-site-tests-after.log`) |
| private-data-check on changed/new files | no findings in new sources. Findings only in the tool's own test fixtures and an old `you@example.com` placeholder at index.html:1536 (unchanged) |

Not checked: a real phone, real WebView backdrop-filter, Android build (bridge calls unchanged; page test confirms), docs-site visual pages (CSS change is small: market cards). Docs screenshots were taken with the mock API, not a mock-model server as docs-site/README describes.
