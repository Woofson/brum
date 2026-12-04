# Email

> Let Brum send email through your own mail server or email provider: password reset links, set-your-password links for new accounts, codes that confirm an address, and notices about changes to an account.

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

**Which accounts can use it:** Brum's own accounts that have a **confirmed** email address (see [Email Addresses](#3-email-addresses)) and are not disabled. Accounts of the computer (Linux or Windows) and single sign-on accounts change their password there, so they get no link.

**Behind a reverse proxy:** the link starts with **Brum's public address** from the Email settings, so it works from outside your network too.

---

## 3. Email Addresses

### Adding and confirming your own

People add their address in **Settings → Account → Profile**. Brum then needs to know the address really is theirs before it sends password links there:

1. Under the Email field, click **Confirm it**.
2. Brum emails a **6-digit code**. Type it into Brum. The code works for 15 minutes, and stops after 5 wrong tries.

Until it is confirmed, the profile says *Not confirmed yet*, and "Forgot password?" sends nothing to it. Security notices still go to it. Changing the address makes it unconfirmed again.

These count as confirmed straight away:

* Addresses an **admin** types (in **Admin → Users** or the **New User** box).
* Addresses saved **before** confirming existed.
* An address a password link was used from, since only its owner could open the link.

### Asking people for an address

In **Admin Control Panel → Security & Safety → Email Addresses**, admins choose per role:

| Choice | What happens |
| :--- | :--- |
| **Off** | Nothing is asked. |
| **Remind** (default) | After signing in, people without a confirmed address get a box asking for one. **Later** hides it until the browser is closed. |
| **Require** | People without a confirmed address can do nothing else until they add and confirm one (or log out). Brum enforces it, also through its API. |

The rules only apply **while email is set up**. Single sign-on accounts are left out, since their address comes from the identity service. Accounts of this computer (Linux or Windows) are asked too, because Brum sends them security notices. When two-factor sign-in is also required, it is set up first.

The same page says whether email works, and lists **Brum accounts without an email address**, and those whose address is not confirmed yet: the people who cannot use "Forgot password?".

### Links from admins

When email is set up, admins never have to type or see someone else's password:

* **New User → Email them a link to choose their own password.** The person gets *Choose your Brum password* with their username and a button. The link works **once, for 72 hours**, and opens a welcome screen to choose a password. Until then nobody can sign in to the account: Brum gave it a random password nobody knows. Lost or too old? Use **Reset password → Email them a link**.
* **Reset password → Email them a link to choose a new one.** For an account with a confirmed address. The link works once, for 72 hours, and **their current password keeps working until they use it**: a gentle answer to "I forgot my password". When an account may have been taken over, choose *Generate* or *Set a password* instead: they end every login at once.

At most 3 links an hour per account. Sending one is written to the **Activity Log**.

---

## 4. Security Notices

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

## 5. Common Providers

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

## 6. Good to Know

### No encryption

With *None*, your mail password and every email travel **unencrypted** between Brum and the mail server. Only use it for a mail server on the same machine or your own trusted network.

### Several machines (Fleet)

Each Brum machine has its own email settings, and its own rules for asking for an address. Set up email on each machine whose accounts should get email.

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
