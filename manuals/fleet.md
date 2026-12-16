# Several Machines (Fleet)

Brum calls your machines together a **Fleet**: a desktop, a NAS, a media PC, a server in a cupboard. Each machine runs its own Brum. The one you open in the browser, your **main Brum**, reaches the others for you, so every file on every machine is a pane away.

This page covers setting one up, what you can do with it, who can do what, and how to take a machine out again. All settings are in the [Configuration Guide](configuration.md#fleet-federation-defaults--user-overrides).

> **Know this first.** A Fleet makes Brum a remote control for every machine in it: their files, and for admins their settings, terminals and services. The machines share one key that signs logins. Whoever has that key, or an admin login, can act as anyone, admin included, on all of them. Only add machines you own, keep the Fleet on your private network, and lock out any machine you remove: see [Removing a machine and locking it out](#removing-a-machine-and-locking-it-out).

---

## How it fits together

* **Each machine keeps its own files and its own rules.** Nothing is copied to a central place. When you open the NAS in a pane, your main Brum asks the NAS's Brum for the list, and the NAS's Brum decides what you may see.
* **One login for all machines.** The machines share a key that signs logins (the **Fleet key**), so a login on the main Brum is accepted by the others. Pairing codes hand out that key for you. It is also what makes a Fleet powerful: see [Safety](#safety).
* **Accounts with the same name.** A login is accepted, but the account must exist on the machine too. Admins and people who use several machines need an account with the same name on each one, or a link when the names differ: see [Different account names on different machines](#different-account-names-on-different-machines).
* **Only your private network.** Brum is made for your home network or an overlay network (Tailscale, NetBird, WireGuard). Never put any machine of the Fleet on the open internet.

---

## Setting up: a main Brum and two machines

The example uses a main Brum and two more machines, a NAS and a media PC. It takes about ten minutes.

### 1. Install Brum on every machine

Any of the ways in the [Installation Guide](../INSTALL.md) works, and machines may mix systems: Linux, Windows, Docker.

On the machines that join, Brum must listen on the network, not only on the machine itself:

* **Linux and Windows**: Brum listens on every network by default. If you changed that, open **Admin Settings → Server Settings → Network & Access** and set **Can be opened from** to **Every network this machine is on** (or one network address, such as the machine's Tailscale or NetBird address), then **Restart Brum now**. Desktop mode (`brum -s`) only listens on its own computer; run Brum as a service on machines that join.
* **Docker**: nothing to do; `-p 3140:3140` already makes it reachable.

Let port `3140` through the machine's firewall from the main Brum.

### 2. Make a code on the main Brum

Sign in as admin, click the machine name at the top left (**Fleet Control**) → **Manage Fleet** → **Add machine**. Brum shows a code such as `9WBN-C4C7`, with the commands to run. The code works **once**, for **10 minutes**.

Above the code Brum reminds you what you are about to do: the machine that joins gets the Fleet key, so it can act as any user, admin included, on every machine in the Fleet.

### 3. Join from the new machine

Pick one of these on the NAS:

* **Terminal** (Linux): `sudo brum join http://main-brum:3140 9WBN-C4C7 --name nas`, then restart Brum there. Without sudo, Brum stops and shows the command to run, because the service's data needs administrator rights. To join a Brum you run yourself (not the service), add `--user`.
* **PowerShell as administrator** (Windows): `& "C:\Program Files\Brum\brum.exe" join http://main-brum:3140 9WBN-C4C7 --name nas`, then restart Brum there.
* **Brum's own page** on the NAS (any system, and the way to go for Docker): sign in as admin, **Fleet Control** → **Manage Fleet** → **Join a Fleet**, type the main Brum's address and the code. Brum restarts by itself.

`main-brum` stands for the main Brum's address as the NAS sees it, such as `http://192.168.1.10:3140` or its overlay name. `--name` is the name the NAS is listed under; without it, the machine's own name is used.

The main Brum shows straight away that the NAS joined. Both machines now list each other as Fleet machines, marked `paired`.

Machines that joined also see **each other**: each one asks the main Brum for the Fleet's list shortly after it starts, every five minutes, and whenever Fleet Control is opened. The others show there marked **In this Fleet**. Only the main Brum adds and removes machines: when it removes one, the others drop it at their next check. The list is signed with the Fleet key, so a machine whose key is out of date gets none, and nobody on the network can slip in a machine of their own. Machines added by address on the main Brum are not passed on. Needs Brum 1.29 or newer on the main Brum and the machines.

**Who sees a machine**: on the main Brum, **Edit** on a machine that joined has **Who sees this machine**, a list of the other machines with a tick each (all ticked to start with, and machines that join later see it too). Untick a machine and press **Save**: it drops this one at its next check. Hiding is tidiness, not a lock: the hidden machine still accepts the Fleet's logins from anyone who knows its address. To keep people out of a machine, use its accounts and folder rules, or leave it out of the Fleet. Changes are written to the Activity Log.

From now on, whoever is admin on the main Brum is also admin on the NAS. The joining screen and `brum join` both say so.

### 4. Repeat for the media PC

Make a new code on the main Brum and join from the media PC the same way.

### 5. Use them

* **In a pane**: the paw button in a pane's toolbar (**Places & Fleet**) lists your machines; pick one to open it in that pane. The pane shows the machine's name next to the path.
* **Everywhere at once**: **Tools → All machines**.

### The Fleet Control window

**Fleet Control → Manage Fleet** lists this machine and every machine in the Fleet, each on a card with its system, Brum version and whether it is online. Click a card to see the machine's details on the right: its addresses, where it comes from, groups, start folder and the **Connection check** (whether it answers, its version and build; **Check now** asks again). To open a machine, use the paw button in a pane (**Places & Fleet**). Each card has:

* **Edit**: name, colour, groups and start folder. These only change how **your browser** shows and opens the machine; other people and the machine itself are not affected. **Undo my changes**, in the same form, brings back the machine as this Brum lists it. Machines added by address are changed for everyone (admins).
* Machines marked **In this Fleet** (on a machine that joined) come from the main Brum's list; they have no Remove there.
* **Remove** (admins, on the main Brum): see [Removing a machine and locking it out](#removing-a-machine-and-locking-it-out).
* **Leave this Fleet** (admins, on a machine that joined): on the main Brum's card instead of Remove. See [Leaving a Fleet](#leaving-a-fleet).
* **Still to rejoin**: after this machine became the main Brum, the old Fleet's machines until they join here; **Make code** makes their code. See [When the main Brum is gone](#when-the-main-brum-is-gone).

At the top: **Add machine** (a pairing code), **Fleet key**, **Join a Fleet**, and **⋯ More** with **Add by address (advanced)**, **Make an API token**, **Make this the main Brum** (on a machine that joined), and saving or loading the list of machines this browser knows. The ⟳ button checks again which machines are online.

### Adding machines by hand instead

Without a code, a machine can also be added by its address: **Manage Fleet → ⋯ More → Add by address (advanced)** (or **Add machine → Add a machine by address**), with its name, address(es), an API token made on that machine (or none, when all machines share one secret, set with `BRUM_JWT_SECRET` or `BRUM_JWT_SECRET_FILE`), start folders, colour, groups and read only. The token is kept encrypted. Such machines are changed or removed in the same list, and take effect at once. See [Shared Cluster Secret](configuration.md#1-shared-cluster-secret-brum_jwt_secret--brum_jwt_secret_file).

Machines can also still be written in `config.toml` under `[[fleet.nodes]]`; they show in the list locked. **Move these into Brum**, under them in Manage Fleet → Add machine (or **Admin Settings → Server Settings → Move them into Brum**), moves them into Brum's list, together with any other settings still in the file, and keeps a copy of the old file. Paired machines, machines added by address and machines from `config.toml` can be mixed.

---

## Working across machines

### Panes on different machines

Every pane can show a different machine, with up to four panes at once. Keys, tabs, views, viewers and the right-click menu work the same as on your own disks. Each machine can have a colour and tags, set in **Manage Fleet**.

### Copying and moving

With the two panes on different machines, <kbd>F5</kbd> (copy) and <kbd>F6</kbd> (move), and drag and drop, are done by the Brum servers, not by the browser:

* **Direct**: the receiving machine fetches the files straight from the sending one. When the two cannot reach each other, your main Brum passes the files between them. The task list says which happened.
* **Keeps going**: the copy runs on the main Brum. Closing or reloading the tab does not stop it.
* **Checked**: with **Security & Integrity Checks** on (the shield in the header, on by default), each file's SHA-256 is worked out on both machines and compared before the copy replaces anything. Files are written under a temporary name first, so a broken copy never overwrites a good file. A move removes the original only after its copy is checked.
* **Pause, Resume, Stop, Retry**: in the task list. **Retry** copies only what did not make it, and a large file continues where it stopped.

The details are in [Copying and Moving Between Machines](configuration.md#5-copying-and-moving-between-machines).

### Compare and sync

**Tools → Compare → Two folders** compares folders on any two machines: pick the machine for each side, or click **Use my panels**.

* **Quick or certain**: **Compare** looks at sizes and dates; **Compare contents** also compares checksums on each machine.
* **Make one side like the other**: preview what a one-way sync would copy, replace and remove, then run it, or save it as a scheduled backup in Backup & Sync.

### All machines

**Tools → All machines** works on several machines at once. Tick the machines, or pick a group (the tags you gave them):

* **Search**: find files by name on every ticked machine; results are grouped by machine, and a click opens the hit in a pane.
* **Same file**: check one path on every machine: which have it, which differ, and compare two of them.
* **Free space**: the drives of every machine side by side.
* **Send**: copy the files selected in a pane to several machines in one go (also from the right-click menu: **Copy To** → **Send to machines…**).

### System Dashboard

**Tools → System Dashboard** shows how each machine is doing, one tab per machine: CPU, memory, disks, network, temperatures, and for admins also the busiest programs, services and what Brum is doing. A coloured dot on each tab says at a glance if a machine needs a look. Each machine decides who may see its figures, and can stop sharing them with the Fleet in **Server Settings → System Dashboard**. See [System Dashboard](chewtoys.md#system-dashboard-tools--system-dashboard).

### Backups to other machines

**Backup & Sync** can back up to another Fleet machine, with schedules, old versions and restore. See [Backup & Sync](chewtoys.md).

---

## Who can do what

* **Accounts**: each machine uses its own account settings (home folder, allowed folders, read-only role) for the person signed in, so a person's limits on the NAS are the NAS's, not the main Brum's.
* **Folder rules**: on each machine, **Admin Settings → Folder Rules** says who may read a folder, write in it, or not touch it. See [Folder Rules](configuration.md#folder-rules).
* **Different names**: a person who is `alex` on one machine and `sam` on another can be linked; see below.
* **Your own settings** (theme, layout, columns and the rest) follow you to the other machines, with the newest change winning; folders and other things that belong to one machine stay there. See [Where Are My Settings Kept?](configuration.md#where-are-my-settings-kept).
* **Read-only machines**: a machine set to `read_only = true` is never written to.
* **Activity log**: each machine records who changed which files on it, also when the change came through the Fleet: **Admin Settings → Activity Log**, with a CSV download. See [Activity Log](configuration.md#activity-log).

### Different account names on different machines

The same person often has different names: `alex` on the Linux machines, `sam` on the Windows PC. When the Linux Brum opens the Windows PC in a pane, the login says `alex`, and the Windows PC has no such account, so it refuses.

Link the names on the machine that is opened (here the Windows PC): **Admin Settings → Users**, on the `sam` account, type `alex` in **Also accept Fleet logins named**, and **Save**. Logins named `alex` from the other machines then work there as `sam`: with sam's role, personal folder, allowed folders, folder rules and two-factor rules on that machine, and new files belong to sam.

* **The opened machine decides.** Only its admins make links; the machine that sends the login cannot.
* **Both ways means two links.** For the Windows PC to open the Linux machines too, link `sam` to the `alex` account on each Linux machine.
* **One name, one account.** A name can be linked to one account only, and a name that already has an account on that machine cannot be linked. If an account with that name is made later, it wins and the link is not used.
* **Only Fleet logins.** Signing in on the machine itself with the linked name does not work, and API tokens are never linked.
* **Recorded.** Each linked login is written once to the machine's **Activity Log** ("Fleet login alex from another Fleet machine acting as sam"), and so are changes to the links.
* **What a link allows.** Every machine of the Fleet can sign logins with any name (see [Safety](#safety)), so a link does not let more machines in; it decides which account a name gets on this machine.

---

## Removing a machine and locking it out

Every machine in the Fleet holds the Fleet key. Taking a machine off the list does not take the key back: a machine that still has it can sign in as anyone on all the others. To lock a machine out, Brum changes the Fleet key and gives the new one only to the machines that stay.

This is done on the **main Brum**, the one the other machines joined. On a machine that joined, the Fleet key screen says which machine manages the key.

### The Fleet key screen

**Fleet Control → Manage Fleet → Fleet key** shows how many machines share the key and when it last changed. The same line is at the top of Fleet Control, and in **Admin Settings → Security & Safety → Fleet**.

### Remove and lock out

**Remove** on the machine's card in **Manage Fleet** (also in the list under **Add machine**) offers two choices for a machine that joined with a code:

* **Remove and lock out** (recommended): removes the machine and changes the Fleet key in one step.
* **Only remove from the list**: for a machine you already wiped or retired. If it still exists, it can still sign in. Brum then shows a red reminder, in Fleet Control, on the Fleet key screen and on Security & Safety, until the key is changed or the machine joins again.

**Change Fleet key…** on the Fleet key screen does the same without removing anything, for example after a machine was stolen or wiped, or simply now and then.

### Before anything changes

Brum first asks every machine in the Fleet and shows what will happen:

* which machines get the new key, and which do not (not reachable, or running Brum older than 1.29): those must join again afterwards;
* **everyone is signed out on every machine** and signs in again once; you stay signed in where you made the change;
* **API tokens stop working**, on the main Brum and on the machines that get the new key, because they are signed with the key: Brum lists them so you can make new ones (**Admin Settings → API & Fleet Tokens**). A machine added by address with a token made on a machine that gets the new key needs that new token too;
* jobs still running, such as copies between machines, which may stop; better wait until they finish;
* visitors of password-protected share links type the password again.

Nothing happens until you confirm.

### Afterwards

A list shows each machine:

* **uses the new key**;
* **has the new key and switches at its first sign-in**: it got the key but not the final go-ahead (a network hiccup). It switches by itself the first time it sees a login made with the new key;
* **missed the new key**: it must join again.

Every change is written to the **Activity Log** on the main Brum and on each machine that switched.

### Joining again

A machine that missed the new key, or that you locked out and want back, joins again with a new code, as when it joined the first time:

1. On the main Brum: **Make code to rejoin** on the result list, or **Manage Fleet → Add machine**.
2. On the machine: **Fleet Control → Manage Fleet → Fleet key**. It says **This machine's Fleet key is out of date**; **Join again** opens with the main Brum's address filled in, so you only type the code. (**Join a Fleet** and `brum join` work as well.)

A machine that joins again from the same address keeps its place and name in the main Brum's list. A code is always needed: a locked-out machine can only come back when an admin on the main Brum lets it.

### Leaving a Fleet

On a machine that joined, the main Brum's card in **Manage Fleet** has **Leave this Fleet** (admins). Brum asks first, then:

* deletes the Fleet key and makes a key of its own, so nobody from the Fleet can sign in there any more, and API tokens made for the Fleet stop working there;
* takes the main Brum off its list; machines added by address stay;
* keeps you signed in; other people sign in again.

The main Brum still lists the machine afterwards: an admin there removes it (**Only remove from the list** is enough, since the machine no longer uses the key). To come back, join again with a new code. Leaving is written to the Activity Log.

### When the main Brum is gone

The main Brum is the only one that adds machines, removes them and changes the Fleet key. If it is gone for good (a dead disk, reinstalled, lost or stolen), the other machines keep working with each other, but nobody can add or lock out a machine any more. Then one of them takes over: on that machine, **Manage Fleet → ⋯ More → Make this the main Brum** (admins). When the main Brum does not answer, its details in Manage Fleet point there too.

Brum explains first, then:

* makes a new Fleet key, so logins and API tokens from the old main Brum stop working on this machine at once; you stay signed in, other people sign in again;
* takes the old main Brum off its list; if it ever comes back, it is no longer part of the Fleet;
* becomes the main Brum: it makes pairing codes and manages the Fleet key from now on;
* keeps the Fleet's other machines in its list as **Still to rejoin**, each with **Make code**.

Each of the other machines then joins the new main Brum: click **Make code** on its card, and on that machine open **Manage Fleet → Fleet key → Join again** (or **Join a Fleet**) with the new main Brum's address and the code. It forgets the old main Brum and its list, and shows up as a normal machine of the Fleet. A machine you do not want back: **Remove** on its card. Taking over is written to the Activity Log.

Use this only when the old main Brum is really gone. While it still runs, the two Fleets do not accept each other's logins.

### Keys set by hand

When the Fleet key is set by hand on the machines (`BRUM_JWT_SECRET`, `BRUM_JWT_SECRET_FILE`, `jwt_secret` or `jwt_secret_file`), Brum cannot change it. The Fleet key screen says so. To lock a machine out: make a new random key (`openssl rand -hex 32`), put it in the same place on every machine that stays, restart Brum on each, and remove the old key from the machine you lock out.

### Wiping a machine

To take Brum off a machine completely, see [Removing Brum and Starting Clean](start-clean.md). Remove it on the main Brum too; once it is wiped, **Only remove from the list** is enough, but **Remove and lock out** does no harm.

---

## Safety

* **The Fleet key is the Fleet.** Any machine that holds it can sign logins every other machine accepts, for any account name, admin included. Someone with administrator rights on one machine can read the key there. A Fleet is only as safe as its least safe machine: only add machines you own and keep up to date.
* **An admin login reaches everything.** Admins can open every machine's files, settings, terminals and services through the Fleet. Use strong passwords and turn on [two-factor authentication](configuration.md#two-factor-authentication) for admins.
* **Lock out what you remove.** Use **Remove and lock out**, or change the Fleet key after a machine was lost, stolen, sold or wiped. Brum keeps reminding you while a removed machine still has the key.
* **Unencrypted networks**: over plain `http` the key travels unencrypted while pairing and while it is changed, and so does everything else between the machines. A locked-out machine that can watch your network at that moment could read the new key. Keep the Fleet on your own network or an overlay network (Tailscale, NetBird, WireGuard), or turn on HTTPS (**Admin Settings → Server Settings → HTTPS**) on the machines; see [Machines on https](#machines-on-https).
* **Never on the open internet.** No machine of the Fleet should be reachable from the internet without a VPN or a reverse proxy with logins in front of it.
* **Reports**: see [Security](https://github.com/Woofson/brum/blob/main/SECURITY.md) for how to report a problem and the published advisories.

### Machines on https

When machines serve HTTPS ([HTTPS](configuration.md#https)), everything between them is encrypted: opened folders, copies, terminals, backups. Each Brum checks the other machine's certificate on every new connection:

* **A certificate browsers trust** (Let's Encrypt, `tailscale cert`) is accepted, as in a browser.
* **Brum's own certificate** is accepted only once this Brum remembers it for that machine. Pairing with a code remembers both machines' certificates by itself: over https the new machine does not send the code, but a proof made from the code and the certificate it sees, so someone listening in learns nothing, and someone in between is noticed.
* **Machines added by hand**, or written in `config.toml`: **Manage Fleet** → **Add machine** lists their certificates under **Certificates of machines on https**. **Compare and trust** shows the fingerprint. Check that the other machine shows the same one under **Server Settings → HTTPS**, then trust it.
* **An unknown or changed certificate is never accepted quietly.** Brum does not connect, says why, and Manage Fleet shows the new fingerprint. A machine that made a new certificate (by itself every two years or so, or with **Make a new certificate**) has to be trusted again on the others. A certificate that changed without that can mean someone is in between.
* Connections that are already open stay open; new ones check the certificate.
* Removing a machine forgets its certificate.

---

## When something does not work

| What you see | What to check |
| :--- | :--- |
| The machine shows as offline | Brum runs there, listens on the network (`host = "0.0.0.0"`, not `127.0.0.1`), and the firewall lets port `3140` through from the main Brum. |
| The machine says "unauthorized" or "This account does not exist on this machine" | Both machines share the same Fleet key (on the machine: **Manage Fleet → Fleet key** says whether its key is current; if not, join again with a new code), and your account exists on that machine with the same name, or your name there is linked; see [Different account names on different machines](#different-account-names-on-different-machines). |
| "This machine's Fleet key is out of date" | The main Brum changed the Fleet key while this machine was offline, or removed and locked it out. **Join again** with a new code from the main Brum; see [Joining again](#joining-again). |
| A machine "missed the new key" after a key change | It was offline or runs Brum older than 1.29. Update it if needed, then let it join again with a new code. |
| Scripts or tools stopped working after a key change | Their API tokens were signed with the old key. Make new tokens under **Admin Settings → API & Fleet Tokens**. |
| "This machine already uses a shared secret" when joining | The machine has `BRUM_JWT_SECRET`, `jwt_secret` or a secret file set. Remove it to join with a code, or give it the Fleet's key by hand. |
| "The code is wrong or has expired" | Codes work once, for 10 minutes. Make a new one. |
| "The certificate of … is not trusted yet" or "… changed" | The machine uses Brum's own certificate. In **Manage Fleet** → **Add machine**, compare the fingerprint with the one that machine shows under **Server Settings → HTTPS**, then **Compare and trust**. |
| Joining over https says the certificate changed during pairing | Something answered with a different certificate halfway. Try again on your own network. |
| A copy goes through the browser and asks you to keep the tab open | The other machine runs Brum 1.22 or older. Update it. |
