<p align="center">
  <img src="website/assets/accordance.png" width="96" alt="Accordance logo">
</p>

<h1 align="center">Accordance</h1>

<p align="center">
  Self-hosted chat, voice and screen sharing for your own community.
</p>

<p align="center">
  <a href="https://accordance.chat"><b>accordance.chat</b> (Coming Soon)</a> ·
  <a href="https://hub.docker.com/r/zazen9/accordance">Docker Hub</a> ·
  <a href="https://github.com/Zazen9/accordance-rs/releases">Downloads</a> ·
  <a href="website/docs/index.md">Documentation</a>
</p>

<p align="center">
  <img src="website/assets/client-chat.webp" width="800" alt="Accordance text chat">
</p>

Accordance gives a group its own chat server: text channels, direct messages,
file attachments, voice channels and screen sharing. You run the server
yourself as a Docker container. It serves the web app, and the desktop apps
connect to the same server.

> **Status:** early pre-release (`v0.1.x`). Expect rough edges, and back up your
> data before every update.

## Features

- **Text chat:** channels, direct messages, live history, a member list with
  online status, and attachments with in-app previews.
- **Voice:** voice channels with mute, deafen, device selection and a noise
  gate.
- **Screen sharing:** readable 1080p at 30 fps, with share audio.
  Hardware-accelerated encoding on Linux (NVENC, VA-API).
- **Administration:** roles, invites, moderation, custom emojis, storage
  quotas and nine themes, including one that follows your system.
- **Private by design:** you host it, connections are encrypted (HTTPS/WSS,
  DTLS-SRTP), and the server contacts no outside services.

| Voice and sharing | Server settings |
| --- | --- |
| <img src="website/assets/client-voice.webp" alt="A voice channel with call controls"> | <img src="website/assets/client-settings.webp" alt="Server settings overview"> |

## Clients

| Client | Status | Get it |
| --- | --- | --- |
| **Web app** | Available | Open your server's address in a Chromium-based browser (Chrome, Edge, Brave). Firefox is not supported yet. |
| **Linux** (x64, ARM64) | Available | `accordance-linux-x64.AppImage` or `accordance-linux-arm64.AppImage` from [Releases](https://github.com/Zazen9/accordance-rs/releases) |
| **Windows** (x64) | Preview, unsigned | `accordance-windows-x64-setup.exe` from [Releases](https://github.com/Zazen9/accordance-rs/releases) |
| **macOS** | Planned | — |
| iOS, Android | Later | — |

The web app comes with every server, so there's nothing to install. The
desktop apps add native screen capture and hardware video encoding. They also
keep running in the system tray during a call and store your sign-in in the
system keychain.

### Linux

```sh
chmod +x accordance-linux-x64.AppImage
./accordance-linux-x64.AppImage
```

<details>
<summary>Add Accordance to your application menu</summary>

If your desktop doesn't integrate AppImages automatically, move the AppImage
to where you want to keep it and run this from that folder. It needs
`desktop-file-utils` and `xdg-utils`.

```bash
appimage="$PWD/accordance-linux-x64.AppImage" # Use the arm64 filename on ARM64.
chmod +x "$appimage"
(
    set -e
    work=$(mktemp -d)
    trap 'rm -r -- "$work"' EXIT
    cd "$work"
    "$appimage" --appimage-extract 'usr/share/applications/accordance.desktop'
    "$appimage" --appimage-extract 'usr/share/icons/hicolor/256x256/apps/accordance.png'
    xdg-icon-resource install --novendor --mode user --size 256 \
        squashfs-root/usr/share/icons/hicolor/256x256/apps/accordance.png accordance
    desktop-file-install --dir="${XDG_DATA_HOME:-$HOME/.local/share}/applications" \
        --set-key=Exec --set-value="\"$appimage\"" \
        squashfs-root/usr/share/applications/accordance.desktop
)
```

</details>

### Windows

Run `accordance-windows-x64-setup.exe`. The installer isn't signed yet, so
Windows SmartScreen will warn you. Choose **More info → Run anyway**.

## Run a server with Docker

The image [`zazen9/accordance`](https://hub.docker.com/r/zazen9/accordance)
contains the server and the web app, for amd64 and ARM64.

**You need:** Docker with the Compose plugin, a domain name that points to
your host, and access to your firewall or router.

The example setup puts [Caddy](https://caddyserver.com) in front of
Accordance. Caddy gets an HTTPS certificate automatically.

1. Get [`docker/compose.yaml`](docker/compose.yaml) and
   [`docker/Caddyfile`](docker/Caddyfile) from this repository.
2. Replace `chat.example.com` with your domain in both files. The image is
   `zazen9/accordance:latest`. To stay on one version, use a version tag
   such as `zazen9/accordance:0.1.2`.
3. Open these ports to the internet:

   | Port | Used for |
   | --- | --- |
   | `80`, `443` TCP | HTTPS through Caddy (`443` UDP adds HTTP/3) |
   | `40000` TCP **and** UDP | Voice and screen sharing |

   Don't publish port `4991`. Only Caddy should reach it.
4. Start the server and watch its log:

   ```sh
   docker compose -f docker/compose.yaml up -d
   docker compose -f docker/compose.yaml logs -f accordance
   ```

5. Open `https://your-domain` and create an account. On first start, the log
   prints a one-time **server claim token**. Keep it private. Paste it into
   **Claim server** in the left sidebar, and that account becomes the owner.

Where your data lives:

| Volume | Contents |
| --- | --- |
| `accordance-data` → `/home/bun/.config/accordance` | Database, `config.ini`, backups, logs |
| `accordance-storage` → `/storage` | Attachments, avatars, emojis, server logo |

Set `PUID` and `PGID` to control which user owns the files.
`ACCORDANCE_WEBRTC_ANNOUNCED_ADDRESS` must be your domain. Without it, calls
only work on the server's own machine.

**More:**
- [Back up, update and restore](website/docs/clients/docker.md). Back up
  both volumes before every update.
- [nginx and other reverse proxy setups](docs/REVERSE_PROXY.md)
- [Unraid template](templates/accordance.xml)
- [TrueNAS SCALE Custom App](docs/TRUENAS.md)
- [Configuration reference](website/docs/setup/config.md)

## Building from source

Accordance is written in Rust. The client uses [Dioxus](https://dioxuslabs.com)
and runs in the browser (WASM) and on the desktop ([Blitz](https://github.com/DioxusLabs/blitz)).
The server uses axum, SQLite and mediasoup. See
[building the clients](website/docs/clients/building.md). Release builds run
in GitHub Actions: a `v*` tag publishes the Docker image, the AppImages and
the Windows installer.

The project website and its documentation are in [`website/`](website/). See
[preview and publishing](website/PLAN.md#preview-and-publish).

## License

Accordance is licensed under the [MIT License](https://opensource.org/license/mit).
