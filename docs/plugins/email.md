---
title: email
description: Your email, Gmail, Outlook or Proton Mail - recent and unread mail, search, read one mail, a short inbox summary, drafts and replies; sending always asks first.
order: 3
---

# email

Your email, Gmail, Outlook or Proton Mail - recent and unread mail, search, read one mail, a short inbox summary, drafts and replies; sending always asks first.

- Backend: `core` (src/email.rs, src/outlook.rs, src/proton.rs; the core makes the calls and keeps the token)
- Needs: `network`: [gmail.googleapis.com, graph.microsoft.com]; `oauth`: gmail (Outlook and Proton use their own settings)
- Quick-command words: [email, emails, e-mail, gmail, outlook, microsoft 365, office 365, proton, proton mail, inbox, unread mail, my mail]
- Guide for the model: [guide.md](../../server/plugins/email/guide.md) (runtime file, loaded by the engine)
- Manifest: [plugin.yaml](../../server/plugins/email/plugin.yaml)

## Tools

| Tool | Tags | Asks first |
|---|---|---|
| `inbox` | reads | no |
| `search` | reads | no |
| `read` | reads | no |
| `summarize_inbox` | reads | no |
| `draft` | writes | no |
| `reply_draft` | writes | no |
| `send` | sends, always_ask | yes |
| `delete_draft` | deletes | yes |

Asks first comes from `autonomy` in `plugin.yaml`. The core can raise it (see [Approvals](../agents/approvals.md)).

## Limits

Your Gmail through Gmail's API (`gmail.googleapis.com`), your Outlook.com or Microsoft 365 mail through Microsoft Graph (`graph.microsoft.com`), or your Proton Mail through Proton Mail Bridge on this computer or your home network. Settings, Skills, Email picks which; `EMAIL_PROVIDER` is `gmail` (the default), `outlook` or `proton`. The tools and their safety rules are the same for all three.

Gmail sign-in is the `gmail` OAuth provider: Google, offline access, Client ID and Client Secret, its own `GMAIL_*` secrets (separate from Google Health's `GOOGLE_*`, so each signs in and out alone). Scopes: `gmail.readonly`, `gmail.compose` (drafts), `gmail.send`.

Outlook sign-in is the `outlook` OAuth provider: Microsoft identity platform with Authorization Code + PKCE and no client secret. The app registration must allow personal Microsoft accounts and work or school accounts (the `common` tenant), the redirect URI shown in Settings, and the delegated `User.Read`, `Mail.Read`, `Mail.ReadWrite`, `Mail.Send` and `offline_access` scopes. Tokens are `OUTLOOK_*` secrets and are refreshed by the core. `src/outlook.rs` talks only to `graph.microsoft.com` (`AGENT_OUTLOOK_API` for tests) and maps Graph messages to the same shapes as Gmail: list, read, drafts, reply drafts and send. Search understands the common Gmail-style words (`from:`, `subject:`, `is:unread`, `is:read`, `has:attachment`, `newer_than:`, `older_than:`, `after:`, `before:` and plain words); unsupported words come back in `ignored`.

Everything read is outside content.

Safety, in code:
- Every result is outside content (`<outside>`, any tag inside broken), so a turn that read mail is an outside turn: jobs it makes never ring, `notify` cannot be urgent, and so on.
- `send` is always a `high` risk card, whatever the settings say (`PATCH /v1/config` refuses `auto`). The card question is built by the core from the real arguments: To, Cc, Subject and the first 1500 characters of the text, plus "Sent mail cannot be taken back". `details.email` carries the same fields for the page. Voice cannot approve it.
- Addresses and the subject are checked; a newline anywhere in a header is refused (no header injection). At most 20 recipients per field.

Setup (one time, Gmail):
1. In the Google Cloud console, open the project (the Google Health one works), go to APIs and Services, Library, and enable the **Gmail API**.
2. OAuth consent screen, Data access: add the scopes `.../auth/gmail.readonly`, `.../auth/gmail.compose`, `.../auth/gmail.send`. While the app is in testing, add your own Google account as a test user.
3. Credentials: use an OAuth client (or make one) and add the redirect address shown in Settings, Skills, Email.
4. In the app: Settings, Skills, Email: paste the Client ID and Client Secret, Connect Gmail, allow every box. If Google Health was set up before the Gmail scopes existed, this sign-in is separate; connecting again later asks for consent again (`prompt=consent`) so Google sends a fresh refresh token.

Setup (one time, Outlook):
1. In the Microsoft Entra admin center (Azure portal), open App registrations and register an app. Under Supported account types choose personal Microsoft accounts and work or school accounts.
2. Add the redirect URI shown in Settings, Skills, Email as a Mobile and desktop application redirect (or Web for a browser page). No client secret is made or stored.
3. Under API permissions, add delegated Microsoft Graph permissions `User.Read`, `Mail.Read`, `Mail.ReadWrite`, `Mail.Send`, and `offline_access` (the last is an OpenID permission, not Graph). Grant consent if your tenant asks for it.
4. In the app: Settings, Skills, Email, choose Outlook, paste the Application (client) ID, tap Connect Outlook and allow every box.

## Proton Mail (through Bridge)

Proton has no public mail API. Its own program, [Proton Mail Bridge](https://proton.me/mail/bridge) (paid Proton plans), signs in to Proton and offers the mailbox as local IMAP and SMTP. The `email` plugin talks to it from `src/proton.rs`.

- **Setup (one time).** Run Bridge where the server can reach it: on the server itself (`protonmail-bridge --cli`, then `login`, then `info` shows the user name and password) or on another computer on your home network. In Settings, Skills, Email choose Proton Mail and enter the Bridge user name (your Proton address), the Bridge password (the one `info` shows, not your Proton password), and the address and ports (default 127.0.0.1, IMAP 1143, SMTP 1025). Save logs in for real and only keeps the settings if it worked.
- **Bridge certificate.** Bridge makes its own certificate. The first save remembers its SHA-256 fingerprint (`PROTON_BRIDGE_CERT`, shown in Settings) and every later connection must present exactly that certificate, or it is refused with a plain message. If you reinstall Bridge, save the connection again.
- **Where the password goes.** Only over that pinned TLS connection (STARTTLS), and only to `127.0.0.1`, `localhost`, a private network address, or a `.local`/`.lan` name. Any other address is refused when you save. Unencrypted connections are only possible on 127.0.0.1 (tests).
- **Secrets.** `PROTON_BRIDGE_USER`, `PROTON_BRIDGE_PASSWORD`, `PROTON_BRIDGE_HOST`, `PROTON_BRIDGE_IMAP_PORT`, `PROTON_BRIDGE_SMTP_PORT`, `PROTON_BRIDGE_CERT`. The password is never returned by the API, shown to the model or put in the audit log. Disconnect removes them all and switches back to Gmail.
- **Ids.** A Proton mail id is the folder letter and its number: `i-1042` (Inbox), `a-` (All Mail, from `search`), `d-` (Drafts), `s-` (Sent). `delete_draft` only deletes ids that start with `d-`.
- **Search.** `search` looks in All Mail, `inbox` and `summarize_inbox` in the Inbox. Gmail-style words are turned into IMAP search keys (see the guide for the list). Proton mail has no snippet, so lists show sender, subject, date and unread.
- **Sending.** SMTP through Bridge, which also files the mail in Sent. Same always-ask card as Gmail.

Endpoints (owner only): `GET /v1/email` (provider and all connection status, never a password), `PUT /v1/email/provider {provider}` (`gmail`, `outlook` or `proton`), `PUT /v1/email/proton {user, password, host?, imap_port?, smtp_port?}`, `POST /v1/email/proton/check`, `DELETE /v1/email/proton`. Outlook sign-in uses the generic `/v1/oauth/outlook` endpoints.
