---
title: home-assistant
description: Your smart home through Home Assistant - list devices, read their state, turn lights and switches on or off, run scenes and other services.
order: 8
---

# home-assistant

Your smart home through Home Assistant - list devices, read their state, turn lights and switches on or off, run scenes and other services.

- Backend: `core` (src/home_assistant.rs; the core makes the calls and keeps the token)
- Needs: `network`: [] (your own Home Assistant address); `secrets`: [HA_URL, HA_TOKEN]
- Guide for the model: [guide.md](../../server/plugins/home-assistant/guide.md) (runtime file, loaded by the engine)
- Manifest: [plugin.yaml](../../server/plugins/home-assistant/plugin.yaml)

## Tools

| Tool | Tags | Asks first |
|---|---|---|
| `entities` | reads | no |
| `state` | reads | no |
| `call` | writes | yes |

Asks first comes from `autonomy` in `plugin.yaml`. The core can raise it (see [Approvals](../agents/approvals.md)).

## Limits

Your Home Assistant through its REST API. Needs secret `HA_URL` (like `http://homeassistant.local:8123`) and `HA_TOKEN` (a long-lived access token). `call` changes real devices, so it asks first. `homeassistant.restart`, `homeassistant.stop`, `shell_command`, `python_script`, `hassio` and `rest_command` are refused in code.

## Two ways to connect

1. **The integration (preferred).** `home-assistant/custom_components/assistx` runs inside Home Assistant and dials out to this server with a `node` token named `home-assistant`, the same long poll computers use ([Computers](../architecture/computers.md)). The server never reaches into your home network, so no VPN or open port is needed. The link is not listed as a computer and gets no file work. Settings, Integrations, home-assistant makes the token ("Connect with the Home Assistant integration"). Install steps: `home-assistant/README.md`.
2. **Address and token.** The secrets `HA_URL` and `HA_TOKEN`. The server must be able to reach that address.

When the integration is online it wins. Refused services are checked on the server and again inside the integration.
