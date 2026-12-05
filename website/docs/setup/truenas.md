# Install Accordance on TrueNAS SCALE

On Docker-based TrueNAS SCALE releases (24.10 or newer), deploy Accordance using **Install via YAML**. The same container serves the web client and accepts desktop connections.

- [Download the Accordance YAML](https://raw.githubusercontent.com/Zazen9/Accordance/main/docker/truenas.yaml)
- [TrueNAS Custom App instructions](https://apps.truenas.com/managing-apps/installing-custom-apps/)

## Prepare storage and networking

1. Select an Apps pool. Create two datasets, such as `tank/accordance/appdata` and `tank/accordance/storage`. Replace both example `/mnt/tank/…` host paths in the YAML with your actual dataset paths. The datasets must already exist.
2. The example runs with `PUID: "568"` and `PGID: "568"`. Grant that account write access to both datasets, or set the IDs for the account which owns them.
3. Set `ACCORDANCE_WEBRTC_ANNOUNCED_ADDRESS` to the hostname clients use to reach the NAS on the media port. Use a hostname without a scheme or port. Use `ACCORDANCE_WEBRTC_INTERNAL_ANNOUNCED_ADDRESS` for a reachable LAN address when LAN clients cannot use the public address. Forward `40000` over both TCP and UDP for remote calls.
4. Configure your reverse proxy for HTTPS and WebSockets. The default port binding, `127.0.0.1:4991`, is reachable only from the NAS itself. If your proxy cannot reach that loopback address, bind the HTTP port to the NAS’s LAN IP, restrict access to the proxy, and set `ACCORDANCE_TRUSTED_PROXIES` to the proxy address or range as seen by Accordance. See the [reverse proxy guide](https://github.com/Zazen9/Accordance/blob/main/docs/REVERSE_PROXY.md).

| Dataset | Container path | Contents |
| --- | --- | --- |
| Appdata | `/home/bun/.config/accordance` | SQLite, `config.ini`, and pre-migration database snapshots |
| Storage | `/storage` | Attachments, avatars, emojis, and other uploaded files |

## Install and claim ownership

1. In **Apps → Discover Apps**, open the overflow menu and choose **Install via YAML**.
2. Name the app `accordance`. Paste the edited YAML into **Custom Config**, save, and wait for the application to start. If it fails to start, inspect the app log and check the dataset paths, permissions, and port bindings.
3. Open the server’s HTTPS address. In the app logs, privately copy the one-time setup token. Sign in with the intended owner account and paste the token into **Claim server**.
4. Test with a second account. Send a message, open an attachment, and join a voice call. For public deployments, repeat the call from outside your LAN.

## Update, restore, or migrate from Unraid

Record the deployed image tag. Stop the app and snapshot or back up both datasets before upgrading. Edit the app YAML to choose the target image tag and redeploy with the same dataset mounts. Verify sign-in, older messages, uploads, and a call after restart. For a restore, recover both datasets into fresh locations and use the recorded image tag.

To migrate from Unraid, stop the original container and copy the contents of Appdata and Storage into their corresponding datasets. Preserve the `public` directory within Storage, since it holds the uploaded files. If your old deployment kept uploads inside Appdata, copy its `public` directory into Storage. Set the TrueNAS dataset permissions, start with the old image version, and verify recovery before upgrading or retiring the old server.

See [backup and restore](docs.html?page=clients%2Fdocker.md) for more on full backups versus database snapshots.
