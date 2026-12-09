---
title: home-assistant
description: Your smart home through Home Assistant - list devices, read their state, turn lights and switches on or off, run scenes, and schedule automations by time, alarm or place.
order: 8
---

# home-assistant

Your smart home through Home Assistant - list devices, read their state, turn lights and switches on or off, run scenes, and schedule automations by time, alarm or place.

- Backend: `core` (src/home_assistant.rs; the core makes the calls and keeps the token)
- Needs: `network`: [] (your own Home Assistant address); `secrets`: [HA_URL, HA_TOKEN]
- Guide for the model: [guide.md](../../server/plugins/home-assistant/guide.md) (runtime file, loaded by the engine)
- Manifest: [plugin.yaml](../../server/plugins/home-assistant/plugin.yaml)

## Tools

| Tool | Tags | Asks first |
|---|---|---|
| `entities` | reads | no |
| `state` | reads | no |
| `status` | reads | no |
| `control` | writes | yes |
| `call` | writes | yes |
| `automate` | writes, always_ask | yes |
| `automations` | reads | no |
| `cancel_automation` | writes | yes |

Asks first comes from `autonomy` in `plugin.yaml`. The core can raise it (see [Approvals](../agents/approvals.md)).

## Limits

Your Home Assistant through its REST API. Needs secret `HA_URL` (like `http://homeassistant.local:8123`) and `HA_TOKEN` (a long-lived access token). `control` and `call` change real devices, so they ask first. `homeassistant.restart`, `homeassistant.stop`, `shell_command`, `python_script`, `hassio` and `rest_command` are refused in code.

A device that reports `unavailable` or `unknown` is not `off`. Control results carry `state_verified`: the core asks Home Assistant to refresh the entity and checks the state several times. If the device does not confirm, the model is told to say only that the command was sent, not that the device changed.

## Device and command allow/block lists

Settings, Skills, Home Assistant fetches the real entity list from Home Assistant. The owner can choose:

- `device_mode`: `off`, `allow` (only selected entities) or `block` (selected entities refused).
- `command_mode`: the same for service commands. Entries can be `light.turn_on`, `turn_off`, `light.*`, a domain, or `*`.

The rules are stored per account and enforced in the core before every read, control call, integration call and scheduled action. `entities` and search hide devices the owner did not allow. When device rules are on, service calls must name an explicit allowed `entity_id`; area, label, device and floor targets are refused so they cannot bypass the list. Empty allow lists allow nothing.

Endpoints (owner only): `GET /v1/home-assistant/settings` (settings + fetched devices + command suggestions), `PATCH /v1/home-assistant/settings`, `GET /v1/home-assistant/devices`.

## Automations

`automate {device, action, trigger, ...}` makes one exact device action run at a time, when an alarm rings or is dismissed, or when the phone arrives at or leaves a saved place. Creation always asks once and stores the action; the scheduler runs that exact action later without a model turn. The action is checked again against the current access lists before it runs, and `control` verifies the resulting state. `automations` lists them; `cancel_automation` cancels one.

Unattended actions are limited to lights, switches, fans, climate, media players, scenes, scripts, input booleans, humidifiers and vacuums. Locks, alarm panels and garage doors stay manual. A turn that has read outside content (mail, web, files) cannot create an automation.

## Two ways to connect

1. **The integration (preferred).** `home-assistant/custom_components/assistx` runs inside Home Assistant and dials out to this server with a `node` token named `home-assistant`, the same long poll computers use ([Computers](../architecture/computers.md)). The server never reaches into your home network, so no VPN or open port is needed. The link is not listed as a computer and gets no file work. Settings, Skills, home-assistant makes the token ("Connect with the Home Assistant integration"). Install steps: `home-assistant/README.md`.
2. **Address and token.** The secrets `HA_URL` and `HA_TOKEN`. The server must be able to reach that address.

When the integration is online it wins. Refused services are checked on the server and again inside the integration.
