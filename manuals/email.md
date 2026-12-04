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

## 2. Forgot Password

When email is set up, the login page shows **Forgot password?** under the Log In button.

1. Type your **username or email address** and click **Send the link**.
2. Brum emails a button to **choose a new password**. The link works **once, for 30 minutes**.
3. Choose the new password (the same rules as anywhere else in Brum) and sign in with it.

What Brum does to keep this safe:

* **The same answer every time.** "If an account with an email address matches, we have sent it a link", whether or not the account exists, so nobody can use the form to find out who has an account.
* **Only the newest link works.** Asking again replaces the earlier link. Any password change, also by an admin, cancels open links.
* **The secret stays out of logs.** It travels after the `#` in the link, which browsers never send to servers or reverse proxies, and Brum stores only a fingerprint (hash) of it.
* **Everyone is signed out.** Saving the new password ends every login of that account, on every device, and forgets devices remembered for two-factor sign-in.
* **Two-factor sign-in still applies.** Someone who gets into your email still needs your authenticator code. Lost both your password and your phone? An admin can reset them (Admin → Users).
* **Limits.** At most 3 emails per account and 10 requests per network address an hour. Wrong or old links count toward Brum's usual limit on sign-in tries.
* Requests and resets are written to the **Activity Log**.

**Which accounts can use it:** Brum's own accounts that have an email address and are not disabled. People add their own address in **Settings → Account → Profile**; admins can set it in **Admin → Users** (the **Email** field on each account). Accounts of the computer (Linux or Windows) and single sign-on accounts change their password there, so they get no email.

**Behind a reverse proxy:** the link starts with **Brum's public address** from the Email settings, so it works from outside your network too.

---

## 3. Security Notices

When email is set up, Brum tells people by email when something important happens to their account:

| What happened | Email |
| :--- | :--- |
| The password was changed by its owner | *Your Brum password was changed* |
| An admin reset the password | *Your Brum password was changed* |
| The password was reset with a link from an email | *Your Brum password was changed* |
| Two-factor sign-in was turned off, by its owner or an admin | *Two-factor sign-in was turned off on your Brum account* |
| New two-factor recovery codes were made | *New recovery codes for your Brum account* |
| The email address was changed | *The email address of your Brum account was changed*, sent to the **old** address |

Each one says what happened, to which account, and when, and ends with: *If this was you, there is nothing to do. If not, contact your administrator straight away.*

* The notice about a changed address goes to the old address, so someone who takes over an account cannot quietly move its email elsewhere first. It does not say what the new address is.
* Notices go to any account with an address, also accounts of this computer (Linux or Windows), since their two-factor sign-in lives in Brum.
* They are sent in the background. If the mail server is slow or down, the change still happens straight away; the failure is written to Brum's log.
* There is no separate switch: notices are part of email being on.

---

## 4. Common Providers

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

## 5. Good to Know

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
