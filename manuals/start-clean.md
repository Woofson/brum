# Removing Brum and Starting Clean

How to take Brum off a machine completely: its accounts, settings, keys, logs and Fleet list, so the next install starts as new. Your own files, the ones Brum showed you, are never touched.

Uninstalling alone keeps Brum's data on purpose, so an update or a reinstall finds everything as it was. The steps below remove that data too.

---

## Before you start

* **In a Fleet**: remove the machine on the main Brum first (**Fleet Control → Add machine**, **Remove**). Once the machine is wiped its Fleet key is gone, so **Only remove from the list** is enough. If you are wiping the main Brum itself, every machine that joined it has to join the new main again with a code.
* **Want to keep something?** Make a copy of the database first (`brum.db` in the folders below), or move your settings to another machine with **Admin Settings → Server Settings**.

---

## Linux

### Debian, Ubuntu and Proxmox LXC (the `.deb` package)

```bash
sudo systemctl stop brum
sudo apt purge brum
sudo rm -rf /var/lib/brum /var/log/brum /var/cache/brum /etc/brum
```

Use `purge`, not `remove`. A plain `remove` keeps `/etc/brum/config.toml` registered, and a reinstall then does not put the file back if it was deleted by hand. `purge` also removes the sign-in setup the package made (`/etc/pam.d/brum`).

### Arch Linux (AUR)

```bash
sudo systemctl stop brum
sudo pacman -Rns brum        # or brum-bin
sudo rm -rf /var/lib/brum /var/log/brum /var/cache/brum /etc/brum
```

### What these folders hold

| Folder | What |
| :--- | :--- |
| `/etc/brum` | `config.toml`, `brum.env`, themes, the system Chewtoys folder |
| `/var/lib/brum` | Database, key files (`brum-secrets.key`, `fleet-secret.key`), note attachments, profile pictures, Chewtoys, SSH host keys, rclone settings |
| `/var/log/brum` | Logs |
| `/var/cache/brum` | Unpacked disk images |

### A Brum you ran yourself (not the service)

Also delete:

```bash
rm -rf ~/.config/brum ~/.local/share/brum
```

and any `brum.db` (with `brum.db-shm` and `brum.db-wal`) in the folder where you started Brum.

### Machines that once ran Brum 1.24.0 or older

Older versions kept data in other places. Brum moved it to `/var/lib/brum` long ago, but leftovers may remain:

* `/root/.config/brum`: delete it.
* `/data`: delete only Brum's files there (`brum.db`, `brum.db-shm`, `brum.db-wal`, `brum-secrets.key`, `BRUM-DATA-MOVED.txt`), **not** the folder itself, which may hold your own files.

---

## Windows

### 1. Uninstall

Any of these stops and removes the Brum service and the tray icon:

* **Settings → Apps → Installed apps → Brum → Uninstall**
* `winget uninstall Woofson.Brum`
* `scoop uninstall brum --purge`

### 2. Remove Brum's data

Open **PowerShell as administrator** and run:

```powershell
Remove-Item -Recurse -Force "C:\ProgramData\Brum", "C:\Program Files\Brum" -ErrorAction SilentlyContinue
Remove-Item -Recurse -Force "$env:APPDATA\Brum", "$env:LOCALAPPDATA\Brum" -ErrorAction SilentlyContinue
Remove-Item -Recurse -Force "C:\Windows\System32\config\systemprofile\AppData\Roaming\brum", "C:\Windows\System32\config\systemprofile\AppData\Local\brum" -ErrorAction SilentlyContinue
```

| Folder | What |
| :--- | :--- |
| `C:\ProgramData\Brum` | The service's database, key files, logs and Chewtoys |
| `C:\Program Files\Brum` | The program and `config.toml` (a `config.toml` you changed may be left behind) |
| `%APPDATA%\Brum`, `%LOCALAPPDATA%\Brum` | Desktop mode (`brum -s`) data and logs of the signed-in Windows account |
| `...\systemprofile\AppData\...\brum` | Settings of the Windows system account, which the service runs as |

The second line only covers the Windows account you are signed in as. Run it again in every other account that used Brum in desktop mode.

A **portable** copy (an unpacked `brum.exe`) keeps its `brum.db` and key files next to `brum.exe`: delete that folder.

---

## Docker

```bash
docker compose down        # or: docker rm -f brum
docker volume rm <the volume mounted at /data>
```

Or delete the host folder you mounted at `/data`. The image itself can stay; it holds no data.

---

## The browser

Brum also keeps a few view settings in your web browser (columns, layout, the last folder). For a clean first visit, clear the site data for Brum's address (in most browsers: the lock or info icon next to the address → **Site settings** → **Delete data**), or open Brum in a private window.

---

## Installing again

Install as usual. On the first start Brum makes a new database, new keys and a new first admin password (see the install guide for your system). If the machine is to join a Fleet again, make a pairing code on the main Brum and join with it: see [Several Machines (Fleet)](fleet.md).
