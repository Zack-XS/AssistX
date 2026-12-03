# Deploy: intelligence-source picker (2026-12-02)

## Deployed
- Commit `63a13a9ad7ae697328a227841ae174076b7e891e`, branch `conductor/assistx-2026-12-02`, worktree `.worktrees/integration`. Nothing pushed to GitHub. No APK built or replaced. No live model settings changed.
- Only `server/` is sent, into `~/assistantx` on the server (same as `~/bin/assistantx-deploy`).

## Backup (taken before any change)
- `~/assistantx-backup-intel-20261202-175917/` on assistantx-server, mode 700, files mode 600.
  - `data.tgz`: whole `~/assistantx/data` (server.db, server.key, accounts/, app/, server.env and its .bak files), 57.6 MB.
  - `agent-core.old`: the binary that ran before.
- The older backup `~/assistantx-backup-20261202` was not touched. The new backup holds plain keys; delete it when happy.

## Build
- `cargo build --release` on the server: Finished release in 25s, no errors. No tests were run, and nothing ran against live data.
- Mistake, fixed: my first copy used the repo root, not `server/`, so the first build failed (no src/lib.rs) and the old `src prompts tests examples` folders were removed. The running service was not touched (its binary was unchanged). I deleted the stray folders I had extracted (android docs docs-site home-assistant market tools server README.md), re-sent `server/`, and the build passed.

## Restart and health
- Restarted `assistantx` at 18:00 PST. `systemctl --user is-active assistantx`: active.
- `/v1/health` on 127.0.0.1:8790: `{"accounts":true,"name":"AssistX","ok":true,"setup":false,"version":"0.1.0"}`.
- Journal after restart: "listening on http://0.0.0.0:8790 accounts: on accounts waiting or active: 2". No error or migration-failure lines.

## Picker evidence
- The server serves no web page: `/` answers 401 JSON. The picker lives in the app page (`android/app/src/main/assets/index.html`, about line 1710: radiogroup "Intelligence source"), which ships inside the APK. The APK was not rebuilt, so the installed phone app will not show the picker until a new APK is released.
- Server side is live: the new binary contains "Proton Bridge" and "Local (Smart)". The model and source routes answer 401 without sign-in, as expected.
- NOT checked: signed-in calls. No account token is stored on the server.

## Kiro routing
- `AGENT_MODEL_KIND=kiro` was already in `server.env` before this deploy (unchanged). `kiro-cli` is at `/home/main/.local/bin/kiro-cli`. So Kiro is the default model path. No chat was sent through it, so end-to-end Kiro replies are not tested.

## Rollback
1. `ssh assistantx-server`
2. `systemctl --user stop assistantx`
3. `B=~/assistantx-backup-intel-20261202-175917; cd ~/assistantx && tar -xzf $B/data.tgz`
4. `cp $B/agent-core.old ~/assistantx/target/release/agent-core`
5. `systemctl --user start assistantx`, then check `curl 127.0.0.1:8790/v1/health`.
- Source files (src, prompts, tests, examples) are not in the backup. To roll them back, redeploy `server/` from the previous commit `70d1b01`.

## Limits
- Do not run `agent-core token list` on live data.
- The picker is not visible in the phone app until the APK is rebuilt (out of scope here).

## Limitation: first-copy cleanup not proven
The first copy extracted `android docs docs-site home-assistant market tools server README.md` into `~/assistantx`, and those names were then deleted as stray. This file does not show a listing of `~/assistantx` before or after, so the review could not prove whether any of the deleted names (for example `tools`, `market`, `home-assistant`) existed before the deploy. No before/after listing is added here, because none was taken. The backup holds only `data.tgz` and the binary. The running service uses the built binary and `data/`.
