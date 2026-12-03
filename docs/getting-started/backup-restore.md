---
title: Backup and restore
description: Back up and restore the database and its key.
order: 4
---

# Backup and restore

Losing `data/db.key` loses the database. Keep a backup file somewhere safe.

## Back up

    AGENT_DATA_DIR=data agent-core backup ~/assistx.bak

- One file, mode 0600. It holds an encrypted copy of `core.db` (and `server.db` if present) and their key files.
- Safe while the server runs. It will not overwrite an existing file.
- The file carries the keys. Anyone with it can read your data: store it like a password.

## Restore

1. Stop the server.
2. `AGENT_DATA_DIR=data agent-core restore ~/assistx.bak`
3. Start the server.

Restore checks that each database opens with its key before it changes anything. Files it replaces are kept as `core.db.before-restore` and `db.key.before-restore`; delete them when all is well.

## Limits

- Not included: account databases under `accounts/`, memory and report files, and keys set by `AGENT_DB_KEY` or `AGENT_KEY_DIR` (keep those yourself).

## Old plain copy

An old plain database is encrypted at start. Its plain copy `core.db.plain-backup` is removed once the encrypted file has been read back. If removal fails, the log says so: delete it by hand.
