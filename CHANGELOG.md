# 📜 Changelog

All notable changes to **Brum** (formerly CommanderDog) will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [1.29.0] - 2026-12-16

### Security
- **Removing a Fleet Machine Now Locks It Out (GHSA-76w2-w6cw-q7fr, medium)**: Every machine in a Fleet holds the Fleet key, which signs logins for all of them. Taking a machine off the list did not take the key back, so a removed machine could still sign people in, admin included, on every other machine. **Remove** on a machine that joined now offers **Remove and lock out** (recommended): Brum changes the Fleet key and gives the new one only to the machines that stay. **Fleet Control → Fleet key → Change Fleet key…** does the same without removing anything. Before anything changes, Brum shows which machines get the new key, that everyone signs in again once, which API tokens stop working, and running copies between machines. A machine that missed the new key (offline, or an older Brum) joins again with a new code; **Join again** fills in the main Brum's address. Machines removed without locking out are listed in Fleet Control and on Admin Settings → Security & Safety until the key is changed. Every change is written to the Activity Log.

### Changes
- **How Powerful a Fleet Is, Said Plainly**: Making a pairing code says that a machine you add can act as any user, admin included, on every machine in the Fleet; joining says that whoever is admin on the main Brum is admin here too (also in `brum join`). Fleet Control and Security & Safety show how many machines share the Fleet key and when it last changed.
- **Machines in a Fleet See Each Other (Closes #214)**: Machines that joined now list each other, not only the main Brum. Each asks the main Brum for the Fleet's list shortly after it starts, every five minutes and when Fleet Control is opened; the others show there as **In this Fleet** and can be opened straight away with the Fleet's login. Only the main Brum adds and removes machines. The list is signed with the Fleet key, so a machine whose key is out of date gets none. Needs 1.29.0 on the main Brum and the machines.
- **Who Sees a Machine**: On the main Brum, **Edit** on a machine that joined has **Who sees this machine**, a list of the other machines with a tick each. Unticked machines no longer list it. This keeps lists tidy; it is not a lock, as the machine still accepts the Fleet's logins.
- **Leave this Fleet**: On a machine that joined, the main Brum's card in Fleet Control has **Leave this Fleet**. The machine deletes the Fleet key, makes a key of its own and drops the Fleet's machines from its list; you stay signed in. To come back, join again with a new code.
- **Fleet Control Tidied Up**: One card per machine with **Edit** and **Remove**; clicking a card shows its addresses, where it comes from, groups, start folder and the connection check. "Set Active" and the reset arrow are gone: **Edit → Undo my changes** forgets what your browser changed about a machine. Adding a machine by address, making an API token and saving or loading the browser's list are under **⋯ More**. Plain words throughout ("machines", not "nodes").
- **Shift+Delete Deletes Permanently**: Shift+Delete and Shift+F8 skip the trash in panels and in the picture and document viewers, always after the "cannot be undone" question, as the keyboard manual already said.
- **Removing Brum and Starting Clean**: A new manual explains how to remove Brum and all its data from Linux, Windows and Docker, or start again with a clean Brum.

### Fixes
- **Clearer Message When Another Machine Refuses Your Login**: The panel says "Can't sign in on …" instead of "Can't reach …" and explains why: the machine has no account with your name (with where to link it), or it does not share the Fleet key (join it again, after updating an older Brum). Fleet Control marks such machines **Can't sign in**, and the machine's details show whether your login works there. Before, such a machine looked online until it was opened, and was then marked offline.
- **A Terminal Whose Shell Ends at Once Stays Open**: When a shell ended right after starting, the terminal only flashed and closed. The tab now stays open with what the shell printed and how it ended (exit code and time); typing `exit` still closes it. Brum's log records each terminal's shell, folder and exit.
- **AltGr No Longer Triggers Shortcuts**: On keyboards where AltGr types characters such as `\`, `@`, `{` or `~` (Norwegian, German and others), Windows reports AltGr as Ctrl+Alt, so typing `\` or `~` outside a text box opened or closed the terminal. Characters typed with AltGr are never shortcuts now.
- **Machines Open in the Panel You Are In**: Choosing a machine in the machine menu at the top or in search always switched the left panel. It now switches the panel you are in.

## [1.28.0] - 2026-12-11

### Changes
- **System Dashboard (Closes #188)**: Tools → System Dashboard shows how this machine is doing right now: CPU (all together and per core, with the load), memory and swap, disks (space, reading and writing), network connections with their addresses and traffic, temperatures and fans where the machine reports them, and the system itself (name, system, how long it has been running, Brum version). CPU, memory, disks and network have small graphs of the last minutes, kept in the page only. It refreshes every 2, 3, 5 or 10 seconds or is paused (every 3 seconds by default, remembered per person), and measures nothing while it is closed or the browser tab is in the background. It only looks: nothing can be started, stopped or changed from it. It floats like other tools and can be docked into a Panel.
- **A Dashboard Tab for Every Fleet Machine (Refs #188)**: With other Fleet machines, the System Dashboard has one tab per machine, each with that machine's full dashboard. A dot on each tab shows at a glance how the machine is doing: green when all is fine, yellow or red when CPU, memory, a disk or a temperature needs attention, and grey when there are no figures (not reachable, not sharing, or an older Brum); point at a tab to see why. The open tab refreshes at the chosen speed, the others about every 15 seconds. The dashboard opens on the tab you last looked at.
- **Busiest Programs, Services and Brum's Own Work for Admins (Refs #188)**: Admins also see what Brum is doing (its own CPU and memory, logins in use, backups and copies running), the 15 busiest programs by CPU or memory with whose they are (never their command lines, which can hold passwords), and the machine's services with Need a look, Running and All (Linux with systemd, and Windows).
- **Who Sees the System Dashboard (Refs #188)**: Admins only by default. Admin Settings → Server Settings → System Dashboard lets an admin allow other roles, who then see the figures but not the programs, services and Brum's own work. Each machine decides for itself, and "Share this machine's figures with the Fleet" (on by default) can keep a machine's figures to itself. Also in `config.toml` as `[dashboard]` `allowed_roles` and `share_with_fleet`. Both are used straight away, without a restart.
- **Different Account Names on Different Machines (Closes #198)**: Admin Settings → Users → "Also accept Fleet logins named" links a name from your other Fleet machines to an account on this machine, for people whose account has another name here. The linked login gets this account's role, folders, folder rules and two-factor rules. A name that has its own account here cannot be linked (the real account wins), and links never apply to logins made on this machine or to API tokens. Each linked login, and each change to the links, is written to the Activity Log.
- **Your Settings Follow You Across the Fleet (Closes #196)**: Personal settings now go with you to your other Fleet machines: changes are passed on at once, a machine that was switched off catches up when Brum opens, and the newest change wins for each setting. Start folders, which machine each panel shows, the Fleet list, quick destinations, your own bin folder and hidden drives stay on each machine. On by default; the switch is in Settings → Account → Sync Between Devices. Resetting to Brum's defaults is per machine.
- **Enter Logs In to Remote Folders**: In the password box for SSH, SFTP and Windows/NAS shares, pressing Enter now logs in, as the Connect button does.

### Fixes
- **Brum No Longer Asks for the SSH Password in Every Folder**: When a connection was added without a password, the password box filled in your Brum account name instead of the user name in the connection. A first try with that name stayed remembered and was used again for every folder, so the box came back each time. The box now fills in the connection's user name, a login the server turns down is forgotten, and a newer login to the same server replaces the older one.
- **Times and Dates Follow Your Region Settings Everywhere**: The System Dashboard's times and temperatures, the HTTPS certificate dates and the two-factor device dates now follow Settings → Region & Formats (24-hour or 12-hour time, date style, °C or °F) instead of the browser's own style.
- **Clearer Message for Fleet Logins Without an Account (Refs #198)**: A login from another Fleet machine for a Brum account that does not exist here now says so, instead of a general refusal.

## [1.27.0] - 2026-12-07

### Changes
- **Email: Mail Server Settings and a Test Email (Refs #207)**: Brum can send email through your own mail server or email provider. Set it up in Admin Settings → Server Settings → Email (mail server, port, encryption, sign-in, sender name and address, and Brum's public address for links), then send a test email to check it. Saved changes are used straight away, without a restart. The password is stored encrypted and never shown again. Email is optional: without it, everything works as before. Each Fleet machine has its own email settings. See the new Email manual.
- **Forgot Password by Email (Refs #207)**: With email set up, the login page offers "Forgot password?" for Brum's own accounts. The emailed link works once and for 30 minutes, ends the account's other logins when used, and asks for the 2FA code if the account uses one. The page never says whether an account or address exists, and requests are limited per account and per address.
- **Security Notices by Email (Refs #207)**: Accounts with an email address get a short email when their password is changed or reset, two-factor authentication is turned off or reset, new recovery codes are made, or their email address changes (the old address is told, without the new one).
- **Email Addresses Set by Admins, Confirmed Addresses (Closes #207)**: Admins can set an account's email address in Admin Settings → Users. An address you type in yourself is confirmed with a 6-digit code sent to it; addresses set by an admin, and addresses saved before this version, count as confirmed. Password links only go to confirmed addresses. Admin Settings → Security & Safety → Email Addresses chooses per role whether an address is not needed, reminded about (the default) or required, only while email is set up, and shows which accounts have no (confirmed) address.
- **Set-Your-Password Links (Refs #207)**: New User can email the new account a link to choose its own password (valid for 72 hours), and Reset password can email a link while the current password keeps working until the link is used.
- **Admin Settings Tidied Up (Closes #211)**: The Administrator Control Panel is now called Admin Settings and works like Settings. Server Settings is one page, with its parts (Network & Access, HTTPS, Sign-in, Email, ...) listed under it in the sidebar instead of a row of buttons above the settings; clicking one jumps to it. Security & Safety lists its parts the same way. The search box is in the title bar and finds any server setting from every page. Saved settings are not changed.
- **Easier to Read Settings (Refs #211)**: In Settings and Admin Settings, the explanations under each setting are brighter and slightly larger, with more room between rows; switches that are off are clearly visible; and text boxes and dropdowns have clearer edges. Admin Settings → Users uses normal field names instead of tiny capitals. In both the dark and light themes.
- **Double-Tap to Go Up Can Be Turned Off on Touch Screens (Refs #209)**: Settings → Panes & Files → Browsing has a new switch, "Double-tap empty space to go up on touch screens" (on by default). Double-clicking with a mouse is not affected.

### Fixes
- **Double Tap on a Folder Opens It (Fixes #209)**: On touch screens a single tap opens a folder, so a double tap opened it and the second tap went straight back up, leaving the folder you came from highlighted. A tap within half a second after a folder opens no longer goes up.
- **Builds With Older Rust Versions**: Brum failed to build from source (for example the `brum` package on the Arch User Repository) with Rust versions older than the newest one, in the single sign-on code. It builds again with older versions.
- **Failed Single Sign-On No Longer Says "Signed In"**: When signing in through single sign-on failed, the page showed the error and also a "Successfully signed in via SSO" message. It now shows only the error.

### Internal
- **Old SoundDog Leftovers Removed (Closes #212)**: Old names for the media player kept for compatibility since #100 are gone; nothing used them, and one was defined twice. Panes saved with the old player docked open the media player. A new test makes sure no function name in the page code is defined twice.

## [1.26.0] - 2026-12-04

### Changes
- **HTTPS Built In (Closes #210)**: Brum can serve HTTPS by itself, so passwords, login cookies and files travel encrypted without a reverse proxy. Turn it on in Admin Control Panel → Server Settings → HTTPS, with Brum's own certificate or your own certificate files. Brum's own certificate is made for this machine's names and addresses (home network and VPNs), lasts 825 days and renews itself; the status shows its fingerprint to compare with the browser, with Download the certificate and Make a new certificate. Own files (Let's Encrypt, `tailscale cert`, your own certificate authority) are picked up again within a minute when they are renewed, without a restart. HTTPS uses the usual port (3140); plain http from other devices is sent on to https, while `http://localhost` on the machine itself keeps working. Turning HTTPS on or off is tried out for two minutes and undone unless you press Keep it, like a new address. Files that cannot work are refused when saved, a broken certificate stops the start instead of falling back to plain http, and `BRUM_HTTPS=off` gets you back in. Also in `config.toml` (`https`, `tls_cert`, `tls_key`, `tls_names`, `hsts`) and as environment variables (`BRUM_HTTPS`, `BRUM_TLS_CERT`, `BRUM_TLS_KEY`, `BRUM_HSTS`). Off by default. The manual explains how to trust Brum's certificate on Windows, macOS, Linux, Android and iPhone, and how to get a free Let's Encrypt certificate with Tailscale, acme.sh or certbot without opening anything to the internet.
- **Fleet Machines over HTTPS (Refs #210)**: Everything between Fleet machines on https is encrypted: opened folders, copies, comparing, terminals and backups. Each machine checks the other's certificate on every new connection: certificates browsers trust are accepted, Brum's own certificates only once they are remembered, and unknown or changed ones are refused, never accepted quietly. Pairing with a code over https remembers both machines' certificates, and the new machine sends a proof made from the code and the certificate instead of the code itself. Manage Fleet → Add machine lists the certificates of machines on https, with Compare and trust for machines added by hand or whose certificate changed.
- **Two-Factor Authentication (Refs #206)**: Brum accounts and Linux or Windows accounts can add a code from an authenticator app to their sign-in, in Settings → Account → Two-Factor Authentication: scan the QR code, confirm a code, and keep the 10 recovery codes for a lost phone. Turning it off or making new recovery codes needs the password and a code. Admins can require it per role (the account sets it up at its next sign-in and cannot turn it off), ask for the code on the lock screen too, let browsers skip the code for 7 to 90 days with "Remember this device" (each account sees and can forget its devices), and reset it for someone who lost their phone. Admin → Users shows who uses it and lists accounts without it. Logins from other Fleet machines without a code are refused where the account or its role requires one.
- **Sign-In and Locking Rules Enforced by Brum (Refs #206)**: How long a sign-in lasts, locking after a while without use, signing out after a longer while, and not locking during copies are now one card in Admin Control Panel → Security & Safety, and Brum itself enforces them, not only the open page. A locked login can only unlock or sign out, also in other tabs, through the API and after a restart, and signing out when idle happens also when the browser was closed. Changes apply at once. Existing settings are kept.
- **Passwords: Reset, New Password at Next Sign-In, Rules (Closes #205)**: Admin → Users → Reset password makes a new password (shown once) or sets one, and ends the account's logins. An account can be made to choose a new password at its next sign-in; until then Brum refuses everything else, also on other Fleet machines and for API tokens. New accounts get this by default, and so do the generated first admin password and `brum reset-admin-password`. New passwords need at least 12 characters (Server Settings → Sign-in) and may not be the username or the current password. Admins can no longer remove their own admin role, disable or delete themselves. Password changes, resets and refused tries are in the Activity Log.
- **Machine Name Badge and Login Page Belong to the Machine (Refs #196)**: The badge with the machine's name and the login page's title and line under it are now set once for the machine in Server Settings → Machine Name Badge & Login Page, and apply as soon as they are saved, without a restart. Before, they were personal browser settings, and an old name could travel to new installs. Old personal copies are removed.
- **New Accounts Start From Brum's Defaults (Refs #196)**: A new account, a fresh install or a reset now starts with Brum's default settings, instead of whatever the first browser remembered (which could belong to another account or an older Brum at the same address). "Reset to Brum's defaults" starts over in every browser. Sign-in, notes kept in the browser, game scores and window positions are kept.

### Security
- **Changing Your Own Password Asks for the Current One (Refs #205)**: Settings → Account → Password now asks for your current password, and wrong tries count like wrong sign-ins. Before, a signed-in page could change the password without it.

## [1.25.1] - 2026-11-20

### Fixes
- **A Wrong Password No Longer Locks the Computer's Account**: Signing in to Brum with a Windows or Linux account could get that account locked on the computer itself after a few typos. Brum asked Windows up to four times for every wrong password (and Linux up to five times), and the lock screen quietly sent a wrong password a second time through the login. Windows 11 locks an account after 10 failures by default, and some Linux systems (Arch Linux) after 3. Now a wrong password counts once on the computer: Brum only asks again when the refusal was not about the password, and stops at once when the account is locked, disabled or expired. Brum also pauses sign-in tries for an account after 2 wrong passwords in 15 minutes for Linux accounts and 3 for Windows accounts, before the computer would lock it, and says so on the login page and lock screen. The login page and lock screen share this count, and the right password clears it. Brum's own accounts keep 10 tries in 5 minutes.
- **Microsoft Accounts on Windows Confirmed (Closes #178)**: Signing in with a Microsoft account's email address, made possible in 1.21.0, is now confirmed on Windows 11. Brum remembers which form of the name Windows accepted and asks only that way next time, so a wrong password costs one failure there too.
- **Files Brum Creates Belong to You (Fixes #208)**: Under the Linux service, files saved, uploaded, created, copied, moved, unpacked or made by tools through Brum in your own folders were owned by root, so your own account could not change them without `sudo`. They now belong to your Linux account, and saving a file keeps its owner and permissions (including the executable bit). System folders and folders owned by others are left as they are. Nothing changes for the desktop app, Windows, root, or accounts without a Linux login.

### Documentation
- **Where Are My Settings Kept? (Refs #196)**: The Settings and Configuration manual explains the two copies of your settings (in each browser and on the Brum machine), why an old theme or name can come back after a fresh install, and how to start over with default settings everywhere.

## [1.25.0] - 2026-11-17

### Changes
- **Cloud Storage Through rclone (Closes #189)**: Jottacloud, Google Drive, OneDrive, Dropbox, Backblaze B2, pCloud and about 70 other services open in panes at `rclone://`, or through Cloud Storage in a pane's location menu. Browse, view, upload, make folders, rename, delete, and copy or move (F5/F6) between cloud storage and this machine's disks or between services. Admin Control Panel → Cloud Storage installs rclone from rclone.org, checked against rclone's published checksum (or uses the rclone package of your system or the one in the Docker image). It lists the services with Test and Remove, and adds Jottacloud with a personal login token from Jottacloud's website. Other services are set up once with `rclone config` and show up by themselves. The Linux service, Docker and the Windows service keep their services in Brum's own private rclone settings file and take over the remotes their account used before, once, so existing backups to `rclone://` places keep working. Administrators may use every service; other users need `remote`, `rclone` or a single remote (`rclone://jotta`) in their allowed folders. See the new Cloud Storage manual.
- **Six New Woofsons Themes**: Soft Amber Graphite, Ember Nordic, Iron & Amber, Blued Steel, Iron & Moss and Blued Olive, dark themes in the Woofsons style, now come with Brum.
- **Back Up a Folder, Back to Where You Were (Refs #200)**: Going up a level (Backspace, the ".." row, the path bar or the browser's Back) now puts the cursor on the folder you just left and scrolls it into view, instead of jumping to the top of the list. Going up several levels at once lands on the folder that held where you were.
- **Active Pane Glow Can Be Turned Off (Refs #200)**: Settings → Panel Border has a new "Active Pane Glow" choice: Soft (as before), Strong, or Off. With Off the active pane shows only its border and the bright dot on its pane button, and the dots of the other panes are dimmed. Together with a 0px border and no ring, panes are completely plain.
- **Pane Settings Popup Stays Open (Refs #200)**: The popup from a pane's number button now has the Active Pane Glow choice too, next to border width and ring style. Its buttons (colours, border, ring, glow, angle, moving the pane, Save All to Cloud) no longer close the popup: it stays open and shows the new choice, so several settings can be tried in a row. Clicking outside it or on the pane button closes it as before.
- **Settings Regrouped, Calmer Switches (Refs #203)**: Settings has seven pages instead of fifteen tabs: Account, Appearance, Panes & Files, Safety, Menus & Shortcuts, Apps & Add-ons and About. The sidebar lists the parts of the open page, and clicking one jumps to it. The Admin Control Panel is grouped under Users & Access, Server, Storage and Records, and Server Settings uses plain headings (Network & Access, Sign-in, Folders, Fleet, Defaults for New Users, ...) instead of questions. On/off settings are switches on the right of each row in soft colours, ticked boxes are a light tint instead of solid amber, and card headings are in normal text colour, so the text is easier to read. Saved settings are not changed; links from menus to the old places open the new page.
- **Settings in Plain Words, One Profile Page (Refs #203)**: The labels, explanations and choices in Settings and the Admin Control Panel are rewritten in everyday words (for example "Save files safely" instead of "Atomic File Writes", "Scroll panes together" instead of "Synchronize Pane Scrolling (Sync Scroll)", "Allowed services" instead of "Granular RBAC"). The ring choices around the active pane are None, Thin, Medium and Thick, in Settings and in the pane popup. Clicking your picture in the profile menu, and Profile & Password in the launcher, now open Settings → Account instead of a separate copy of the same form. The drag-and-drop question about checked copies is shown once, under Copying & Moving.
- **Find a Setting (Refs #203)**: Settings has a search box in its title bar. Typing lists every matching setting with the page and part it is on, best matches first (the setting's own name, then its section, its explanation and its choices). Clicking a match, or pressing Enter for the first one, opens its page and briefly highlights the setting. Escape clears the search and goes back to the page you were on. Settings you cannot use on this device or account are left out.
- **Admin Page for File Safety (Refs #203)**: The safety rules for everyone (the bin, the questions before deleting or replacing, checking copies, safe saving, Windows' own bin) are on their own page, Admin Control Panel → Security & Safety, next to auto-lock, with the same Save and Undo bar as Server Settings. Server Settings no longer has a Safety group; its search still finds these settings. Nothing saved changes.
- **Duplicate in the Right-Click Menu**: Right-click a file or folder (or several) and choose Duplicate to make a copy next to it, named like `report (copy).pdf`, then `report (copy 2).pdf`. Folders are copied with everything in them, and a copy never replaces another file. For one item the copy is selected with its name ready to edit (Esc keeps the suggested name). Offered for files and folders on the machine's own disks.
- **Tidier Right-Click Menu**: The menus for folders, files, several items and empty space are in a clear order: open first, then cut, copy, paste, copy to, move to and duplicate, then rename and delete, then download, share and archives, then tools, custom actions and new, and Properties last. Each item appears once (Batch Rename, Backup & Sync, Disk Usage, Git and the Sharing Center were each listed several times), Paste only shows when something was copied, Extract only for archives, and tools for a kind of file (PDF Studio, media player, 3D CAD Studio, browsing disk images, vaults) only for those files.
- **Same Menus on Phones and Tablets**: The Actions button and long-press open the same tidied menus. Touch tablets (up to 1366 pixels wide) now get the touch button bar with Copy, Move, Upload, Download, Delete and Actions instead of the F1–F10 key bar, as phones do; tablets used with a mouse keep the key bar. Keyboard hints (Ctrl+X, F2, ...) are left out of menus on touch screens. The pane's ⋮ menu uses the same words as the right-click menu and Settings (Copy To Other Pane, Scroll Panes Together: On/Off, Mount Remote Storage Here, ...).
- **Double-Click for a New Tab**: Double-clicking the empty part of a pane's tab row opens a new tab, like the + button.
- **Admin Rights in the Terminal Explained (Refs #199)**: The manual now explains why `sudo` does not work in the terminal of the Linux service, how to allow it on a machine without changing Brum's files, how to undo it, and what you give up. Brum stays locked down by default.
- **Tip When sudo Is Blocked (Refs #199)**: When `sudo` in a Brum terminal stops with "no new privileges", Brum shows a short tip once, with a link to that part of the manual.

### Fixes
- **Right-Click Menu Settings Now Apply**: Switching items off or changing their order in Settings → Menus & Shortcuts → Right-Click Menu had no effect on the menu. It now decides what the folder and file menus show and in which order, and the menu for several items follows the file list. Saved choices are kept; items added since are slotted in.
- **Settings That Did Nothing (Refs #203)**: "Confirm before deleting files", "Confirm before overwriting existing files" and "Remember last opened directories" under General had no effect; the working switches are in Safety and in Startup. The trash switch was shown twice and the second copy was not updated, and a second window title card saved over the first and its Reset cleared the wrong value. Each setting is now shown once, and the trash switch is saved to your profile like the others.
- **`/tmp` in Brum Is the Real `/tmp` (Fixes #201)**: The Linux service gave Brum and everything it started a private `/tmp` that was emptied on every Brum restart. Files saved there from a Brum terminal or panel disappeared, panels did not show the `/tmp` other programs use, and `tmux` or `screen` sessions started in a Brum terminal were cut off after a restart: they kept running, but could not be reached again. Brum now uses the machine's normal `/tmp`. Debian and Arch Linux upgrades pick this up after a restart. If you copied `brum.service` by hand or used `brum service install`, see "`/tmp` is the real `/tmp`" in the Settings and Configuration manual for the one extra step, and for how to switch the private `/tmp` back on.
- **LXC Install Script Works Again (Fixes #202)**: The install script for LXC and plain Debian/Ubuntu (`install.sh` in the Linux download, and the one-line install in the LXC / Proxmox manual) only installed anything when run inside a built source folder. The one-liner stopped with an error, and `install.sh` from the download did nothing. The script now installs from the download and from a source folder. On its own it downloads the latest release and checks it against the release's checksum file before installing. Running it again now upgrades without losing settings: your `/etc/brum/config.toml` and theme files are kept, and a changed shipped version is put beside them as `.new`. A running Brum is restarted, so the new version is used straight away. It no longer creates the unused `/data` folder.
- **Faster Page Loads (Refs #200)**: Every icon redraw asked the icon library to redraw all icons in the page, hundreds of them, including ones already drawn; this happened many times per refresh and while working. Only new icons and icons that changed are drawn now. Each pane's folder was also listed twice on every refresh; it is listed once. Drawing the panes on a refresh now takes a fraction of the time.
- **No More Theme Flicker on Refresh (Refs #200)**: A refresh showed up to three themes in a row: the one the browser remembered, the standard theme as a stand-in for themes from theme files and custom themes (only known once the machine's theme list arrived, which came last), and finally the right one. The theme list now arrives with your settings, the last theme shown is remembered in full, and the stand-in is never shown. A normal refresh applies the theme once; after choosing another theme in a different browser, it changes once.
- **Column Widths and Other Settings No Longer Reset (Refs #200, #196)**: Every settings save sent all settings, so a browser tab left open with older column widths put them back the moment any setting was changed there. A save now sends only the settings that changed. Also, when the page could not read your settings from the server on opening, nothing was saved for the rest of the visit; changes made then are now saved.

## [1.24.1] - 2026-11-16

### Security
- **Fleet Logins of System Accounts (GHSA-5ch7-vw5j-2fqv, medium)**: A login from another Fleet machine for a system account (a Linux or Windows login) that had not signed in on this machine yet took its role, home folder and folder limits from the machine that made it. An account that is an administrator on one machine was then an administrator on the others too, and was accepted even where no such account exists. Such a login now gets its role and home folder from this machine, as a direct sign-in here would, never more than the other machine gave it, and is refused if the account does not exist here. On Windows such an account counts as a normal user until it signs in there once. Brum accounts were not affected.

### Changes
- **Empty Folders Look Empty (Refs #197)**: Folders with content now have a solid icon and empty folders an outlined one, in the details list, the icon grid, the folder tree and the Nerd Font icon style. Folders on remote storage, where Brum does not look inside, stay solid, so nothing is wrongly shown as empty. Folders with their own icons (Downloads, Pictures, `.git` and others), icons you set yourself and the Emoji style are unchanged.

### Fixes
- **Folder Icon Colour Setting Works Again**: Settings → Folder Icon Color Accent had no effect on the standard icons, and "Follow Theme Accent" used a fixed amber instead of the theme's accent colour. Folder icons now use the chosen colour, or the theme's accent.
- **Linux Service Keeps Its Data in the Standard Places**: The Debian package created an empty `/data` folder, and Brum took any `/data` folder as a sign it was running in Docker. A normal Linux install then kept its database in `/data`, gave new accounts personal folders under `/data/users`, and wrote its logs into root's home folder. The service now keeps its database, keys and note attachments in `/var/lib/brum` and its logs in `/var/log/brum`, both created by systemd. `/data` is only used inside the Docker image. On its first start the service moves the data of an earlier version from `/data` or `/etc/brum` into `/var/lib/brum` once, all or nothing, and leaves a note in the old folder. `sudo brum reset-admin-password` and `sudo brum join` use the same database as the service. Brum started by an ordinary user keeps using that user's home folder.
- **Nothing of the Service in Root's Home Folder**: The system service also wrote Chewtoys, profile pictures, SSH host keys, empty theme folders and the default Notes folder into root's home folder, and unpacked disk images into root's cache. These now go to `/var/lib/brum`, and unpacked disk images to `/var/cache/brum`. On its first start the service moves what earlier versions left in `/root/.config/brum`. A `/root/Notes` folder made by an earlier version stays in use where it is.
- **Full Removal Removes the Sign-In Setup**: `apt purge brum` now also removes `/etc/pam.d/brum`, the sign-in setup the package made. A file of that name written by hand is left alone.
- **Arch Linux Keeps Your config.toml on Upgrades**: The AUR packages did not mark `/etc/brum/config.toml` as a settings file, so every upgrade replaced it with the shipped one and undid edits and "Move them into Brum". Pacman now keeps your file and puts a new shipped version beside it as `config.toml.pacnew`.
- **Service No Longer Retries Forever**: When the service could not start at all (for example after `/etc/brum` or the program was removed), systemd retried every 5 seconds without end and filled the journal for days. A missing `/etc/brum` no longer blocks the start, and after 10 failed starts in 10 minutes systemd stops trying and marks the service as failed. Crashes while running are still restarted. To start it again sooner: `systemctl reset-failed brum` and `systemctl start brum`.
- **Profiles No Longer Leak Between Accounts on One Browser**: The page kept a copy of the name, picture, email and bio in the browser, not tied to any account, and showed it for the next person who signed in there. One account's name and picture appeared for another, and saving the profile form could copy them into the wrong account. That copy is now only used in desktop mode and without sign-in; with sign-in, details always come from the signed-in account, logging out clears them, and copies left by earlier versions are removed.
- **Password Change Needs Confirmation**: The profile window opened from the avatar menu now asks for the new password twice and saves nothing when the two differ, like Settings → Account. All new-password boxes tell the browser not to fill in a saved password.
- **Own Logs for Brum Started by a User**: On a machine with the service installed, Brum started by an ordinary user picked the service's `/var/log/brum` just because it existed, could not write there and lost its logs. It now uses that folder only when it may write there, and otherwise its own folder in the home directory.
- **Windows Service No Longer Makes Personal Folders in the Windows Folder**: The Windows service runs as the SYSTEM account, whose own folder is inside the Windows folder. Brum built its pattern for new personal folders from that, so an account without a personal folder got (and had created) a folder like `C:\Windows\system32\config\<name>`. The pattern now uses the usual `C:\Users\<name>` folder, and Brum never creates personal folders inside the Windows folder. An empty folder made by an earlier version can be deleted.
- **Windows Checks That a Fleet Account Exists**: A Fleet login for a Windows system account is accepted only if that account exists on the Windows machine, as on Linux, and its personal folder is the account's real profile folder. Different names on different machines (for example `alex` on Linux and `sam` on Windows) can be bridged with a Brum account of the other name on the Windows machine (see #198).
- **`brum join` Without sudo Is Stopped on Linux**: On a Linux machine with the Brum service installed, `brum join` run without sudo joined the Fleet with the data of the user's own Brum instead of the service's, reported success, and the service never got the Fleet key. It now stops, shows the exact `sudo brum join ...` command to run and the restart step. Add `--user` to join the Brum you run yourself on purpose. A database named by its full path (in the settings file or `BRUM_DATABASE_PATH`) is taken as chosen on purpose.
- **Fleet Machines Accept Logins After a Password Change**: Each Brum counts, per account name, when all logins of that account were ended (a password change does this), and a login carries the count of the machine that made it. A joined machine compared that number with its own, unrelated count, so after a password change on either side, opening the other machine in a pane failed with "Unauthorized". A login now also names the machine that made it, and only that machine checks the count. A joined machine still checks the Fleet key, the expiry time and that the account exists there and is not disabled. Logins made before the update keep the old behaviour until you sign in again.
- **Settings No Longer Reset When Switching Browsers (Refs #196)**: When Brum opened, the browser could send its own, older copy of your settings to the server before reading the server's copy, so settings made in another browser (column widths, the helper bar and more) were reset. A browser now reads the server's copy first and sends changes only after that, also after unlocking a page opened while locked. On a new install, the first browser's copy still becomes the saved settings.
- **Database Location Stays in the File When Moving Settings**: "Move them into Brum" dropped lines from `config.toml` that matched Brum's defaults, including where the database is. That default depends on the machine (a `/data` folder makes it `/data/brum.db`), so the settings that only the file may hold, such as the database location, now always stay exactly as written.

## [1.24.0] - 2026-11-16

### Features
- **Fleet Machines Added by Address (Refs #195, Step 5)**: Manage Fleet → Add machine lists every machine in this Brum's Fleet: paired ones, ones added by hand, and ones still written in `config.toml` (locked). Admins can add a machine by its address (name, addresses, API token, start folders, colour, groups, read only), change it and remove it there; changes take effect at once. Tokens are stored encrypted and never sent to the browser. "Move them into Brum" also moves `[[fleet.nodes]]` from `config.toml` into this list, exactly as written; an entry that cannot be kept exactly (no address, or the same id or address as a paired machine) stays in the file, with the reason.
- **Move My Settings into Brum (Refs #195, Step 3)**: When settings are written in `config.toml`, Server Settings offers "Move them into Brum". The settings the page can manage move into Brum's database, and the file keeps only what Brum needs before it starts, plus anything that differs from Brum's defaults that the page does not offer. A copy of the old file is kept next to it (`config.toml.before-move-<date>`). Brum checks beforehand that it works exactly the same afterwards, and changes nothing if it would not, if the file cannot be changed (owned by another account, mounted read-only in Docker), or if the copy cannot be made. Settings whose values cannot be used as written (for example a shared folder that does not exist) stay in the file, with the reason shown. No restart is needed.
- **A Short config.toml for New Installs (Refs #195, Step 3)**: The `config.toml` shipped in every package and installer is now a few lines: where the database is, where Chewtoys are kept, and commented examples. Everything else is in Server Settings. Existing installs keep their own file (package managers and the Windows installer never replace it).
- **Server Settings Page (Refs #195, Step 2)**: Admin → Server Settings shows the server-wide settings in plain words, grouped by question: who can reach this Brum, who can log in, single sign-on, which folders people see, safety, several machines, terminal, Chewtoys, what everyone sees first, other services, and logs. Each setting says what it does; there is a search box, a folder picker for folders, a list editor for shared folders, and a save bar with Undo. Settings written in `config.toml` or set by an environment variable are shown locked with the reason. Saved changes are marked "After restart", and "Restart Brum now" restarts it from the page. A new address or port is checked before saving (it must exist on this machine and be free), the page follows Brum to the new port, and an admin there is asked to keep it: if nobody does within two minutes, Brum goes back to the previous address and port by itself. Every change, keep and undo is written to the Activity Log.
- **Server Settings Saved in Brum (Refs #195, Step 1)**: Server settings can now be saved inside Brum (in its database) instead of only in `config.toml`, as the base for an Admin → Server settings page. At start-up Brum takes its defaults, then the settings saved in Brum, then `config.toml` on top: anything written in the file still wins, and environment variables win over both, so existing setups behave exactly as before. Admins read and save them through `/api/admin/server-settings`; values are checked before saving (a port that cannot work, a folder that does not exist), passwords and keys are stored encrypted and never sent back to the browser, and changes take effect when Brum restarts. `allow_web_config_edit = false` blocks it entirely. The database location, the Fleet signing key, the lock switch, switching logins off and anything that names a program to run can only be set in the file. The start-up log line says how many saved settings are in use.

### Changes
- **Settings Manuals (Refs #195, Step 4)**: The Configuration manual is now "Settings and Configuration": where each kind of setting lives and which one wins, how to use Server Settings and change the address safely, moving settings out of an older `config.toml`, what stays in the file and why, and a table of every setting with its name in Server Settings, in `config.toml` and its default. The Windows, Docker, Fleet, single sign-on, reverse proxy, Android, LXC, Chewtoy and plugin manuals and the README point to Server Settings first. Corrected along the way: the manual named a `--config` option that does not exist (use `BRUM_CONFIG`), the single sign-on example used `backend` instead of `mode`, and the Android example used a `default_path` setting that does not exist.
- **Built-in Defaults Match What Was Shipped**: Without a setting in the file, the largest upload is now 20 GB (was 10 GB), admins may browse the whole machine, and the Home and Root bookmarks and the standard right-click actions are present, as every shipped `config.toml` already set. The header badge settings get the same defaults whether or not `[ui]` is in the file. New installs differ from the old shipped file only where Brum's own choice is better: personal folders follow the system (`C:/Users/{username}` on Windows, `/data/users/{username}` in Docker, `/home/{username}` elsewhere), and Syncthing is switched on when Brum finds it.
- **No Extra Trusted Web Address**: The shipped `config.toml` listed one extra web address under `allowed_origins`, so new installs trusted it for browser requests. It is no longer shipped; existing files may still have it and can drop it (in the file, or in Server Settings → Who can reach this Brum? after moving the settings into Brum).
- **File Safety in the Security Tab**: The "File Integrity & Transaction Safety" switches in Admin → Security & Integrity did not save anything (the bin switch only changed it for that browser). They are replaced by a link to Server Settings → Safety, where they now work for everyone; people still switch the bin on or off for themselves in their own Settings.

### Fixes
- **Move Button for Fleet Machines Only**: Server Settings showed "Move them into Brum" only while ordinary settings were still in `config.toml`, so machines written as `[[fleet.nodes]]` could not be moved once the settings had been. The button now shows whenever anything can move, and Manage Fleet → Add machine has a "Move these into Brum" button under the machines still written in the file. The "Config" label on Fleet Control cards points there.
- **Fleet Control List Scrolling**: The Registered Nodes list in Fleet Control scrolled sideways when a machine showed its system, version and labels, and was held at a fixed height beside a taller form, so it scrolled up and down and cut off the last machine. Card lines now wrap, the list never scrolls sideways, and it uses the full height beside the form (on narrow screens the whole window scrolls instead).

## [1.23.1] - 2026-11-15

### Fixes
- **Windows Without the Visual C++ Runtime (Refs #181)**: `brum.exe` needed Microsoft's Visual C++ runtime (`VCRUNTIME140.dll`), which a fresh Windows does not have: Brum would not start there, and the installer stopped at a "DLL not found" message. The runtime is now built into `brum.exe`, and the release checks that it stays that way. The winget package also lists the runtime as a dependency.
- **Silent Installs**: A silent install (winget, scripts) no longer starts the tray icon, which kept the install from finishing; it starts at the next sign-in.

### Changes
- **Windows Build Check**: A workflow started by hand builds `brum.exe` like a release, checks it and offers it as a download, without publishing anything.

## [1.23.0] - 2026-11-15

Brum as the file manager for all your machines. **All Fleet machines should be updated together**: copies, Compare and pairing between machines need 1.23.0 on both sides (older machines get a clear message and the previous behaviour).

### Security
- **Fleet Machines on the Login Page (GHSA-8rgf-8pgm-v444, low)**: The settings the login page reads (`/api/config`) also listed the Fleet machines from `config.toml`, with their names and addresses (not their tokens), to visitors who were not signed in. They are now only sent to signed-in people.

### Features
- **Copies Between Machines (Closes #190)**: F5/F6 between two Fleet machines run on the servers instead of in the browser: the receiving machine fetches the files straight from the sending one, or this Brum passes them on when the two cannot reach each other. Copies keep going after the tab is closed, can be paused, resumed, stopped and retried (an interrupted file continues where it stopped), and every file is checked with SHA-256 on both machines before it replaces anything when Security & Integrity Checks are on. `[fleet] transfer_jobs` (default 2) sets how many run at once.
- **Compare Across Machines (Closes #191)**: Compare (F9) has a machine choice per side and takes each panel's machine. Each machine lists, and with Compare contents checksums, its own side. **Make right like left** / **Make left like right** preview exactly what will be copied, replaced and (only if ticked) moved to the trash, then run as a copy between machines. **Save as backup…** opens Backup & Sync with the same folders.
- **All Machines (Closes #192)**: Tools → All machines: search a name on every machine at once, check whether a file is the same everywhere (and show two side by side), see free space on every drive, and send files to several machines (right-click → Copy to… → Send to machines…). Pick machines by group (the Fleet entries' tags).
- **Activity Log (Refs #193)**: Admin Panel → Activity Log records who changed which files, shares, accounts and settings on each machine, including refused attempts; search, filter and download as CSV. Kept 90 days by default (`[activity]`).
- **Joining with a Pairing Code (Refs #193)**: Fleet → Add machine shows a one-time code (10 minutes); on the new machine run `brum join <address> <code>` or use Fleet → Join a Fleet. Both machines then accept each other's logins and list each other; nothing is written into `config.toml`.
- **Folder Rules (Closes #193)**: Admin Panel → Folder Rules, or `[[access.rules]]` in `config.toml`: who may read, write or not touch a folder on each machine. The most specific folder wins, a rule can also open a folder, and folders holding something closed cannot be copied, downloaded or deleted around it. A login from another Fleet machine now gets that machine's own settings for the account.

### Changes
- **Start-up Messages**: Shorter and correct: version, settings file and logs in two lines, "Brum is running: open http://localhost:3140" with the address for other devices, and a first-login box that names the right place to change the password. Hints about the first password and the Fleet secret appear only when they apply.
- **Search** runs off the threads that answer requests, so a long search no longer slows Brum down.

### Fixes
- **Panels After Server Tasks**: Panels refresh again when a copy or other server task finishes.
- **Password Advice**: The first-login note, `brum reset-admin-password` and the manuals point to the avatar menu → User Profile & Account Settings for changing a password.

## [1.22.0] - 2026-11-14

Includes the security fixes and fixes listed under 1.21.1, which was not released on its own. **Upgrading is recommended for all-users Windows installs.**

### Features
- **Windows Tray Icon (Closes #184)**: A Brum icon by the clock shows whether Brum is running, with the version and address on hover. A left-click opens Brum; the menu offers Open as app window, Copy address, the logs and data folders, starting, stopping and restarting the service (with administrator approval) and Quit. It follows your own desktop mode when that runs, otherwise the Windows service. `brum tray install|uninstall [--all-users]` starts it at sign-in; the installer offers this, on by default for desktop installs. `--minimized` starts desktop mode with only the tray icon, and `enable_tray = false` switches the icon off.
- **Signing Secret from a File (Closes #186)**: The shared Fleet login secret can be read from a file with `BRUM_JWT_SECRET_FILE` or `jwt_secret_file` in `config.toml`, for Docker secrets and other secret stores. Brum refuses to start when the file is missing or empty, names the secret's source in the log, and warns when the secret is short or the file is readable by others.
- **One Fleet Machine, Several Systems (Closes #187)**: A Fleet machine that boots into different systems (for example Linux and Windows) can be one entry with several addresses (`urls`) and a start folder per system (`start_paths`). Brum uses whichever address answers, shows which system is running, opens that system's start folder and moves to the other address after a reboot. Existing entries keep working unchanged.

### Changes
- **Settings Clean-up (Closes #185)**: Start Minimized, the window frame switch and the global summon hotkey, left over from the old desktop window, did nothing and are removed, together with the `--no-decorations`, `--frameless` and `--decorations` start options. Older config files that still contain them keep loading.
- **Smaller Download**: Eleven unused pictures (about 6.4 MB) are no longer built into Brum.

### Documentation
- **Configuration and Docker Manuals**: The shared cluster secret, reading it from a file, Docker secrets, and Fleet machines with several systems.
- **Windows Manual**: New Tray Icon section.

## [1.21.1] - 2026-11-13

Not released on its own; these changes first ship in 1.22.0.

### Security
- **Windows Service Database (GHSA-9qgm-hfjj-hxq4, medium)**: On all-users Windows installs with the shipped `config.toml`, the Brum service kept its database in the install folder (`C:\Program Files\Brum`), which every local account can read. It held Brum's user list with password hashes, sessions, shares and settings. Saved passwords stayed encrypted. On Windows, a bare `database_path` no longer depends on the folder Brum starts in: installed copies running as the service or administrator use `C:\ProgramData\Brum` (open only to the system account and administrators), other users use their own `%APPDATA%\Brum`, and portable copies keep it next to `brum.exe`. The first start as the service or administrator moves the database, its key file, the first-login note and Proton files there. If untrusted accounts use the machine, change the passwords of Brum's own accounts.
- **System Status Before Login (GHSA-6p5c-gr9f-gxx7, low)**: With login switched on, the status answer used by the login page also told visitors who were not signed in which system account Brum runs as and its home folder. Those two details are now only sent after login.

### Fixes
- **Admin Password Reset from Any Folder**: `brum reset-admin-password` finds the service's database no matter which folder the terminal starts in. Without administrator rights on Windows it says it is using your own desktop-mode data.
- **Microsoft Accounts on Windows (#178)**: When Windows refuses every form of a Microsoft account address, the log explains the usual cause: Windows has no saved password for that account (passwordless or PIN-only sign-in), and signing in to Windows once with the password fixes it.
- **Home Folders from Other Systems**: A home folder written for another system, such as `C:\Users\bolt` in a profile on Linux, is ignored instead of being created as an odd folder next to Brum.
- **Which Config File**: The log names the `config.toml` in use at start-up, for both the program and the Windows service.
- **Config Editor and Windows Paths**: Settings such as `start_path = "C:\Users\bolt"` can be saved from the config editor. Brum repairs only the lines TOML would reject and says which ones.
- **Fleet Lists**: Fleet machines removed from or renamed in `config.toml` no longer linger in each user's saved Fleet list, and two entries for the same address are merged.

### Documentation
- **Windows Manual**: Where Brum keeps its data, which `config.toml` is used, and running the reset command from any folder.

## [1.21.0] - 2026-11-12

### Security
- **Windows All-Users Install (GHSA-385p-4c6h-62cr, high)**: The Windows installer, when installing for all users, let every signed-in Windows account change the install folder and fully control the shared data folder (`C:\ProgramData\Brum`). Another account on the same computer could replace the program run by the Brum service, or read Brum's key file and use it to sign in to Brum or read saved passwords. The installer now keeps the standard install-folder permissions, limits the data folder to the system account and administrators, and repairs existing installs. Brum also locks its key file and first-login note to its own account. **Upgrading is strongly recommended for all-users Windows installs.** On Windows, everyone signs in again once and API tokens must be created again. Desktop mode started without administrator rights now keeps its data in the user's own profile, so it starts fresh after the upgrade. The portable ZIP, Scoop, per-user installs and other platforms were not affected.

### Features
- **First Admin Password (Closes #179)**: The note with the first admin password (next to the database) now stays until that password is changed, instead of vanishing on the first admin login. While it exists, the login page shows where it is (never the password itself). The log explains when `default_admin_pass` in `config.toml` no longer applies, since it is only used on the very first start.
- **Admin Password Reset**: `brum reset-admin-password`, run on the Brum machine, gives the built-in admin a new password, prints it and saves it to the note. On Windows, run it as administrator for the service's data.

### Fixes
- **Microsoft Accounts on Windows (#178)**: Signing in with a full address (`me@mail.com`) now passes it to Windows the way Windows expects, and `MicrosoftAccount\me@mail.com` reaches the same Brum profile. Home folders come from the account's real profile folder. Every refused Windows sign-in is logged with Windows' reason in plain words.
- **winget (#181)**: The package files describe the real installer with per-user and all-users choices and the correct checksum, and each release is submitted to the Windows Package Manager catalogue.
- **Scoop (Closes #182)**: `scoop bucket add woofson https://github.com/Woofson/scoop-bucket.git` and `scoop install brum` work, with a checked download and a desktop shortcut.
- **AUR brum-bin and Release Checksums (Closes #183)**: Release files and `SHA256SUMS.txt` now come only from the release build, so the `brum-bin` checksum always matches the published package.

### Documentation
- **Windows Manual (Closes #180)**: New "First Login & Windows Accounts" section: the first admin password, when `default_admin_pass` applies, resetting the admin password, which `config.toml` is used, and signing in with local, domain and Microsoft accounts.

## [1.20.0] - 2026-11-11

### Features
- **Timestamp Converter (Closes #173)**: A built-in Chewtoy for times and dates. Paste Unix time (seconds to nanoseconds, guessed from the number of digits), an ISO 8601, RFC 3339 or RFC 2822 date, or a whole log line, and see it as your time, UTC, every Unix form and the common text formats, with how long ago it was. Compare one moment across favourite time zones, work out the time between two moments, and add or subtract periods such as `90d` or `1 year 2 months`.
- **Cron Builder (Closes #172)**: A built-in Chewtoy for cron schedules. Build one in plain words (every few minutes, weekdays at 09:00, the last day of the month, the first Monday…) or paste a cron line to read it back, with mistakes explained. Shows the next five run times, the crontab line and the systemd timer form, and says plainly when a schedule cannot be written as one cron line.
- **Samba Hint in Backup & Sync**: Choosing a Samba remote through rclone notes that the first folder is a share on the server, which must already exist.

### Fixes
- **Backup & Sync with rclone (#168)**: Stop interrupts a running rclone step at once instead of waiting for the current file. Steps that get no answer give up after 2 minutes; copies give up only when no data moves for 2 minutes. A destination that cannot be used (such as a Samba share that does not exist) stops the run at the start with one clear reason, instead of every file failing slowly, and common rclone errors are explained in plain words.
- **Disk Images**: Before unpacking a compressed image Brum checks there is enough free space and says so clearly if not, and opening the same image twice while it unpacks reuses the first copy.

## [1.19.0] - 2026-11-06

### Features
- **Proton Drive (Closes #169)**: Proton Drive works as a place in Brum through Proton's official command-line tool. Settings installs it with one click (checked download, also on Alpine/Docker) and signs in through a link or QR code, per Brum user. Browse, open, upload, download, rename and delete in the file panels; reach it from the Places (paw) menu; use it as a Backup & Sync destination (Copy, or Copy and keep old versions, with Proton keeping the versions); and make public share links, with optional password and expiry, from the right-click menu.
- **Collections on a New Machine (Closes #166)**: Open a collection made on another machine from a git remote or a folder. Files that were in a home folder go to your home folder, even with a different username; everything else keeps its full path. Restoring into the original places first shows every file and where it lands; files Brum may not write are skipped and listed in the log.
- **Encrypted Files in Collections (Closes #167)**: Mark files or patterns (for example `.ssh/id_*`, `.env`) to be stored encrypted, so a pushed repository does not reveal them. A passphrase unlocks them, kept in Brum's settings and never in the repository; changing it keeps every saved version readable. Restores decrypt them and make them private to their owner, the preview offers to encrypt files that look like keys, and opening a collection asks for its passphrase. A lost passphrase cannot be recovered.
- **Workbench (Closes #170)**: A built-in Chewtoy with workshop conversions and calculators: units, inch fractions, wire gauges, Ohm's law, resistor colour codes, LED resistors, voltage dividers, cable voltage drop, battery runtime, tap drills and clearance holes, drill sizes, material weight, areas and volumes, spindle speeds, gears, levers and slopes. Type "m6", "12 awg" or "1/4-20" to jump straight to the answer; pin favourites; click a result to copy it.
- **Subnet Calculator (Closes #171)**: A built-in Chewtoy for IPv4 and IPv6 subnets: network, broadcast, host range, masks and splitting a network into smaller ones.
- **Loading Message in Viewers**: Pictures, documents and media that take a while to arrive (Proton Drive, SFTP, Fleet machines) show a loading message instead of a broken file.

### Fixes
- **DeltaCopy to Remote Places**: Copying with DeltaCopy to a remote place uses the normal copy instead of making a local folder with the place's name and reporting success.
- **Collections**: A tracked single file that does not exist yet (as on a new machine) can be restored, and a collection whose remote still points at an empty default branch opens correctly.

### Changes
- **About Page**: One About page in Settings, rewritten around Brum as a file manager for all your places.

## [1.18.0] - 2026-11-05

### Security
- **Saved Credentials and Login Secret (GHSA-f63j-9gj5-cxcc, high)**: Passwords and tokens Brum keeps to use again (bookmark and shared-mount logins, SFTP and Fleet logins of backups, Fleet tokens in user settings) were stored readable in the database, and installations without a configured `BRUM_JWT_SECRET` kept their login signing secret there too, so a copy of `brum.db` could reveal logins or be used to sign in. They are now encrypted with a key kept outside the database (`brum-secrets.key` next to it, or `BRUM_SECRETS_KEY`), and the node-local signing secret is derived from that key. Existing values are converted on first start. **Installations without a configured secret sign in again once, and API tokens made there must be created again.** Keep `brum-secrets.key` with the database: without it, saved passwords must be entered again.
- **Compare Safeguards**: Comparisons run off the request threads, can be stopped, and stay on one drive, so a very large comparison can no longer make the server stop answering.

### Features
- **Backup & Sync, Rebuilt (Closes #161)**: A list of your backups with plain status lines; New backup in four steps (what, where, how, when) with a preview before the first run; Copy, Copy and keep old versions, and Keep two folders the same (which remembers deletions); several folders per backup; schedules every few minutes, hours or daily; a per-file log of every run (kept 90 days, downloadable); Restore from the latest backup or a dated set of old versions, into a separate folder by default and into the original folder only after confirming. Destinations: folders and mounted shares, SFTP (for example a Hetzner Storage Box), rclone remotes and other Brum machines in the Fleet; rsync can do the copying over SSH. Old jobs are carried over automatically.
- **Git Collections (Closes #162)**: Backup & Sync can keep a history of scattered files and folders (configs, `/etc` files, projects) in one git repository, at their real paths, with a version saved each run, an optional remote and Push, warnings for likely keys and large files, and restore from any saved version.
- **Compare (Closes #163)**: One tool for two folders (including subfolders, a plain summary, a Differences filter, copying across in either direction), two files and finding duplicates, replacing Compare & Diff and the Duplicate Finder. Asks before very large comparisons and has a Stop button.
- **Region & Formats (Closes #164)**: Settings → General chooses 24- or 12-hour time, date style, number style, file sizes (KB, KiB or kB), measurements, temperature and the first day of the week, saved per user. Used across file lists, Backup & Sync, Compare and more, and passed to Chewtoys.
- **Tailspin (Closes #160)**: An optional Chewtoy with a decision wheel, yes/no and dice (one die, D&D and Yatzy), kept in the repository as `plugins/tailspin.grr`.

### Fixes
- **Backup & Sync**: Backups no longer stop at 10,000 files, a slow backup is never started twice, folders named `_archive` are backed up, skip rules match whole names, and the folder Browse button works.
- **Compare**: Folders with different contents are no longer shown as identical, and copied files land in the matching subfolder instead of the top folder.
- **Windows Build**: Two unused-import warnings removed.

### Changes
- **Chewtoy Guide**: Chewtoys run sandboxed and cannot run programs on the server; the guide no longer describes backend scripts.
- **Shortcuts Manual**: A shortcut that never existed (`Ctrl+Shift+S`) was removed.

## [1.17.0] - 2026-11-04

### Security
- **Chewtoy Files (GHSA-pv23-5739-f2h3, high)**: A logged-in user could read files outside a Chewtoy's folder through its file addresses. Chewtoy files are now only served from inside their own folder.
- **Page Files (GHSA-qvqw-wx9j-7fcr, high)**: When Brum was started from a folder that holds a `frontend` folder (for example from a source checkout), files outside it could be read without logging in. Page files are now only served from inside that folder.
- **Notes Export (GHSA-rc6h-m6rf-x5j7, medium)**: A note's category or section could make the export write files outside the notes folder. Each is now kept as a single folder name inside it.
- **Login Kept from Page Scripts (Closes #155)**: The web page no longer keeps the login itself. It lives only in a protected cookie that scripts on the page cannot read, named after the port so two Brums on one computer keep separate logins. Logins from older versions are moved over once, so nobody has to log in again. Scripts and API tokens work as before. The terminal no longer puts the login in its address, and the Fleet terminal relay no longer passes the browser's login to other nodes.
- **zstd Update (Closes #150)**: zstd and the page compression libraries moved to the fixed versions, clearing all zstd advisories. SquashFS images use Brum's zstd through a small plug-in until the SquashFS library catches up. zstd files from the trial versions before zstd 1.0 (2015–16) are no longer read.
- **Chewtoy Sandbox**: Sandboxed Chewtoys load their files through short-lived signed addresses, so they also work with login on. The starter template uses only the message bridge.

### Features
- **Compressed Disk and CD Images (Closes #159)**: `.iso`, `.img`, `.raw`, `.dd` and `.bin` images compressed with zstd, gzip, xz or bzip2 open like the uncompressed ones: CD/DVD (ISO 9660 and UDF), SquashFS, disks with partitions or a bare filesystem, and partclone/FOG backups (now also xz and bzip2). Brum unpacks an image once, with progress and cancel in Tasks, and addresses keep the original name. They show the disc icon.
- **Unpacked Image Cache Setting**: Admin panel → Remote Storage & Mounts → Unpacked Image Cache sets how many days unused unpacked copies are kept (default 7, 0 = until cleared), shows the space used, and has Clear now.
- **Calculator, Colours and Tetrion as Chewtoys (Closes #157)**: The three are built into Brum and installed on first start as ordinary Chewtoys. They update automatically with Brum, stay removed once uninstalled, and Settings → Chewtoys can install, update, reinstall or download them. They fit phone and tablet screens.
- **Colours (Closes #154)**: New colour picker Chewtoy with OKLCH, HWB, HSL, HSV and RGB sliders, every format with copy, shades, harmonies, WCAG contrast, saved colours, the Brum theme palette and an eyedropper. Fits without scrolling, with two columns on wide screens.
- **Chewtoy Bridge (Closes #156)**: Sandboxed Chewtoys get their own storage, clipboard, eyedropper, scores and the theme palette through Brum.
- **Open With and Custom Actions (Closes #153)**: Custom Actions have their own right-click entry for files, folders, selections and empty space, with matching built-in Shell Actions, and show what the command printed. Open With is offered in the desktop app and on localhost.
- **Hide Manuals in Notes**: Settings gains "Show Brum manuals in Notes" (on by default).

### Fixes
- **Manuals in Notes**: Brum's manuals open again in Notes instead of failing with "file not found".
- **Fleet Node That Does Not Answer (Closes #158)**: The pane keeps the node's name and folder and shows "Can't reach" with Try again and Back to Local Host, instead of showing a local folder under the remote name. Background refreshes leave it alone.
- **Keyboard in File Panes**: Arrow keys, Space and Enter work again in the file panes. Game keys go to the Chewtoy that was last clicked or opened.
- **Tetrion Keys**: Up drops the piece to the bottom, Down drops fast, and Space/E/X and Q/Z rotate, so it can be played with the arrows alone.

### Changes
- **Built-in Calculator and Tetra Removed**: Docked panes and Tools menu entries move to the Calculator and Tetrion Chewtoys. Packages no longer ship separate `.grr` files.
- **NoteDog and TetraDog Names Retired (Closes #147)**: The server, web page and settings use Notes and Tetrion. `[notedog]` in `config.toml`, the old addresses, saved settings, score tables and note history keep working and are moved over once.

## [1.16.0] - 2026-11-03

### Security
- **Shell Actions, Custom Actions and Open With (GHSA-vqc6-335r-r2m4)**: File names, folders and selections are handed to these commands as separate values instead of being written into the command text, so a file name can never run as a command. Existing commands, including the `{file}`, `{dir}`, `{selection}`, `{target_pane}` and `%1` tokens, keep working. Upgrading is strongly recommended, especially if guests can upload through dropbox shares.
- **Strict Page Policy (Closes #152)**: The main app now runs only Brum's own script files. Every button, menu and dialog was rewired from inline handlers to named actions, so injected script cannot run even if a page shows untrusted text by mistake. Note and document previews can never carry actions.
- **Log Levels**: Access messages are logged at a level that fits. Brum's own page checking the session while logged out, expired logins and ended sessions are info; requests from elsewhere without a login, and forged or revoked tokens are warnings; login, unlock and share password or email rate limits are errors.

### Fixes
- **Diagrams, Maps and 3D**: Mermaid diagrams, the Media Inspector map and the 3D CAD viewer work again. Mermaid 10.9.8, Leaflet 1.9.4 and three.js 0.160.0 are now bundled with Brum instead of loaded from the internet, which the page policy had blocked since v1.15.0. 3D previews on share pages work again too.
- **Usernames and Messages with an Apostrophe**: Admin user buttons (enable/disable, save permissions, delete, all folders), copying a task fault message, and Chewtoy entries in the right-click menu no longer break on names with an apostrophe.
- **Chewtoy Window Buttons**: Dock, maximize and close work on the first Chewtoy window you open.
- **Settings Links**: "Configure Handlers", "Manage Shell Actions" and "Manage Templates" in the right-click menu open Settings, and "Copy Path" in the panel tab menu copies the path.
- **Checksum Dialog**: Shows the file, size and SHA-256 hash as plain lines instead of raw HTML tags.
- **Shell Actions with Spaces**: Built-in Shell Actions (line count, MD5 and others) work on file names that contain spaces.
- **Docker**: The image includes the programs Brum's tools need, and the terminal in Docker is documented.

### Changes
- **Panel Header**: The Back, Forward and Up buttons are removed. Go up with the `..` row, a double-click on empty space, Backspace, or the mouse back button.
- **Hex Editor**: One click listener per byte view instead of one per byte, which keeps large files responsive.

## [1.15.0] - 2026-11-02

### Security
- **Security Hardening**: Shares, logins, per-user data, the Docker image and the page security policy were hardened. Upgrading is strongly recommended, especially for multi-user and internet-facing installs.
  - Share passwords and email checks are remembered in a secure cookie instead of the link, and the file list stays hidden until a share is unlocked. Uploads to a share never overwrite existing files.
  - Logging out, changing a password, and changing or removing a user now end the affected sessions on the server. Other sites can no longer send changes to Brum using your login.
  - Tasks, backup profiles and tags are only visible to the user they belong to (admins see everything). Git push and pull need a system account of your own on the server, or admin rights.
  - The generated admin password is no longer written to the log. It is kept in `initial_admin_credentials.txt` next to the database until first login.
- **Docker Runs as a Normal User (Refs #7)**: The image starts Brum as `PUID`/`PGID` (default `1000:1000`) instead of root. On first start it hands `/data` to that user once; mounted host folders are never changed. Set `BRUM_RUN_AS_ROOT=true` for system-account logins or per-user terminal shells. See the Docker manual.
- **Login-Off Mode (Refs #11)**: With login turned off, Brum only starts on `127.0.0.1` or behind proxies listed in `trusted_proxies`, and turns away requests that bypass the proxy.
- **Page Security Policy (Refs #15)**: The main page no longer allows `eval`, plugins, or changing where links and forms send data.

### Features
- **Terminal Tabs (Fixes #151)**: Run up to 8 terminals side by side. "Open in Terminal" adds a tab for that folder, tabs follow the terminal when docked, and Fleet tabs show the node name.
- **Terminal Clipboard**: Copying in tmux, vim and other programs that use OSC 52 now lands on your computer's clipboard. Programs can only write to it, never read it.
- **Windows Installer**: Releases now include a Windows setup installer next to the portable zip.

### Fixes
- **Git Messages**: Stage, commit, push and pull show Git's real result and error message instead of always reporting success.
- **Terminal Exit**: Typing `exit` now closes the terminal instead of leaving a dead session.

### Upgrade Notes
- **Docker**: Set `PUID`/`PGID` to the owner of your mounted folders, or `BRUM_RUN_AS_ROOT=true` to keep the old behaviour. Logs now persist under `/data/.local/share/brum/logs`.
- **Shares**: Links that carried `?password=` or `?email=` no longer unlock a share; visitors enter it on the share page instead.
- **Login off on a network address**: Add your login proxy to `trusted_proxies`, or Brum will refuse to start.

## [1.12.4] - 2026-10-30

### Security
- **Access Control Hardening**: Tool, share, Git, vault and API token requests now go through the shared permission layer. Upgrading is strongly recommended, especially for multi-user installs.
  - Git hooks no longer run from the Git tool, and repositories with settings that launch programs are refused there. The terminal is unaffected.
  - Existing API tokens are limited to what their owner can access.
  - Restricted users can no longer reach paths outside their allowed folders through tools. Admins follow the same folder rules in these tools.
- **Dependency Updates**: Updated `zip`, `lopdf`, `rustls`, `rustls-webpki`, `webpki-roots`, `quinn-proto` and `libz-sys`. Remaining `zstd` advisories are tracked in #150.

### Features
- **Triple Split 2+1 Layout (Fixes #148)**: Mirrored Triple Split with the large pane on the right.
- **Per-User Terminal Shells**: Added `[terminal.user_shells]` mapping, a singular `[terminal.user_shell]` alias, and shell settings in Users & RBAC.
- **Compare Tool**: Floating and docking, align actions, image viewer, sort filters, folders-first, dotfiles toggle and column sorting (Fixes #146).

### Fixes
- **Docked Terminal (Fixes #149)**: Refreshing panes no longer clears a docked terminal.
- **Terminal Size**: A terminal docked right after opening now always reports its real size.
- **tmux**: Brum terminals no longer inherit tmux session markers when Brum itself runs inside tmux.
- **Firefox**: Double-click opens files and folders again in list, grid and compact views.
- **Ko-fi Button**: Now served from local assets so the page security policy no longer blocks it.
- **Terminal Sessions**: Query tokens are prioritized on WebSocket upgrades, and session cookies sync across reverse proxies.

### Maintenance
- Added an automated workflow running tests, code quality checks and a dependency audit on every push.
- `scripts/release.sh` no longer deletes SQLite databases from the project folder during cleanup.

## [1.9.0] - 2026-10-13

### Architecture & Performance
- **Pure Web & Server Single-Binary Architecture (Fixes #145)**:
  - Deprecated and pruned embedded desktop window wrappers (`src-tauri/`, `wry`, `tao`).
  - Completely eliminated C library dependencies (`gtk3`, `webkit2gtk`, `WebView2Loader.dll`), cutting compilation times in half and enabling zero-bloat builds across minimal workstations and headless servers.
  - Unified Windows packaging into a single `brum.exe` binary, eliminating NTFS case-insensitivity naming collisions.
  - Streamlined desktop workflow: standalone mode (`brum -s` / `brum.exe -s`) auto-authenticates the local OS session and launches the interface in the default browser or borderless browser app mode (`chromium --app=...` / `msedge.exe --app=...`), with full PWA desktop support.

### Features & Security Hardening
- **Web Configuration & Secrets Hardening (Fixes #144)**:
  - Implemented sensitive secret masking (`jwt_secret`, passwords, keys) across `/api/config` and `/api/fleet/sync` endpoints.
  - Introduced `allow_web_config_edit` security toggle in `config.toml` to control web UI configuration modifications.
  - Added support for `BRUM_JWT_SECRET` environment variable injection and `EnvironmentFile` configuration in systemd services.
  - Enhanced connection diagnostics, origin validation, and client IP trust tracing.
- **Fleet Manager Configuration Overrides**:
  - Implemented fleet manager config override synchronization, enabling dynamic updates in `config.toml` (e.g. `start_path`) to propagate cleanly into node registries.
  - Added gateway hub routing for remote fleet nodes accessed from localhost.

### Fixed
- **CLI & Bite Terminal Console**:
  - Enhanced CLI auto-attaching to existing instances when running `brum -s` or `brum --connect`.
  - Resolved bite terminal route mismatch, origin verification with scheme prefixes, and PTY connection handling.
  - Fixed tilde path expansion (`~`) in ChewToy plugin directory resolution.

## [1.8.8] - 2026-10-12

### Fixed
- **Fleet Manager Dynamic UI Node Resolution & Probing**:
  - Restored dynamic UI fleet node proxying and connection health checks (`/api/fleet/ping/probe`) for authenticated users via `X-Fleet-Target-Url` and `X-Fleet-Target-Token`.
  - Maintained strict anti-SSRF protections by validating target hosts and rejecting prohibited loopback, link-local, and cloud metadata targets (`127.0.0.1`, `localhost`, `169.254.169.254`).
  - Restored the ability to test and add fleet nodes on overlay networks directly in the web UI using API tokens.

### Documentation & Configuration
- **Overlay Networking & Master Configuration (`config.toml`)**:
  - Documented homelab and encrypted mesh network topologies (Tailscale, NetBird, WireGuard, LAN).
  - Added comprehensive references for `trusted_proxies`, `allowed_origins`, multi-node fleet definitions (`[fleet]`, `[[fleet.nodes]]`), Chewtoys plugins, rotating logs, and OIDC SSO.

## [1.8.7] - 2026-10-12

### Fixed
- **Systemd Service Database Write Failure (`brum.service`)**:
  - Resolved `SqliteFailure(ReadOnly, "attempt to write a readonly database")` on Linux daemon startup.
  - Replaced `ProtectSystem=full` with `ProtectSystem=true` to prevent systemd from mounting `/etc` read-only when the database resides in `/etc/brum/brum.db`.
  - Added explicit `ReadWritePaths=/etc/brum` to guarantee write access to Brum's working directory and database under hardened systemd sandboxing.

## [1.8.6] - 2026-10-12

### Security & Hardening
- **Frontend Sandbox & Plugin Isolation (Fixes #140)**:
  - Eliminated `allow-same-origin` from all ChewToy plugin and web preview iframes to prevent sandbox escapes and DOM/storage traversal.
  - Added isolating `Content-Security-Policy` (`sandbox ...`) and `X-Content-Type-Options: nosniff` headers to backend plugin asset delivery endpoints.
- **PostMessage Bridge Verification & Permission Enforcement (Fixes #140, #142)**:
  - Enforced strict sender lookup in `window.addEventListener('message')`, ensuring messages originate exclusively from active, registered Chewtoy iframe elements and discarding unauthorized cross-window calls.
  - Enforced declared manifest permissions (`fs:read`, `fs:write`, `ui:notify`) before allowing Chewtoy bridge operations.
  - Removed `getToken()` from `window.Brum.auth`.
- **DOMPurify Sanitization & Inline Handler Escaping (Fixes #141)**:
  - Vendored official DOMPurify and wrapped all Markdown rendering output across Notes and Document Viewer previews.
  - Escaped single quotes in `escapeHtml` and replaced all single-quoted inline event handlers across `app.js` with `escapeJsStr()`.
- **Token Handling & Session Hardening (Fixes #126, #134, #142)**:
  - Removed legacy URL query `?token=` parameter extraction and localStorage caching.
  - Enforced atomic 0600 file modes on sensitive credential files, constant-time token comparison, and loopback bind validation in standalone mode.
- **CORS, SSRF & VFS Sandbox Hardening (Fixes #123, #128, #132, #133, #135, #136, #137, #138, #139)**:
  - Supported subdomain wildcards and overlay CGNAT IP ranges in CORS policies.
  - Restricted remote network schemes (SFTP, SMB, NFS, S3, WebDAV) to administrative users and prevented internal SSRF.
  - Hardened symlink resolution using `symlink_metadata` to reject dangling symlink escapes during file creation.
  - Escaped SMB argument quotes and tightened proxy CIDR validation.
  - Fail closed on OIDC verification failures and unverified email claims.

### Added
- **Per-User Instance Isolation & Rolling File Logging (Fixes #120, #121, #122)**:
  - Added per-user data directory separation for multi-user daemon deployments.
  - Integrated rolling file logging with daily rotation and configurable retention.
  - Dual-mode installer support across Linux desktop and server profiles.

### Performance & Optimization
- **Authentication Caching & Streaming Downloads (Fixes #130)**:
  - Optimized hot-path token verification with bounded cache lookup.
  - Implemented streaming chunked archive downloads to avoid buffering large archives in memory.

### Documentation & Maintenance
- **Network Security Disclaimer**: Added prominent deployment guidance in `README.md` clarifying intended operation on homelabs, local workstations, and overlay networks (Tailscale, WireGuard, NetBird).
- **Cleanup**: Consolidated deployment on `docker-compose.yml` and removed duplicate screenshot assets.

## [1.7.0] - 2026-10-09

### Added
- **Consolidated Layout Switcher Dropdown**:
  - Replaced horizontal header layout buttons with a single dynamic header button (`#btn-layout-menu`) and stacked dropdown menu.
  - Dynamically updates active layout icon, tooltip, and highlight state for Single, Dual Vertical/Horizontal, Triple Columns, Triple Split (1+2), and Quad Pane (2x2).
  - Removed redundant global folder tree button from top application header; tree remains accessible via `Ctrl+T`, Spot!, and per-pane tools.
- **Viewport-Aware Pane Settings & Borderless Minimal Mode**:
  - Scoped "Switch Active Pane" and "Rearrange Position" in Pane Settings menu strictly to Phone & Tablet touch viewports (`<= 1024px`), keeping PC viewports streamlined.
  - Added `0px (None)` border width option across Pane Settings dropdown and Theme Settings for borderless panel layouts.
- **Security & Integrity Management Dashboard**:
  - Added dedicated "Security & Integrity" tab in Admin Control Panel with configurable policies.
  - Standardized File Integrity and Transaction Logging checks as active by default with clear toggles for SHA-256 verification and session auto-lock.
  - Aligned cards with clean vertical stacking hierarchy.
- **Server Config Editor & Live TOML Syntax Highlighting**:
  - Expanded `config.toml` editor into a full-height workspace frame with real-time TOML syntax highlighting.

### Fixed
- **System User Badge & Authentication Identification**:
  - Fixed system user badge incorrectly displaying "Windows/SAM" on Linux systems using PAM authentication.
- **Security Hardening & Input Sanitization** (Fixes #105, #106, #107, #108, #109, #110, #111, #112):
  - Implemented centralized authentication middleware (`AuthLayer`) across all HTTP & WebSocket endpoints.
  - Sanitized configuration responses to prevent exposure of sensitive password hashes and master keys.
  - Removed arbitrary CLI action runner from system controller.
  - Hardened archive extraction and Chewtoy plugin installation against zip-slip and directory traversal.
  - Enforced strict VFS sandbox canonicalization and SSRF protection in fleet proxy routing.

### Changed
- **Architecture & Performance Modernization** (Fixes #117, #118, #119):
  - Modularized monolithic server handler into dedicated submodules (`handlers/`).
  - Added SQLite connection pooling via `r2d2_sqlite` for thread-safe database concurrency.
  - Wrapped heavy synchronous filesystem operations in `tokio::task::spawn_blocking` to avoid Tokio runtime worker starvation.

## [1.6.2] - 2026-10-06

### Added
- **Dual-Binary Windows Architecture & Service Separation**:
  - Separated Windows distribution into `Brum.exe` (Tauri v2 + WebView2 desktop client) and `brumd.exe` (Brum daemon / headless server / service runner) to prevent NTFS case-insensitivity collisions.
  - Added native Windows shortcut management via `brum shortcut install [--desktop]` and `brum shortcut uninstall`.
  - Added helper batch and PowerShell scripts (`create-shortcuts.bat`, `create-shortcuts.ps1`, `remove-shortcuts.bat`) targeting `Brum.exe`.
  - Added Windows NT Service management to `brumd.exe` (`brumd.exe service install|uninstall|start|stop|restart|status`).
- **UNC Share Enumeration & Native Windows SMB**:
  - Implemented Win32 `NetShareEnum` integration in `LocalFs::list_unc_server_shares` to enumerate all available shares on UNC host roots (e.g. `\\meteorite` and `\\meteorite\`).
  - Added fallback Linux UNC share enumeration via `smbclient -L` for cross-platform parity.
- **GitHub Wiki Synchronization Automation**:
  - Added automated GitHub Wiki synchronization (`scripts/sync-wiki.sh`) to the release workflow.

### Fixed
- **HTTP Cache Control & Download Stale Serving**:
  - Set `Cache-Control: no-cache, must-revalidate` and `no-cache, no-store, must-revalidate` across all file download endpoints to prevent browsers from caching modified files.
  - Added timestamp cache-busters (`&_t=${Date.now()}`) and `cache: 'no-store'` in frontend file downloads and cross-node transfers.
- **UNC Path Normalization & Breadcrumb Rendering**:
  - Preserved single-host UNC roots (`\\meteorite` / `//meteorite`) in `clean_path_buf` and `normalize_path` to prevent path reduction to local drive roots.
  - Resolved UNC root breadcrumb rendering to display clean host roots (`🖥️ \\meteorite\`) and multi-segment share hierarchies.
- **Transfers & Archive Handling** (Fixes #102, #103, #104):
  - Fixed cross-node directory transfers, folder uploads, and drag-and-drop.
  - Resolved duplicate root folder nesting during archive extraction.
  - Preserved archive files during cross-node copies without unintended unpacking.

## [1.6.1] - 2026-09-30

### Added
- **Unified Media Player Engine & Core Function Consolidation** (Fixes #100):
  - Consolidated Audioplayer and Media Player into a single, unified native **Media Player** Core Function with zero iframe overhead.
  - Added comprehensive playback support for HTML5 video/audio alongside chiptunes, trackers, and Meridian synthesizer formats (`.mp3`, `.flac`, `.wav`, `.ogg`, `.m4a`, `.aac`, `.opus`, `.wma`, `.mid`, `.midi`, `.mod`, `.xm`, `.it`, `.s3m`, `.sid`, `.nsf`, `.vgm`, `.spc`, `.gbs`, `.gym`, `.rgm`, `.rsn`, `.frm`).
  - Added real-time audio visualizers, 10-band graphic equalizer, playlist queuing (`addTracksToMediaPlaylist`, `addDirectoryToMediaPlaylist`), subtitle detection, and aspect ratio controls.
  - Implemented intuitive window lifecycle: closing terminates playback and dismisses UI, while minimizing seamlessly transitions audio/video to the floating background pill (`#mediaplayer-pill`).
  - Maintained backward-compatible API proxies and aliases for legacy callers and chewtoys.
- **Enhanced Multi-Format Packaging & Theme Bundling**:
  - Bundled all 10 theme presets (`themes/*.toml`) directly into Debian (`/etc/brum/themes/`), Alpine Linux, generic Linux tarballs, and Windows portable ZIP packages.
  - Added automated Windows x86_64 portable ZIP distribution builder (`dist/brum-v1.6.1-windows-x86_64.zip`).

### Fixed
- **UI & DOM Optimization**:
  - Cleaned up over 3,000 lines of obsolete DOM elements, legacy Audioplayer CSS rules, and duplicate helper routines.
  - Pruned unused 128x128 icons from embedded frontend assets to optimize binary size while preserving canonical packaging assets.
- **Authentication & Mascot Polish** (Fixes #101):
  - Resolved mascot layout jitter, corner branding alignment, and session lock avatar integration.

## [1.6.0] - 2026-09-30

### Added
- **Redesigned Login & Lock Screens with Customizable Branding** (Fixes #99):
  - Modern centered authentication card layout with responsive vertical positioning.
  - Seamless direct submission dispatch and Enter keypress handling for login and lock screen unlock flows.
  - Brum mascot mood Easter egg (`brum_happy.webp` and `brum_fierce.webp`) with dynamic mood randomization on load and interactive click-to-toggle animations across header, login card, and About modals.
- **Customizable Context Menus, Menu Builder & Keybinds Manager** (Fixes #98):
  - Dynamic context menu customization in Settings Hub with toggleable actions and customizable download archive formats.
  - Restored clean orthodox ordering with prominent first-level download actions for files (`Save / Download file(s)...`), folders (`Download Folder (.zip)`), and multi-selections (`Save / Download selection (.zip)`).
  - Right-aligned monospace keyboard shortcut tags (`.context-shortcut`: `F3`, `F4`, `Ctrl+C`, `Ctrl+X`, `Ctrl+V`, `F2`, `F8`, `Alt+Enter`, `Ctrl+M`).
  - Direct 7-tab Properties dialog modal trigger (`Alt+Enter`).
- **Native Windows SAM Authentication (`LogonUserW`) & Unified Auth System** (Fixes #84):
  - Native Windows Security Account Manager (SAM) login integration via `LogonUserW` for Windows local and domain accounts.
  - Dynamic Windows SAM vs Linux PAM login badges, system username labels, and automatic admin role detection.
- **Multi-Tab Pane Strip & Properties Dialog Polish**:
  - Compact pane tab strip (`22px` height, `20px` tab items, `10px` font, `11px` icons) with clean corner geometry and artifact-free active tab states.
  - Responsive 7-tab Properties window layout (`620px` width) with compact sub-header navigation fitting all tabs cleanly.
  - Updated high-resolution application screenshots and documentation assets.

### Fixed
- **Authentication & Lock Screen Input Dispatch**:
  - Resolved session lock input handling and restored clean lock screen logout flow.
  - Added standalone and auth-disabled instant login bypass and fallback default admin authentication.
  - Resolved dynamic Windows SAM vs Linux PAM auth labels and admin badges across UI components.

## [1.5.0] - 2026-09-29

### Added
- **Fleet Gateway Reverse Proxy Hub for Distributed LAN Nodes** (Fixes #93):
  - Implemented backend reverse proxy gateway hub (`/api/fleet/proxy/:node_id/*` and `/api/fleet/ping/:node_id`) allowing remote LAN nodes to be accessed seamlessly from public domains and HTTPS origins.
  - Added transparent WebSocket tunneling (`/api/fleet/proxy/:node_id/api/terminal/ws`) for remote interactive terminal sessions with bidirectional frame forwarding.
  - Implemented node routing modes (`auto`, `proxy`, `direct`) in Fleet Manager with automatic gateway badge indicators and live health latency probing.
  - Added mixed-content defense bridging HTTP LAN nodes over HTTPS secure frontend sessions.
- **Modular External Themes & Visual Layout Customization Engine** (Fixes #90):
  - Added support for external `./themes/*.toml` modular theme definitions loaded dynamically at startup.
  - Introduced customizable layout spacing (`gap = "4px"`), border-radius (`radius = "6px"`), folder icon colors (`folder_color`), and window title templates (`title_template = "{path} - Brum"`).
  - Added live theme swatch reactivity and streamlined core `config.toml` structure.
- **USB & Removable Storage Hardware Auto-Detection & Management** (Fixes #95):
  - Added Linux `/sys/block` and `lsblk` auto-detection for USB flash drives and external hard drives.
  - Implemented REST endpoints and UI controls for one-click mount, unmount, and eject management (`/api/system/usb`, `/api/system/usb/mount`, `/api/system/usb/unmount`, `/api/system/usb/eject`).
- **Configurable SSH/SFTP Host Key Verification (TOFU / Known Hosts)** (Fixes #96):
  - Added configurable host key verification modes (`strict`, `accept-new` / TOFU, `off`) and custom known hosts file paths in `config.toml` (`[sftp]`).
- **Server-Side User Profiles, Avatars & Workspace Preferences** (Fixes #97, Fixes #94):
  - Implemented server-side user profile management with custom nicknames, bios, emails, and avatar image uploads (`/api/auth/profile`, `/api/auth/avatar/:username`).
  - Added server-side user preferences persistence across devices and sessions (`/api/auth/user-preferences`).

### Fixed
- **Authentication & Lock Screen Zero-Flash Stability**:
  - Replaced native form submissions with explicit direct button click dispatchers and Enter keypress handlers to prevent silent submission drops.
  - Resolved session lock input handling and restored clean lock screen logout flow.
  - Added standalone and auth-disabled instant login bypass and fallback default admin authentication.
  - Resolved JavaScript evaluation syntax error in `pingFleetNode` ensuring instant client-side execution.

## [1.3.0] - 2026-09-28

### Added
- **Virtual Disk Image & FOG Project VFS Integration** (Fixes #66):
  - Added native VFS browsing and file extraction for virtual disk images (`archive://` / `disk_image.rs`).
  - Implemented container parsers for raw disk images (`.img`, `.raw`), ISO 9660 (`.iso`), SquashFS (`.sqsh`), VMDK sparse containers, and QEMU QCOW2 images.
  - Implemented partition table probing for Master Boot Record (MBR) and GUID Partition Tables (GPT).
  - Integrated native read drivers for FAT12, FAT16, FAT32 (`fatfs`), Ext4 (`ext4`), and NTFS (`ntfs`).
  - Added FOG Project multi-partition image directory auto-detection (`d1.partitions`, `d1.minimum.partitions`, `d1.fixed_size_partitions`, `d1p*.img`).
  - Implemented streaming decompression for Zstandard (`zstd` / `.zst`) and Gzip (`.gz`) Partclone partition streams.
  - Added recursive directory and file drag-and-drop extraction from virtual disk images to the local filesystem with real-time progress metrics.
- **Automated Version-Upgrade Cache Purging & Strict HTTP Revalidation**:
  - Added build and version tracking in `applyAppVersion` that automatically purges stale `sessionStorage` optimistic directory caches (`cd_dircache_*`) and in-memory blob URLs upon version bumps.
  - Configured `Cache-Control: no-cache, no-store, must-revalidate` for `index.html` and `Cache-Control: no-cache, must-revalidate` for JS/CSS assets with SHA-256 ETags.

### Fixed
- **Table Header Sorting & Interaction Guards**:
  - Scoped column sorting strictly to the text labels (`.col-header-text.sortable`), preventing accidental sort triggers when clicking empty header space.
  - Added `ondblclick` event guards on `thead`, `th`, `.col-header`, and `.col-resizer` to prevent double-click events from triggering upward directory navigation (`navPaneUp`).
  - Added dynamic sort direction indicators (`▲` / `▼`) on active column header labels.
  - Fixed parent directory (`..`) row rendering so the size column `-` placeholder uses neutral styling rather than amber accent color.
- **Image Viewer Blob Authentication & Cache Eviction**:
  - Attached authorization headers to image blob fetches and added automatic eviction of corrupt or 0-byte responses from `imageViewerBlobCache`.

## [1.2.1] - 2026-09-27

### Fixed
- **Native Windows Service Dispatcher & SCM Lifecycle Integration** (Fixes Windows Service Error 1053):
  - Added `windows-service` crate integration with native Windows Service Control Manager (SCM) dispatcher (`service_dispatcher::start` and `service_control_handler::register`).
  - Dispatched immediate `SERVICE_RUNNING` status heartbeat to SCM upon startup, completely resolving the 30-second timeout (`The service did not respond to the start or control request in a timely fashion`).
  - Added clean asynchronous graceful server shutdown handling for `SERVICE_CONTROL_STOP` and `SERVICE_CONTROL_SHUTDOWN` events.
  - Added automatic working directory resolution ensuring service execution launched from `C:\Windows\System32` properly accesses configuration, database, and plugins relative to the installation directory.
  - Added `--windows-service`, `--service`, and `service run` command flags, updated `sc.exe` registration in `brum service install`, and added `brum service restart` support.
  - Fixed Web Console shortcut port in Windows Inno Setup installer (`packaging/windows/setup.iss`) to default port `3140`.

## [1.2.0] - 2026-09-27

### Added
- **Windows Installer Options (Standalone Desktop vs Autostart Service)** (Fixes #87):
  - Created native Inno Setup installer script (`packaging/windows/setup.iss`) with selectable installation components.
  - Standalone Desktop Component (`Brum.exe`): Installs Brum as a local desktop file manager with Desktop and Start Menu shortcuts.
  - Windows Service Component (`Brum-cli.exe`): Automatically registers and starts Brum as an autostarting background Windows Service (`brum-cli.exe service install`).
  - Windows Explorer Context Menu: Adds "Open in Brum" to directory and background right-click context menus.
  - Integrated installer compilation into `build-windows.ps1` with automated SHA-256 manifest generation.
- **Media Player Stop on Close Enhancement & User Preference** (Fixes #88):
  - Added configurable stop-on-close preference (`cd_media_stop_on_close`, default: `true`).
  - Closing the Media Player window (<kbd>Esc</kbd> or <kbd>✕</kbd>) immediately pauses and dismisses media playback.
  - Minimizing (<kbd>−</kbd>) preserves background playback via the sleek floating pill widget.
  - Added preference toggle under **Settings → General**.
- **Fleet & Cross-Node SHA-256 Match Verification**:
  - Implemented pure JavaScript SHA-256 fallback engine for non-HTTPS LAN fleet nodes where `window.crypto.subtle` is unavailable.
  - Backend upload endpoints calculate and return destination SHA-256 hashes.
  - Cross-node fleet transfers verify checksums end-to-end and log `SHA-256 Match: <hash>` on task cards.

### Fixed
- **Floating Task Manager 2D Window Drag-Resizing**:
  - Fixed 2D bounding box conversion when resizing from `bottom`/`right` origins.
  - Streamlined dual-corner pull handles (top-left and bottom-right) for predictable, non-inverted resizing.
- **Header Task Button & Pill Transfer Speed Layout Shifts**:
  - Stabilized `#btn-header-tasks` to a fixed width with task count badges and failure alert states.
  - Delegated dynamic transfer speed display to the floating pill with `tabular-nums` formatting to eliminate horizontal UI jitter.

## [1.1.0] - 2026-09-25

### Added
- **XDG Trash Suite, File Restoration & Places Hub Integration** (Fixes #70):
  - Added full Linux XDG Trash specification compliance (`~/.local/share/Trash/files` and `~/.local/share/Trash/info`).
  - Implemented `.trashinfo` metadata generator writing original file paths and RFC 3339 deletion timestamps.
  - Safe 1-click restore functionality putting deleted files and directories back into their exact original filesystem location.
  - Added visual confirmation modals for single-item deletion, multi-file batch trash, and irreversible permanent purge.
  - Integrated Trash into Places Hub (`btn-favorites`) with live trash item counter badge, custom trash icon, and direct folder browsing.
  - Added backend REST endpoints (`/api/tools/trash/list`, `/api/tools/trash/move`, `/api/tools/trash/restore`, `/api/tools/trash/purge`, `/api/tools/trash/empty`) with path collision handling and sanitization.
- **Consolidated Transfer & Ingest Split-Button Hub**:
  - Replaced duplicate separate toolbar buttons with a unified split-action control on panel headers.
  - Main button executes user-configurable 1-click action (defaults to `Copy to Other Pane (F5)`, configurable to `Move (F6)`, `Clone Path`, `Upload Files`, `Upload Folder`, or `Download Zip`).
  - Attached dropdown chevron opens the **Transfer & Ingest Hub** categorized into *Dual-Pane Transfers*, *Device Ingest & Egress*, and *Sharing & Links*.
  - Added direct 1-click action selector in the hub footer with instant UI and cloud preference persistence.

### Changed
- **Reorganized Mobile & Touch Tools Menu**:
  - Restructured `openPaneToolsMenu` (`more-vertical`) into 4 clear high-signal categories (*Ingest & Transfers*, *View & Navigation*, *Pane Customization*, *Storage & Remote*) preserving all touch capabilities on phones, tablets, and foldables.
- **Persistent Slide-Up Terminal Sessions**:
  - Hiding or toggling the terminal drawer closed preserves the running PTY WebSocket session in the background without killing active shells.
  - Reopening the drawer resumes the live session instantly with zero startup lag.

### Fixed
- **Terminal Startup Keystroke & Initial Resize Prompt Redraws**:
  - Debounced `onData` input on connection to prevent residual `Enter` keystrokes from leaking into newly focused xterm instances when opened via Spotlight or shortcuts.
  - Suppressed premature `SIGWINCH` resize events during initial connection handshake to eliminate duplicate prompt redraws.
- **Global Capture-Phase Popover Dismissal**:
  - Fixed outside click dismiss handler to prevent premature `.active` removal from Tools and Profile dropdowns during `pointerdown`, restoring reliable click execution for all launched applications.

## [1.0.1] - 2026-09-24

### Fixed
- **System User Avatar Resolution Across Reverse Proxies & PAM Sessions** (Fixes #69):
  - Added centralized backend avatar resolver detecting system profile images across Linux user environments (`~/.face`, `~/.face.icon`, `~/.face.svg`, and AccountsService `/var/lib/AccountsService/icons/<username>`).
  - Added magic-byte MIME type detection supporting SVG (`image/svg+xml`), PNG, JPEG, and WebP, converting system avatars into Base64 data URIs.
  - Automatically enriches user payloads during PAM logins, system user database synchronization, user retrieval, and session verification (`/api/auth/me`).
  - Fixed frontend avatar precedence when accessing instances through reverse proxies and mesh VPNs (NetBird, Nginx Proxy Manager, Tailscale, Cloudflare), prioritizing server-provided system avatars over stale client `localStorage` state.

### Changed
- **Strict Semantic Versioning Protocol**:
  - Enforced clean SemVer across release lifecycles, eliminating extraneous `-rc` suffixes on standard git tags and releases.

## [1.0.0] - 2026-09-24

### Brum 1.0.0 Milestone: Instant 0ms Optimistic Rendering, Core Functions Window Modernization & Symmetrical Sync
- **Instant 0ms Perceived Boot & Optimistic Pre-Rendering Engine**:
  - Implemented client-side directory fast caching with in-memory store and session storage persistence.
  - Frame-0 instant optimistic pane mounting: mounts pane frames, tabs, breadcrumbs, and directory listings in 0ms before network requests begin.
  - Converted table, thumbnail grid, and compact list rendering to atomic `DocumentFragment` batching, eliminating sequential pop-in, white flash, and layout jitter.
  - Parallel background revalidation across visible panels with silent diff checks to avoid redundant DOM updates.
  - Added **Startup & Session Recovery** configuration in Settings: choose startup directory mode (Restore Last Session, User Home `~`, Root `/`, or Custom Presets per panel) and remote host boot fallback (auto-fallback to local Home to eliminate connection timeouts).
- **Core Functions Modernization (Dual-Mode Floating & Dockable Architecture)**:
  - **File Splitter & Combiner**: Modernized into floating, draggable, resizable, and dockable window with drag-and-drop file ingestion, custom chunk size presets (Floppy, CD, DVD, FAT32, Custom), output naming, progress tracking, and MD5/SHA-256 verification.
  - **PDF Studio**: Transformed into dual-mode floating and dockable window with PDF merge/split, page extraction, rotation, metadata inspector, and direct drag-and-drop file ingestion.
  - **Sharing Center**: Converted to dual-mode window with active public shares management, passcode enforcement, expiration rules, guest access logs, and Dropbox/guest portal integration.
  - **Disk Usage Analyzer**: Converted to dual-mode floating/dockable utility with interactive storage breakdown, size bar charts, and top files explorer.
  - **Batch Renamer & Format Converter**: Enhanced draggable, resizable floating windows with real-time dry-run simulations, regex replacement, and drag-and-drop file imports.
- **Synchronized Pane Scrolling & Relative Directory Navigation** (Fixes #67):
  - Bi-directional mirrored scrolling across visible panels with source pane filtering and loop prevention.
  - Relative directory navigation synchronization mirroring subfolder and parent folder traversal across matching directories.
  - Per-pane inclusion/exclusion toggles in Pane Tools menu and General Settings.
- **Backup, Sync & Replication Studio** (Fixes #68):
  - Overhauled Backup & Sync studio UI with folder pickers, dry-run simulations, and bidirectional replication profiles.
  - Resolved event loop blocking during checksum calculation.
- **Lock Screen Avatar & Profile Customization**:
  - Restored avatar thumbnails, nicknames, and system hostname display on the session lock screen.

## [0.9.0] - 2026-09-24

### OIDC SSO, Floating Player Mini-Pills, Hyprland Two-Tone Borders & Mobile Actions Bar
- **OpenID Connect (OIDC) & SSO Authentication Gateway** (Fixes #61):
  - Native OIDC single-sign-on integration supporting Authentik, Keycloak, and standard Identity Providers.
  - Full configuration parameters (`auth.oidc.enabled`, `client_id`, `client_secret`, `issuer_url`, `redirect_uri`, `scopes`).
  - Automatic PKCE flow, state validation, session generation, and token lifecycle management.
- **Audio & Media Player Background Mini-Pills** (Fixes #60):
  - Minimizes active audio and video players into interactive floating pill badges on background playback.
  - Live elapsed track progress bar, track title ticker, quick play/pause toggles, and click-to-restore window functionality.
- **Custom Pane Borders & Hyprland-Style Two-Tone Gradients**:
  - Configurable border styles (Classic, Subtle, Bold, Hyprland Two-Tone Gradients).
  - Customizable active/inactive colors, gradient rotation angles, and built-in preset palettes in Settings.
- **Sticky Frosted Glass Column Headers & Breadcrumb Quick Refresh**:
  - Sticky table headers on file pane scroll with frosted glass backdrop filter.
  - User-configurable toggle in Settings and instant pane refresh button in the breadcrumb bar.
- **Mobile & Tablet Bottom Actions Bar Modes**:
  - Added layout option to toggle bottom command bar between `Icons and Text`, `Icons Only` (compact 38px height), and `Off / Hidden`.
  - Full safe-area inset preservation and cross-device sync.
- **Image Viewer Centered Navigation Controls**:
  - Mathematically locked navigation pill to absolute dead-center of viewer header, eliminating position shifting across differing filename lengths.
- **Mobile & Android Fold Viewport Hardening**:
  - Respects Android and mobile browser top/bottom status bar safe-area insets.
  - Responsive document viewer toolbar overflow fixes and scrollable sub-toolbars.
- **Offline Assets & Vanilla Windows Compatibility** (Fixes #65):
  - Bundled local vendor assets (Lucide, fonts, fallbacks) to ensure 100% offline functionality.
  - Enhanced emoji and font fallbacks for vanilla Windows installations.
- **Interactive Documentation & QA Manuals** (Fixes #63, Fixes #64):
  - Embedded complete offline user guide and QA testing manual directly inside Notes.
  - Added Android and Termux self-hosted deployment documentation.

## [0.8.11] - 2026-09-21

### Custom Window Title, Dropdown Consistency & Commander Fleet Symmetrical Telemetry
- **Custom Window & Document Title**:
  - Added `--title <TITLE>` CLI argument and `ui.window_title` configuration setting.
  - Added "Browser Window & Instance Title" configuration card in Settings with live preview.
  - Enabled dynamic document title updates with live audio playback (`▶ Track - Artist | BaseTitle`) and media player state.
- **Pane Dropdowns & Keyboard Navigation**:
  - Implemented single-popup toggle behavior across Pane Tools, Pane Settings, Places & Fleet, and Column Chooser.
  - Added touch event listeners (`touchstart`) for mobile and tablet touchscreens.
  - Enhanced global Escape key handler to cleanly dismiss active dropdown popups before modals or file selection.
- **Harmonized Icon & Sizing System**:
  - Standardized all dropdown action icons to uniform 14px sizing with `var(--accent)` amber styling.
  - Replaced raw inline SVGs with Lucide `compass` and `shield-check` icons.
  - Unified danger styling (`var(--danger, #ef4444)`) for remote disconnect actions.
- **Commander Fleet Hostname & Latency Alignment**:
  - Dynamically displays system hostname across Places & Fleet ("Duck"-menu), node selectors, Fleet Switcher, and Fleet Manager modal.
  - Structured Fleet rows into a symmetrical 3-part layout with left status dot, 2-line name/endpoint descriptor, and right-aligned monospace latency pill badge with fixed checkmark alignment.

## [0.8.9] - 2026-09-20

### Zero-Install Client Local VFS & Windows Release Fix
- **Zero-Install Client Local File System Access (VFS)**:
  - Added native browser local folder mounting via the modern Web File System Access API (`showDirectoryPicker()`, `FileSystemDirectoryHandle`, `FileSystemFileHandle`).
  - Implemented `client://<mount_name>` URI scheme with IndexedDB handle persistence across browser sessions.
  - Enabled seamless bidirectional streaming transfers between local client machines and remote servers / fleet nodes.
  - Native in-place actions: browse, branch view, folder creation, in-place renaming, deletion, and direct drag-and-drop from OS desktop into `client://` pane.
  - Full Core Functions integration: Text/Code Editor, Universal Document Viewer (PDF, Markdown, CSV, HTML, Text), Hex Editor, 3D CAD Studio, Audio Player, Image Viewer, and Diff Viewer.
- **Windows Release & Cross-Platform CI/CD Fix**:
  - Resolved `windows_sys` symbol import for `INVALID_FILE_ATTRIBUTES` from `Win32::Storage::FileSystem` for `x86_64-pc-windows-msvc` builds.
  - Cleaned up unused terminal imports and warnings.

## [0.8.8] - 2026-09-20

### 3D CAD Studio, Database Notes, Advanced Sharing Center & Context Menu Refactor
- **Interactive 3D CAD Studio & Model Viewer** (Fixes #53):
  - Added native WebGL/Three.js 3D CAD viewport supporting STL (binary & ASCII), Wavefront OBJ, AutoCAD DXF (`LINE`, `LWPOLYLINE`, `POLYLINE`, `CIRCLE`, `ARC`, `3DFACE`), Polygon File Format (`.ply`), and STEP / STP / IGES / 3MF wireframe geometry.
  - Dual-mode architecture supporting floating draggable/resizable window (`#floating-cad-window`) and docked mode in Pane 1 or Pane 2 (`mountDockedCadStudio`).
  - View presets (`ISO`, `TOP`, `FRONT`, `RIGHT`), Shading modes (`Solid PBR`, `Smooth`, `Wireframe`, `Normal Map`, `Matcap Clay`), and Material theme switchers (`Amber Charcoal`, `Amber Gold`, `Polished Steel`, `Industrial Bronze`, `Cyber Cyan`, `Studio White Clay`).
  - Local cross-section slicing plane with dynamic $X/Y/Z$ axis selector and position slider.
  - Real-time telemetry HUD displaying bounding box dimensions ($W \times H \times D$ in mm), triangle & vertex counts, closed-mesh volume ($\text{cm}^3$), surface area ($\text{cm}^2$), and PLA print weight estimation in grams.
  - High-resolution PNG snapshot exporter and interactive 3D model preview in the Public Showcase Portal (`/share/:token`).
- **Database-Backed Notes & Scratchpad Studio** (Fixes #54):
  - SQLite database-backed persistent notes engine with encryption, tags, color labels, pinned notes, attachments, markdown preview, and internal confirmation modals.
- **Advanced Sharing Center & Public Showcase Portal** (Fixes #56):
  - Time-limited expiring shares, password-protected gates, guest email whitelisting, guest upload dropboxes, and dynamic canvas watermarking overlays.
- **Dedicated File & Folder Context Menus** (Fixes #55):
  - Streamlined right-click context menu into dedicated, distinct menus for directories and files with custom user script actions and quick tools.
- **Viewport Layout & Overflow Hardening** (Fixes #52):
  - Prevented panel stretching outside mobile/tablet viewports and hardened responsive layouts.

## [0.8.7] - 2026-09-13

### Native Core Functions Suite, Duplicate Finder, Fleet Persistence & Dual Multi-Tab VFS
- **Native Core Functions Suite** (Fixes #34, #35, #36, #39, #40, #48):
  - **Batch Renamer**: Integrated powerful pattern substitutions, prefix/suffix appending, numbering, case transformations, and real-time live preview before commit.
  - **Hex Editor**: Added high-performance binary inspector with hexadecimal/ASCII dual-pane byte visualization, search, jump to offset, and in-place editing.
  - **Duplicate Finder**: Native multi-threaded hash engine (Blake3, MD5, SHA1, SHA256) with configurable pre-scan path selection, size/extension filters, side-by-side duplicate groups, auto-selection rules (keep oldest/newest/deepest), and safe batch trash/deletion.
  - **File Tag & Color Label Editor**: Tag manager for assigning custom tags, color labels (red, orange, yellow, green, blue, purple), and metadata filters.
  - **System Log Viewer**: Real-time log visualizer with dynamic search, log level filtering (INFO, WARN, ERROR, DEBUG), follow/tail mode, and export.
  - **Responsive Design System**: Standardized all Core Functions across Phone, Tablet, and PC viewports with 42px headers, 26–28px controls, grab handle headers, and collapsible filter sidebars.
- **Commander Fleet Server-Backed Persistence** (Fixes #24):
  - Synchronized registered Fleet nodes, auth tokens, tags, and cluster profiles into Brum's SQLite backend profile store (`/api/user/preferences`).
  - Seamlessly syncs Fleet nodes across browsers, incognito sessions, and multiple devices.
- **Dual-Panel Multi-Tab VFS & Transparent Archives** (Fixes #37, #38):
  - Added multi-tab navigation per panel with configurable viewport modes (`pc_only`, `all`, `disabled`).
  - Implemented transparent archive browsing for zip, tar, tar.gz, tar.bz2, and 7z archives.
- **Zero-Flash Authentication & Security Shield**:
  - Eliminated UI flashing on reload with synchronous frame-0 auth evaluation and cached profile hydration.

## [0.8.4] - 2026-09-11

### Settings & Admin Control Panel Modernization, Unified Places Hub & Responsive RBAC
- **Modern Settings Design System (F10)** (Fixes #28):
  - Unified all settings into modern `.settings-group-card` containers with uniform `14px` gaps, standardized `28px` inputs, selects (`.settings-select`), and toggle rows (`.settings-checkbox-row`).
  - Moved the Hostname Badge customization into the Themes tab (`tab-palette`) with live interactive preview, corrected contrast on purple badges, and added custom hex pickers and sliders for text, background, border, glow, size, and icons.
  - Modernized the dedicated **Admin Control Panel** (`admin-panel-modal`) with dedicated `.settings-group-card` containers for Remote Mounts, Syncthing Global, Security & Paranoid policies, and Master `config.toml`.
  - Transformed User Accounts & RBAC permissions from a 5-column table into rich, responsive `.admin-user-card` components with user avatar, identity badges (`PAM / Linux` vs `Database`), active/disabled status chips, allowed storage root selector chips, and 11 protocol service permission chips.
  - Added a first-class `About Brum` tab in Settings (`tab-about`) alongside the standalone About modal (`about-modal`), with system runtime diagnostics, OS/hostname detection, and updated developer attributions.
  - Fixed an unclosed `admin-panel-modal` container div in the HTML tree, restoring correct top-level modal DOM isolation and high z-index stacking (`z-index: 3500`).
- **Unified Places Hub & Navigation** (Fixes #26):
  - Unified Saved Bookmarks, Authorized Storage Roots, and Remote VFS Shares into a single cohesive **Places** dropdown (`openPaneFavoritesMenu`).
  - Simplified storage root labels to `Storage Roots` and `Home` (with absolute path on secondary line).
  - Enhanced the remote protocol selector (`.pane-proto-btn`) with a distinct dropdown chevron indicator positioned to the right of path breadcrumbs.

## [0.8.3-rc21] - 2026-09-11

### Scope Discipline & Anti-Vibe-Coding Rules
- **Anti-Vibe-Coding & Feature Triage Protocol**:
  - Added Section 4 to `GEMINI.md` establishing mandatory triage protocols for newly proposed features to prevent feature creep.
  - Mandated asking the user to choose between GitHub issue tracking/spec planning, immediate implementation (vibe-coding), or prioritizing existing backlog issues before introducing new features.

## [0.8.3-rc20] - 2026-09-11

### Configurable Haptic Touch Feedback
- **User-Configurable Haptic Feedback Setting**:
  - Added a dedicated "Haptic Touch Feedback" toggle in Settings modal under General / Confirmations & Safety.
  - Implemented a centralized `triggerHaptic(duration)` dispatcher in `frontend/app.js` that checks user preferences before triggering `navigator.vibrate`, with silent error catching and graceful degradation on unsupported hardware.
  - Replaced all direct vibration triggers across the frontend (swipe navigation, pull-to-refresh, table long-press selection, grid long-press menu, panel badge rearrangement) with `triggerHaptic`.
  - Added full synchronization with user preferences (`getAllUserPreferences`, `applyAllUserPreferences`) and persistent local storage (`cd_haptic_feedback`).

## [0.8.3-rc19] - 2026-09-11

### Zero-Flash Authentication & Session Lock Security Shield
- **Eliminated Flash of Protected UI (FOUC) on Reload/Refresh**:
  - Implemented an immediate synchronous critical `<style>` and `<script>` shield in `<head>` that determines authentication and lock state on frame 0, instantly displaying `#login-modal` or `#session-lock-screen` before the body renders.
  - Added strict CSS visibility and pointer-events shielding (`visibility: hidden !important; opacity: 0 !important;`) on application layout elements (`.app-header`, `.fkey-bar`, `.app-main-layout`, `#panes-grid`) until authentication and unlock verification succeed.
  - Cached authenticated user profiles in `localStorage` (`cd_user_info`) to immediately pre-populate lock screen usernames and avatars on page reloads without network roundtrip delay.
  - Deferred pane initialization and file listing in `checkResponsiveViewportLayout()` and `DOMContentLoaded` until credentials or unlock status are positively validated.

## [0.8.3-rc18] - 2026-09-11

### Foldable Screen Unfold Layout Transitions & Vertical Stacking Fix
- **Foldable & Tablet Unfold Dual-Column Layout Synchronization**:
  - Fixed an issue where transitioning/unfolding from an outer phone screen (`<= 600px`) to an inner dual/tablet screen (`601px` to `1024px`) could leave panes vertically stacked until a page reload if desktop layouts or pane rearrangements were performed on PC.
  - Initialized responsive tracking variables on page load and attached `triggerResponsiveViewportUpdate()` to `window.visualViewport` resize, `window` resize, `orientationchange`, and `DOMContentLoaded`/`load` lifecycle hooks with debounce settling to reliably capture hardware unfolding animations.
  - Reinforced `@media (min-width: 601px) and (max-width: 1024px)` CSS grid templates to strictly enforce side-by-side vertical columns (`grid-template-columns: 1fr 1fr; grid-template-rows: 1fr;`) and reset all child `.pane` positioning (`grid-column: auto; grid-row: auto;`), completely preventing desktop row-spans from bleeding into tablet and foldable viewports.

## [0.8.3-rc17] - 2026-09-11

### Tablet & Foldable Branding Visibility
- **Restored Header Brand Text on Tablet & Foldable Viewports**:
  - Re-enabled the brand title text (`.app-logo-text`, "Brum") on tablet and foldable viewports (`601px` to `1024px`) alongside the app logo icon and hostname environment badge.
  - Preserved streamlined Phone viewport (`<= 600px`) header branding, displaying exclusively the logo icon and hostname badge to maximize available toolbar space for navigation and panel tools.

## [0.8.3-rc16] - 2026-09-11

### Phone Slide-to-Swap Gestures & Touch Engine Modernization
- **Instant Touch-Slide Pane Swapping on Phone Viewports**:
  - Implemented real-time slide detection during `touchmove` in `setupTouchGestures()`, instantly swapping active panels as soon as a horizontal drag exceeds the 38px gesture threshold.
  - Added full gesture lifecycle support spanning `touchstart`, `touchmove`, `touchend`, and `touchcancel` with one-swap-per-gesture debouncing and haptic feedback (`navigator.vibrate`).
  - Decoupled Phone pane DOM count from desktop layout settings so `getVisiblePaneCount()` always returns `effectiveMax` (default 2 panes) on phone viewports regardless of stored desktop layout presets.
  - Configured `touch-action: pan-y !important;` on phone pane wrappers and tables to pass horizontal swipe gestures cleanly to the gesture engine while preserving smooth vertical scrolling.

## [0.8.3-rc15] - 2026-09-11

### Phone Swipe Navigation & Viewport Column Overflow Elimination
- **Phone Multi-Pane Swipe Navigation Restored**:
  - Restored multi-pane DOM lifecycle on Phone viewports (`<= 600px`), enabling 2 panels to exist in DOM by default while CSS cleanly shows the focused active panel full-screen.
  - Upgraded `setupTouchGestures()` with window-level gesture capture, touch target boundary validation, and haptic feedback (`navigator.vibrate`) for seamless swipe transitions between panels.
  - Linked `setActivePane()` with `updateMobileBottomBar()` to immediately update bottom bar indicators upon panel switches.
- **Complete Horizontal Scroll Elimination on Phone & Tablet/Foldable**:
  - Prevented desktop pixel widths (`--col-*-w` and inline styles) from overriding tablet and phone column constraints in `applyAllColumnWidths()`.
  - Enforced `table-layout: fixed !important; width: 100% !important; overflow-x: hidden !important;` on `.file-table` across both Phone and Tablet viewports.
  - On Tablet (`601px - 1024px`), Name column flexes dynamically to fill remaining pane width while secondary metadata columns use compact fixed widths, completely eliminating table overflow.
  - Fixed `.pane-main-view` scroll containment to `overflow-x: hidden !important; touch-action: pan-y !important;` across all responsive breakpoints.

## [0.8.3-rc14] - 2026-09-11

### Decoupled Viewport Layout Architecture & Phone Column Fixes
- **Decoupled Viewport Layout Persistence**:
  - Decoupled panel layout state across **PC** (`cd_layout_pc` / `layout_pc`), **Tablet/Foldable** (`cd_layout_tablet` / `layout_tablet`), and **Phone** (`cd_layout_phone` / `layout_phone`) viewports.
  - Users can now maintain a 3- or 4-pane configuration on desktop while tablets cleanly maintain a 2-pane dual-split and phones use single-pane focus without cross-device layout pollution.
  - Viewport-specific layouts are seamlessly synced to cloud server preferences and automatically adapted upon responsive window resizing and device orientation changes.
- **Phone Horizontal Scroll Shield**:
  - Eliminated horizontal pane overflow on mobile/phone viewports caused by desktop-specific column pixel widths overriding responsive CSS.
  - Updated `applyAllColumnWidths()` to bypass inline pixel widths on Phone viewports, enforcing streamlined fluid widths for Name, Size, and Date while suppressing desktop secondary columns.
  - Applied CSS overflow shields (`overflow-x: hidden !important`) to all pane container hierarchy elements on `@media (max-width: 600px)`.

## [0.8.3-rc13] - 2026-09-11

### Phone Touch Customizer & Viewport Pane Constraints
- **Touch Press-and-Hold Panel Customizer on Phone & Mobile**:
  - Implemented dedicated touch press-and-hold (long press / 450ms) handler with vibration feedback on panel number badge buttons (`.pane-badge-btn`), opening the Pane Settings & Customizer popup cleanly without cycling panes.
  - Added *"Pane Settings & Customizer..."* entry to the mobile/foldable Pane Tools (`...`) dropdown menu as an additional direct entry point.
  - Added `-webkit-touch-callout: none` and `touch-action: manipulation` to prevent OS callout menus from interfering with long press interactions.
- **Phone & Tablet Maximum Panes Viewport Constraint & Setting Override**:
  - Constrained Phone and Tablet/Foldable viewports (`<= 1024px`) to a maximum of 2 panels by default in `getVisiblePaneCount()`.
  - Added a user override setting in **Settings &rarr; General UI & Behavior**: *"Phone & Tablet Maximum Panels"* (`cd_phone_tablet_max_panes` / `phone_tablet_max_panes`) supporting 1 (Single Focus), 2 (Default Dual Mode), 3 (Triple Layout), or 4 (Full Quad Layout).
  - Added responsive resize listener (`checkResponsivePaneCount`) to automatically adapt rendered panels upon window resizing and screen rotation across breakpoints.

## [0.8.3-rc12] - 2026-09-11

### Dynamic Panel Rearrangement & Reorder Settings (Fixes #15)
- **Direct Drag-and-Drop Panel Reordering**:
  - Implemented intuitive drag-and-drop rearrangement by dragging pane number badges (`1`, `2`, `3`, `4`) directly across the workspace grid.
  - Added visual drop targeting (`.pane-reorder-target` with amber accent glow) and active drag indicators.
  - Seamlessly swaps panel state, directory history, view modes, grid sizes, docked tools, custom names, border colors, and persistent `localStorage` / cloud settings.
- **Configurable Panel Reordering Setting**:
  - Added a user-configurable toggle in **Settings &rarr; General UI & Behavior**: *"Enable Drag-and-Drop Panel Rearrangement on Desktop Viewports"*.
  - Synced preference across local storage and server cloud workspaces (`pane_reorder_enabled`).
- **Pane Settings Menu Rearrangement Controls**:
  - Added quick **"Move Left"**, **"Move Right"**, and **"Swap with Pane X"** action buttons inside the Pane Settings dropdown menu (`openPaneSettingsMenu`) for rapid keyboard/click reordering.

## [0.8.3-rc11] - 2026-09-11

### Unified "Places" Hub & Navigation Protocol Enhancements (Fixes #26)
- **Unified Places Hub**:
  - Re-architected and renamed the quick navigation menu to **"Places"**, merging local storage roots, user bookmarks, and remote VFS shares into a single comprehensive navigation dropdown.
  - Sourced custom `nf-md-duck` Nerd Font icon for Places buttons and headers.
  - Streamlined category headers, removing the redundant `"Authorized Storage Roots"` header in favor of a clean `"Storage Roots"` grouping.
  - Added bottom action for quick connection to remote storage alongside current folder bookmarking.
- **Protocol Dropdown Enhancements & Layout Rearrangement**:
  - Moved the remote protocol / VFS launcher button out of `.pane-nav-btns` to the **right side of the path breadcrumbs bar** for improved ergonomics.
  - Enhanced protocol dropdown selectors (`#remote-proto-select`, `#bm-select-protocol`, `#hetzner-mode`) with custom amber accent styling and clear chevron arrows.
- **Storage Root Label Cleanups**:
  - Shortened default personal home storage root label from `"Personal Home (/path)"` to simply `"Home"` in backend storage resolution and folder tree fallback builders.

## [0.8.3-rc10] - 2026-09-11

### Streamlined Dialog Ergonomics & Button Sizing Standards (Fixes #27)
- **Dialog Header & Content Modernization**:
  - Renamed `#deltacopy-modal` title to `Copy (F5)` with standardized header icon styling.
  - Modernized DeltaCopy options box with `DeltaCopy Options:` header and streamlined option labels: **Skip** (Skip unchanged files), **Verification** (Verify bit-for-bit CRC32 checksum), **Retry** (Auto-retry up to 3 times), and **Keep Metadata** (Retain original timestamps and permissions).
  - Streamlined `#custom-dest-modal` title to `Transfer / Move to Destination (F6)`.
  - Removed redundant `"New Name / Destination:"` label in `#rename-modal` for cleaner focus and immediate editing.
- **Configurable Default Copy Action**:
  - Added user setting in **Settings -> General** for **Default Copy (F5) Action** (`DeltaCopy` vs `Standard Copy`).
  - Automatically highlights and focuses the user's preferred action button when opening the Copy dialog, and maps the primary Enter key action to the selected default.
- **Modal Action Button Sizing & Radius Standards**:
  - Applied `.modal-action-btn` across all file operation dialogs (Copy F5, Move/Transfer F6, Rename F2, Mkdir F7) enforcing uniform `28px` height, `border-radius: var(--radius)` (`6px`), `14px` icons, and consistent hover/active feedback.

## [0.8.3-rc9] - 2026-09-11

### Terminal PTY Security & POSIX Privilege Dropping (Fixes #21)
- **POSIX Privilege Dropping & User Switching**:
  - Implemented automatic POSIX privilege dropping in Bite! Web Terminal: when running as a root daemon on Linux/Unix, non-root authenticated users spawn interactive shells through `su -l <username>`, dropping root privileges to match the user's UID, GID, and supplementary groups.
  - Initialized full login shell environment and user home directory bindings upon PTY allocation.
- **Terminal WebSocket Authentication & Token Verification**:
  - Added token and claims verification on the `/api/ws/terminal` endpoint supporting Bearer headers, query string (`?token=...` / `?cd_token=...`), and session cookies.
  - Forwarded active authentication tokens from frontend WebSocket initialization in `frontend/app.js`.
- **RBAC & Virtual User Policy Configuration (`[terminal]`)**:
  - Added `[terminal]` master configuration with `enabled`, `allow_roles`, `allow_virtual_users`, `drop_privileges`, and `default_shell`.
  - Blocked virtual database accounts from spawning unrestricted root shells when running as root daemon unless explicitly authorized.

## [0.8.3-rc8] - 2026-09-11

### Roadmap Streamlining & Changelog CLI Compiler
- **Issue Tracker as Exclusive Roadmap**:
  - Re-architected `ROADMAP.md` to establish GitHub Issues (`https://github.com/Woofson/brum/issues`) and Milestones as the exclusive single source of truth for active sprint tasks, feature backlogs, and bug triage.
  - Eliminated redundant, volatile task tables from markdown documentation to prevent synchronization drift and token waste.
  - Retained the permanent ChewToy replacement matrix, design language tokens, and multi-platform distribution strategy.
- **Changelog Compiler CLI (`scripts/changelog.sh`)**:
  - Created executable changelog compiler tool (`./scripts/changelog.sh`) to query, format, and stream release notes directly to stdout.
  - Supported querying latest releases (`./scripts/changelog.sh`), historical batches (`-n <count>`), specific versions (`0.8.2`), conventional git changelogs (`./scripts/changelog.sh git [range]`), and GitHub releases.

## [0.8.3-rc7] - 2026-09-11

### Responsive Auth Header Typography & Brand Refinements
- **Login Modal Header & Logo Polish**:
  - Removed enclosing square container and borders from the login modal bear logo (`.login-brand-icon`).
  - Sized login bear logo to 34px (`.login-brand-img`) matching corner logo dimensions with clean amber drop-shadow.
  - On PC viewport (`>1024px`): hidden top-left corner brand, rendered "Brum" title and "Brum brum.. - Is the noise of a happy teddybear!" subtitle, and displayed centered Brum-Splash.
  - On Phone & Tablet viewports (`<=1024px`): retained top-left corner brand, hid background splash, and rendered classic "Hello friend." / "Brum is ready when you are." labels.

## [0.8.3-rc6] - 2026-09-10

### Centered Splash & Normalized Background Illumination
- **Centered Bear Watermark & Left Modals**:
  - Re-centered the Brum bear splash (`.auth-watermark-backdrop`) directly in the center of the viewport with balanced floating motion.
  - Retained left-aligned frosted glass authentication card layout on desktop viewports (`>900px`).
  - Normalized background illumination across `#login-modal` and `.session-lock-screen` with balanced amber charcoal radial gradients.

## [0.8.3-rc5] - 2026-09-10

### Asymmetric Desktop Layout for Auth & Lock Screens
- **Side-by-Side Modern Auth Composition**:
  - Re-architected desktop (`>900px`) login and lock screens to a left-aligned modal layout (`padding-left: max(40px, 12vw)`), giving the glowing bear watermark full unobstructed focus on the right side of the screen.
  - Positioned watermark backdrop to the right with gentle drifting, rotation, and amber backlighting halo (`radial-gradient at 72% 50%`).
  - Added responsive adaptivity for tablets and phones (`<=900px` / `<=600px`) with centered alignments.

## [0.8.3-rc4] - 2026-09-10

### Enhanced Translucency & Backlit Watermark Splash
- **Luminous Backlighting & Enhanced Watermark Presence**:
  - Boosted bear watermark opacity to `0.72` with vivid dual-layer amber drop shadows (`rgba(245, 158, 11, 0.55)` and `0.30`).
  - Added centralized radial gradient illumination halo (`520px`) behind the watermark on both login and lock screen overlays.
  - Increased card translucency (`rgba(16, 17, 22, 0.42)` with `blur(18px)`) and input glass transparency, allowing the amber silhouette and details of the bear to clearly show through the glass.

## [0.8.3-rc3] - 2026-09-10

### Frosted Glass Glassmorphism for Auth & Lock Screens
- **Glassmorphic Authentication Architecture**:
  - Implemented deep frosted glass styling across both `.login-card` and `.lock-screen-card` with `backdrop-filter: blur(28px) saturate(190%)` and semi-transparent charcoal amber surface blending (`rgba(22, 22, 27, 0.68)`).
  - Designed translucent input fields with inner shadows, backdrop blur, and amber focus rings.
  - Upgraded card headers, branding badge, and user avatar containers with luminous glass gradients and subtle specular highlights.

## [0.8.3-rc2] - 2026-09-10

### Visual & Brand Polish
- **Auth & Lock Screen Ambient Watermark**:
  - Integrated `assets/brum_clean.webp` ambient backdrop watermark and splash behind `#login-modal` and `#session-lock-screen`.
  - Added subtle amber glow drop-shadow with floating animation and responsive scaling across mobile and desktop viewports.
  - Synchronized high-resolution clean logo assets into `assets/` and embedded `frontend/assets/`.

## [0.8.3-rc1] - 2026-09-10

### Built-in Larvikite & Kittelsen Theme Suites
- **Integrated Kittelsen & Larvikite Theme Suites**:
  - Integrated 8 built-in themes into default configuration, backend theme provider (`src/config/mod.rs`), `config.toml`, and frontend palette:
    - **Larvikite Series**: `skumring` (Larvikite Skumring), `demring` (Larvikite Demring), `trollnatt` (Larvikite Trollnatt), and `myrtaake` (Larvikite Myrtåke).
    - **Kittelsen Series**: `bergtatt` (Kittelsen Bergtatt), `soria-moria` (Kittelsen Soria Moria), `pestanatt` (Kittelsen Pestanatt), and `sotslette` (Kittelsen Sotslette).
  - Added visual swatch cards, settings dropdown options, and Spotlight command palette switchers (`Ctrl+K`) for all 8 themes.
  - Added standalone `themes/kittelsen.toml` theme bundle for external directory discovery.

## [0.8.2] - 2026-09-10

### Project Rebrand to Brum ("Multi-Pane Web Environment - By Woofson") & Dual-Mode Compatibility
- **Complete Application Rebranding**:
  - Rebranded the platform from CommanderDog to **Brum** ("Multi-Pane Web Environment (File Commander/Manager) - By Woofson").
  - Updated centralized package name and version in [`Cargo.toml`](Cargo.toml) to `brum = "0.8.2-rc1"`.
  - Rebranded frontend web interfaces, dialogs, lock screen, login screen, About modal, and Spotlight palette.
- **Graceful Backward Compatibility**:
  - Config directory resolution prioritizes `~/.config/brum/config.toml` and `/etc/brum/config.toml` with automatic fallback to legacy `~/.config/commanderdog/config.toml` and `/etc/commanderdog/config.toml`.
  - Database resolution prioritizes `brum.db` with seamless fallback to existing `commanderdog.db` SQLite databases.
  - Environment variable resolver supports `BRUM_*` keys while preserving fallback support for `CD_*` variables (`BRUM_PORT`/`CD_PORT`, `BRUM_BIND`/`CD_BIND`, `BRUM_DATABASE_PATH`/`CD_DATABASE_PATH`, etc.).
  - Default initial admin credentials updated to username `admin` and password `brum` (with backward compatibility).
- **Packaging, Services & Deployment Ecosystem**:
  - Updated systemd unit file to `brum.service` and Linux desktop shortcut to `brum.desktop`.
  - Updated Docker container specification and `docker-compose.yml` to `ghcr.io/woofson/brum`.
  - Updated Arch Linux AUR PKGBUILDs (`brum`, `brum-bin`), Alpine Linux `APKBUILD`, Windows Scoop bucket (`brum.json`), and Windows WinGet package manifests.
  - Updated release packaging scripts ([`scripts/build-packages.sh`](scripts/build-packages.sh), [`scripts/release.sh`](scripts/release.sh), [`scripts/lxc-install.sh`](scripts/lxc-install.sh)).

## [0.8.1] - 2026-09-08

### ChewToy Nomenclature, Context Menu Auto-Dismiss, Windows Desktop Icon & Local Profile Customization (fixes #14, fixes #17, fixes #20)
- **Windows Standalone Taskbar & Tray Icon Fix (fixes #20)**:
  - Resolved missing taskbar icon when running CommanderDog Desktop in standalone/portable mode on Windows.
  - Explicitly assigned embedded default window icons to programmatic `WebviewWindowBuilder` instances and system tray builders during app initialization.
- **Context Menu & Tools Auto-Dismiss Unified Behavior (fixes #17)**:
  - Resolved issue where triggering file actions (Rename, Delete, Quick View, Edit, Copy/Move to pane, Archive, Custom actions) left the right-click context menu open on screen.
  - Upgraded context click listener delegation so clicking actionable items inside nested submenus (New, Copy to, Move to, Archive, Tools) or top-level actions immediately dismisses the context menu while executing the requested action.
  - Added automatic dismissal when selecting ChewToys and actions from the main tools launchpad dropdown menu (`closeToolsMenu()`).
- **ChewToy UI Nomenclature Harmonization**: Harmonized user-facing ChewToy brand labels across the navigation launchpad, tools dropdown, Spotlight command palette (`Ctrl+K`), and window titlebars:
  - `NoteDog` ➔ **`Notes`**
  - `EditorDog` ➔ **`Edit`**
  - `PDFDog` ➔ **`PDF Studio`**
  - `ARFAMP` ➔ **`AMP`**
  - `TetraDog` ➔ **`Tetra`**
- **Local Mode Username & Avatar Customization (fixes #14)**:
  - Enabled full display name/nickname, custom email, and avatar customization in standalone local mode.
  - Added native OS avatar auto-detection on Linux checking for user dotfiles (`~/.face` and `~/.face.icon`).
  - Added offline/local persistence fallback via `localStorage` (`cd_local_nickname`, `cd_local_avatar`, `cd_local_email`) ensuring immediate UI updates and profile persistence across refreshes.
  - Updated `/api/auth/profile` and `/api/auth/me` endpoints to seamlessly handle standalone local user profile synchronization without requiring JWT bearer tokens.

## [0.8.0-rc9] - 2026-09-08

### Windows File/Folder Navigation, UNC Normalization & Case-Insensitive VFS (fixes #18)
- **Windows File & Folder Navigation**: Resolved issue where clicking or entering files/folders on Windows would fail (#18). Backend and frontend now properly resolve and navigate Windows drives, folders, and network shares.
- **UNC & Verbatim Prefix Normalization**: Implemented `clean_path_buf` and `dunce_canonicalize` to automatically strip extended-length `\\?\` and `\\?\UNC\` verbatim prefixes from canonicalized paths, preventing access-control failures and broken breadcrumbs.
- **Case-Insensitive Path Access Validation**: Upgraded backend `validate_path_access` and `path_starts_with_case_insensitive` to perform case-insensitive component matching for Windows drives and directories (e.g. `c:\` vs `C:\`), resolving spurious 403 Forbidden errors.
- **Windows System Roots & Initial Pathing**: Updated default root path on Windows to point to the user's home directory or `C:\` instead of `/`. Tree folder view now dynamically loads Windows drives without displaying a broken `/` root item.
- **Robust Cross-Platform Path Helpers**: Updated frontend `getBasename` and `getParentDirectory` to handle both `/` and `\` directory separators across all protocols (local, Windows drives, UNC, SFTP, SMB, vaults, archives).

## [0.8.0-rc8] - 2026-09-08

### Discrete Column Separators & Theme-Aware Gridlines
- **Discrete Column Separators**: Added subtle, theme-aware 1px vertical hairline dividers between table columns (`th:not(:last-child)` and `td.file-cell:not(:last-child)`) across all viewports to provide distinct visual separation when scanning file metadata.
- **Theme-Aware Divider Tokens**: Introduced `--border-col-divider` and `--border-col-header-divider` tokens for *Woofsons Amber Charcoal* (Dark) and *Woofsons Amber Zink* (Light) themes with calibrated alpha blending.
- **Togglable Column Gridlines Preference**: Added live toggle controls for column separators under [General Settings](file:///home/bolt/projects/commanderdog/frontend/index.html#L1105) and the column chooser header context menu, complete with local persistence and server sync.

## [0.8.0-rc7] - 2026-09-08

### Calvin S ASCII Banner & Touch Column Resizing Architecture
- **Calvin S Figlet ASCII Banner**: Replaced the CLI startup banner with the fitted `Calvin S` unicode box-drawing figlet font for a compact, clean startup header.
- **Unclipped Centered Touch Column Resizers**: Resolved touch column resizing by setting `overflow: visible` on table headers, positioning a `34px` touch hit zone centered directly on column boundaries (`z-index: 60`, `touch-action: none !important`), and adding an active vertical indicator line.
- **Dynamic CSS Variable Column Sizing**: Connected table column widths to CSS custom properties (`--col-*-w`) and high-priority inline overrides so live touch and mouse resizing immediately updates widths without being blocked by media query constraints.
- **Multi-Input Capture & Propagation Isolation**: Added touch/pointer event capture (`setPointerCapture`, capture-phase listeners, passive: false) and stopped propagation to prevent accidental column sorting while dragging on touchscreens.

## [0.8.0-rc6] - 2026-09-08

### Responsive 60/40 File Table Columns & Touch-Friendly Resizing
- **Proportional 60/40 Column Allocation on Phone & Tablet**: Allocated ~60% horizontal priority to the `Name` column on Phone (<600px) and Tablet/Foldable (601px–1024px) viewports, distributing remaining space proportionally across secondary columns (Size, Modified, Mode, Owner) to prevent long filenames from being squished.
- **Touch-Friendly Pointer Event Column Resizers**: Migrated column resize handlers to Pointer Events (`onpointerdown` with `setPointerCapture`) and expanded touch hitboxes (`30px` on coarse pointers), enabling effortless finger/stylus column dragging on touchscreens.
- **Semantic File Table Cell Classes**: Added dedicated semantic CSS classes (`file-cell-ext`, `file-cell-size`, `file-cell-modified`, `file-cell-created`, `file-cell-mode`, `file-cell-owner`, `file-cell-group`, `file-cell-hash`, `file-cell-tags`) across all table rows for precise viewport-level styling.

## [0.8.0-rc5] - 2026-09-08

### Single-Line File Listing Optimization & Customizable Display Preferences
- **Single-Line File Listing Default**: Re-established clean, space-optimized single-line rows across all viewports (Phone, Tablet, Desktop) with standardized 32px height, prominent MIME icons, and clear `filename.ext` alignment.
- **Compact Date Formatting**: Introduced short, legible timestamp formatting (`MM-DD HH:mm` for current-year files, `YYYY-MM-DD` for older entries) enabled by default to conserve horizontal screen space.
- **Togglable `<DIR>` Directory Indicators**: Directory sizes now default to clean blank entries, with an optional toggle to show classic `<DIR>` tags in the size column.
- **Optional Phone Multi-Line Subtext**: Retained rich multi-line metadata subtext (permissions, owner, size, date) as a togglable user preference (`cd_file_list_multiline`) configurable in Settings and the column header context menu.
- **Context Menu & Settings Integration**: Added display options toggles directly inside the table column chooser context menu and General Settings modal.

## [0.8.0-rc4] - 2026-09-08

### Responsive Viewports, Mobile Permissions Subtext & Standardized Form Controls
- **Phone Viewport Permissions & Ownership Subtext**: Added mobile metadata subtext (`.file-subtext-mobile`) displaying file size, UNIX permissions (`rwxr-xr-x`), and owner/group (`user:group`) directly below file names on Phone viewports (<600px) (#8).
- **Adaptive Micro-Text Typography Scaling**: Tuned font hierarchies, line heights, tag badges, breadcrumbs, and bottom action bar buttons for Phone touch viewports (<600px) and Tablet/Foldable screens (600px–1024px) (#5, #6).
- **Theme Engine Standardized Form Controls**: Harmonized theme-aware form styling across *Woofsons Amber Charcoal* (Dark) and *Woofsons Amber Zink* (Light), featuring custom amber-accent tickboxes, radio buttons, focus rings, and custom SVG chevron dropdown selects (#10).
- **Token-Efficient GitHub Backlog Triage Helper**: Added [`scripts/issues.sh`](file:///home/bolt/projects/commanderdog/scripts/issues.sh) CLI utility for compact, token-efficient issue queries and category digests.

## [0.8.0-rc3] - 2026-09-08

### Integrated Terminal WebSocket Safety, Prompt Redraw & Viewport Fit
- **WebSocket Connection Race Conditions**: Resolved race condition where rapid socket reconnection or drawer toggles caused `[WebSocket connection error]` by properly detaching previous event listeners before disposal and guarding connection states (#16).
- **Prompt Duplication Fix**: Removed forced backend `PS1` and `PROMPT_COMMAND` overrides, calibrated initial PTY dimension exchange, debounced frontend terminal resize signals, and added backend size deduplication to prevent spurious `SIGWINCH` duplicate prompt redraws on launch.
- **Docked Viewport Layout & Overflow**: Fixed bottom line cutoff and vertical overflow in docked pane mode by setting strict box-sizing, flex column layouts, and container constraints for `.terminal-body` (#16).

## [0.8.0-rc2] - 2026-09-08

### NoteDog Docked Preview & Split Markdown Engine
- **Full Markdown Preview in Docked Mode**: Unified the Markdown parsing engine across floating and docked NoteDog modes; docked preview now renders rich Markdown headings (`#`, `##`, `###`), fenced code blocks with syntax highlight and Mermaid diagrams, interactive task checkboxes (`- [ ]`, `- [x]`), blockquotes, bullet lists, tables, and color spans (#2).
- **Split View Layout Alignment**: Ensured side-by-side split view mode (edit on left, live rendered Markdown preview on right) expands with flex container column and full width alignment across all docked panes (#2).
- **Live Bi-Directional Input & View Mode Sync**: Synchronized real-time typing, view mode switching (`edit`, `split`, `preview`), and interactive checkbox clicks between floating and docked NoteDog instances.

## [0.8.0-rc1] - 2026-09-08

### Header Layout, Icons & Responsive Viewport Enhancements
- **Header Tools & Task Manager Order**: Swapped the header layout sequence so the ChewToys & Tools Launchpad menu precedes the Background Tasks & Transfers pill (#11).
- **Modernized Upload Icon**: Replaced legacy cloud-upload icon (`upload-cloud`) with clean, streamlined tray upload indicator (`upload`) across desktop headers, context menus, pane toolbars, and mobile bottom action bars (#12).
- **Responsive Branding Badge Visibility**: Refined header logo text visibility rules to automatically hide on Phone screens (<600px) to maximize toolbar space while displaying clearly on Tablet/Foldable screens (600px–1024px) and Desktop viewports (#7).

### Mobile Bookmarks & NoteDog Docking Fixes
- **Mobile Phone Bookmarks Manager Trigger**: Resolved issue where tapping Bookmarks in the mobile pane tools drawer failed due to hidden desktop button anchoring; implemented fixed popup viewport positioning, direct Bookmarks Manager trigger, and outside-touch auto-dismissal (#9).
- **NoteDog Docked Selection Lag & Stale Content**: Fixed selection delay and stale content rendering in docked mode by making notebook/section/note selection handlers async and dynamically synchronizing all active docked pane textareas, previews, and header titles (#1).

## [0.7.9] - 2026-09-07

### ⚡ HTTP Range Request & Media Streaming Engine Fix
- **HTTP `Range` Header Streaming (`206 Partial Content` & `416 Range Not Satisfiable`)**:
  - **Continuous Media Playback Engine Fix**:
    - Resolved the audio playback stalling issue occurring at ~20 seconds where HTML5 `<audio>`/`<video>` elements pause initial buffer chunks and request subsequent byte slices via `Range: bytes=<offset>-`.
    - Fully implemented RFC 7233 / 9110 Range parsing with asynchronous chunk slicing (`build_local_file_range_response` and `build_bytes_range_response`) for local files, `vault://`, `smb://`, and `sftp://` media streams.

### 🏷️ ARFAMP Official Rebranding
- **Winamp / SoundDog ChewToy Rebranded to `ARFAMP`**:
  - Rebranded the audio player & Winamp 2.x clone chewtoy to **`ARFAMP`** across the entire UI and documentation.
  - Updated main player window titlebar (`ARFAMP 2.91`), equalizer title (`ARFAMP EQUALIZER`), and playlist title (`ARFAMP PLAYLIST`).
  - Updated context menu actions to "Play in ARFAMP ▶", "Add to ARFAMP Queue ➕", and "Play Folder in ARFAMP".
  - Updated Spotlight Search descriptors and Tools menu registry to `ARFAMP`.
  - Updated default marquee scrolling ticker to `*** 1. Woofsons Lab - ARFAMP 2.91 Jukebox ***`.
  - Updated minimized floating pill badge and title to `ARFAMP`.
  - Updated playlist export default filename to `ARFAMP_Playlist_YYYY-MM-DD.m3u`.

## [0.7.8] - 2026-09-07

### 📻 ARFAMP: Authentic Winamp 2.x Clone & Studio Equalizer ChewToy
- **18th Built-in Power ChewToy (`ARFAMP`)**:
  - **Modular Winamp 2.x Multi-Window Architecture**:
    - **Classic 3-Module Layout**: Main Player Window, 10-Band Graphic Equalizer, and Playlist Editor.
    - **Window Shade Mode**: Individual windowshade collapsing for Main Window, EQ, and Playlist via titlebar button `▲`/`▼`, titlebar double-click, and global shortcut <kbd>Alt+W</kbd>.
    - **Green/Amber Fluorescent LED 7-Segment Digital Timer**: Real-time timer display with interactive toggle between *Time Elapsed* and *Time Remaining* (`-MM:SS`).
    - **Marquee Scrolling Track Ticker**: Amber LED track title ticker with bitrate (`KBPS`), sample rate (`KHZ`), and `STEREO`/`MONO` active channel indicators.
    - **Real-Time 60 FPS Winamp Visualizer**: Canvas visualizer featuring 18-band segmented green/amber/red LED spectrum analyzer with falling peak caps, CRT phosphor oscilloscope waveform, and ambient glow.
    - **10-Band Graphic Equalizer (EQ)**: Authentic Winamp center frequencies (`60Hz`, `170Hz`, `310Hz`, `600Hz`, `1kHz`, `3kHz`, `6kHz`, `12kHz`, `14kHz`, `16kHz`), Preamp fader (-6dB to +6dB), ON/AUTO switches, and presets (*Flat, Bass Boost, Rock, Synthwave, Acoustic/Vocal, Jazz, Classical, Pop*).
    - **Playlist Editor**: Monospace numbered track list (`1. Artist - Title (MM:SS)`), filter search bar, selection tracking, drag & drop track loading, and action buttons (`+FILE`, `+DIR`, `-FILE`, `-ALL`, `SHUF`, `LIST` .m3u export).
    - **Authentic Winamp Keyboard Shortcuts**:
      - <kbd>Z</kbd> (Previous Track), <kbd>X</kbd> (Play), <kbd>C</kbd> (Pause / Unpause), <kbd>V</kbd> (Stop), <kbd>B</kbd> (Next Track), <kbd>L</kbd> (Open Files).
      - <kbd>Alt+W</kbd> (Windowshade Mode), <kbd>Alt+G</kbd> (Toggle Equalizer), <kbd>Alt+E</kbd> (Toggle Playlist).
      - <kbd>S</kbd> (Shuffle), <kbd>R</kbd> (Repeat), <kbd>←</kbd>/<kbd>→</kbd> (Seek ±5s), <kbd>↑</kbd>/<kbd>↓</kbd> (Volume ±5%), <kbd>Delete</kbd> (Remove Selected Track).
  - **Full-Spectrum Background Audio Engine**: Continuous uninterrupted audio streaming and queue playback that persists across directory navigation, pane transitions, and background workflows.
  - **Dual-Mode Operational Architecture**: Draggable & resizable floating window (`42px` grab handle header with standard `28px` action controls) and in-pane docking into Panels 1–4 with automatic panel state persistence.
  - **Mini-Player Pill & Media Session API**: Minimized floating pill (`#sounddog-pill`) with animated soundwave indicator, and full integration with OS lock screen controls and hardware media keys (`navigator.mediaSession`).
  - **File Commander & Context Menu Integration**: "Play in ARFAMP ▶" and "Add to ARFAMP Queue ➕" context menu options on audio files and directories, and double-click handler for all audio file extensions (`.mp3`, `.flac`, `.wav`, `.ogg`, `.m4a`, `.aac`, `.opus`, `.webm`, `.weba`).

## [0.7.7-rc7] - 2026-09-07

### 🐛 TetraDog Input Lifecycle & Window Visibility Specificity Fix
- **Floating Window Display & Close Specificity Fix**:
  - Removed aggressive `display: flex !important;` rule on `.floating-tetradog-window` that was overriding inline `style="display: none;"` states on mobile.
  - Fixed issue where the window would render in an uninitialized state while `win.style.display` remained `'none'`, causing keyboard and touch inputs to be rejected and preventing `closeTetraDog()` from hiding the window.
  - Refined mobile modal header cleanup selectors to ensure `.modal-close-btn` and buttons with `data-lucide="x"` always maintain full clickability (`display: inline-flex !important; pointer-events: auto !important;`).
  - Added explicit `setTetraDogView('game')` in `openTetraDog()` ensuring game canvas views and event handlers are actively mounted on launch.

## [0.7.7-rc6] - 2026-09-07

### 🌐 Mobile Viewport & Vivaldi / Android Bottom Address Bar Collision Fix
- **Dynamic Viewport Height & Bottom Chrome Synchronization**:
  - Resolved mobile browser address bar collisions (specifically in Vivaldi for Android, Chrome, and Samsung Internet with bottom address/navigation bars):
    - Replaced static `100vh` rules on mobile floating windows with dynamic `height: 100dvh` and CSS variable `var(--viewport-height, 100dvh)`.
    - Bound `window.visualViewport` height and offset tracking with dynamic `--mobile-bottom-offset` calculations and `max(env(safe-area-inset-bottom), var(--mobile-bottom-offset))` padding.
    - Updated TetraDog arena and canvas container to dynamically scale (`max-height: calc(var(--viewport-height, 100dvh) - 200px - ...)`), fully preventing bottom status bars and NES gamepad thumb controls from being obscured behind bottom browser address bars.

## [0.7.7-rc5] - 2026-09-07

### 📱 ChewToy & Modal Mobile Header Refinement: Clean Window Controls
- **Mobile Header Clutter Elimination**:
  - Automatically hidden redundant desktop window controls on Phone viewports (`@media (max-width: 640px)`):
    - **Dock Button** (`panel-left-close` / `dock...`), **Minimize Button** (`minus` / `minimize...`), **Maximize/Fullscreen Button** (`maximize-2` / `fullscreen...`), and **Float Button** (`picture-in-picture` / `external-link`).
  - Standardized phone header actions across all ChewToys (EditorDog, NoteDog, Calculator, TetraDog, Task Manager, Universal Document/PDF Viewer, Image Viewer, Git Manager, Disk Usage Analyzer, Bite! Terminal Console) to display strictly the essential ChewToy brand / view switcher and the **Close Button** (`x`).
  - Added universal CSS and layout cleanup rules ensuring zero horizontal header squishing or accidental mis-taps on phone screens.

## [0.7.7-rc4] - 2026-09-07

### 🎮 TetraDog: NES Retro Controller & Ultra-Compact Mobile Viewport Optimization
- **Tactile Virtual NES-Style Thumb Controller**:
  - Implemented an authentic, thumb-friendly NES retro layout at the bottom of the screen designed specifically for single-handed and dual-thumb mobile play:
    - **Left Thumb Zone**: 4-Way tactile cross D-Pad (<kbd>↑</kbd> Hard Drop / Slam, <kbd>←</kbd> Move Left, <kbd>→</kbd> Move Right, <kbd>↓</kbd> Soft Drop) with instant tactile touch feedback.
    - **Center Zone**: Rubber-style pill buttons for <kbd>HOLD</kbd> (Select) and <kbd>PAUSE</kbd> (Start).
    - **Right Thumb Zone**: Angled <kbd>B</kbd> (Rotate Counter-Clockwise `↺`) and <kbd>A</kbd> (Rotate Clockwise `↻`) round action buttons with ruby and amber gradients for intuitive thumb rolling.
  - Full multi-touch support (`{ passive: false }` with `preventDefault`) preventing browser viewport scrolling, zoom, or gesture conflicts while holding directional buttons and tapping rotation.
- **Ultra-Compact Mobile Display Layout (Z Fold & Slim Screen Optimization)**:
  - Engineered compact layout specifically tailored for narrow displays (such as Galaxy Z Fold outer screens ~374–412px wide and compact phones):
    - **Mini Side Cards**: Scaled Hold card (`44×44px`) and Next preview card (`44×96px`) flanking the main board.
    - **Symmetrical Mobile Top HUD**: Centered Mode badge and Top Score HUD directly above the board canvas.
    - **Adaptive Auto-Scaling Arena**: Board canvas dynamically maintains exact 1:2 aspect ratio (`aspect-ratio: 1 / 2; max-height: calc(100vh - 210px)`) fitting the entire board, sidecards, HUD, NES controller, and status bar with zero horizontal or vertical overflow.

## [0.7.7-rc3] - 2026-09-07

### 🕹️ TetraDog: Classic Arcade Tetris ChewToy & Synchronized Leaderboard
- **Full-Spectrum Arcade ChewToy (`TetraDog`)**:
  - Implemented 17th built-in ChewToy with dual operational modes: freely draggable/resizable floating window (`42px` header with grab handles) and in-pane docked mode across Panes 1–4.
  - **Status-Bar & Toolbar Optimization**:
    - Relocated live **Score**, **Level**, and **Lines** counters down to a dedicated bottom status bar (`.tetradog-statusbar`).
    - Positioned mode badge (`MARATHON` / `SPRINT` / `ULTRA`) and **Top Score** prominently inside the main game arena stats card.
    - Added inverted high-contrast sound toggle trigger in the status bar with live mute indicator.
    - Cleaned top window header bar to strictly standard Orthodox actions (view switchers, dock, minimize, maximize, close) with theme selection consolidated exclusively under TetraDog Settings.
  - **Mobile Touch & Tablet Viewport Optimization**:
    - Compact 3-column responsive layout for Phone and Tablet viewports fitting game board, hold canvas, next preview, and enlarged touch virtual D-pad without vertical viewport clipping.
  - **Grid & Coordinate Alignment**: Standardized active board to 20 visible rows (`10×20`), eliminated top-buffer clipping gaps, and enabled immediate piece visibility upon spawn.
  - **Instant Play Lifecycle**: Auto-starts falling tetrominoes on window open or keypress without requiring extra modal clicks.
  - **Frame-Accurate 60 FPS HTML5 Canvas Engine**: Zero-lag fixed-timestep game loop (`requestAnimationFrame`) with sub-pixel crisp rendering and master gravity scaling (Levels 1–20+ / 20G instant drop).
  - **Authentic Mechanics & Guideline Parity**:
    - **Fair 7-Bag Randomizer**: 7-bag piece generation eliminating piece droughts.
    - **Super Rotation System (SRS)**: Complete 4-state rotation with 5-point wall kick tests for standard pieces (`J`, `L`, `S`, `T`, `Z`) and `I` tetromino, plus optional classic NES single-rotation toggle.
    - **Ghost Piece Projection**: Accurate translucent landing shadow preview.
    - **Hold Queue & Next Preview**: Instant 1-swap hold slot (<kbd>C</kbd> / <kbd>Shift</kbd>) and 3-piece next queue.
    - **Lock Delay & Scoring**: 500ms lock delay with 15-reset safety limit, Back-to-Back Tetris multipliers (`1.5×`), and T-Spin detection.
    - **3 Game Modes**: Marathon, Sprint (40 lines time attack), and Ultra (3-minute score attack).
  - **Competitive Controls & Tuning**:
    - Customizable **DAS** (Delayed Auto Shift, 60–250ms) and **ARR** (Auto Repeat Rate, 0–50ms / instant shift).
    - Responsive mobile / tablet on-screen touch virtual D-pad controls.
  - **Zero-Dependency 8-Bit Web Audio Synthesizer**:
    - Pure browser Web Audio API synthesized retro sound effects (move clicks, rotate chirps, hard drop slam, lock sound, line clear chords, Tetris fanfare, level-up arpeggios, and game over chimes) with master volume slider and 1-click mute.
  - **Synchronized SQLite Multi-User Leaderboards**:
    - Server-side SQLite `tetradog_scores` table and REST API endpoints (`/api/chewtoys/tetradog/scores`).
    - Synchronized instance-wide leaderboards displaying global Top 50, user rankings, personal bests, player aliases, line clears, and timestamps across all CommanderDog user accounts.
  - **Retro Theme Palettes**:
    - Instant 1-click theme switching between *Woofsons Amber Charcoal*, *Game Boy Monochrome Green*, *NES 8-Bit Vibrant*, and *Arcade Cyberpunk*.

## [0.7.6] - 2026-09-07

### 🔄 Complete Cross-Device User Preference Sync & Docker Persistence Engine
- **Full-Spectrum User Preference Synchronization**:
  - Cloud preferences engine persists and synchronizes all 15+ UI/UX customization dimensions across web sessions, mobile viewports, and desktop clients:
    - **Themes & Custom Palettes**: Active theme (`cd_theme`), custom themes (`cd_custom_themes`).
    - **Typography & Sizing**: Base UI font size (`cd_font_size`).
    - **Border & Active Pane Styles**: Pane border width (`cd_border_width`), active ring style (`cd_ring_style`).
    - **Custom Hostname Badging**: Hostname badge toggle, custom label, color palette, style, icon, and font size.
    - **Directory Table Customization**: Column widths (`cd_col_widths`) and column visibility toggles (`cd_col_visibility`).
    - **View Modes & Hierarchy**: Per-pane view modes (details, grid, compact), grid thumbnail sizes, and directory tree toggles.
    - **Navigation & Safety Toggles**: Dotfiles / hidden files toggle, F-keys bottom bar, parent directory `..` row, double-click to navigate parent directory, and auto-open task manager.
    - **Drag & Drop Behavior**: Default DnD action, prompt mode, and paranoid safety confirmation toggle.
    - **Icon Themes & Nerd Fonts**: Global icon theme, global folder icon, custom filetype icon rules, and preset suites (Nerd Fonts & Emojis).
    - **New File Templates Suite**: Custom file creation templates and boilerplate generators.
    - **Editor & Diff Configurations**: Code editor theme, font size, word wrap, minimap, diff whitespace ignore, and split/unified diff view.
    - **Workspaces & Panes**: Custom pane names, custom border tints, default layout, and initial start paths.
- **Native Vector Nerd Font Glyphs Everywhere**:
  - Fully transitioned all folder and directory representations across file listings (Table Details, Grid Gallery, Compact List) and utility modals to crisp, scalable vector Nerd Font glyphs (`` / ``).
- **Instantaneous Real-Time Synchronization**:
  - Attached real-time debounced updates (`queueSaveUserPreferencesToServer()`) across all preference modifiers in Settings Modal, view switchers, grid size controls, tree toggles, DnD configurations, and custom icon creators.
  - Implemented sync-guarding (`skipSync`) during startup hydration to eliminate redundant round-trips and UI flickering.
- **Persistent Across Container Updates**:
  - Preferences persist directly in `commanderdog.db` SQLite database volume, ensuring preferences survive Docker container updates, recreation, and multi-user deployments.

## [0.7.6-rc7] - 2026-09-07

### 🔄 Real-Time Pane Color Cross-Device Synchronization Fix
- **Direct Palette & Swatch Server Sync**:
  - Connected `queueSaveUserPreferencesToServer()` directly to [`setPaneColorPref()`](file:///home/bolt/projects/commanderdog/frontend/app.js#L13142) and [`switchLayout()`](file:///home/bolt/projects/commanderdog/frontend/app.js#L11542), guaranteeing instant server-side persistence whenever a user selects a color swatch, hex code, cycles colors, or toggles layouts.
- **Unrestricted Web / Remote Client Sync**:
  - Decoupled cloud workspace loading and saving from desktop standalone mode guard so remote browser sessions, local networks, and mobile phones seamlessly exchange preference payloads over `/api/user/preferences`.
  - Fixed `SystemStatusResponse` standalone flag ([`src/server/mod.rs`](file:///home/bolt/projects/commanderdog/src/server/mod.rs#L290)) to strictly reflect the server binary's CLI mode.

## [0.7.6-rc6] - 2026-09-07

### 🌐 Cross-Device Tab Naming, Coloring & Workspace Persistence (Web/Server Mode)
- **Server-Backed User Preferences Store**:
  - Implemented `user_preferences` SQLite storage ([`src/auth/mod.rs`](file:///home/bolt/projects/commanderdog/src/auth/mod.rs#L160)) and REST endpoints (`GET`, `POST`, `DELETE` [`/api/user/preferences`](file:///home/bolt/projects/commanderdog/src/server/mod.rs#L80)) allowing per-user persistence of pane configurations across all client devices.
  - Automatically serializes and syncs:
    - Custom pane names / labels (`pane_names`)
    - Custom pane border & badge color themes (`pane_colors`)
    - Default workspace pane layout (`default_layout`, e.g. `layout-dual-vertical`, `layout-quad`)
    - Per-pane initial start directories (`pane_start_paths`)
- **Seamless Frontend Hydration & Live Cloud Sync**:
  - Automatically loads user preferences on startup and authentication ([`loadUserPreferencesFromServer()`](file:///home/bolt/projects/commanderdog/frontend/app.js#L101)).
  - Real-time debounced background sync (`queueSaveUserPreferencesToServer()`) whenever panes are renamed, colors cycled, or layouts switched.
  - Fallback local cache (`localStorage`) ensures instantaneous page rendering without layout shift or UI flickering.
- **Dedicated UI Management & Isolation**:
  - Added dedicated **"Cross-Device Workspace Defaults (Server Mode)"** card in Settings Modal (F10 -> General), enabling 1-click workspace saving or server defaults reset.
  - Added Start Directory configuration and "Save All to Cloud" quick action directly in Pane Settings popover ([`openPaneSettingsMenu()`](file:///home/bolt/projects/commanderdog/frontend/app.js#L13320)).
  - Strict feature isolation (`.web-only-setting`, `.server-only-setting` in [`frontend/app.css`](file:///home/bolt/projects/commanderdog/frontend/app.css#L10013)) hides cloud sync controls in local standalone desktop sessions.

## [0.7.6-rc5] - 2026-09-07

### 👻 Phone Viewport Ambient Pane Ghost Watermark Indicator
- **Ambient Pane Number / Custom Name Watermark**:
  - Added `.pane-ghost-watermark` in the background of active directory panels (`.pane-main-view`) and docked ChewToys on phone viewports (`@media (max-width: 600px)`), rendering the active pane's number (e.g. `1`, `2`) or custom user-assigned name (e.g. `DOWNLOADS`, `SERVER`) in large, subtle, low-opacity typography (`0.055`).
  - Completely non-interactive and transparent to touch gestures (`pointer-events: none; user-select: none; z-index: 0;`), displaying cleanly behind directory file rows without obstructing readability or tap actions.
- **Dynamic Sizing & Accent Color Synchronization**:
  - Clamps typography between huge monospace numerals (`min(44vw, 190px)`) and adaptive letter-spaced custom strings (`.pane-ghost-long`, `min(13vw, 52px)`).
  - Dynamically synchronizes text and color accents with pane rename events (`updatePaneTitles()`) and custom pane color picks (`applyPaneColors()`).
  - Added smooth transition fade-in (`@keyframes ghostFadeIn 0.2s`) when toggling between panes.

## [0.7.6-rc4] - 2026-09-07

### 📱 Responsive ChewToys & Floating Utilities Architecture (Phone & Tablet)
- **Non-Floating Presentation Across Phone & Tablet (`max-width: 1024px`)**:
  - Unified all ChewToys and floating tools ([`NoteDog`](file:///home/bolt/projects/commanderdog/frontend/index.html#L2281), [`EditorDog`](file:///home/bolt/projects/commanderdog/frontend/index.html#L1983), [`Calculator`](file:///home/bolt/projects/commanderdog/frontend/index.html#L2180), Document Viewer, Image Viewer, Task Manager, Disk Usage, DiffDog) into fixed, fullscreen modals (`100vw x 100dvh`) without awkward offsets, dragging overflows, or desktop 2D resize handles.
  - Tablet viewports (`601px - 1024px`) present centered modals or side-by-side splits with clamped dimensions, eliminating accidental off-screen displacement.
- **Icon-Only Branding on Phone Screens (`max-width: 600px`)**:
  - Added `.chewtoy-brand-text` across all utility headers, automatically hiding long branding strings (e.g. "NoteDog", "EditorDog", "Calculator", "Stats: Disk Usage & Storage Treemap Analyzer", "Comparison & Diff Engine") on phone viewports to preserve maximum horizontal real estate for search inputs, actions, and close buttons.
- **NoteDog Mobile Master-Detail Navigation**:
  - Implemented 1-tap master-detail flow on phone screens (`<= 600px`): full-width notebooks/sections/notes explorer transitions directly into the full-width note editor upon selection, with a dedicated back button ([`#btn-notedog-mobile-back`](file:///home/bolt/projects/commanderdog/frontend/index.html#L2376)) in the workspace header to return to the notes list.
  - Optimized NoteDog's formatting bar with smooth horizontal swipe scrolling and clamped action buttons without wrapping or viewport overflow.

## [0.7.6-rc3] - 2026-09-07

### 📱 Streamlined Phone Viewport: Redundant Switcher Removal & Unified Badge Switching
- **Removed Redundant Mobile Pane Switcher Bar**:
  - Removed the top `.mobile-pane-switcher-bar` and `.mobile-pane-tab` full-width buttons on mobile viewports, relying on the unified pane number/color badge ([`.pane-badge-btn`](file:///home/bolt/projects/commanderdog/frontend/app.js#L843)) in the pane toolbar.
- **Direct Tap-to-Switch on Phone Screens**:
  - Tapping [`.pane-badge-btn`](file:///home/bolt/projects/commanderdog/frontend/app.js#L843) on narrow phone screens (`<= 600px`) seamlessly cycles between active panes, while long-press or right-click opens the full pane renaming, color, and border settings.
- **Embedded Pane Switcher in Settings Popover**:
  - Added a quick "Switch Active Pane" button bar directly into the pane settings popover ([`openPaneSettingsMenu()`](file:///home/bolt/projects/commanderdog/frontend/app.js#L13088)), providing 1-tap pane jumping from any device.

## [0.7.6-rc2] - 2026-09-07

### 📱 Mobile Phone Viewport Touch Pass-Through & Status-Bar Touch Targets
- **Task Drawer Peek Bar Pointer Event Pass-Through**:
  - Configured `pointer-events: none` on `.mobile-task-peek-bar` and `pointer-events: auto` exclusively on `.mobile-peek-pill` in [`frontend/app.css`](file:///home/bolt/projects/commanderdog/frontend/app.css#L4753). This eliminates transparent overlay dead zones across the bottom of the screen, allowing touch events to reach the Details button and status-bar controls unhindered.
- **Enhanced Mobile Status-Bar Touch Ergonomics**:
  - Expanded `.pane-footer-view-btn` touch hit targets to `22px x 22px` with `13px` icons and `touch-action: manipulation` on mobile/phone screens (`<= 768px`).
  - Elevated status-bar controls to `z-index: 105` and streamlined the peek handle pill height (`12px`) for optimal tap precision.

## [0.7.6-rc1] - 2026-09-07

### 🧹 Panel Status-Bar View Modes & Table Header Column Config Integration
- **View Mode Buttons Moved to Status-Bar**:
  - Relocated the Details, Thumbnail Gallery, and Compact Multi-Column list buttons from the pane top header down into the panel's bottom status-bar (`.pane-footer` in [`frontend/app.js`](file:///home/bolt/projects/commanderdog/frontend/app.js#L993)), placed rightmost after the file size indicators.
  - Added a subtle vertical divider (`.pane-footer-sep`) between the size stats and view-mode button group.
  - Implemented an inverted button aesthetic (`.pane-footer-view-btn` in [`frontend/app.css`](file:///home/bolt/projects/commanderdog/frontend/app.css#L1037)) with recessed dark background and high-contrast amber active state.
  - Kept panel status-bar height strictly constrained to `24px` to preserve compact orthodox density.
- **Table Header Column Config Button**:
  - Added an inverted column configuration button (`.pane-col-config-btn`, `sliders-horizontal`) inside the leftmost icon cell header (`<th class="col-header col-icon">`) directly preceding the "Name" column.
  - Opens the table columns chooser popover (`openColumnHeaderContextMenu`) for column visibility and auto-fit adjustments.
- **Cleaned Up Pane Header Bar**:
  - Removed `.viewmode-btn-group` from `.pane-header` to maximize path bar and breadcrumbs visibility.

## [0.7.5-rc9] - 2026-09-07

### 🌿 Flat Branch View Relocated to Directory Pane Toolbars
- **Per-Pane Branch View Button**:
  - Relocated the Flat Branch View button (`.pane-branch-btn`, `#btn-branch-${index}`) from the top application header directly into each directory panel's navigation toolbar (`.pane-nav-btns` in [`frontend/app.js`](file:///home/bolt/projects/commanderdog/frontend/app.js#L885)), positioned right next to the pane's folder tree toggle (`#btn-tree-${index}`).
  - Removed `#btn-toggle-branch` from the top main header toolbar in [`frontend/index.html`](file:///home/bolt/projects/commanderdog/frontend/index.html).
- **Per-Pane State Synchronization & Visual Styling**:
  - Enhanced `updateBranchToggleState()` to dynamically synchronize `.active` accent highlighting across each pane's individual `#btn-branch-${index}` button based on `pane.isBranchView`.
  - Added CSS rule support for `.pane-branch-btn.active` and `.pane-tree-btn.active` in [`frontend/app.css`](file:///home/bolt/projects/commanderdog/frontend/app.css#L780) adhering to the standard amber accent aesthetic.

## [0.7.5-rc8] - 2026-09-07

### 🌿 Flat Branch View Header Toolbar Integration & ChewToys Clean-Up
- **Header Toolbar Button Addition**:
  - Added a dedicated Flat Branch View toggle button ([`#btn-toggle-branch`](file:///home/bolt/projects/commanderdog/frontend/index.html#L67), `Ctrl+B`) directly next to the Tree sidebar button in the primary header toolbar.
  - Linked active state highlighting (`.active`) to dynamically reflect the active pane's flat branch view mode.
- **ChewToys Menu Clean-Up**:
  - Removed "Flat" branch view from the ChewToys / Tools launchpad dropdown menu (`#tools-dropdown-menu` and `DEFAULT_TOOLS_MENU`), matching the "Tree" streamlining.

## [0.7.5-rc7] - 2026-09-07

### 🧹 ChewToys Launchpad Streamlining
- **ChewToys Menu Cleanup**:
  - Removed duplicate "Tree" item from the ChewToys / Tools launchpad dropdown menu (`#tools-dropdown-menu` and `DEFAULT_TOOLS_MENU`), consolidating directory tree toggling to the primary header button (`#btn-toggle-tree`, `Ctrl+T`).

## [0.7.5-rc6] - 2026-09-07

### 🖥️ Native Desktop External Program Integration & Web Feature Isolation
- **External Programs Definition (Desktop Standalone Only)**:
  - Added dedicated **"External Programs"** configuration tab in Settings (F10) for standalone desktop sessions (`App.isStandalone === true`).
  - Configurable commands for **External Text & Code Editor (F4)**, **External Document / Media Viewer (F3)**, and **External Terminal Emulator** with quick 1-click presets (VS Code, VSCodium, Gedit, Kate, Sublime, Notepad++, Neovim GUI, VLC, MPV, EOG, Feh, Zathura, Alacritty, Kitty, GNOME Terminal, Konsole, WezTerm).
  - Checkboxes to seamlessly override F4 (Edit) and F3 (Quick View) keyboard shortcuts and context clicks to directly launch user-defined desktop applications.
  - Included dynamic command token interpolation (`%1` / `{file}`, `{dir}`, `{selection}`, `{target_pane}`) and test launch buttons for each program.
- **Strict Web vs Desktop Feature Isolation**:
  - Implemented `.desktop-only-setting` / `.standalone-only` CSS and JS isolation rules ensuring external program settings, "Open With" handlers, desktop windowing/tray preferences, and native terminal launchers are **strictly hidden in the web version** to eliminate out-of-context host executions for remote browser clients.
- **Backend Working Directory & Command Parameter Handling**:
  - Enhanced `/api/system/open-with` with automatic `{dir}` replacement and `current_dir` process spawning so launched external programs immediately open in the target item's folder.

## [0.7.5-rc5] - 2026-09-07

### 📱 Responsive Phone & Tablet Menu Clamping & Fullscreen Modal Adaptations
- **Phone Viewport Fullscreen Modals & Scrollable Pill Navigation**:
  - Implemented responsive fullscreen viewports for Settings and Admin Control Panel (`width: 100vw; height: 100dvh; border-radius: 0;`) on mobile screens (`<= 640px`).
  - Converted the vertical sidebar on Phone viewports into a single-row, horizontally scrollable chip carousel (`.settings-sidebar` with `overflow-x: auto; scrollbar-width: none; border-radius: 20px;`) to preserve 100% vertical space for content.
- **Tablet & Foldable Modal Optimization**:
  - Configured compact 190px sidebar layout and 95vw width for tablets and foldables (`641px - 1024px`), preventing text clipping.
- **Dropdown Viewport Bounding Clamps**:
  - Added fixed viewport-clamped positioning for Tools launchpad (`#tools-dropdown-menu`), profile menu (`#profile-dropdown-menu`), and pane favorites/color dropdowns on Phone viewports, preventing menus from bleeding past screen edges or escaping below bottom bars.

## [0.7.5-rc4] - 2026-09-07

### 🐛 Fix DOM Modal Nesting Between Settings and Admin Control Panel
- **DOM Hierarchy & Modal Isolation**:
  - Fixed an unclosed `<div>` container in `#settings-modal` that caused `#admin-panel-modal` to nest as an internal child element of the Settings modal.
  - Resolved the bug where opening the Admin Control Panel from the user profile dropdown failed to display and subsequently popped up both modals upon triggering F10 Settings.

## [0.7.5-rc3] - 2026-09-07

### 🗂️ Unified Vertical Sidebar Navigation for Settings & Admin Control Panel
- **F10 Settings Modal Sidebar Architecture**:
  - Replaced cramped horizontal tabs with a modern, scrollable two-column layout featuring an amber-accented vertical sidebar navigation list (`.settings-sidebar` + `.settings-content-area`).
  - Categorized all 9 settings tabs into structured groups: `Appearance & UI`, `Workflow & ChewToys`, and `System & Shortcuts`.
  - Fully eliminates tab crowding, multi-row wrapping, and out-of-frame tab clipping across all desktop and laptop resolutions.
- **Administrator Control Panel Sidebar Unification**:
  - Unified the dedicated Administrator Control Panel modal with the identical sleek vertical sidebar layout.
  - Grouped administration categories into `Server Administration` and `Security & Config`.
- **Responsive Mobile & Tablet Viewport Adaptations**:
  - Added responsive media queries for screens under 720px to fluidly transition sidebar items into compact horizontal chips without layout breakage.

## [0.7.5-rc2] - 2026-09-07

### ⚡ Comprehensive Engine Performance & Concurrency Acceleration
- **In-Memory TTL Caching for User & Group Resolution**:
  - Implemented a 60-second thread-safe in-memory cache (`USER_GROUP_CACHE` with `parking_lot::RwLock`) for `/etc/passwd` and `/etc/group` in `LocalFs`.
  - Eliminates synchronous disk reads and string parsing on repeated directory listings and panel navigation.
- **HTTP Payload Compression Layer (Gzip / Brotli / Zstd)**:
  - Integrated `tower_http::compression::CompressionLayer` across the Axum router.
  - Automatically compresses large JSON responses (directory listings with 5,000+ items, git commit logs, search results) by 80–90%, dramatically reducing latency over WiFi/WAN.
- **Embedded Static Asset Caching & ETag Validation (`rust-embed`)**:
  - Implemented strong SHA-256 `ETag` generation, `If-None-Match` -> `304 Not Modified` conditional responses, and explicit `Content-Length` headers in `handle_static_asset`.
  - Added `Cache-Control: public, max-age=31536000, immutable` for static fonts and icons.
- **SQLite WAL Mode & Concurrency Pragmas**:
  - Configured SQLite connections with `PRAGMA journal_mode = WAL`, `PRAGMA synchronous = NORMAL`, `PRAGMA temp_store = MEMORY`, `PRAGMA cache_size = -16000` (16 MB cache), and `PRAGMA busy_timeout = 5000`.
  - Unlocks concurrent non-blocking reads while writing, eliminates disk synchronization bottlenecks, and prevents lock contention.
- **DeltaCopy & VFS Streaming Buffer Tuning**:
  - Upgraded block-delta and streaming chunk buffers from 64 KB to 256 KB, cutting system call context switches by 4x.

## [0.7.5-rc1] - 2026-09-07

### 🚀 High-Speed In-Memory Blob URL LRU Cache & Standalone WebKitGTK Acceleration
- **In-Memory Blob URL LRU Cache (`imageViewerBlobCache`)**:
  - Implemented client-side in-memory Blob URL caching with LRU eviction (up to 80 decoded images in RAM).
  - Subsequent image visits and adjacent browsing hits display in **0.0ms** instantly with zero network/disk latency.
- **Asynchronous Blob Streaming & Single-Thread Stall Prevention**:
  - Fetches image buffers via native background async `fetch()` rather than synchronous WebKitGTK `<img>` network stalls, eliminating UI thread lockups on large WebP and high-resolution photos in standalone desktop mode.
- **Enhanced Multi-Step Adjacent Prefetching**:
  - `preloadAdjacentImages` now pre-fetches 3 images ahead and 3 images behind directly into RAM Blobs, enabling 60+ FPS smooth slideshow browsing via mouse wheel and arrow keys.
- **Explicit Content-Length Headers**:
  - Added `Content-Length` headers across all backend download and streaming responses (`src/server/mod.rs`), preventing chunked re-allocation bottlenecks in WebKitGTK/libsoup.

## [0.7.4-rc9] - 2026-09-05

### ⚡ Ultra-Fast WebP & Media Viewer Streaming, HTTP Caching & Async I/O
- **MIME Auto-Inline Streaming**:
  - Automatically serves `Content-Disposition: inline` on all media MIME types (`image/*`, `video/*`, `audio/*`, `application/pdf`, `text/*`) across local filesystem, Vault, SMB, and SFTP endpoints.
  - Allows browser progressive decoders and hardware accelerators (WebP VP8/VP8L chunks, AVIF, PNG) to decode frames on the fly without buffering into download sandboxes.
- **HTTP Caching & 304 Not Modified Support**:
  - Implemented strong `ETag` validation and `Cache-Control: public, max-age=86400, must-revalidate` on file download & streaming routes.
  - Validates `If-None-Match` requests to return lightweight `304 Not Modified` responses, eliminating redundant data transfer during image flipping.
- **Async Tokio Disk I/O**:
  - Replaced blocking synchronous file reads (`std::fs::read`) with non-blocking async `tokio::fs::read` and `tokio::fs::metadata`.
- **Dual-Layer Media Token & Cookie Authentication**:
  - Implemented automatic `cd_token` cookie authentication and `?token=` query fallback in `extract_claims_or_local` and `handle_download`.
  - Added centralized `getDownloadUrl()` in `frontend/app.js` with remote URI credential resolution (SFTP/SMB/Vault) and session token injection across all image, audio, video, PDF, and inspector views.

## [0.7.4-rc8] - 2026-09-05

### 🎨 Frameless Icon Suite & 128px Amber Asset Integration
- **New Frameless & 128px Amber Icon Suite**:
  - Integrated full set of 128x128 lossless `.webp` icons across both root `assets/` and embedded `frontend/assets/128/`.
  - **Frameless Apps / ChewToys Launchpad**: Updated main header launchpad trigger (`#btn-tools-menu`), Settings Tools tab, and context menus with modern frameless apps icon (`amber-frameless-apps.webp`).
  - **Frameless Settings & Config**: Updated Settings modal header, profile menu item, and context menu template actions with crisp frameless settings icon (`amber-frameless-settings.webp`).
  - **Frameless Admin & Security**: Integrated frameless administrator shield icon into Admin Control Panel modal header and profile dropdown (`amber-frameless-admin.webp`).
  - **Frameless Search & Quick-Switcher**: Replaced mobile Spotlight trigger with frameless search icon (`amber-frameless-search.webp`).
  - **About & Info**: Added dedicated info badge icon to About CommanderDog modal header, profile menu, and Spotlight actions (`amber-info.webp`).
  - **Folder Tree & Flat Branch Views**: Integrated dedicated amber folder tree (`amber-folder-tree.webp`) and Git branch (`amber-git-branch.webp`) icons into Tools dropdown, tree sidebar header, branch banner, and Spotlight.
  - **Stats & Disk Usage Treemap**: Integrated dedicated amber piechart icon (`amber-piechart.webp`) into Disk Usage ChewToy modal header, Tools launchpad menu, and context menus.

## [0.7.4-rc7] - 2026-09-05

### 🖼️ Enhanced Photo/Image Viewer Mouse Scroll & In-Viewer File Operations
- **Tri-Mode Mouse Wheel Interaction**:
  - **Image Cycling at 1:1 Scale**: Scrolling wheel down/up browses to next/previous image with smooth 160ms debounce.
  - **Pan on Zoom (`zoom > 100%`)**: Natural vertical wheel scrolling and horizontal Shift-wheel panning across zoomed images.
  - **Zoom on Key/Mode**: Holding <kbd>Ctrl</kbd>/<kbd>Cmd</kbd> or enabling Direct Zoom mode seamlessly zooms in/out at the mouse cursor position.
- **In-Viewer File Operations Suite**:
  - Added dedicated toolbar action buttons & global shortcuts to both the **Image Viewer** and **Universal Document Viewer**:
    - **Rename (<kbd>F2</kbd>)**: Rename current image or document in-place with instant preview reload.
    - **Copy to Opposite Panel (<kbd>F5</kbd>)**: Direct transfer to opposite pane destination.
    - **Move to Opposite Panel (<kbd>F6</kbd>)**: Moves file to opposite pane and automatically progresses to the next image/closes viewer.
    - **Delete / Trash (<kbd>F8</kbd> / <kbd>Del</kbd>)**: Trashes or permanently deletes file with confirm dialog and auto-advances.
- **Top-Level Z-Index Layering for Confirmation Modals**:
  - Elevated `#app-dialog-modal` to `z-index: 9999` and transfer modals to `z-index: 3200`, completely preventing confirmation dialogs from rendering beneath active floating or full-screen viewers.

## [0.7.4-rc6] - 2026-09-05

### 🪟 Multi-Panel Real-Time Synchronization Across All Mutations
- **Universal Multi-Panel Directory Refresh**:
  - Whenever a file or folder is deleted (via F8, context menu, or keyboard), created, renamed, uploaded, extracted, or saved, all active visible panels (`refreshAllPanes()`) are automatically updated immediately.
  - Fixes synchronization issue where opening the same folder in two panels left deleted/modified files stale in the second panel.
- **Stale Selection Pruning Across Panels**:
  - Automatically clears deleted and moved items from selection state across all open panels, preventing ghost selections.
- **Full Mutation Coverage**:
  - Audited and updated all filesystem mutation endpoints in frontend: `triggerDelete`, `executeMkdir`, `executeRename`, `executeBulkRename`, `executeCompressArchive`, `executeExtractArchive`, `handleDirectFileUpload`, drag-and-drop upload, editor tab saves, security permissions, and NoteDog deletions.

## [0.7.4-rc5] - 2026-09-05

### 🔄 Guaranteed Real-Time Source & Destination Directory Refresh
- **Active Task Completion Tracking**:
  - Implemented `trackTransferTask` in frontend to actively monitor background transfer lifecycle via `/api/tasks/:id`.
  - Guaranteed automatic universal pane refresh (`refreshAllPanes()`) as soon as operations complete or stream progress across all visible panes.
  - Added dedicated `/api/tasks/:id` endpoint in backend Task Manager for sub-millisecond task status resolution.
- **Robust Transfer Execution & Error Resiliency**:
  - Hardened `refreshPane` with boundary index checks preventing unhandled index errors.
  - Immediately clears selection on source panels upon executing moves.
  - Ensured source and destination panes are reliably refreshed on F5/F6 orthodox keys, drag-and-drop, context menus, and clipboard paste.

## [0.7.4-rc4] - 2026-09-05

### 🛑 Global Clean Quit / Exit Shortcut (<kbd>Ctrl+Q</kbd> / <kbd>Cmd+Q</kbd>)
- **Global Clean Termination**:
  - Wired <kbd>Ctrl+Q</kbd> / <kbd>Cmd+Q</kbd> to initiate clean application shutdown across native desktop standalone mode and web sessions.
  - Features an elegant confirmation modal (`showConfirmDialog`) before sending graceful `POST /api/system/exit` termination.
  - Added <kbd>Ctrl+Q</kbd> to Keybindings reference table in Settings (<kbd>F10</kbd>) and `README.md`.

## [0.7.4-rc3] - 2026-09-05

### 🎯 Strict Drag-and-Drop & Drag-and-Select Separation
- **Strict Empty-Space Starting Requirement for Marquee Selection**:
  - Drag-and-select (rubberband marquee) now exclusively starts when mouse interaction originates on **empty space** (blank background, margins, or space below file rows/cards).
  - Dragging starting on any file row, card, or item seamlessly triggers **HTML5 Drag-and-Drop** transfers to target folders and panes without collision.
- **Unified Drag-and-Drop Across All View Modes**:
  - Added full HTML5 drag-and-drop support (`dragstart`, `dragover`, `dragleave`, `drop`) and visual drag-hover cues (`.drag-over-card`, `.drag-over-item`) to Grid Gallery and Compact List views.

## [0.7.4-rc2] - 2026-09-05

### 🖱️ Mouse Deselection & Dedicated Installation Guide
- **Mouse Deselection on Empty Space & Single Clicks**:
  - Clicking on empty space (outside files or below lists) now cleanly deselects all selected items in table, grid, and compact list views.
  - Clicking a single row without modifier keys deselects all other selected items and focuses the target item.
  - Pressing <kbd>Escape</kbd> when no modal/menu is active now instantly deselects all selected items in the active pane.
  - Fixed grid card and compact list item propagation on double click and context menus.
- **Dedicated Comprehensive `INSTALL.md`**:
  - Documented native desktop builds (`cargo build --release --features gui`), tiling window manager borderless execution (`commanderdog -s --frameless`), Hyprland window rules, Arch AUR packages, Windows installers, and headless server mode.
  - Indexed across `README.md` and `manuals/README.md`.

## [0.7.4-rc1] - 2026-09-05

### 🚀 Marquee Drag-Selection, Shift Multi-Select & Configurable Drag-and-Drop
- **Marquee / Rubberband Drag-and-Select**:
  - Implemented smooth visual rubberband drag-selection with amber highlight rectangle on mouse input across table, grid, and compact view modes.
  - Real-time bounding box intersection detection dynamically selects files and updates pane footer badges.
  - Full modifier key support (<kbd>Shift</kbd> to add to selection, <kbd>Ctrl</kbd>/<kbd>Cmd</kbd> to toggle individual items).
- **Continuous Row Range Selection (<kbd>Shift</kbd> + Click / Arrow Keys)**:
  - Added Windows File Explorer / Total Commander standard range selection preserving anchor index for intuitive range expansion and shrinking.
  - Keyboard range selection support via <kbd>Shift</kbd> + <kbd>ArrowUp</kbd> / <kbd>Shift</kbd> + <kbd>ArrowDown</kbd>.
- **Configurable Drag-and-Drop Defaults & "No Asking" Direct Mode**:
  - Added Drag-and-Drop & Transfer Defaults section in Settings (<kbd>F10</kbd>).
  - Selectable default action: `Ask Every Time`, `Move`, or `Copy`.
  - Confirmation prompt modes: `Always Ask / Show Confirmation Dialog` or `Direct Execution (No Asking / Silent Action)`.
  - Configurable paranoid SHA-256 prompt behavior on drag-and-drop.
- **TetraDog (Arcade Tetris ChewToy) Roadmap Integration**:
  - Added full technical specifications for `TetraDog` arcade Tetris ChewToy to `ROADMAP.md`, `manuals/chewtoys.md`, and `manuals/wishlist.md`.

## [0.7.3] - 2026-09-04

### 🚀 Milestone 0.7.3 Release: WebP Power Suite, High-DPI ChewToys & Visual Disk Analyzer
- **Lossless WebP Asset Engine & Ultra-Lightweight Footprint**:
  - Migrated 100% of internal ChewToy and UI icon assets to crystal-clear, lossless `.webp` format.
  - Reduced total embedded asset footprint by **98%**, delivering instantaneous sub-50ms page and view transitions even over remote NetBird/VPN reverse proxy tunnels.
  - Properly aligned 128×128 canvas dimensions across all 22 custom ChewToy icons.
- **Smart Responsive Header & Mobile Hostname Switcher**:
  - Dynamic responsive header optimization: automatically hides brand text on mobile viewports when the host environment badge is active, preventing header button overflow while preserving full branding when disabled.
- **Visual Disk Usage Treemap & Storage Inspector**:
  - Interactive proportional storage treemap with direct folder drill-down, multi-color proportional capacity bars, and top-20 subtree heavy-file analyzer.
  - Integrated 1-click "Open in Pane" jump navigation directly into CommanderDog dual panes.
- **NoteDog Cryptographic Studio (ChaCha20-Poly1305 / Argon2id)**:
  - Full binary and cryptographic interoperability with NoteDog TUI client (`NOTEDOG_ENC_V1` container format).
  - In-workspace decryption unlock cards, transparent on-save re-encryption, and 1-click note conversion (<kbd>Ctrl+E</kbd>).
- **Streamlined Modal Ergonomics (<kbd>F7</kbd> Mkdir & <kbd>F2</kbd> Rename)**:
  - Instant autofocus, intelligent base-name selection excluding extensions, and fast keyboard workflows (<kbd>Enter</kbd> to confirm, <kbd>Esc</kbd> to dismiss).
- **Native Multi-Resolution Platform Packaging**:
  - 7-layer native Windows `.ico` generation (16×16 to 256×256) and complete Windows Store / Tauri tile suites.

- **Uniform Woofsons Amber Icon Suite Integration**:
  - Integrated full suite of 14 uniform amber PNG icons across all application surfaces:
    - `amber-chewtoy-2.png`: Dedicated top header launchpad trigger button (`#btn-tools-menu`).
    - `amber-chewtoy.png`: Settings "Tools Menu" tab and Launchpad customizer header.
    - `amber-pdftool.png`: PDFDog power studio modal header, Launchpad dropdown, Spotlight action, and context menu.
    - `amber-diff.png`: Compare & Diff engine modal header, Launchpad, Spotlight (`F9`), and context menus.
    - `amber-terminal.png`: Terminal console drawer header, Launchpad, Spotlight, and docked pane header.
    - `amber-sync.png`: Backup & Sync studio modal header, backup profile editor, Launchpad, and context menus.
    - `amber-spot.png`: Spotlight search bar icon, search palette footer branding, and Launchpad menu item.
    - `amber-calc.png`: Floating calculator header, minimized floating pill, Launchpad, and Spotlight.
    - `amber-note.png`: NoteDog floating window, revision history modal, note creation modal, Launchpad, and Spotlight.
    - `amber-settings.png` / `conf.png`: User profile dropdown (`F10`), `#settings-modal` header, `#confd-assembler-modal` header, and context menus.
    - `amber-task.png`: Top header active transfer badge (`#header-task-icon`), floating transfer manager header, and docked queue.
    - `amber-sharemgr.png`: Active Shares & Dropboxes modal header, share creation dialog, Launchpad, and file context menu.
    - `amber-docs.png`: Universal Document & Text Viewer header (`#doc-viewer-modal`).
    - `amber-media.png`: Rich Media EXIF GPS Inspector and Audio/Video player modal headers.
    - `amber-syntaxedit.png` / `edit.png`: EditorDog floating header, docked editor header, Launchpad, Spotlight (`F4`), and context menus.
- **HTML DOM Hierarchy & Loading State Repair**:
  - Closed orphaned tags in `#notedog-versions-modal` inside `frontend/index.html`, eliminating an issue where subsequent DOM elements were trapped in a hidden modal.
- **Embedded Asset Synchronization**:
  - Synchronized new graphical assets directly into `frontend/assets/` to ensure `RustEmbed` serves all ChewToy, NoteDog, and Settings icons without 404 fallbacks.
- **Modal Layer Stacking & Context Resolution**:
  - Elevated `.modal-overlay` base layer to `z-index: 2800` across `app.css` and dialog markup to prevent modals from rendering beneath floating utilities or backdrops.
  - Hardened item and pane resolution in `triggerRename()` and `triggerMkdir()` with proper context resets.

## [0.7.3-rc9] - 2026-09-04

### 📁 Streamlined New Folder Creation Modal (F7)
- **Ergonomic Quick-Mkdir Dialog**:
  - **ChewToy Standards & Visual Hierarchy**: Upgraded `#mkdir-modal` with 420px width, `folder-plus` Lucide icon in amber accent, clean monospace input field, and a dedicated confirmation button.
  - **Instant Autofocus & Selection**: Opening the modal via <kbd>F7</kbd>, bottom toolbar "F7 Mkdir", context menu "New Folder...", or Spotlight command immediately focuses the input field with text selected for instant typing.
  - **Keyboard Workflow**: Pressing <kbd>Enter</kbd> submits and creates the folder via `POST /api/fs/mkdir`; pressing <kbd>Esc</kbd> cancels and dismisses the dialog immediately.
  - **Context-Aware Pane Resolution**: Accurate directory targeting when triggered from pane context menus or right-click actions (`App.contextPaneIndex`).
  - **Clear User Feedback**: Displays real-time toast feedback on creation success or sanitized error feedback on failure.

## [0.7.3-rc8] - 2026-09-04

### 🔒 NoteDog Cross-TUI Encryption Suite & Streamlined Rename Modal
- **Streamlined Rename Modal (`F2`)**:
  - **Instant Autofocus & Smart Selection**: Pressing <kbd>F2</kbd>, clicking the bottom toolbar "F2 Rename", or choosing context menu "Rename" opens a clean, focused modal. The filename is automatically pre-selected excluding its extension (e.g. `report` in `report.pdf`, or entire name for folders/dotfiles).
  - **Keyboard Ergonomics**: <kbd>Enter</kbd> confirms and executes rename via `/api/fs/rename`; <kbd>Esc</kbd> immediately cancels and closes the modal.
- **NoteDog Encrypted Notes & Cross-TUI Compatibility**:
  - **100% NoteDog TUI Cryptographic Interoperability**: Implemented symmetric authenticated encryption using **ChaCha20-Poly1305** and **Argon2id** key derivation, providing identical binary format (`NOTEDOG_ENC_V1` header + 16-byte salt + 12-byte nonce + ciphertext + Poly1305 tag) to the NoteDog TUI terminal client.
  - **In-Workspace Decryption Unlock Card**: Selecting a `.md.enc` note presents an in-place unlock card with password field, Enter-to-unlock, and session passphrase caching.
  - **Transparent Encrypted Editing & Saving**: Editing decrypted notes in NoteDog automatically re-encrypts the payload upon saving (<kbd>Ctrl+S</kbd> or auto-save) without ever touching disk in plaintext.
  - **1-Click Note Encryption Toggle (<kbd>Ctrl+E</kbd>)**: Convert any unencrypted note `.md` to `.md.enc` with a passphrase, or decrypt back to plain `.md`.
  - **Batch Section & Notebook Encryption / Decryption**: Added dedicated 🔒 actions to encrypt/decrypt entire sections or notebooks with directory `.encrypted` markers.
  - **New Note Creation Modal**: Direct modal to create plain or encrypted notes with optional custom passphrases.

## [0.7.3-rc7] - 2026-09-04

### 🏷️ ChewToy Unified Shortened Nomenclature & Dedicated Icon Suite
- **16 Standardized ChewToy Power Tool Names**:
  - Harmonized the entire built-in tool suite across the Launchpad dropdown menu, Settings customization tab, Spotlight Quick-Switcher (`Ctrl+K`), and panel context menus:
    1. **`Spot!`** — Spotlight Quick-Shifter & Command Palette (`Ctrl+K`)
    2. **`Task Manager`** — Background Transfers & Job Queue
    3. **`Terminal`** — Slide-Up PTY Web Terminal Console (`'`)
    4. **`EditorDog`** — Multi-Tab Code & Text Editor (`F4`)
    5. **`Calculator`** — Floating Calculator & Unit Converter
    6. **`Tree`** — Folder Hierarchy Tree (`Ctrl+T`)
    7. **`Flat`** — Flat / Branch Recursive View (`Ctrl+B`)
    8. **`NoteDog`** — Notes & Markdown Studio
    9. **`Compare`** — Side-by-Side Diff Engine (`F9`)
    10. **`Search`** — Deep File Search (`Ctrl+F`)
    11. **`Share Manager`** — Active Shares & Dropboxes
    12. **`Backup`** — Delta Backup & Sync Studio (SyncToy / Bvckup2)
    13. **`Stats`** — Disk Usage & Treemap Space Analyzer
    14. **`Syncthing`** — Live Continuous P2P Syncthing Dashboard
    15. **`ConvertX`** — Universal Transcoder & File Converters
    16. **`PDFDog`** — PDF Power Studio (Merge, Split, Rotate, Extract)
- **New Graphical Assets & Visual Identity Integration**:
  - **ChewToys Suite Launcher**: Main header suite button now displays the dedicated `assets/chewtoy.png` icon.
  - **NoteDog Studio Identity**: NoteDog floating window header, Launchpad menu, Spotlight search, and minimized pill now render `assets/note.png`.
  - **Settings & Config Identity**: Settings (<kbd>F10</kbd>) modal header, profile dropdown item, and Spotlight entries now render `assets/conf.png`.
- **Dynamic Config Upgrades**:
  - Updated `getToolsMenuConfig()` to seamlessly upgrade labels and icons while preserving any custom tool ordering or visibility preferences in `localStorage`.

## [0.7.3-rc6] - 2026-09-04

### 🌲 Flat / Branch View Performance Overhaul & UX Streamlining
- **High-Performance Bounded Backend Lister**:
  - **Pruned Directory Traversal**: Configured `WalkDir` with iterator-level `filter_entry` pruning that stops descent into hidden directories (`.git`, `.cache`, `.cargo`, `node_modules`) when `show_hidden=false`, avoiding scanning millions of irrelevant files.
  - **Entry Cap & Safety Limit**: Implemented a configurable entry cap (`MAX_BRANCH_ENTRIES = 5,000`, max 25,000) with a `is_truncated` response flag, eliminating browser freezing, memory blowups, and massive JSON payloads on root/system folders.
  - **Non-Blocking Async Execution**: Offloaded `LocalFs::list_branch_view` to `tokio::task::spawn_blocking` to prevent blocking the axum event loop and terminal/WebSocket traffic.
  - **Lightweight Metadata Resolution**: Eliminated redundant per-directory `read_dir` empty checks during recursive scans for 10x-50x speedups on large filesystems.
- **Persistent Sticky Branch View Banner (`.pane-branch-banner`)**:
  - Added a dedicated, amber-accented banner pinned above the file table/grid/compact lists with item count, truncation indicator badge, and a prominent **`[ ✕ Exit Branch View (Ctrl+B) ]`** button.
- **Cancelable Scan Engine & AbortController**:
  - Integrated `AbortController` into `loadPaneDirectory` allowing users to cleanly cancel in-flight recursive branch scans via a "✕ Cancel Scan" button without leaving the UI in a hanging state.
- **Intuitive Multi-Trigger Exit Pathways**:
  - Seamlessly exit flat branch view back to normal folder view via `Ctrl+B`, the sticky banner exit button, breadcrumb badge exit button, double clicking `..` (parent dir), double clicking any directory in the branch list, clicking any ancestor directory in the breadcrumb bar, or selecting bookmarks/tree nodes.
- **Clickable Ancestor Breadcrumb Navigation**:
  - Breadcrumbs in Branch View now render full clickable directory paths, allowing users to jump directly to any ancestor folder in standard view with a single click.

## [0.7.3-rc5] - 2026-09-04

### 🎨 Dedicated ChewToy Icon Integrations & Customizable Tools Launchpad
- **Terminal (Bite!) Visual Identity**:
  - Integrated dedicated high-resolution graphical asset `assets/term.png` across the slide-up Terminal drawer header, in-pane docked terminal headers, panel right-click context menu ("Open in Terminal"), Tools dropdown, and Spotlight quick-actions.
- **Sleek & Larger Icons in Tools & Launchpad Dropdown**:
  - Standardized Tools & Utilities dropdown menu icons to 18px with crisp alignment and balanced vertical spacing.
- **Customizable & Rearrangable Tools Launchpad**:
  - **Native Drag-and-Drop Reordering**: Rearrange the order of ChewToys and tools in the Launchpad dropdown menu with real-time drag-and-drop handles (`⋮⋮`).
  - **1-Click Direction Controls**: Fast Move to Top (⤒), Move Up (▲), Move Down (▼), and Move to Bottom (⤓) ChewToy buttons.
  - **Item Visibility Toggles**: Checkboxes to show or hide any tool from the dropdown suite with active visible counter (`X / 16 Visible`).
  - **Dedicated Settings Tab & Dropdown Quick-Action**: Added "Tools Menu" manager tab in Settings Modal and an instant "Customize Tools Menu..." footer shortcut in the dropdown.
  - **State Persistence & Reset**: User preferences persist across sessions in `localStorage` with a 1-click "Reset Defaults" action.
- **EditorDog, Calculator & Task Manager Visual Identity**:
  - Integrated dedicated high-resolution graphical assets `assets/edit.png`, `assets/calc.png`, and `assets/task.png` across the entire application interface.
  - Upgraded the main header Task activity button (`#btn-header-tasks`), Tools & Launchpad dropdown items, floating window headers, minimized floating pills (`#tasks-pill`, `#editor-pill`, `#calc-pill`), and in-pane docked ChewToy titles to render their respective dedicated graphical icons.
  - Added full image icon support in the Spotlight Quick-Switcher (Ctrl+K).

## [0.7.2] - 2026-09-04

### 🪟 ChewToy Design System, Delta Sync Templates, Hostname Badges & Polish
- **Delta Backup & Sync Studio Templates & Visual Exclusion Builder**:
  - **1-Click Profile Templates**: Added quick replication presets (`🪞 NAS Mirror`, `💻 Codebase Sync`, `📦 Snapshot Vault`, `📸 Media Backup`) for both live diff studio and scheduled job creator.
  - **Visual Exclusion Builder**: Interactive preset exclusion chips (`node_modules`, `.git`, `target/`, `.cache/`, `tmp/`, `*.tmp`, `.DS_Store`, `Thumbs.db`, `*.log`, `dist/`, `*.bak`) with dynamic custom pattern tag input.
  - **Pattern Engine & SQLite Migration**: Integrated wildcard and substring path matching into sync scanning/execution and persisted exclusions per backup profile in SQLite.
- **ChewToy Design & Layout Language Specification**:
  - Enforced 42px header bar standard with full drag handle (`cursor: grab;`), uniform `28px` square buttons, and right-aligned icon-only layout switches.
  - Standardized flat stealthy window control buttons (Minimize, Maximize, Dock, Float, Close) across all ChewToys.
  - Unified sub-headers and inner workspace toolbars to `26px x 26px` buttons across NoteDog, Git Manager, Diff Engine, Disk Usage, and Sync Studio.
  - Docked in-pane ChewToys now use icon-only float buttons (`external-link`).
- **Terminal Console (Bite!) Lifecycle**:
  - Added clean handling for `Ctrl+D` (EOF), shell `logout`, and `exit` commands to automatically close the docked drawer/window and reset PTY state.
- **Chewtoy & Tools Launchpad Icon**:
  - Replaced generic grid icon with dedicated `assets/tool.png` icon on the main header Tools & Launchpad suite.
- **EditorDog Compact Canvas & Interactive Status Bar Selector**:
  - Removed redundant inner document pane sub-headers; tabs now connect directly to the editor canvas for maximum vertical space.
  - Interactive status bar language selector (`RUST ▾`, `JS / TS ▾`, etc.) with auto-detection and 1-click syntax mode switching.
- **Compact Breadcrumbs & Sleek Panel Git Badges**:
  - Tightened breadcrumb spacing (`gap: 2px;`), streamlined separator chips, and compacted storage root dropdown buttons.
  - Minified panel git branch badge (9.5px, 17px height, 10px icons) for an uncluttered path navigation bar.
- **Universal "New ▶" Context Menu & File Template Engine**:
  - Accessible anywhere across all file rows, cards, compact items, and empty background space.
  - Built-in rich templates for Plain Text (`.txt`), Markdown (`.md`), HTML5 (`.html`), CSS (`.css`), JavaScript (`.js`), TypeScript (`.ts`), Python (`.py`), Rust (`.rs`), Bash (`.sh`), JSON (`.json`), and YAML (`.yaml`).
  - Dynamic variable expansion: `{{TITLE}}` (humanized title), `{{FILENAME}}`, `{{NAME}}`, `{{DATE}}` (`YYYY-MM-DD`), `{{TIME}}`, `{{USER}}`, `{{ISO_DATE}}`, `{{YEAR}}`, `{{MONTH}}`, `{{DAY}}`, `{{AUTHOR}}`.
  - Interactive "Create from Template" dialog with real-time live preview code editor and instant EditorDog opening.
  - Full "Templates" manager tab in Settings to create, edit, duplicate, test, or delete custom file templates, plus 1-click "Save Selected File as Template" action.
- **Task Manager & Activity Polish**:
  - Balanced 32px height for main activity button, resolved stuck UI pill states, and added automated completed tasks pruning.
- **Documentation Reorganization**:
  - Reorganized root documentation into a structured [`manuals/`](manuals/README.md) hierarchy and synchronized `ROADMAP.md`.

---

## [0.7.1] - 2026-09-03

### 🎨 Universal Floating Viewers, Live Tail Streaming, Bundled Fonts & Themes
- **Universal Floating & Resizable Viewers**:
  - Detachable floating window mode for Universal Document/Text viewer and Image viewer with window geometry persistence in `localStorage`.
  - Non-fiddly, full title bar drag handle and desktop edge/corner resizing.
  - Live log follow mode (`tail -f`) with custom line count filtering (`-n 50`, `100`, `250`, `500`, `1000`, `All`), glowing live indicator, and word-wrap toggle.
  - Unified right-aligned header layout with uniform `28px` control buttons.
- **Offline Embedded JetBrainsMono Nerd Fonts**:
  - Embedded local `JetBrainsMono Nerd Font` and `Symbols Nerd Font` into the binary via `rust_embed` for native out-of-the-box `eza --icons`, `starship`, and `fish` powerline glyphs without requiring client OS font installations.
- **Official Woofsons Amber Palette & Auto-Merge Engine**:
  - Implemented official **`Woofsons Amber Charcoal`** (Dark) and **`Woofsons Amber Zink`** (Light) themes.
  - Automatic configuration merge ensuring new built-in themes are dynamically available even on existing installations with prior `config.toml` files.
  - Fixed white-on-white text contrast bug across all `<select>` and `<option>` elements globally.
- **Procedural Randomized Login Background & Version Sync**:
  - Dynamically computes random focal positions, radii, and amber opacities on each reload so no two logins look identical.
  - Centralized compile-time versioning in `Cargo.toml` with early unauthenticated API sync updating all `.login-version-badge` and UI badges dynamically.
- **Chewtoy Enhancements & Direct Downloads**:
  - **Right-Click Context Menu**: Added **"Save / Download File"** action directly in the file context menu for 1-click downloads.
  - **Notes (NoteDog Chewtoy)**: Fixed note loading authorization header resolution and added NoteDog TUI `.md.enc` encryption detection.
  - **Bite! Terminal Console**: Added dynamic `ResizeObserver` to docked terminal host automatically updating xterm dimensions and dispatching PTY WebSocket resize frames.
  - **Background Transfers & Task Manager**: Fixed stuck "Uploading..." floating pill by enforcing `.active` CSS class toggling in `finally` blocks.

---

## [0.7.0] - 2026-09-01

### 📝 NoteDog Notes Studio & Orthodox Power Tools Suite
- **NoteDog Hierarchical Markdown Notes Studio**:
  - **Tree Organizer & Notebook Structure**: Seamless creation, nesting, categorization, and editing of markdown documents with folder hierarchies.
  - **Interactive Checklists & Tasks**: Live interactive checklist parsing (`[ ]` / `[x]`) with instant status persistence.
  - **Template Engine**: Instant note creation from built-in templates (*Meeting Notes*, *Project Plan*, *Checklist / SOP*, *Daily Journal*).
  - **Automatic Snapshot Revision History**: In-place version snapshots stored under `.notedog_versions/` with 1-click preview and rollback.
  - **Instant Search & Tag Filtering**: Fast real-time keyword indexing and tag filtering across all user notes.
- **Enhanced Color Labels & Custom Tagging System**:
  - Direct metadata tagging with persistent SQLite indexes and file table badges.
  - Extended color preset palette (`🔴 🟠 🟡 🟢 🔵 🟣`) and instant filter shortcuts.
- **Multi-Platform Release & Packaging Updates**:
  - Linux packaging: Arch Linux (`PKGBUILD`, `commanderdog-bin.PKGBUILD`), Alpine Linux (`APKBUILD`), Debian/Ubuntu binaries, and multi-arch Docker images.
  - Windows packaging: Tauri v2 standalone native executable, MSI installer, NSIS setup, Scoop manifest, and Winget manifests.

---

## [0.6.9] - 2026-08-31

### ⚡ Bvckup 2 & SyncToy Delta Backup Engine, Background Daemons & Folder Watchers
- **4 Core Replication Profiles (SyncToy & Bvckup 2)**:
  - **🔄 Synchronize (Two-Way Sync)**: Bi-directional replication with collision and conflict detection, syncing newer files across both left and right panes.
  - **🪞 Echo / Mirror (One-Way Backup)**: Makes Destination an exact 1:1 replica of Source (left-to-right), updating modified files and automatically deleting destination orphans.
  - **➕ Contribute / Additive Backup**: Replicates additions and modifications from Source to Destination without deleting any destination files.
  - **🕰️ Subscribe / Historical Versioning**: Retains older versions of modified and deleted files in timestamped `_archive/YYYY-MM-DD_HHmmss/` snapshot trees with automatic retention pruning (e.g. 30 days).
- **Block-Level In-Place Binary Delta Copy Engine (Bvckup 2 Speed)**:
  - **Fine-Grained 64KB Chunk Hashing**: Compares source and destination blocks using CRC32 checksums, skipping identical blocks and writing *only* modified byte blocks in-place directly on disk.
  - **High-Speed Differential Patching**: Massive speedup for large databases, virtual disk images, video projects, and log files with zero redundant transfers.
  - **Cryptographic Verification**: Post-transfer bit-perfect integrity validation supporting CRC32 and SHA-256 signatures.
- **Automated Backup Profiles & Background Scheduler**:
  - **Persistent SQLite Backup Profile Manager**: Create, edit, toggle, and delete named backup jobs stored securely in the database.
  - **Background Tokio Scheduler Daemon**: Periodic automated execution for intervals (every X minutes/hours) and daily scheduled times (e.g. `02:00`).
  - **⚡ Real-Time Continuous Watchers**: Automated folder monitoring triggers syncing changes as soon as files are modified.
  - **Webhook Notifications**: Automated JSON POST webhook alerts on backup completion/failure for Discord, Slack, Telegram, Matrix, or custom servers.
  - **Execution History & Audit Log**: Audit log tracking timestamp, profile name, status (Success/Failed), files copied/updated/deleted/archived, and elapsed duration.
- **Upgraded Sync & Backup Studio UI**:
  - **3-Tab Navigation**: Seamless switching between *Live Diff & Replication*, *Backup Jobs & Scheduler*, and *Run History & Logs*.
  - **Interactive Profile Selection Cards**: Visual cards with descriptive summaries for Synchronize, Echo, Contribute, and Subscribe.
  - **Rich Action Badges & Filters**: Clear visual status indicators (`➔ Copy Right`, `⬅ Copy Left`, `⚡ Delta Patch`, `📦 Archive Old`, `🗑 Delete`, `✔ Equal`).
  - **1-Click Profile Creation**: Pre-fill and save any active diff comparison into a reusable automated backup job.

---

## [0.6.8] - 2026-08-31

### 📐 Resizable Columns, Custom Column Chooser, Multi-Size Grid & Folder Tree Sidebar
- **Interactive Drag-to-Resize Table Columns**:
  - **Dynamic Column Resizers**: Smooth grab-and-drag dividers on all table headers (`Name`, `Ext`, `Size`, `Modified`, `Created`, `Mode`, `Owner`, `Group`, `SHA-256`, `Tags`).
  - **Double-Click Auto-Fit (`autoFitColumn`)**: Double-clicking any column divider automatically scans DOM content widths and fits the column perfectly (with min 45px / max 600px limits).
  - **Auto-Fit All Columns**: One-click action to auto-fit all visible columns simultaneously.
  - **Sticky LocalStorage Persistence**: Column widths save to `localStorage.cd_col_widths` and seamlessly restore across sessions and panes.
- **Custom Column Chooser & Header Settings Popover**:
  - **Right-Click Table Header Chooser**: Right-clicking any column header opens a sleek popover with checkboxes to toggle any column on or off on the fly.
  - **Quick Header Slider Button**: Added `sliders-horizontal` tool button to pane top bar for instant column visibility customization.
  - **Extended Columns**: Added support for *Date Created*, *SHA-256 Checksum Preview*, and *Color Labels & Tags* directly in the file table.
  - **Reset to Defaults**: 1-click restore to standard orthodox column widths and visibility.
- **Thumbnail Gallery Multi-Size View Modes**:
  - **4 Card Preview Sizes**: Seamless switching between Small (`90px`), Medium (`130px`), Large (`180px`), and Extra Large (`260px`) grid cards.
  - **Rich Card Previews**: High-DPI thumbnails for images, videos, documents, audio discs, and folders with item counts.
- **Collapsible Directory Tree Sidebar Per Pane**:
  - **Pane Folder Tree (`[ 🌳 ]` Toggle)**: Added collapsible sidebar on the left side of any pane header.
  - **Expandable Hierarchy**: Live dynamic asynchronous subfolder expansion fetching subdirectories on demand.
  - **Active Node Sync**: Automatically highlights and navigates the tree node when browsing directories in the active pane.
  - **Draggable Sidebar Resizer**: Smooth drag divider to resize tree width between 120px and 450px with `localStorage` persistence.

---

## [0.6.7] - 2026-08-31

### 🖱️ Orthodox Context Menu & Submenus, Windows Properties Dialog & GitHub Markdown Engine
- **Orthodox Right-Click Context Menu & Submenus**:
  - **Full-Width Viewport & Touch Submenus Fix**: Eliminated media query pointer restrictions and parent clipping (`overflow: visible`), enabling multi-level flyout submenus across all display resolutions.
  - **Dynamic Collision Avoidance**: Automatically flips submenus to the left if near the right edge of the screen and offsets upwards if near the bottom viewport edge.
  - **Tiered Action Hierarchy**: Cleanly structured into *Open with...*, *Quick view (F3)*, *Edit (F4)*, *Properties (Alt+Enter)*, *Copy to...*, *Move to...*, *Clipboard Actions (Copy/Cut/Paste/Rename/Delete)*, *Archive Submenu*, and *Tools Submenu*.
- **Windows-Style Properties Dialog (`Alt+Enter`)**:
  - **Tab 1: General & Media/EXIF**: Detailed file metadata, dimensions, camera model, lens, exposure, audio/video stream codecs, and bitrate.
  - **Tab 2: Security & Permissions**: Interactive POSIX 3x3 permission matrix (`rwx` for User, Group, Others), octal display/input (`0755`), recursive permission applicator, and Owner/Group selectors.
  - **Tab 3: Checksums & Hashes**: On-demand calculation of SHA-256, MD5, and SHA-1 cryptographic hashes with 1-click clipboard copy.
  - **Tab 4: Color Labels & Tags**: Full palette selector and tag chip editor with instant SQLite persistence.
- **GitHub-Flavored Markdown (GFM) & HTML Rendering**:
  - **Raw HTML Tag Support**: Full support for `<details>`, `<summary>`, `<kbd>`, `<div>`, `<center>`, `<img>`, `<table>`, `<sup>`, `<sub>`, `<del>`, and `<br>` in EditorDog preview and Quick View.
  - **GitHub Alerts**: Dedicated callouts for `> [!NOTE]`, `> [!TIP]`, `> [!IMPORTANT]`, `> [!WARNING]`, and `> [!CAUTION]`.
  - **Code Blocks & Mermaid**: PrismJS syntax highlighting with 1-click *"Copy Code"* buttons and live Mermaid diagram rendering.
  - **Dual-Engine Architecture**: Integrated `marked.js` with zero-dependency offline fallback parser for airgapped environments.
- **Refined Header Color Dot & Custom Tags**:
  - Top context header featuring a crisp circular dot with expandable mini color palette (`[ 🔴 🟠 🟡 🟢 🔵 🟣 ✕ ] [More...]`).
  - Dynamic tag icon glowing emerald green (`#22c55e`) when tags are present on the file, and neutral gray when unassigned.
  - Dedicated simple Custom Tags modal with chip pill management and instant add/remove.
  - Fixed database persistence bug where clearing color labels was only visual; now explicitly updates and clears SQLite records.

---

## [0.6.6] - 2026-08-31

### ⚙️ Windows NT Service, Autostart & Rich Filetype Icon Suite
- **Windows NT Service & Autostart Management**:
  - Headless background service management via `commanderdog service [install|uninstall|start|stop|status]`.
  - Windows registry Run key autostart and Linux desktop integration.
  - Minimization to system tray via `--minimized` / `--tray-only`.
- **Extended Rich MIME Icon Suite**:
  - Over 100+ specialized high-DPI vector icons for programming languages, 3D models, databases, media codecs, and system directories.
  - Multi-resolution Windows `.ico` bundle for Windows Taskbar and Start Menu.
- **Intelligent User Home Directory Fallback**:
  - Automatic resolution of PAM / LDAP / DB home directory on fresh login sessions, preventing access errors on restricted roots (`/`).

---

## [0.6.0] - 2026-08-30

### 🪟 Windows Native Desktop, Installers & Package Distribution
- **Microsoft WebView2 Native Desktop App (`CommanderDog.exe`)**:
  - Tauri v2 standalone desktop architecture targeting `x86_64-pc-windows-msvc` utilizing built-in Microsoft WebView2 runtime without Electron overhead.
  - Interactive Windows System Tray icon with quick Summon/Hide and Minimize-to-Tray on close.
- **Windows Packaging & Package Managers**:
  - **Setup Installers (`.msi` / `.exe`)**: Automated NSIS setup installer and WiX `.msi` bundle with Desktop and Start Menu shortcut generation.
  - **Portable `.zip` Distribution**: Zero-install standalone archive with in-place database (`commanderdog.db`) and configuration persistence.
  - **Windows Package Managers**: Automated **Winget** (`winget install Woofson.CommanderDog`) and **Scoop** bucket manifests in `packaging/windows/`.
  - **Windows Explorer Context Menu**: Added 1-click registration scripts (`register-context-menu.reg`) integrating *"Open in CommanderDog"* into directory and background right-click context menus.
- **Windows Filesystem & UNC Path Engine**:
  - Full drive letter breadcrumb navigation (`C:\`, `D:\`, `Z:\`).
  - Universal Windows environment variable resolution (`%USERPROFILE%`, `%APPDATA%`, `%LOCALAPPDATA%`, `%TEMP%`).
  - Windows UNC network share access (`\\server\share\path`).
  - Slide-up web terminal defaulting to Windows PowerShell / `COMSPEC` (`cmd.exe`).
- **Release Matrix CI/CD Pipeline**:
  - Created `.github/workflows/release.yml` for automated multi-target builds across `windows-latest` (MSVC) and `ubuntu-22.04` (Debian/Tarball) with automatic SHA-256 integrity checksum generation.
- **Documentation**:
  - Added comprehensive [**`WINDOWS.md`**](WINDOWS.md) installation, deployment, and packaging guide.

---

## [0.5.5] - 2026-08-29

### 🔒 Transparent Encrypted Vaults (AES-256-GCM / Argon2id) & Subsystem Deletions
- **Transparent Encrypted Vaults (`.cdvault` / `.cdv`)**:
  - Zero-knowledge, self-contained password-protected virtual filesystem containers.
  - Authenticated encryption powered by **AES-256-GCM** (96-bit random nonce + 128-bit authentication tag per data block).
  - Password key derivation via **Argon2id** with a 16-byte cryptographically secure salt.
  - Zero plaintext disk leakage: on-the-fly decryption and streaming directly in volatile RAM buffers.
  - Auto-lock inactivity timers (5m, 15m, 30m, 1h, 4h, session) with immediate memory purging upon lock.
  - 1-Click breadcrumb lock chip and full in-memory live editing with **EditorDog**.
  - Comprehensive documentation in [**`VAULT.md`**](VAULT.md).
- **Subsystem & Cross-Mount Deletion Engine**:
  - Implemented cross-device copy+delete fallback for trash operations overcoming Linux `EXDEV` limitations across separate mounts and subsystem partitions.
  - Added `force_remove_entry` with automatic `0777` permission correction and system `rm -rf --` CLI fallback for root/subsystem mounted folders.
- **Context Menu UX Hardening**:
  - Capture-phase global dismiss listener ensuring all context menu action clicks immediately close the menu.

---

## [0.5.0] - 2026-08-29

### 🔒 Security, UI Modernization & Streamlined UX Release
- **Comprehensive Credential Leakage Elimination & URI Sanitization**:
  - Audited and secured all frontend components and backend endpoints against credential exposure.
  - Sftp/Smb VFS backends (`src/vfs/sftp.rs`, `src/vfs/mod.rs`) strictly serialize clean `sftp://user@host:port/path` into `FileEntry` and `DirectoryListing` without embedded passwords.
  - Deep File Search, Spotlight, Disk Usage, File Operations, and Breadcrumbs automatically sanitize all displayed paths.
  - Ephemeral in-memory authentication router (`resolveAuthUri`) transparently handles session credentials over the wire while keeping DOM and storage 100% credential-free.
- **Leftmost Unified Pane Button & Customization Popover**:
  - Replaced scattered palette icons and rename badges with a single, leftmost `[ 🟡 1 ]` button on each pane header across Desktop, Laptop, Tablet, Foldable, and Mobile.
  - Integrated 1-click customization popover: Rename label, 9-preset color swatches + custom hex color picker, border width (`1px`–`4px`), and active ring style.
  - Streamlined default pane naming to clean, non-redundant numbers (`1`, `2`, `3`, `4`).
- **Streamlined Top Navbar & App Launcher**:
  - Swapped Tools menu icon with modern **`layout-grid`** app launcher grid icon.
  - Moved Settings into the User Profile main menu and preserved quick-access global shortcuts (<kbd>F10</kbd> / F-key bar).
  - Cleaned redundant Lock and Terminal buttons from the top bar.
- **Touch & Click Dropdown Auto-Dismiss**:
  - Launching tools (EditorDog, Calculator, Terminal, Git, Sync, Search) from menus immediately dismisses the parent dropdown.
- **1-Click Remote Disconnect & Close Archive**:
  - Added instant `[ 🔌 ]` Unplug and `[ ✕ ]` Close Archive chips directly in breadcrumbs at index 0 for mobile, tablet, and desktop.
- **SFTP Remote `$HOME` Resolution**:
  - Empty path or `~` now opens the remote user's home folder directly using `sftp.realpath(".")`.

---

## [0.4.2] - 2026-08-29

### 🔒 Fixed & Enhanced — SSH/SFTP Client & Multi-Tier Authentication
- **Multi-Tier SSH Authentication Engine**:
  - Fixed `"no auth socket"` / agent connection errors by isolating SSH-Agent queries to only occur when an agent is actually reachable and responsive.
  - Implemented multi-tier authentication cascade:
    1. **Password Authentication**: Standard password verification.
    2. **Keyboard-Interactive Fallback**: Automatic keyboard-interactive prompt handler for servers requiring interactive challenge-response or 2FA.
    3. **Explicit & User SSH Keys**: Automatic discovery of user identity keys (`~/.ssh/id_ed25519`, `~/.ssh/id_rsa`, `~/.ssh/id_ecdsa`, `~/.ssh/id_dsa`).
    4. **SSH Agent Discovery**: Graceful connection to `SSH_AUTH_SOCK` identities without failing hard if the socket is absent.
- **Robust SFTP URI Encoding & Credential Handling**:
  - Implemented standard percent-encoding and decoding for usernames and passwords containing special characters (e.g. `@`, `:`, `/`, `%`).
  - Fixed SFTP credential propagation in Frontend modals (`openRemoteModal`, `saveNewGlobalMount`, and `connectRemoteToActivePane`).
- **Zero-Dependency Runtime Dynamic PAM Engine**:
  - Replaced legacy `pam-auth` crate and `-lpam_misc` compile-time linking with native runtime dynamic loading (`dlopen("libpam.so.0")`).
  - Completely eliminates linker errors (`rust-lld: error: unable to find library -lpam_misc` / `-lpam`) across Arch Linux, CachyOS, Debian, Ubuntu, and Fedora.
  - `cargo run` now builds and runs immediately out-of-the-box on Linux while maintaining seamless local Linux user PAM authentication.
- **Complete SFTP VFS Operations**:
  - Added direct SFTP support to `handle_read_file`, `handle_write_file`, `handle_download`, `handle_upload`, and remote connection tester (`handle_test_remote`).

---

## [0.4.1] - 2026-08-28

### 🛡️ Added — Configurable Storage Roots & Sandboxed User RBAC
- **Configurable Storage Roots (`[[storage.roots]]`)**:
  - Define any number of storage roots in `config.toml` (e.g. Mass Storage `/mnt/storage`, Application Data `/data`, Read-Only Backups `/mnt/backups`).
  - Each root supports `id`, `name`, `path`, `read_only: bool`, and `allowed_roles`.
- **System-Wide Sandboxing Switch (`allow_entire_system = false`)**:
  - Prevents CommanderDog from accessing arbitrary host files outside allowed storage roots and personal user homes.
  - When disabled, non-admin users and sandboxed accounts cannot traverse to `/etc`, `/sys`, or other unauthorized host paths.
- **Unified Path Validation Engine (`validate_path_access`)**:
  - Enforces path normalization (resolving `..`, `.`, traversal attacks) across all filesystem endpoints: listing, read, write, upload, download, move, copy, deltacopy, chmod, chown, delete, archive, diff, sync, and disk usage.
- **Per-User Allowed Roots RBAC (`allowed_roots`)**:
  - User accounts can be assigned specific allowed roots (e.g. `["storage", "data"]`) or `["*"]` for all roots.
  - Automatic SQLite migration: `ALTER TABLE users ADD COLUMN allowed_roots TEXT DEFAULT '["*"]'`.
- **Dynamic Home Directory Resolution**:
  - Linux PAM users dynamically resolve authentic `$HOME` from `/etc/passwd` (e.g. `/home/bolt`).
  - Virtual/Database users use configured `home_dir` with template fallback (`default_user_home_template = "/home/{username}"`).
- **Admin UI & Favorites Integration**:
  - Admin User Management table features interactive **Allowed Storage Roots** checkboxes alongside Protocol Services.
  - Pane **⭐ Quick Favorites** dropdown dynamically loads and renders authorized storage roots from `GET /api/storage/roots`.

### 🐳 Added — Multi-Arch Alpine & Debian Containers (GHCR)
- **Multi-Arch Docker Images (`linux/amd64`, `linux/arm64`)**:
  - `ghcr.io/woofson/commanderdog:alpine`: Ultra-lightweight static musl container (~18 MB).
  - `ghcr.io/woofson/commanderdog:latest` & `:bookworm`: Debian 12 Bookworm slim container (~35 MB).
- **Automated CI/CD Publishing**: GitHub Actions workflow (`.github/workflows/docker-publish.yml`) with automated QEMU multi-arch cross-compilation and GHCR publishing.

---

## [0.4.0] - 2026-08-28

### 🪓 Added — File Splitter, Git Client & User Home Startup
- **Multi-Part File Splitter & Combiner**:
  - Split large archives into sized chunks (`.001`, `.002`, ...) with `.sha256` integrity manifest generation.
  - 1-Click synchronous file combiner with automated SHA-256 checksum verification.
- **Integrated Git Client**:
  - Real-time Git status indicator for repository directories.
  - Side-by-side git diff viewer with staged vs unstaged file tracking.
  - Commit composer, Git log history, and branch push/pull operations.
- **Universal Tilde Expansion & User `$HOME` Startup**:
  - Panes automatically launch in `/home/$USER` on session start.
  - Universal path expansion for `~` and `~/...` across all directory and API handlers.

---

## [0.3.6] - 2026-08-28

### 🎨 Added — XDG Configuration, External Themes & Custom Palette Builder
- **Unified Fast-Path XDG Configuration**:
  - Sub-millisecond single-pass configuration loading from `~/.config/commanderdog/config.toml` (and `/etc/commanderdog/config.toml`).
- **External TOML Themes Discovery**:
  - Automatically loads custom `.toml` themes dropped into `~/.config/commanderdog/themes/` or `/etc/commanderdog/themes/`.
  - Supports single-theme flat files and multi-theme array files (`[[themes]]`).
- **In-Browser Web Custom Theme Creator & Exporter**:
  - Interactive theme designer in Settings (<kbd>F10</kbd>) with live color pickers and 1-click TOML download.
- **Tiling WM Borderless Mode**:
  - CLI flags `--no-decorations` / `--frameless` and configuration setting `window_decorations = false` for seamless Hyprland/Sway integration.

---

## [0.3.5] - 2026-08-26

### 🖥️ Added — Native Standalone Window & Wayland Explicit Sync
- **Standalone Native Desktop App (`commanderdog --standalone`)**:
  - Runs with native WebKitGTK / WebView2 engine without Electron overhead (~25–35 MB RAM footprint).
- **Wayland / Hyprland GDK Error 71 Resolution**:
  - Explicit synchronization handling to eliminate `wl_surface` protocol crashes on Wayland compositors.
- **Automated AUR Packaging**:
  - Arch Linux AUR packages: `commanderdog` (source) and `commanderdog-bin` (pre-compiled binary).

---

## [0.3.0] - 2026-08-24

### 🪟 Added — In-Pane Tool Docking & Power Tools
- **In-Pane Docking Engine (`⇲ Dock / ⇱ Float`)**:
  - Dock EditorDog, Terminal Console, Byte Calculator, Background Transfers, and Git Client directly into any active directory pane.
- **Dual-Pane Text & Markdown Editor**:
  - Syntax highlighting for 12+ programming languages, Find & Replace engine, and live Markdown preview with Mermaid.js diagram support.
- **ConvertX Universal File Converter**:
  - In-browser conversion for images (WebP, PNG, JPG, AVIF), audio (MP3, WAV, FLAC, OGG), video (MP4, WebM, MKV, GIF), and documents (PDF, TXT, HTML).

---

## [0.2.0] - 2026-08-22

### ⚡ Added — DeltaCopy Engine & Cloud Storage Integrations
- **DeltaCopy / RoboCopy / TeraCopy Engine**:
  - Delta-skip unchanged files, post-transfer cryptographic SHA-256 verification, and exponential backoff auto-retries.
- **Multi-Cloud & Remote Protocols**:
  - Samba/CIFS (`smb://`), NFSv3/v4 (`nfs://`), AWS S3/MinIO/R2, SFTP/SSH, WebDAV, Proton Drive E2EE, and Syncthing dashboard.
- **Visual POSIX Permissions ($3\times 3$ Matrix)**:
  - Interactive `chmod`/`chown` matrix with real-time octal calculation and system user/group synchronization.

---

## [0.1.0] - 2026-08-20

### 🚀 Initial Release
- Multi-Tab orthodox 1-to-4 toggleable file panes (`Alt+1`–`4`).
- Orthodox keyboard shortcuts (`Tab`, `F1`–`F10`, `Insert`, `Space`).
- Slide-up native Web Terminal (PTY over WebSockets).
- Real-time background task manager and floating progress indicator.
