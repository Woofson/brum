# Brum Documentation & Manuals Index

> 📖 **Official GitHub Wiki**: All Brum manuals and guides are published and maintained live on the [**Brum GitHub Wiki**](https://github.com/Woofson/brum/wiki).

Welcome to the **Brum** manual and documentation index.

---

## Available Topic Manuals & Guides

### Core Features & Usage
| Manual | Description |
| :--- | :--- |
| [**`fleet.md`**](fleet.md) | Several machines (Fleet): a main Brum plus more machines joined with pairing codes, copies and compare between machines, All machines, the System Dashboard, folder rules and the activity log |
| [**`chewtoys.md`**](chewtoys.md) | Comprehensive manual for Native Core Functions & Chewtoys (3D CAD Studio, Splitter & Combiner, PDF Studio, Sharing Center, Disk Usage, Notes, Media Player, Terminal, Format Converter, Batch Renamer, Vaults, Fleet Manager) |
| [**`plugin-development.md`**](plugin-development.md) | Modular Chewtoy & Plugin development guide: `.grr` package standard, `plugin.toml`, `window.Brum` SDK & Admin RBAC |
| [**`shortcuts.md`**](shortcuts.md) | Complete orthodox keyboard shortcuts (<kbd>F1</kbd>–<kbd>F10</kbd>), panel controls, player hotkeys, and mouse/touch gestures |
| [**`configuration.md`**](configuration.md) | Settings and configuration: Server Settings, moving settings out of `config.toml`, what stays in the file, and every setting with its default |
| [**`protocols.md`**](protocols.md) | Remote & Client VFS protocols guide (Client Local `client://`, SFTP, SMB/CIFS, NFS, WebDAV, S3, Proton Drive, Hetzner, Syncthing) |
| [**`email.md`**](email.md) | Email through your own mail server or provider: Server Settings → Email, forgot password, confirmed addresses, set-your-password links, security notices, common providers |
| [**`cloud-storage.md`**](cloud-storage.md) | Cloud storage through rclone: install with a checksum check, guided Jottacloud setup, any other service via `rclone config`, `rclone://` panes, copies, backups, who may use it |
| [**`proton-drive.md`**](proton-drive.md) | Proton Drive: one-click install of Proton's official program, sign-in with link or QR code, `proton://` panels, backups, share links, Docker |
| [**`vaults.md`**](vaults.md) | Encrypted `.cdvault` containers with Argon2id + AES-256-GCM RAM-only zero-leakage filesystem |
| [**`sharing.md`**](sharing.md) | Advanced public link sharing, Sharing Center, client portals, granular ACLs, dynamic watermarking & upload dropzones |
| [**`authentik-sso.md`**](authentik-sso.md) | Enterprise OpenID Connect (OIDC) & Authentik SSO setup guide, auto-provisioning & role mapping |

### Installation & Deployment Runbooks
| Manual | Description |
| :--- | :--- |
| [**`INSTALL.md`**](../INSTALL.md) | Centralized install guide: Native Desktop (`--features gui`), Tiling WMs (`-s --frameless`), AUR, Windows, Docker |
| [**`windows.md`**](windows.md) | Windows Desktop setup (`Brum.exe`), Winget, Scoop, MSI/EXE installers, and WebView2 |
| [**`android-termux.md`**](android-termux.md) | Android & Termux guide: Native binary, PRoot/UserLAnd, PWA, Termux:Boot autostart & Wi-Fi Fleet node |
| [**`docker.md`**](docker.md) | Multi-arch Docker & GHCR container deployment with Compose, Portainer, and volume persistence |
| [**`lxc-proxmox.md`**](lxc-proxmox.md) | 1-click Proxmox VE & Debian LXC container setup, TurnKey Linux, and systemd service management |
| [**`reverse-proxy.md`**](reverse-proxy.md) | Reverse proxy & tunneling runbooks: Fleet Gateway Hub (Reverse Proxy for LAN nodes), Tailscale, NetBird, Caddy 2, Nginx, Traefik, Cloudflare |
| [**`start-clean.md`**](start-clean.md) | Removing Brum completely and starting clean: what to delete on Linux (package, Arch, self-run), Windows (installer, winget, Scoop, portable), Docker and in the browser |

### Design & Quality Assurance
| Manual | Description |
| :--- | :--- |
| [**`themes-and-palette.md`**](themes-and-palette.md) | Official Woofsons Amber design tokens, `Woofsons Amber Charcoal` & `Woofsons Amber Zink` custom theme creation |
| [**`qa-testing.md`**](qa-testing.md) | Comprehensive QA test matrix, unit test suites, manual verification, and release checklists |

---

## Project Links & Specifications
* **Milestones & Roadmap**: [GitHub Milestones](https://github.com/Woofson/brum/milestones)
* **Sprint Backlog & Issues**: [GitHub Issues](https://github.com/Woofson/brum/issues)
* **Release History & Changelog**: [`../CHANGELOG.md`](../CHANGELOG.md)
* **Design Language & Guidelines**: [`../RULES.md`](../RULES.md)
