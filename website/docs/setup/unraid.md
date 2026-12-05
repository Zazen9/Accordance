# Install Accordance on Unraid

Use the Accordance Docker template to run the server and the included web client. Enable Docker in Unraid and decide which shares should hold the database and uploaded files before creating the container.

- [Accordance XML template](https://github.com/Zazen9/Accordance/blob/main/templates/accordance.xml)
- [Unraid container management](https://docs.unraid.net/go/docker-management/)

## Load the template

From the Unraid terminal, download the XML into the Docker user templates directory. The command keeps an existing template with the same filename.

```sh
(
    set -eu
    dir=/boot/config/plugins/dockerMan/templates-user
    mkdir -p "$dir"
    tmp=$(mktemp "$dir/.accordance.XXXXXX")
    trap 'rm -f "$tmp"' EXIT
    curl -fLsS https://raw.githubusercontent.com/Zazen9/Accordance/main/templates/accordance.xml -o "$tmp"
    cp -n "$tmp" "$dir/my-accordance.xml"
)
```

In the WebGUI, open **Docker → Add Container** and select the saved **Accordance** template. Review these fields before applying the template.

| Field | What to set |
| --- | --- |
| Repository | `zazen9/accordance:latest` or a published version tag you want to pin. |
| Appdata | Defaults to `/mnt/user/appdata/accordance`, mapped to `/home/bun/.config/accordance`. Holds the database, configuration and database snapshots. |
| Storage | Defaults to `/mnt/user/appdata/accordance-storage`, mapped to `/storage`. Holds attachments, avatars, emojis, and other uploads. |
| Server DNS name | Enter the hostname clients use to reach WebRTC, without a scheme or port. Use the NAS’s LAN IP for a LAN-only deployment. |
| Web UI | The host HTTP port starts at `4991`. Point your reverse proxy at this port and keep it off the public internet. |
| WebRTC TCP and UDP | Both mappings use `40000`. If you change the media port, keep the host and container ports aligned and update Accordance’s WebRTC port setting. |
| PUID and PGID | Defaults to Unraid’s `99:100`. The configured account needs write access to both host folders. |

Leave **Storage path in the container** at `/storage` when using the supplied mount. If LAN clients cannot reach the public hostname, set **WebRTC Internal Announced Address** to the reachable Unraid LAN address.

## Connect and claim ownership

Configure your HTTPS reverse proxy to forward WebSocket upgrades to the Web UI port. Forward `40000/tcp` and `40000/udp` directly to Unraid for remote voice and screen sharing. See the [reverse proxy guide](https://github.com/Zazen9/Accordance/blob/main/docs/REVERSE_PROXY.md).

Apply the template. Open the container logs privately and copy the one-time setup token. Open the server’s HTTPS address, sign in with the intended owner account, and enter the token in **Claim server**. With a second account, test chat, an attachment, and a call. For public deployments, also test from outside your LAN.

## Update or restore

1. Record the current image tag. Stop Accordance and copy both mapped host folders to backup storage. Keep the copy private.
2. Keep the existing Appdata and Storage mappings. Use Unraid’s Docker update action for a tracked tag, or edit **Repository** to pick a specific published version.
3. After the container restarts, check sign-in, an older message, an older attachment, and a voice call.

For recovery, copy both backups into fresh host folders, map them on the recovery container, and start it with the image tag recorded with the backup. If testing alongside the original, choose a different host or avoid port conflicts. Retain the original folders until you verify recovery. See [backup and restore](docs.html?page=clients%2Fdocker.md).
