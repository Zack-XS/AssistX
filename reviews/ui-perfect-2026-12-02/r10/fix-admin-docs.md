# R10 fix: admin drawer and docs minors

Branch `conductor/ui-perfect-2026-12-02`. Local commit only, not pushed.

## Fixed

| ID | Where | Change |
|---|---|---|
| AD-9 | `server/web/admin.html:154,155,158-162,164-166` | Drawer title, `.kv b`, phone label and danger text wrap anywhere. `.drawer .db` hides sideways overflow, children get `min-width:0`. Action buttons wrap and shrink. `.actions` is one column under 400px. |
| AD-10 | `admin.html:78` | Side bar admin name wraps. |
| AD-11 | `admin.html:638-642` | A modal locks page scroll. Closing it keeps the lock if the drawer is still open. |
| AD-12 | `admin.html:161` | Drawer buttons are 40px tall above 760px. The phone 44px rule is kept. |
| (extra) | `admin.html:172,173` | Modal title and text wrap, so a long name in a confirm box fits. |
| DR-3 | `docs-site/src/theme.rs:470` | Under 840px, table links and home footer links are at least 44px wide. |
| DR-4 | `theme.rs:304-307` | Roadmap `summary` toggles are 44px tall (flex, 6px gap). |
| DR-5 | `theme.rs:120` | Sidebar section title links get 4px padding with matching negative margin. |
| DR-6 | `theme.rs:84` | Focused skip link is 44px tall. |

## Skipped

- AD-13 (break names at `-` `_` `.`): optional nit. Arbitrary breaks keep every name in view, so I left it.

## Verified (AssistX server only, scratch deleted)

- `docs-site`: `cargo test -j1` 32 passed, `cargo build --release` ok, `build` wrote 107 pages (`check` ran on a partial copy first, then the build passed on the full copy).
- Playwright with system Chrome, light and dark at 320, 390, 840, 1100, mocked admin API, 40-char names: 118 PASS.
  - Drawer: no sideways scroll, every child inside the panel, title left of the close button, buttons at least 40px (44px on phones).
  - Modal over the drawer: no overflow, body stays locked after the modal closes. Modal alone locks scroll.
  - Side bar name does not reach the sign-out button.
  - Accounts, Overview, Activity: no page scroll. Phone menu tap path, resize reset, phone 44px target sweep on six docs pages all pass.
- Remaining script FAILs are old checker issues, not page faults: stat icon size expects 18 (icons are 14 by design), skip-link test after focus moved, programmatic scroll in the lock test, and 840/1100 sweeps that list `.anchor` links and inline roadmap links (inline text links, pointer-fine).
- A scratch copy and `~/ui-r9-rate` were removed with Python `shutil.rmtree`. No server left running. A Chrome from another job (profile-light-820) is still running; I did not touch it.

Not tested: screen reader, Safari, real touch, print, forced colours, live admin data.
