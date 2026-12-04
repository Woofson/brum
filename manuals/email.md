# Email

> Let Brum send email through your own mail server or email provider: password reset links and notices about changes to an account.

Email is **optional**. Without it, Brum works exactly as before; anything that needs email simply does not show up.

Brum does not need an outside email service of its own. It signs in to the outgoing mail server (SMTP) of an email account you already have, like any email program does, and sends from there.

---

## 1. Setting It Up

Everything is in **Admin Control Panel → Server Settings → Email**. Only admins see this page.

| Setting | What to fill in |
| :--- | :--- |
| **Send email** | Switch on when the rest is filled in. Brum refuses to switch on without a mail server, a sender address and Brum's public address. |
| **Mail server** | Your provider's outgoing (SMTP) server, for example `smtp.gmail.com`. |
| **Port** | `587` for STARTTLS (most providers), `465` for TLS, `25` for none. |
| **Encryption** | What your provider says: STARTTLS or TLS. See [No encryption](#no-encryption) before choosing *None*. |
| **Mail server username** | Usually your full email address. Leave empty if the server needs no sign-in. |
| **Mail server password** | Often an **app password** rather than your normal password (see below). Stored encrypted with Brum's secret key and never shown again; type a new one to replace it. |
| **Sender name** | The name people see the email come from. `Brum` unless you change it. |
| **Sender address** | The address emails come from. Most providers only send from your own address, or from one you added there first. |
| **Brum's public address** | The address people open Brum at, like `https://brum.example.com`. Links in emails start with it. Brum cannot work it out on its own behind a reverse proxy or a router, so it must be filled in. |

Saved changes are used **straight away**; no restart is needed.

### Send a test email

At the bottom of the page, type an address and click **Send test email**. Leave the address empty to send it to the address on your own account.

The test uses the **saved** settings, so save first. If it fails, Brum shows the mail server's own answer, for example:

* *authentication failed* / *535*: wrong username or password, or the provider wants an app password.
* *connection refused* or a timeout: wrong server name or port, or a firewall blocks outgoing mail. Many home internet providers block port 25.
* *certificate* errors: the server name does not match the server's certificate. Use the name your provider gives, not an IP address.

---

## 2. Common Providers

Providers change these from time to time; their own help pages have the latest values.

| Provider | Mail server | Port | Encryption | Password |
| :--- | :--- | :--- | :--- | :--- |
| Gmail / Google Workspace | `smtp.gmail.com` | `587` | STARTTLS | An app password (needs 2-step verification on the Google account) |
| Fastmail | `smtp.fastmail.com` | `465` | TLS | An app password from Settings → Privacy & Security |
| iCloud Mail | `smtp.mail.me.com` | `587` | STARTTLS | An app-specific password from your Apple Account |
| A mail server on this machine (Postfix, OpenSMTPD…) | `localhost` | `25` | None | Usually no username or password |

### App passwords

Many providers no longer let programs sign in with your normal password once two-step sign-in is on. Instead you make an **app password** in the provider's account settings and use it only for Brum. It can be removed there at any time without changing your normal password.

---

## 3. Good to Know

### No encryption

With *None*, your mail password and every email travel **unencrypted** between Brum and the mail server. Only use it for a mail server on the same machine or your own trusted network.

### Several machines (Fleet)

Each Brum machine has its own email settings. Set up email on each machine whose accounts should get email.

### Setting it in `config.toml`

The same settings can go in `config.toml` under `[email]`. A setting there always wins and shows as locked in the page:

```toml
[email]
enabled = true
host = "smtp.example.com"
port = 587
security = "starttls"   # "starttls", "tls" or "none"
username = "brum@example.com"
password = "app-password"
from_name = "Brum"
from_address = "brum@example.com"
public_url = "https://brum.example.com"
```

A password in the file is stored there as plain text, readable by anyone who can read the file. Setting it in the page keeps it encrypted.

### What the emails look like

Plain text with a simple HTML version, without pictures or anything loaded from the internet.

See also: [Configuration](configuration.md) for every Server Setting, [Reverse Proxy](reverse-proxy.md) for running Brum behind its own web address.
