<p align="center">
  <img src="website/assets/accordance.png" width="96" alt="Accordance logo">
</p>

<h1 align="center">Accordance</h1>

<p align="center">Self-hosted text chat, voice channels, and screen sharing.</p>

<p align="center">
  <a href="https://accordance.chat">Website</a> ·
  <a href="https://github.com/Zazen9/Accordance/releases">Downloads</a> ·
  <a href="https://hub.docker.com/r/zazen9/accordance">Docker Hub</a> ·
  <a href="website/docs/index.md">Documentation</a>
</p>

![Accordance text chat in the Archsage Sapphire theme](website/assets/client-chat.webp)

Run Accordance on your own server with Docker. The server includes the browser
client, and the Linux and Windows desktop clients connect to the same server.

**Release status:** Accordance is in preview. Match the desktop client and server
to the same release when testing. This README describes the current source tree,
which can include changes newer than the available installers.

## Contents

- [Features](#features)
- [Install a client](#install-a-client)
- [Use chat and voice](#use-chat-and-voice)
- [Run a server with Docker](#run-a-server-with-docker)
- [Manage your server](#manage-your-server)
- [Back up, update, and restore](#back-up-update-and-restore)
- [Troubleshooting](#troubleshooting)
- [Build from source](#build-from-source)
- [License](#license)

## Features

- **Chat and files.** Text channels, direct messages, editable messages, emoji
  reactions, custom emojis, attachments, and in-app previews.
- **Voice.** Mute, deafen, device selection, join and leave sounds, and local
  per-member volume from **0% to 150%**. Joining from a second device takes
  over the call while the original device stays signed in to chat.
- **Microphone processing.** Voice isolation (desktop), RNNoise, a noise gate,
  a compressor for loud peaks, and an expander for quiet background sound. The
  compressor and expander process the outgoing microphone.
- **Screen sharing and soundboard.** Share a screen with optional audio where
  the platform supports it. Play built-in or uploaded clips in the call and
  hear your own clip once. Desktop builds can use hardware video encoding
  where available.
- **Appearance and presence.** Themes including System, chat font and size,
  Away and Appear offline controls, and optional desktop activity in Dynamic
  mode. A detected game takes priority over music.
- **Administration.** Private channels, roles, invitations, session
  management, moderation, attachment quotas, and confirmed ownership
  transfer. Your server stores messages and files. Public deployments use
  HTTPS/WSS for client traffic and DTLS-SRTP for call media in transit.

| Voice call | Settings and updates |
| --- | --- |
| ![Voice channel with a participant card and call controls](website/assets/client-voice.webp) | ![About settings, build information, and update controls](website/assets/client-settings.webp) |

## Install a client

| Platform | How to start |
| --- | --- |
| Web | Open the HTTPS address of your Accordance server. Start with a current desktop Chromium browser for voice and sharing. Camera, microphone, and screen-capture availability can vary by browser and OS. |
| Linux x64 or ARM64 | Download the matching `accordance-linux-x64.AppImage` or `accordance-linux-arm64.AppImage`. |
| Windows x64 | Download and run `accordance-windows-x64-setup.exe`. The preview installer is unsigned, so Windows may show a SmartScreen prompt. |
| macOS, iOS, and Android | Use the web client where its features are supported. Native packages are on the roadmap. |

Download desktop builds and their checksums from [GitHub Releases](https://github.com/Zazen9/Accordance/releases). See the [browser guide](website/docs/web/browser-support.md) for capture permissions.

### Linux AppImage

```sh
chmod +x accordance-linux-x64.AppImage
./accordance-linux-x64.AppImage
```

Use the ARM64 filename on an ARM64 system. To add the AppImage to your
application menu manually, move it to its permanent location and run the
following from that directory. This uses `desktop-file-utils` and `xdg-utils`.

<details>
<summary>Install the desktop entry and icon</summary>

```bash
appimage="$PWD/accordance-linux-x64.AppImage"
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

### Connect and check for updates

In the desktop client, enter your server’s final HTTPS address. In the browser,
open that address directly. If registration is restricted, open the full invite
link from your administrator. Allow microphone access when joining voice.

On desktop, open **Settings → About → Check for updates**. **Update now**
appears when a newer release has an applicable installer for your platform.
Web clients get the web bundle from their server. Use a server image update to
upgrade that bundle.

## Use chat and voice

- Choose a text channel from the sidebar. Use the paperclip to attach a file
  and the message actions to edit or react.
- Choose a voice channel to join. Use **Devices** to select your microphone and
  speakers. Adjust one member’s volume from their call card or its right-click
  menu. The adjustment only changes what you hear.
- Choose **Share screen**, then select a screen, window, or tab. Share audio
  when your platform and selected source support it. If browser cleanup fails,
  use **Retry stopping share** before starting a new share.
- Open **Settings → Audio** for microphone processing and **Settings →
  Appearance** for themes, chat font, and chat text size.
- Open the status button between Settings and Sign out. Choose **Automatic**,
  **Away**, **Appear offline**, or **Dynamic**. A desktop client signed in to
  that server can report a detected game or Spotify track in Dynamic mode.
  Other members can see that activity in the browser.

## Run a server with Docker

The [Docker image](https://hub.docker.com/r/zazen9/accordance) contains the server
and browser client for amd64 and ARM64. The example uses Caddy for HTTPS.

1. Install Docker with the Compose plugin. Point a DNS name at your host.
2. Download the source archive for your chosen release or clone the repository.
   Keep [`docker/compose.yaml`](docker/compose.yaml) and
   [`docker/Caddyfile`](docker/Caddyfile) together. In both files, replace
   `chat.example.com` with your hostname. In Compose, set the image to the
   corresponding version tag or use `zazen9/accordance:latest`.
3. Open or forward the ports below. Keep Accordance’s HTTP port `4991` reachable
   only by your reverse proxy.

   | Port | Protocol | Purpose |
   | --- | --- | --- |
   | 80 and 443 | TCP | Caddy, HTTPS, and WebSockets |
   | 443 | UDP | Optional HTTP/3 for Caddy |
   | 40000 | TCP and UDP | Direct voice and screen-sharing media |

4. From the directory that contains `docker/`, start the stack and read the
   first-start logs.

   ```sh
   docker compose -f docker/compose.yaml up -d
   docker compose -f docker/compose.yaml logs accordance
   ```

5. Open your server’s HTTPS address and sign in with the account that should
   own it. Paste the one-time token from the logs into **Claim server** in the
   sidebar. Keep the token private. Verify sign-in, a message, an attachment,
   and a voice call with a second account.

| Compose volume | Container path | Contents |
| --- | --- | --- |
| `accordance-data` | `/home/bun/.config/accordance` | SQLite database, `config.ini`, database snapshots, and logs |
| `accordance-storage` | `/storage` | Attachments, avatars, emojis, and other uploaded assets |

Use `PUID` and `PGID` for ownership of the server files. Set
`ACCORDANCE_WEBRTC_ANNOUNCED_ADDRESS` to the media hostname without a scheme or
port. If LAN clients cannot reach that hostname, configure
`ACCORDANCE_WEBRTC_INTERNAL_ANNOUNCED_ADDRESS` with a reachable LAN address.

For other deployments, see [nginx and reverse proxy examples](docs/REVERSE_PROXY.md),
the [Unraid installation guide](website/docs/setup/unraid.md),
[TrueNAS SCALE setup](website/docs/setup/truenas.md), and the
[configuration reference](website/docs/setup/config.md).

## Manage your server

Open **Settings** after signing in as an owner or a member with the relevant
permissions.

| Page | What to configure |
| --- | --- |
| Overview and Channels | Server name, sign-ups, direct messages, categories, and access to private channels |
| Roles and Invites | Permissions by role and invite links with expiry, use limits, and an optional role |
| Moderation | Members, sessions, kicks, bans, and ownership transfer |
| Emojis and Soundboard | Custom emojis and the server’s call clips |
| Storage | Largest upload, member and server quotas, behaviour at quota, and signed-link lifetime |

To transfer ownership, choose **Make sole owner** for the recipient, type the
display name shown in the dialog, and select **Transfer ownership**.

In a call, choose **Soundboard** to play clips. Members with **Manage soundboard**
can add, replace, and remove clips under Settings. Upload 16-bit PCM WAV files
up to **5 seconds** and **1 MiB**. The server supports **24 uploaded clips** in
addition to the presets.

If you choose automatic quota eviction, attachments are eligible after
**60 days**, and older attachments are removed only when enough space can be
reclaimed for the upload. Link lifetime controls how long a generated file URL
works. File retention is governed by quota and message management.

## Back up, update, and restore

Record the image tag and back up **both volumes** before updating. From the
directory containing `docker/`, stop Accordance for a consistent copy and
write a dated gzip archive. Keep a private copy off the host.

<details>
<summary>Create and verify a full backup</summary>

```sh
(
    set -eu
    umask 077
    archive="accordance-backup-$(date -u +%Y%m%dT%H%M%SZ)-$$.tar.gz"
    partial="$archive.partial"
    trap 'rm -f "$partial"' EXIT

    docker compose -f docker/compose.yaml stop accordance
    docker compose -f docker/compose.yaml run --rm --no-deps -T \
        --entrypoint tar accordance -czf - -C / home/bun/.config/accordance storage > "$partial"
    gzip -t "$partial"
    tar -tzf "$partial" >/dev/null
    mv "$partial" "$archive"
    printf 'Saved %s\n' "$archive"
    docker compose -f docker/compose.yaml start accordance
)
```

A failed backup leaves Accordance stopped. Resolve the failure and verify a
backup before upgrading. Keep the previous image tag with the archive.

</details>

Automatic pre-migration snapshots, when enabled, are uncompressed SQLite
files in the data volume’s `backups/` directory. Use a full backup to recover
the database, configuration, and uploads together.

After backing up, set the desired image tag and recreate the Accordance
container with its current volumes.

```sh
docker compose -f docker/compose.yaml pull accordance
docker compose -f docker/compose.yaml up -d accordance
docker compose -f docker/compose.yaml logs --tail=80 accordance
```

Verify a recent message, attachment, and call. For a restore, use the original
image tag and extract the verified archive into fresh volumes under a separate
Compose project. Test sign-in, an older message, and an older attachment before
switching traffic. The [restore guide](website/docs/clients/docker.md#rehearse-a-restore-or-roll-back)
includes commands for recovery and Unraid.

## Troubleshooting

| Symptom | Check |
| --- | --- |
| Server page opens but sign-in fails | Use the server’s final HTTPS address and a current invite if sign-ups are restricted. |
| Chat disconnects or stops updating | Check WebSocket forwarding and the proxy’s read timeout. |
| Voice stays connecting | Check the announced hostname and port `40000` over both TCP and UDP. Test from another network to check public forwarding. |
| The browser cannot share or use the mic | Use HTTPS, review site permissions, and try a current desktop browser. Linux Wayland source availability can depend on the desktop portal. |
| An attachment is refused | Compare **Settings → Storage → Largest upload**, member and server quotas, and the reverse proxy’s request body limit. |
| Server health is unclear | View the Accordance container logs and check `/healthz` through your proxy. Verify chat and voice separately. |

See the [troubleshooting guide](website/docs/faq/index.md) for more detail.

## Build from source

Accordance uses Rust, Dioxus for the shared client, Blitz for the native desktop
renderer, and axum, SQLite, and mediasoup on the server. Build the server and
browser bundle using the release Dockerfile.

```sh
git clone https://github.com/Zazen9/Accordance.git
cd Accordance
docker build -f docker/server.Dockerfile -t accordance:local .
```

To run this image, set the Accordance service image in Compose to
`accordance:local`. See the [client build guide](website/docs/clients/building.md)
and [CI workflow](.github/workflows/ci.yml) for platform dependencies and toolchain
setup. From an environment with those dependencies, run the core CI checks.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked
cargo test --workspace --locked
```

See the [release checklist](CHECKLIST.md) for live checks and the
[website guide](website/PLAN.md) to preview and package the static site.

## License

Accordance is released under the [MIT License](https://opensource.org/license/mit).
