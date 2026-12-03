# Server update: Kiro tool/reply fix (2026-12-03)

## Merge
- `conductor/kiro-tool-replies` (2e292ee) merged into `conductor/assistx-2026-12-02` (was 6057606). No conflicts, both sides kept (automation fix stays).
- Merge commit: `1d33402f9e89e167a451e95666d1a39b9c46ae5d`. Local only. Not pushed to GitHub. No Android build. `.worktrees/kiro-tool-replies` untouched.
- Changed: server/src/engine.rs, server/src/kiro.rs, server/tests/golden.rs, server/tests/kiro_model.rs, one log file.

## Tests (throwaway copy ~/integ-kiro-20261202 on the AssistX server, AGENT_MODEL_KIND=mock, cargo test -j1 --no-fail-fast)
| Suite | Result |
|---|---|
| lib | 211 passed |
| accounts | 15 |
| auth_proxy | 1 |
| golden | 154 |
| ha_small_model | 6 |
| intelligence_kiro_missing | 1 |
| intelligence_source | 10 (all passed; the known parallel race did NOT appear, no rerun needed) |
| kiro_model | 10 (+1 real-Kiro test ignored by default) |
| lists | 5 |
| memory_fixes | 5 |
| page | 12 |
| skill_guides | 3 |
| skill_requests | 5 |
| skills | 6 |
Total: 444 passed, 0 failed.
Note: the copy needed the two untracked git-ignored files server/tests/fixtures/bridge-test-{cert,key}.der, copied from the main tree into the scratch copy only.

## Real Kiro check (before deploy, scratch copy, real logged-in kiro-cli, no live data)
- Automation-like prompt ("scheduled task ... without the user present", tools list_add and skill_load; "add milk and eggs to Groceries"). Result: no refusal, no "cannot load tools", no Kiro claim. Reply text None, one tool call: `list_add {"list":"Groceries","items":["milk","eggs"]}` (7.7s).
- Built-in smoke test `real_kiro_is_assistx_and_calls_tools_with_args` ("Who are you? Are you Kiro? ...") passed with --ignored: exactly one list_add call with right args, reply does not say "I'm Kiro".

## Backup (before any change)
- `~/assistantx-backup-kiro-20261202-185354/` on assistantx-server (mode 700): data.tgz (60 MB, whole data/), src.tgz (src prompts tests examples Cargo.toml Cargo.lock), agent-core.old (previous binary). Holds plain keys; delete when happy.

## Deploy
- Sent `server/` at 1d33402f9e89e167a451e95666d1a39b9c46ae5d into ~/assistantx (tracked files only; data/ and target/ untouched). `cargo build --release`: finished in 25s, no errors.
- Restarted `assistantx` 18:54 PST. `systemctl --user is-active assistantx`: active. `/v1/health`: {"accounts":true,"name":"AssistX","ok":true,"setup":false,"version":"0.1.0"}. Journal: listening on :8790, accounts waiting or active: 2, no errors.
- server.env unchanged: AGENT_MODEL_KIND=kiro, AGENT_KIRO_BIN=/home/main/.local/bin/kiro-cli.
- Scratch copy removed.

## Rollback
1. ssh assistantx-server; systemctl --user stop assistantx
2. B=~/assistantx-backup-kiro-20261202-185354; cd ~/assistantx && tar -xzf $B/data.tgz && tar -xzf $B/src.tgz
3. cp $B/agent-core.old target/release/agent-core; systemctl --user start assistantx; curl 127.0.0.1:8790/v1/health

## Limitations
- Not tested: a signed-in chat or automation on the live account (no token on server; none run to protect live data). Real Kiro was tested only in a scratch copy with the real kiro-cli login.
- Old chats may keep earlier "I'm Kiro" replies in history, which can nudge the model.
- Kiro uses Kiro credits. Android app unchanged.
