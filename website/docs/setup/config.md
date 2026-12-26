# Server configuration

Accordance creates `config.ini` in the data directory on first start. In the standard container, that directory is `/home/bun/.config/accordance`. Changes to networking under `[server]` and `[webRtc]` take effect after restarting the server. The corresponding `ACCORDANCE_*` environment variables override file values.

## Web and reverse proxy

- `server.port` defaults to `4991`. Point the reverse proxy to this internal HTTP port. The proxy terminates HTTPS and forwards WebSocket upgrades.
- `server.trustedProxies[]` lists the addresses or CIDR ranges trusted to report the client IP and original scheme. To set the list in the environment, use comma-separated addresses or ranges in `ACCORDANCE_TRUSTED_PROXIES`.
- Leave `server.allowInsecureHttp` set to `false` for public deployments. Keep port `4991` off the public internet.

## Calls and screen sharing

- `webRtc.port` defaults to `40000`. Publish and forward the same port over both TCP and UDP. Media connects directly on this port.
- Set `webRtc.announcedAddress` or `ACCORDANCE_WEBRTC_ANNOUNCED_ADDRESS` to the hostname clients use to reach the media port. Enter the hostname by itself, without a URL scheme or port.
- If LAN clients cannot reach the public media address, set `webRtc.internalAnnouncedAddress` or `ACCORDANCE_WEBRTC_INTERNAL_ANNOUNCED_ADDRESS` to a reachable LAN address.

## Persistent data

Keep the data volume when replacing a container. It holds the database and configuration. If the Compose file uses `ACCORDANCE_STORAGE_PATH` for a separate uploads volume, back up that volume with the data volume and reuse both for upgrades.

## Live settings in v0.2.5

The server watches `[settings]` and `[storage]` for edits. If the panel saves a change but cannot write the file, the server logs a warning. Confirm important changes such as registration restrictions in the file and check the logs before restarting.

## Changes in development after v0.2.5

The following behavior applies to builds with the live configuration update. Check your server’s [release notes](https://github.com/Zazen9/Accordance/releases) before relying on it.

`config.ini` is the source of truth for the server options in `[settings]` and `[storage]`. On startup, the server reads those values and fills missing keys from the current database settings when the file is writable. The join password stays out of the file.

Opening Server Settings reads the latest configuration. Saving changes updates the file and applies the resulting settings before the server confirms the save. Direct edits are picked up within three seconds. Use one entry per setting, with either `key=value` or `key: value`. For example, `allowNewUsers=false` requires an invitation for new accounts.

For troubleshooting, enable **Show share diagnostics** in **Server Settings → Overview** or set `showShareDiagnostics=true` under `[settings]`. Everyone in voice chats on updated clients can then open **Share diagnostics**. Reports stay local unless someone copies and shares them. The setting defaults to `false`. Turning it off closes open reports and hides the button without interrupting the call.

If the file is unreadable or malformed, or a supported setting is invalid or appears twice, startup fails. During a live edit the server keeps its last valid settings until you fix the file. If an older version left two entries for the same option, keep only the value you intend to use.

Mount the data directory as a writable volume. The server saves changes by replacing `config.ini` with a temporary file from the same directory. It can read a symbolic link or a read-only file, but the panel cannot replace either. Mounting just the file can also prevent replacement. Avoid editing the same setting from the file and panel simultaneously.

See the [reverse proxy examples](https://github.com/Zazen9/Accordance/blob/main/docs/REVERSE_PROXY.md) and [Docker deployment notes](docs.html?page=clients%2Fdocker.md).
