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
| `AGENT_KIRO_MODEL` | Kiro's default | The model, unless the owner picked one in Settings, Models |
| `AGENT_KIRO_TIMEOUT_SECS` | `180` | Longest one model step may take |
| `AGENT_KIRO_TRANSPORT` | `acp` | `acp`: native tool calls over ACP (below). `cli`: the older one-process-per-step text protocol |

No credentials are stored by AssistX. `KIRO_*` variables, `PATH` and `HOME` are passed on; the rest of the environment is cleared.

## How it works (ACP, the default)

`src/acp.rs` and `src/mcp.rs`. Measured on 2026-12-14 with Claude Haiku 5.5 on the same eight requests as the Dec 3 tests (lists, memory, calendar, reminders): every tool call was right the first time, and the requests took 1.7 to 11.7 seconds (two memory questions needed no tool at all). The older path took 12 to 119 seconds on the server on Dec 3, and on kiro-cli 3.10.2 it was refused for every request ("The selected model cannot continue this conversation").

- **One process.** The server starts `kiro-cli acp --agent-engine=v3` once, when a Kiro model is first needed, and talks to it in JSON-RPC over stdin and stdout. It runs in an empty scratch folder that holds one agent, `assistx`: its own short prompt, `"tools": ["@assistx"]`, no MCP config from the machine, and a permission rule that allows only that server.
- **One session per turn.** The first step of a turn opens a Kiro session (`session/new`, with the owner's model as `modelId` and `modeId: assistx`) and sends the whole system prompt and chat as one prompt. Later steps of the same turn use the same session, so nothing is sent twice. When the turn ends (done, error or cancelled) the session is cancelled and deleted, so Kiro keeps no copy of the chat. A session left behind is closed after 20 minutes unused.
- **Native tools.** Each session gets its own MCP server, `assistx`, at this server's own `/v1/mcp` with a random 256-bit secret as its bearer (only `initialize`, `tools/list`, `tools/call` and `ping`; no account token works there, and the secret dies with the turn). Its tools are the core tools plus every usable plugin tool as its own function, `<plugin>__<tool>` (for example `scheduler__create_reminder`), with a description that says whether it needs a yes and, for common tools, an exact example. Undo-only tools and tools set to `never` are left out.
- **The engine stays in charge.** A call that comes in over MCP is handed to the engine as an ordinary tool call (`<plugin>__<tool>` becomes `run_plugin_tool`), so the Safety Gate, approvals, the action log and the `[core] RESULT` line work as for any model; Kiro waits for the result. The next step answers the waiting call with that result (and any plugin guide or memory entry loaded meanwhile). A call that waits for a tap on a card keeps Kiro waiting (tested to 150 seconds); if Kiro gives up anyway, the result goes in a new prompt in the same session.
- **Pictures.** Kiro takes images in prompts, and MCP tool results can carry images, so pictures the user sends and the `screen` skill's picture reach models that can see: the Claude models (and `auto`). Amazon Ergo cannot (on 2026-12-14 it answered "Unknown" for a plain colour), so for it pictures are named in words. See [Attachments](architecture/attachments.md).
- **Kiro's own tools are not offered.** Kiro asks the client before any tool it is not sure of; anything not from `assistx` is refused, and the log says when the model tried one.
- **Credits.** Each prompt's credit use is logged (`kiro acp: prompt used 0.0246 credits`). Claude Haiku 5.5 used 0.01 to 0.05 credits per request in the test; one Amazon Ergo image call used 0.17.
- **When ACP is not there.** If `kiro-cli acp` will not start, or cannot take an MCP server over HTTP (an old kiro-cli), the log says why and the older path below is used. A failed start is tried again after a minute.

## The older path (`AGENT_KIRO_TRANSPORT=cli`)

- One process per model call: `kiro-cli chat --v3 --no-interactive --trust-tools= --output-format stream-json`, prompt on stdin, run in an empty scratch folder. All Kiro built-in tools are denied.
- Calls are stateless. AssistX sends its system prompt (memory facts, skills), tool list and chat history each time.
- Tools use a text protocol: the model answers `<tool_call>{"name":..,"args":{..}}</tool_call>`; AssistX parses it and runs the tool with its own approvals.
- Replies stream only when no tools are on offer; otherwise text is held until the call ends. It cannot send pictures.

## Errors

A missing binary, a login problem, a timeout and an empty reply each give a one-line message that says what to fix.

## Known limits

- Kiro bills its own credits per call. Check Kiro's terms for this use before relying on it.
- Chat text goes to Kiro's service. Background jobs also use it when this kind is set.
- Replies over ACP are not streamed word by word: the reply shows when the model is done (most take a few seconds).

## Choosing the Kiro model from the app

Settings, Intelligence has an "Intelligence source" list. Pick **Kiro CLI** to show a default Kiro model and a model for each job (chat, memory sorting, scheduled jobs, plugin building, active plugins). The list comes from `kiro-cli chat --list-models --format json`; if that fails, type a model id. "auto" lets Kiro choose. A task model beats the default. See docs/architecture/models.md.
