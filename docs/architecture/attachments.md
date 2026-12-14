---
title: Attachments
description: Pictures and text files the user gives the assistant, and how models that can see get them.
order: 21
---

# Attachments

The user can give the assistant a picture or a small text file: picked in the chat, shared to the app from another app, or a picture of the phone's screen taken by the `screen` skill. Status: built (2026-12). Code: `src/attachments.rs`, `src/engine.rs`, `src/acp.rs`, `src/openai_compat.rs`.

This changes an older rule ("no image bytes reach the server"): the owner asked for it, so the picture itself reaches the server and the model, but only when the model can see, and only from the user's own action each time.

## Routes

```
POST /v1/attachments        {data: base64, mime?, name?, source?: upload|share}  -> 201 {id, mime, size, width?, height?}
GET  /v1/attachments/{id}   the bytes, with their type (for the page to show them)
POST /v1/threads/{id}/messages {text, attachments: [id, ...]}   at most 8; an unknown id is 400
```

Owner or client token. The phone's `screen` answer comes in through the phone-action route instead (below).

## What is kept

- **Checked by the bytes**, not the name or the type the client says: a JPEG, PNG, GIF or WebP picture (at most 6 MB), or UTF-8 text (at most 200 KB). SVG and anything else is refused, since it can hold script.
- **Kept in the encrypted database** (table `attachments`: id, created, mime, name, size, width, height, source, bytes), never as a file. Removed after 30 days.
- The page makes pictures smaller first (long side 1600 px, JPEG 0.85), so a picture is usually 150 to 400 KB.

## How a model gets them

- Each attachment becomes its own **outside** message after the user's words: a picture as a short `[core]` line that names it plus `images: [id]` on the message, a text file as its text inside an outside wrapper. So a turn with a picture counts as having read outside content, and the Safety Gate asks first for risky tools: a picture can hold text that tries to give orders.
- Just before each model call, `attachments::prepare` adds the newest pictures, at most 4, as `image_data` to their messages when the model can see (`Adapter::vision`). Older ones, and every picture for a model that cannot see, are named in words ("this model cannot see pictures").
- **Kiro over ACP** sends them as image blocks in the prompt, and a tool's picture (the screen) as an image in the MCP result. The Claude models see them; Amazon Ergo does not. **OpenAI-compatible** profiles send `image_url` parts when the profile can see (`gemini`, or `AGENT_MODEL_VISION=1`); a tool's picture follows its result as a user message. The older Kiro path cannot send pictures.
- `GET /v1/models` says `vision: true|false` for the model in use. The chat's picker shows only when it is true.

## The `screen` skill

`look {reason?}` (plugin `screen`, `src/engine.rs`): the core queues the phone action `screenshot`; the phone shows Android's own screen-share prompt every time, takes one frame with the assistant's own card hidden, and answers `POST /v1/phone/actions/{id} {ok, image, mime, width, height}`. The picture is kept as an attachment with `source: screen` and rides with the tool result, which is outside content. The core waits up to 60 seconds. It is refused when nobody is watching (a scheduled task), in a turn that already read outside content (a mail or page could ask for it), and when the model cannot see pictures.
