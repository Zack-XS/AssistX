"""Config flow: the AssistX server address and the token it made for Home Assistant."""

from __future__ import annotations

import voluptuous as vol

from homeassistant import config_entries
from homeassistant.helpers.aiohttp_client import async_get_clientsession

from .const import CONF_SERVER, CONF_TOKEN, DOMAIN


async def _probe(hass, server: str, token: str) -> str | None:
    """Return None when the server and token work, else an error key."""
    session = async_get_clientsession(hass)
    try:
        async with session.post(
            f"{server}/v1/nodes/work/poll",
            json={"probe": True, "hostname": "home-assistant", "os": "home-assistant"},
            headers={"Authorization": f"Bearer {token}"},
            timeout=15,
        ) as r:
            if r.status in (200, 204):
                return None
            if r.status in (401, 403):
                return "invalid_auth"
            return "cannot_connect"
    except Exception:  # noqa: BLE001 - any network failure is "cannot connect"
        return "cannot_connect"


class AssistXConfigFlow(config_entries.ConfigFlow, domain=DOMAIN):
    VERSION = 1

    async def async_step_user(self, user_input=None):
        errors = {}
        if user_input is not None:
            server = user_input[CONF_SERVER].strip().rstrip("/")
            if not server.startswith(("http://", "https://")):
                errors[CONF_SERVER] = "bad_url"
            else:
                err = await _probe(self.hass, server, user_input[CONF_TOKEN].strip())
                if err is None:
                    await self.async_set_unique_id("assistx")
                    self._abort_if_unique_id_configured()
                    return self.async_create_entry(
                        title="AssistX",
                        data={CONF_SERVER: server, CONF_TOKEN: user_input[CONF_TOKEN].strip()},
                    )
                errors["base"] = err
        schema = vol.Schema({vol.Required(CONF_SERVER): str, vol.Required(CONF_TOKEN): str})
        return self.async_show_form(step_id="user", data_schema=schema, errors=errors)
