"""Constants for the AssistX integration."""

DOMAIN = "assistx"
CONF_SERVER = "server"
CONF_TOKEN = "token"

# Services the assistant may never run, even when asked (the server refuses them too).
REFUSED_SERVICES = {("homeassistant", "restart"), ("homeassistant", "stop")}
REFUSED_DOMAINS = {"shell_command", "python_script", "hassio", "rest_command"}
