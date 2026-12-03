---
title: Using Kiro as the AssistX model
description: Run AssistX replies through kiro-cli instead of a local or mock model.
order: 50
---
# Using Kiro as the AssistX model

AssistX can ask `kiro-cli` (headless) for every model reply. Mock and local models are unchanged.

## Turn it on

1. Install Kiro CLI on the machine that runs the server, and sign in once: `kiro-cli login`
   (or set `KIRO_API_KEY` in the server's environment).
2. Set `AGENT_MODEL_KIND=kiro` and restart the server.

| Variable | Default | Meaning |
|---|---|---|
| `AGENT_MODEL_KIND` | `openai` | `kiro` selects this backend |
| `AGENT_KIRO_BIN` | `kiro-cli` | Path to the binary |
| `AGENT_KIRO_MODEL` | Kiro's default | Passed as `--model` |
| `AGENT_KIRO_TIMEOUT_SECS` | `180` | Kill the call after this long |

No credentials are stored by AssistX. `KIRO_*` variables, `PATH` and `HOME` are passed on; the rest of the environment is cleared.

## How it works

- One process per model call: `kiro-cli chat --v3 --no-interactive --trust-tools= --output-format stream-json`, prompt on stdin, run in an empty scratch folder. All Kiro built-in tools are denied.
- Calls are stateless. AssistX sends its system prompt (memory facts, skills), tool list and chat history each time, so memory and skills work as before. No Kiro session is resumed.
- Tools use a text protocol: the model answers `<tool_call>{"name":..,"args":{..}}</tool_call>`; AssistX parses it and runs the tool with its own approvals.
- Replies stream only when no tools are on offer; otherwise text is held until the call ends.

## Errors

A missing binary, a login problem, a timeout and an empty reply each give a one-line message that says what to fix.

## Known limits

- Each call starts a process; expect seconds of delay (about 1.6s model time plus startup, measured once).
- Kiro bills its own credits per call. Check Kiro's terms for this use before relying on it.
- Chat text goes to Kiro's service. Background jobs also use it when this kind is set.

## Choosing the Kiro model from the app

Settings, Intelligence has an "Intelligence source" list. Pick **Kiro CLI** to show a default Kiro model and a model for each job (chat, memory sorting, scheduled jobs, plugin building, active plugins). The list comes from `kiro-cli chat --list-models --format json`; if that fails, type a model id. "auto" lets Kiro choose. A task model beats the default. See docs/architecture/models.md.
