---
title: First 10 minutes
description: Install, start, first chat, first skill and a backup, step by step.
order: 0
---

# First 10 minutes

You need a computer with Rust installed and a model (Ollama is easy). For a run with no model, use the mock in step 2.

## 1. Install

```sh
git clone https://github.com/Zack-XS/AssistX.git
cd AssistX/server
export PATH="$HOME/.cargo/bin:$PATH"
cargo build -j1 --release
```

## 2. Start

```sh
AGENT_MODEL_BASE_URL=http://127.0.0.1:11434/v1 AGENT_MODEL_NAME=llama3.1 \
  ./target/release/agent-core
```

No model yet? Add `AGENT_MODEL_KIND=mock` and `AGENT_MOCK_SCRIPT=script.json` instead ([Run the server](run-server.md)).

Shortcut: `tools/install.sh` builds the server and prints your owner token.

In a second window:

```sh
curl http://127.0.0.1:8787/v1/health
```

It answers. The first start also made `data/owner.token`. It is the key to your server. Keep it private.

## 3. First chat

```sh
TOKEN=$(cat data/owner.token)
ID=$(curl -s -X POST -H "Authorization: Bearer $TOKEN" http://127.0.0.1:8787/v1/threads)
echo "$ID"
```

Take the thread `id` from that answer, then:

```sh
curl -s -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"text":"Hi. Remember that my cat is called Miso."}' \
  http://127.0.0.1:8787/v1/threads/<id>/messages
```

Prefer a screen? Open `server/examples/dummy-client/index.html`, or [connect the Android app](run-android.md) with the server address and token.

## 4. First skill

A skill is a text file the assistant can load. You approve it before it is used.

1. Send a `SKILL.md` to quarantine (owner token only):

   ```sh
   curl -s -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
     -d '{"skill_md":"---\nname: my-first-skill\ndescription: Greets me warmly.\n---\nGreet me by name and be brief."}' \
     http://127.0.0.1:8787/v1/skills/import
   ```

2. Read the preview in the answer. Copy the bundle hash.
3. Approve it with that hash:

   ```sh
   curl -s -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
     -d '{"sha256":"<bundle hash>"}' http://127.0.0.1:8787/v1/skills/<id>/approve
   ```

You can also import one from the [market folder](../skills/marketplace.md). Skills never run code and never grant a tool.

## 5. First backup

Stop the server, copy the whole `data/` folder, start it again:

```sh
cp -a data "data-backup-$(date +%F)"
```

`data/` holds the database, its key (`db.key`) and your tokens. Keep the copy somewhere private, off this machine. A copy without `db.key` cannot be opened.

## What next

- Use it away from home: [HTTPS and remote use](../security/https-remote.md).
- Every setting: [Configuration](configuration.md).
- Phone: [Run the Android app](run-android.md).
