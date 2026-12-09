"""AssistX for Home Assistant.

Home Assistant dials OUT to the AssistX server and keeps asking for work (a long poll, the same
way a connected computer does). AssistX never needs to reach into your home network, so nothing
is opened on the router and no VPN is needed. The token only lets this integration fetch work.

Jobs: entities, state, call, check. A service call also passes the same refusals as the server.
"""

from __future__ import annotations

import asyncio
import logging
import re

from homeassistant.config_entries import ConfigEntry
from homeassistant.const import __version__ as HA_VERSION
from homeassistant.core import HomeAssistant
from homeassistant.helpers.aiohttp_client import async_get_clientsession

from .const import CONF_SERVER, CONF_TOKEN, DOMAIN, REFUSED_DOMAINS, REFUSED_SERVICES

_LOGGER = logging.getLogger(__name__)
_PART = re.compile(r"^[a-z0-9_]{1,64}$")
_ENTITY = re.compile(r"^[a-z0-9_]{1,64}\.[a-z0-9_]{1,64}$")


def _entity_row(st):
    return {"entity_id": st.entity_id, "name": st.name, "state": st.state}


async def _run(hass: HomeAssistant, tool: str, args: dict):
    args = args or {}
    if tool == "entities":
        domain = (args.get("domain") or "").lower() or None
        q = (args.get("search") or "").lower() or None
        rows = []
        for st in hass.states.async_all():
            if domain and st.domain != domain:
                continue
            if q and q not in st.entity_id.lower() and q not in (st.name or "").lower():
                continue
            rows.append(_entity_row(st))
        limit = 2000 if args.get("all") else 100
        return {"entities": rows[:limit], "matched": len(rows), "truncated": len(rows) > limit}
    if tool == "state":
        eid = args.get("entity_id") or ""
        if not _ENTITY.match(eid):
            raise ValueError("entity_id is required (from entities)")
        st = hass.states.get(eid)
        if st is None:
            raise ValueError("Home Assistant has no such device or service.")
        return {"entity_id": st.entity_id, "state": st.state, "attributes": dict(st.attributes)}
    if tool == "call":
        domain, service = args.get("domain") or "", args.get("service") or ""
        if not (_PART.match(domain) and _PART.match(service)):
            raise ValueError("domain and service look like light and turn_on")
        if domain in REFUSED_DOMAINS or (domain, service) in REFUSED_SERVICES:
            raise ValueError(f"{domain}.{service} is not allowed from here.")
        data = args.get("data") or {}
        if not isinstance(data, dict):
            raise ValueError("data must be an object")
        data = dict(data)
        eid = args.get("entity_id")
        if eid is not None:
            if not _ENTITY.match(str(eid)):
                raise ValueError("entity_id looks like light.kitchen; take it from entities")
            data["entity_id"] = eid
        if not hass.services.has_service(domain, service):
            raise ValueError("Home Assistant has no such device or service.")
        await hass.services.async_call(domain, service, data, blocking=True)
        return {"ok": True}
    if tool == "check":
        return {
            "ok": True,
            "name": hass.config.location_name,
            "version": HA_VERSION,
            "entities": len(hass.states.async_all()),
        }
    raise ValueError(f"home-assistant has no tool {tool}")


async def _loop(hass: HomeAssistant, server: str, token: str) -> None:
    session = async_get_clientsession(hass)
    headers = {"Authorization": f"Bearer {token}"}
    me = {"hostname": "home-assistant", "os": "home-assistant", "version": "0.1.0"}
    delay = 2
    while True:
        try:
            async with session.post(f"{server}/v1/nodes/work/poll", json=me, headers=headers, timeout=40) as r:
                if r.status == 204:
                    delay = 2
                    continue
                if r.status != 200:
                    raise RuntimeError(f"poll answered {r.status}")
                job = await r.json()
            delay = 2
            try:
                body = {"ok": True, "result": await _run(hass, job.get("tool", ""), job.get("args"))}
            except Exception as err:  # noqa: BLE001 - the model gets the message, not a crash
                body = {"ok": False, "error": str(err)[:500]}
            async with session.post(f"{server}/v1/nodes/work/{job['id']}", json=body, headers=headers, timeout=15) as r2:
                if r2.status >= 300:
                    _LOGGER.warning("AssistX did not take the answer (%s)", r2.status)
        except asyncio.CancelledError:
            raise
        except Exception as err:  # noqa: BLE001
            _LOGGER.warning("AssistX link down, retrying in %ss: %s", delay, err)
            await asyncio.sleep(delay)
            delay = min(delay * 2, 60)


async def async_setup_entry(hass: HomeAssistant, entry: ConfigEntry) -> bool:
    task = entry.async_create_background_task(
        hass, _loop(hass, entry.data[CONF_SERVER], entry.data[CONF_TOKEN]), f"{DOMAIN}_link"
    )
    hass.data.setdefault(DOMAIN, {})[entry.entry_id] = task
    return True


async def async_unload_entry(hass: HomeAssistant, entry: ConfigEntry) -> bool:
    task = hass.data.get(DOMAIN, {}).pop(entry.entry_id, None)
    if task:
        task.cancel()
    return True
