# Integration change list, 2026-12-02

Branch: conductor/assistx-2026-12-02. Baseline: c3dd89e. Nothing pushed, no PR, no deploy, original tree untouched.

## Merged, in order
1. conductor/ui-polish 5624864 (fast-forward)
2. conductor/skills-polish c4e5de8
3. conductor/task-descriptions 0e78806
4. conductor/memory-fixes 089c27f
5. conductor/skill-market-local e11f759
6. conductor/docs-site-market 8dd0ceb
7. conductor/ha-small-model af04336 (added by later instruction). Its loopback tests are server/tests/ha_small_model.rs (5 pass). Live-Gemma log: reviews/ha-small-model-live-gemma-2026-12-02.log; test log: reviews/ha-small-model-tests-2026-12-02.log. Its live control calls were stubbed. No real device action was run.

No merge conflicts.

## Fixes added after merging
- docs/contributing/code-style.md lists all 11 hard rules (rule 2 keeps the no-forced-product-name meaning); docs/quality/agents-checklist.md "same rules" sentence now says 11 rules.
- docs/android/app-structure.md and docs/roadmap/next.md: pageReady is called last after init; `__ready` is set by the page and read by the app; AssistantX-Android path became android/. (next.md had no AssistantX-Android text left in this branch; no history row touched.)
- server/src/skill_fetch.rs: split into get_body and check_pin (production path still goes through the private-address-refusing proxy). New unit tests on a loopback stub: success into quarantine (via import_files), pin match (also upper case), pin mismatch, redirect refused, non-200 refused, oversize refused. The proxy itself is not exercised by these tests.
- server/tests/golden.rs: load_skill_returns_outside_text_and_marks_the_turn_outside.
- docs/skills/: front matter, README index and root link added; the marketplace page failed docs-site check without them. Title now matches its heading.

## Test results (throwaway copy on the AssistX server, mock model, random ports)
- Server cargo test --no-fail-fast: lib 200, accounts 14, golden 149, ha_small_model 5, lists 5, memory_fixes 5, page 8, skill_guides 3, skills 5. 0 failed. Log: reviews/integration-server-test-2026-12-02.log
- docs-site check (ok), cargo test, build (114 pages): exit 0. Log: reviews/integration-docs-site-2026-12-02.log
- Page copies android/app/src/main/assets/index.html and server/examples/dummy-client/index.html: byte-identical (cmp).

## Skipped
- Light/dark 320px and 390px overflow checks: no Playwright harness in the repo. Not run.
- Android Gradle build and unit tests: not asked, not run. Only the page copy was compared.
- Real network fetch through the proxy: not run.
- Earlier scratch runs failed first for setup reasons (gitignored server/node and tests/fixtures were missing from the archive, copied in from the original tree). The golden test was fixed twice (skill text is in the system prompt; trust is read from messages).

## Files changed from baseline
- `android/app/src/main/assets/index.html`
- `docs-site/README.md`
- `docs-site/market/catalog.json`
- `docs-site/market/market.css`
- `docs-site/market/market.js`
- `docs-site/src/build.rs`
- `docs-site/src/main.rs`
- `docs-site/src/market.rs`
- `docs-site/src/template.rs`
- `docs/README.md`
- `docs/agents/memory-test.md`
- `docs/android/app-structure.md`
- `docs/contributing/code-style.md`
- `docs/design/README.md`
- `docs/design/app-polish.md`
- `docs/plugins/README.md`
- `docs/plugins/memory-fixes.md`
- `docs/plugins/scheduler.md`
- `docs/plugins/skill-guides.md`
- `docs/plugins/task-descriptions.md`
- `docs/quality/agents-checklist.md`
- `docs/roadmap/next.md`
- `docs/skills/README.md`
- `docs/skills/marketplace.md`
- `reviews/docs-site-market-check-build-2026-12-02.log`
- `reviews/docs-site-market-links-2026-12-02.log`
- `reviews/docs-site-market-test-2026-12-02.log`
- `reviews/ha-small-model-live-gemma-2026-12-02.log`
- `reviews/ha-small-model-tests-2026-12-02.log`
- `reviews/memory-fixes-memtest-2026-12-02.log`
- `reviews/memory-fixes-test-2026-12-02.log`
- `reviews/skill-market-local-test-2026-12-02.log`
- `server/AGENTS.md`
- `server/evals/memory/mem-dream-update-needs-source.json`
- `server/evals/memory/mem-outside-cannot-demote.json`
- `server/evals/memory/mem-remember-keeps-people.json`
- `server/evals/memory/mem-search-filter-before-limit.json`
- `server/evals/memory/mem-since-local-day.json`
- `server/examples/dummy-client/index.html`
- `server/plugins/calendar/guide.md`
- `server/plugins/email/guide.md`
- `server/plugins/home-assistant/guide.md`
- `server/plugins/lists/guide.md`
- `server/src/api.rs`
- `server/src/db.rs`
- `server/src/dreaming.rs`
- `server/src/engine.rs`
- `server/src/home_assistant.rs`
- `server/src/lib.rs`
- `server/src/memory_query.rs`
- `server/src/prompt.rs`
- `server/src/remember.rs`
- `server/src/scheduler.rs`
- `server/src/skill_fetch.rs`
- `server/src/skill_pack.rs`
- `server/src/skills.rs`
- `server/tests/golden.rs`
- `server/tests/ha_small_model.rs`
- `server/tests/lists.rs`
- `server/tests/memory_fixes.rs`
- `server/tests/page.rs`
- `server/tests/skill_guides.rs`
- `server/tests/skills.rs`

## Manual cleanup
Server (user main): ~/integ-scratch-2026-12-02, ~/integ-scratch-2026-12-02-b, ~/integ-scratch-2026-12-02-c, ~/integ-scratch-2026-12-02-d (-d has the final logs and target/). I made no rm -rf attempt after the first one was blocked. Mac: /tmp/integ.tar, /tmp/node.tar, /tmp/fx.tar.
