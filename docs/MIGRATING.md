# Moving from the TypeScript server to the Rust server

The Rust server (`zazen9/accordance-rs`) is a drop-in replacement for the TypeScript
Accordance server image. Back up your data folder first, then point the container at
the new image with the same volume.

## What stays the same

- **Data**: the same SQLite database and migrations, uploads and data path
  (`/home/bun/.config/accordance`). An existing data folder opens unchanged, and a
  folder the Rust server has used still opens under the TypeScript server.
- **Container**: UID 1000 by default, `PUID`/`PGID` remapping or running as non-root,
  HTTP on 4991, WebRTC on 40000 (UDP and TCP), and a built-in health check.
- **Configuration**: `config.ini` in the data folder and the `ACCORDANCE_*`
  environment variables, with the same keys.
- **Accounts and sign-in**: existing passwords and tokens keep working; signed-in apps
  stay signed in.

## What changes

### You must set

- **The server's DNS name for voice**: `webRtc.announcedAddress` in `config.ini`, or
  `ACCORDANCE_WEBRTC_ANNOUNCED_ADDRESS`, for example `chat.example.com`. The
  TypeScript server looked your public IP up from outside services when this was
  empty; the Rust server contacts no outside service, so without it calls only work
  on the server's own machine. Apps look the name up themselves, so dynamic DNS keeps
  working when your IP changes.
- **HTTPS through a reverse proxy** for anyone on the internet. Plain HTTP is accepted
  only from the server's own machine and network (including Tailscale); from public
  addresses it is refused. See [REVERSE_PROXY.md](REVERSE_PROXY.md).

### Different behaviour

- **Web interface**: `/` serves the Rust web client, not the React client. It covers
  sign-in, chat, DMs, voice and screen sharing, but has no admin screens yet (roles,
  emojis, invites, moderation, server settings).
- **Server settings in `config.ini`**: the admin settings now also live in
  `config.ini`, in `[settings]` and `[storage]`, added at the first start with your
  current values. Edit them there (applied within seconds) or in the admin panel
  (written back to the file). The join password stays out of the file.
- **New `config.ini` files are commented**, explaining every key. An existing file is
  kept; only the two new sections are added to it.
- **Login rate limit**: 9 attempts a minute by default (was 5). A value saved in the
  admin panel still applies.
- **Sign-in history**: records the operating system and device, but no location (the
  TypeScript server asked an outside service for it).

### Not available

- **Plugins**: not supported yet. The `enablePlugins` setting is stored but nothing
  runs. Servers that rely on plugins should stay on the TypeScript server for now.
- **Single sign-on (OIDC)**: removed. Accounts sign in with a password or an invite.
- **Server metrics** (`others.getMetrics`): not collected yet.
- **Self-update**: none; update by pulling a new image.

## Steps

1. Stop the old container and back up the data folder.
2. Set the DNS name (`ACCORDANCE_WEBRTC_ANNOUNCED_ADDRESS`) and make sure your reverse
   proxy forwards HTTPS and WebSockets to port 4991 (see REVERSE_PROXY.md).
3. Start `zazen9/accordance-rs` with the same volume and ports.
4. Check the logs for the startup warnings, sign in from an app, and join a call.

To go back, start the old image on the same volume.
