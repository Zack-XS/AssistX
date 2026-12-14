---
title: screen
description: Look at the user's phone screen when they ask what is on it.
order: 20
---

# screen

Look at the user's phone screen when they ask what is on it ("what's on my screen?", "read this to me"). The phone asks the user to share the screen every time, and only models that can see pictures can use it.

- Backend: `core` (src/engine.rs `screen`, src/phone.rs `screenshot`, src/attachments.rs)
- Needs: the Android app, and a model that can see (Claude Haiku through Kiro; not Amazon Ergo)
- Quick-command words: ["my screen", "on screen", "on my screen", "this screen", "screenshot", "what am i looking at", "look at this"]
- Guide for the model: [guide.md](../../server/plugins/screen/guide.md) (runtime file, loaded by the engine)
- Manifest: [plugin.yaml](../../server/plugins/screen/plugin.yaml)

## Tools

| Tool | Tags | Asks first |
|---|---|---|
| `look` | reads | no (the phone's own share prompt asks every time) |

## Limits

- Refused in a turn nobody watches, in a turn that already read outside content, and when the model cannot see pictures.
- What the picture shows is outside content.
- The voice card hides itself while the picture is taken, so the picture shows what is under it.
- See [Attachments](../architecture/attachments.md) for how the picture is kept and sent.
