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

<p align="center">
  <strong><a href="#install-a-client">Join a server</a> ·
  <a href="#run-a-server-with-docker">Host with Docker</a> ·
  <a href="#build-from-source">Build from source</a></strong>
</p>

![Accordance text chat in the Archsage Sapphire theme](website/assets/client-chat.webp)

One Docker deployment serves the web client and stores your messages and files.
Join from a browser or use the native Linux and Windows apps.

> **Preview** · This guide covers the current source tree. Some features may
> arrive in a future installer. For testing, match the desktop and server releases.

[Features](#features) · [Chat and voice](#use-chat-and-voice) · [Administration](#manage-your-server) · [Backups and updates](#back-up-update-and-restore) · [Troubleshooting](#troubleshooting)

## Features

- **Chat and files.** Organize conversations in channels and direct messages.
  Mention members, edit messages, react with custom emoji, and preview attachments.
- **Voice channels.** Ring a member, adjust individual voices, or play a
  soundboard clip. Join from a second device to move the call there while
  keeping chat open on the first.
- **Screen sharing.** Share a screen with audio where supported. Desktop
  clients can use hardware video encoding when available.
- **Personalization.** Follow the system theme or pick your own. Adjust chat
  typography and choose whether to show your game or music to other members.
- **Server controls.** Manage private channels, roles, invitations, sessions,
  and storage quotas. Public deployments use HTTPS and WSS for client traffic
  and DTLS-SRTP for media between each client and the server.

| Voice call | Settings and updates |
| --- | --- |
| ![Voice channel with a participant card and call controls](website/assets/client-voice.webp) | ![About settings, build information, and update controls](website/assets/client-settings.webp) |

## Install a client

| Platform | How to start |
| --- | --- |
| Web | Open the HTTPS address of your Accordance server. For voice and sharing, start with a current Chromium-based desktop browser. |
| Linux x64 | Run `accordance-linux-x64.AppImage`. |
| Linux ARM64 | Run `accordance-linux-arm64.AppImage`. |
| Windows x64 | Download and run `accordance-windows-x64-setup.exe`. The preview installer is unsigned, so Windows may show a SmartScreen prompt. |
| macOS, iOS, and Android | Use the web client where its features are supported. Native packages are on the roadmap. |

Get desktop builds and checksums from [GitHub Releases](https://github.com/Zazen9/Accordance/releases).
See the [browser guide](website/docs/web/browser-support.md) for capture permissions.

### Linux AppImage

```sh
chmod +x accordance-linux-x64.AppImage
./accordance-linux-x64.AppImage
```

On ARM64, substitute `accordance-linux-arm64.AppImage` in both examples.

To share computer audio on Linux, install the PulseAudio command-line tools
(`pactl` and `parec`). They work with PulseAudio or PipeWire's PulseAudio
compatibility server. If either startup check takes longer than two seconds,
the client reports the problem and continues sharing the picture without
computer audio.

<details>
<summary>Optional · Add Accordance to the Linux application menu</summary>

Move the AppImage to its permanent location, then run this from that directory.
You’ll need `desktop-file-utils` and `xdg-utils`.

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

Desktop clients save sign-ins in the OS credential store and connect to one
server at a time. Switching servers during a call requires confirmation.

In **Settings → About**, compare the client and server versions. On desktop,
choose **Check for updates**, then **Update now** if a compatible installer
is available. Packaged Linux and Windows clients enable **Launch at sign-in**
on first run. You can turn it off here. The web client updates with the server.

## Use chat and voice

### Messages and notifications

Choose a text channel or direct message. Type `@` to pick a member, use the
paperclip to attach a file, or open a message’s actions to edit or react.

Use **Search** in a channel to find messages and filenames across channels
you can access. Direct messages are excluded. Open a result to see it in
context while keeping your draft in the current chat. **Pins** lists pinned
messages in the current chat. Members with permission can pin or unpin
top-level messages.

On Linux and Windows with a system tray, closing the window keeps Accordance
connected, including any active call. Click the tray icon or choose **Show
Accordance** to return. Choose **Quit Accordance** to disconnect and exit.
Without a tray host, closing the window exits the app.

Desktop alerts cover direct messages and mentions. On the web, go to
**Settings → Notifications → Enable browser notifications** and allow access.
Mute individual chats or set a **Notification cooldown** to space out alerts.
Unread counts still update during the cooldown.

### Calls and screen sharing

1. Join a voice channel and choose **Devices** to select your microphone and
   speakers. Use **Ring a member** to invite someone to join.
2. Adjust a member’s volume from **0% to 150%** on their call card or its
   right-click menu. This affects only what you hear and is saved per server
   on this device.
3. Choose **Share screen** and pick a screen, window, or tab from the available
   sources. Enable audio if supported. **Stop sharing** ends the picture and
   shared sound. You stay in the call with your microphone settings unchanged.
   Accordance retries temporary cleanup failures twice. If **Retry stopping
   share** appears, choose it before starting another share.
4. If another member’s voice or screen share goes missing, Accordance tries
   to restore it while you stay in the call. If a notice offers **Retry**,
   choose it to try again. **Dismiss** hides the notice.

Members with permission to set a **Commander** can select the crown on a
voice tile. While the Commander speaks, other voices drop to 30% volume.
Select the same crown again to clear the role.

### Microphone and presence

- **Settings → Audio** includes noise cancellation, a speech-aware gate,
  a compressor for loud peaks, and an expander for quiet background sound.
  On desktop, **Enhanced voice isolation** is on by default. With noise
  cancellation enabled, switch it off during a call to compare with RNNoise.
  The web client uses RNNoise with browser noise suppression as a fallback.
- **Settings → Appearance** controls the theme, chat font, and text size.
- **Status** sits between Settings and Sign out. Choose **Automatic**, **Away**,
  **Appear offline**, or **Dynamic**. In Dynamic mode, a connected desktop
  client can show other members your game or Spotify track. Games take priority.

## Run a server with Docker

The [Docker image](https://hub.docker.com/r/zazen9/accordance) contains the server
and browser client for amd64 and ARM64. The example uses Caddy for HTTPS.

### Prepare the host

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

### Start and claim the server

1. From the directory that contains `docker/`, start the stack and read the
   first-start logs.

   ```sh
   docker compose -f docker/compose.yaml up -d
   docker compose -f docker/compose.yaml logs accordance
   ```

2. Open your server’s HTTPS address and sign in with the account that should
   own it. Paste the one-time token from the logs into **Claim server** in the
   sidebar. Keep the token private. Verify sign-in, a message, an attachment,
   and a voice call with a second account.

### Storage and networking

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
| Storage | Largest upload, member and server quotas, behavior at quota, and signed-link lifetime |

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

### Update the server

After backing up, set the desired image tag and recreate the Accordance
container with its current volumes.

```sh
docker compose -f docker/compose.yaml pull accordance
docker compose -f docker/compose.yaml up -d accordance
docker compose -f docker/compose.yaml logs --tail=80 accordance
```

Verify a recent message, attachment, and call.

### Restore from a backup

Use the original image tag and extract the verified archive into fresh volumes under a separate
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
cargo clippy --locked --target wasm32-unknown-unknown -p app --no-default-features --features web
```

On Linux, CI also tests the patched Blitz renderer and the native AppImage
feature set. The live suites use a temporary loopback server per test,
generated accounts, synthetic audio and video, and silent playback.

```sh
cargo test --locked -p blitz-dom --lib
cargo clippy --locked -p app -p voice-engine --no-default-features --features app/native,app/vaapi --all-targets
cargo test --locked -p app -p voice-engine --no-default-features --features app/native,app/vaapi
cargo build --locked -p server
python3 tools/ci/live-tests.py
```

See the [release checklist](CHECKLIST.md) for live checks and the
[website guide](website/PLAN.md) to preview and package the static site.

## License

Copyright © 2026 Zazen9. You may redistribute and modify Accordance under the
[GNU General Public License, version 3 only](LICENSE) (`GPL-3.0-only`).
Accordance comes without warranty. Earlier MIT releases retain their original terms.
Third-party code, media, fonts and models retain their own terms. See
[LICSPLIT.md](LICSPLIT.md) for the license decisions, source locations and
open redistribution issues. In the client, open **Settings → About → Licenses and credits**.

- [Rust dependencies and source downloads](licenses/rust.txt) · [Server worker](licenses/worker.txt) · [Client signaling](crates/mediasoup-signaling/NOTICE)
- [WebRTC, codecs and Blitz](licenses/native/README.md) · [Fonts](crates/app/assets/fonts/) · [OpenMoji](crates/app/assets/openmoji/README.md)
- [Silero VAD](crates/speech-gate/SILERO-LICENSE) · [GigaEdge](crates/rustyedge-ultra/weights/LICENSE-GigaEdge.txt) · [nnnoiseless](licenses/nnnoiseless.txt)

Desktop builds use FFmpeg © the FFmpeg developers. The reviewed WebRTC archives
include LGPL 2.1 or later FFmpeg. The separate v0.2.5 Windows DLLs use LGPL 3 or
later. Both v0.2.5 Linux AppImages include GPL-enabled FFmpeg and a dependency
with GPLv2-only files. [Review the distribution issues](LICSPLIT.md#desktop-releases)
before redistributing these builds.

### mediasoup ISC License

Accordance uses mediasoup on the server. Its [ISC License](licenses/mediasoup.txt) applies to mediasoup.

Copyright © 2015, Iñaki Baz Castillo &lt;ibc@aliax.net&gt;, José Luis Millán &lt;jmillan@aliax.net&gt;

### NVIDIA Video Codec SDK

Linux AppImages built by GitHub Actions include NvCodec.
This software contains source code provided by NVIDIA Corporation.
The [NVIDIA notices](licenses/native/nvidia.txt) distinguish the three API
headers, copyright (c) 2010-2022 NVIDIA Corporation, from the SDK sample files,
copyright 2017-2022 NVIDIA Corporation. All rights reserved for the samples.
See the [SDK distribution terms and open questions](LICSPLIT.md#nvidia).

The [Linux AppImage workflow](.github/workflows/linux-appimage.yml) fetches
the private sources automatically for both x64 and ARM64. A manual branch
run uploads the images and checksums as Actions artifacts. A `v*` tag also
attaches them to the matching release. Select `verify_only` to test without
uploading. The separate Protected NvCodec check is optional. Windows uses
FFmpeg NVENC for screen sharing. The Docker server and browser client do
not build the SDK.

An ordinary Cargo build omits the private WebRTC codecs. Linux VA-API and
FFmpeg NVENC work independently. For an authorized local Linux build, install the CUDA headers, set `CUDA_HOME` if the toolkit is
outside `/usr/local/cuda`, and authenticate Git for read access to
`Zazen9/Accordance-NvCodec`. Run from the Accordance root.

```sh
tools/with-nvcodec.sh cargo build --locked -p app --no-default-features --features native,vaapi
```

The wrapper fetches a pinned commit into the user cache. To use an authorized
local mirror, set `ACCORDANCE_NVCODEC_REPO=../Accordance-NvCodec` before the
first fetch. Keep SDK sources, compiler logs and build caches private.
