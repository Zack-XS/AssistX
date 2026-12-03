---
title: Use AssistX safely from outside your home
description: Put the server behind HTTPS with a proxy or tunnel, and set the token and rate limit settings.
order: 6
---

# Use AssistX safely from outside your home

By default the server speaks plain HTTP on `127.0.0.1`. That is safe on one computer. It is not safe on the internet: anyone on the path can read the token and your chats. Away from home, put HTTPS in front of it.

**Rule:** never open the AssistX port to the internet. The server stays on `127.0.0.1`. A proxy or tunnel on the same machine takes the outside connection.

## Pick one

| Way | Good for | Who can reach it |
|---|---|---|
| Tailscale serve | One person, phone and laptop | Only your own devices |
| Caddy (reverse proxy) | A name on the open internet | Anyone who has the token |
| Cloudflare Tunnel | No open port at home | Anyone who has the token |

If you can, use Tailscale. Nobody else can even reach it.

## Server settings (all ways)

Put these in `data/server.env`, then restart.

| Setting | Set it to | Why |
|---|---|---|
| `AGENT_BIND` | `127.0.0.1` (the default) | Only the proxy on this machine can connect. |
| `AGENT_ALLOWED_HOSTS` | your public name, for example `assist.example.com` | The server refuses any other `Host` value. |
| `AGENT_TRUST_PROXY` | `1` | Rate limits then count the real caller from `X-Forwarded-For`, not the proxy. Only a proxy on loopback is trusted. |
| `AGENT_ALLOWED_ORIGINS` | only if a web page calls the API | A browser origin allowed to call it. |

Do not set `AGENT_TRUST_PROXY=1` if nothing sits in front of the server on loopback.

## Way 1: Tailscale

```sh
sudo tailscale serve --bg --https=443 http://127.0.0.1:8787
```

Your address is `https://<machine>.<tailnet>.ts.net`. Set `AGENT_ALLOWED_HOSTS` to that name. Use the same address in the app.

## Way 2: Caddy

`Caddyfile`:

```
assist.example.com {
    reverse_proxy 127.0.0.1:8787
}
```

Caddy gets and renews the certificate by itself. Point the DNS name at the machine and open ports 80 and 443 only.

## Way 3: Cloudflare Tunnel

```sh
cloudflared tunnel --url http://127.0.0.1:8787
```

For a fixed name, make a named tunnel and route your host to `http://127.0.0.1:8787`. Set `AGENT_ALLOWED_HOSTS` to that host name.

## Tokens

- The owner token is in `data/owner.token`. It can do everything. Keep it off the phone if you can.
- Give each device its own token: `agent-core token create client phone`.
- Lost a phone? `agent-core token list`, then `agent-core token revoke <id>`.
- Never put a token in a URL or a screenshot.

## Rate limits

| Setting | Default | What it does |
|---|---|---|
| `AGENT_AUTH_FAILS_PER_MINUTE` | `10` | Wrong tokens allowed per minute from one address. After that: `429 rate_limited` with `Retry-After`. `0` = no limit. A right token clears the count. |

Wrong server passwords and account tokens are also slowed down: five in a row lock that address for 30 seconds, then longer, up to 15 minutes ([Accounts](../architecture/accounts.md)). Token checks use a constant-time compare.

Without `AGENT_TRUST_PROXY=1` behind a proxy, every caller looks like the proxy, so one bad guesser could lock out everyone. Set it.

## Check it

```sh
curl -s https://assist.example.com/v1/health
curl -s -o /dev/null -w '%{http_code}\n' http://<server-ip>:8787/v1/health   # must fail from outside
```

The first call answers. The second must not connect from another network.

More: [Server hardening](server-hardening.md), [Deploy](../architecture/deploy.md), [Configuration](../getting-started/configuration.md).
