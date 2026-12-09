---
title: What AssistX is
description: An AI assistant that acts like a buddy who runs your life.
order: 1
---

# What AssistX is

AssistX is an AI assistant that acts like a buddy who runs your life. It fixes the usual problems of chat assistants like ChatGPT or Gemini, and puts it all in one place:

| Usual problem | What AssistX does |
|---|---|
| Forgets you between chats | Keeps a memory and sorts it each night ([Memory](../architecture/memory.md), [Dreaming](../agents/dreaming.md)) |
| Only talks, does not act | Uses tools: calendar, alarms, lists, music, mail, files, phone ([Plugins](../plugins/README.md)) |
| Waits to be asked | Runs jobs, checks in, sends a morning brief ([Scheduled checks](../agents/scheduled-checks.md)) |
| Cannot learn new skills | Writes its own plugins, with your yes ([Plugin maker](../agents/plugin-maker.md)) |
| Risky when it acts | Risky acts need your tap; safety is in code ([Security](../security/README.md)) |
| Your data sits with someone else | Runs on your own server; any model can plug in ([Models](../architecture/models.md)) |

Two parts make it: the server in `server/` (Rust engine and API) and the Android app in `android/`. Your own computers can join too, so the assistant can work with their files.

> Naming: the server's own rules say the assistant has no fixed name and the user may name it. "AssistX" is the project name. See [Open questions](../roadmap/open-questions.md).

## One account on every device

Your data lives on your server, in your account ([Accounts](../architecture/accounts.md)). Each device joins in its own way:

| Device | How it joins | What it does |
|---|---|---|
| Phone | The Android app. Enter the server address, then sign in with your username and password, or create an account with an invite code. | Chat, plan, alarms, lists, voice, location and health. |
| Desktop or browser | Sign in the same way. The server records the device as `desktop` or `browser`. | The same account, memory and plan as the phone. |
| Computer | `agent-node` connects to the server with its own token ([Computers](../architecture/computers.md)). | Lets the assistant list, read, search and write files in the folders you allow. |
| Server | You run it ([Run the server](../getting-started/run-server.md)). | Holds the account, the memory and the plan, and runs the model. |

To see where you are signed in, ask for your devices (`GET /v1/devices`; the app shows them as Your devices). Each one has a name, a kind (`android`, `desktop` or `browser`) and a last-seen time. Sign one out and it has to sign in again ([Accounts](../architecture/accounts.md#signed-in-devices)).

## What this is

An open-source server that turns any language model into a personal assistant that runs a person's day. The Android app is one front end; others can be built on the [API](../architecture/api.md).

It does not make the model smarter. It makes the system around the model smarter: it remembers, it acts, it starts work on its own, and it grows new abilities.

## Parts

```
Front end (the Android app, or your own)
   |  HTTP + SSE
   v
API  -->  Turn Engine  -->  Model Adapter  --> any LLM
            |   ^
            |   +-- Prompt Assembler (base prompt + index + loaded items)
            v
   Safety Gate  -->  Tool Runtime (sandbox)  <-->  Plugins (files)
            |
            v
   Memory Store (DB)  <--  Dreaming job
   Scheduler (core timer, starts turns)
   Event Feed (tells front ends what happened)
   Action Log
```

The scheduler and Safety Gate parts are in [Scheduler and notices](../architecture/scheduler-and-notices.md) and [Turn engine](../architecture/turn-engine.md).

## Where it stands

The server, the Android app and its page, voice, and several accounts per server are built. See [Done](../roadmap/done.md) for what is built and [Next](../roadmap/next.md) for what is not.
