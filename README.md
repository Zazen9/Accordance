# Accordance

Accordance is a self-hosted chat and voice server with text channels, direct messages,
file attachments, and screen sharing. The Rust server ships as a Docker image and serves
the web client at `/`. Desktop clients connect to the same server.

## Linux desktop AppImage

Download the AppImage for your architecture from GitHub Releases, or use the
**Linux AppImage** workflow artifacts for development builds. To publish both
architectures and their checksums, run **Linux AppImage** in GitHub Actions and
select a `v*` tag under **Use workflow from**. Use a tag on a commit containing
the release workflow.
Make `accordance-linux-x64.AppImage` or `accordance-linux-arm64.AppImage` executable
and run it.

On Wayland, use your desktop's AppImage integration if available so it can
find the bundled launcher and icon. To register them manually, place the
AppImage where you want to keep it, open a shell in that directory, and run
the following commands in Bash. They use `desktop-file-install` and
`xdg-icon-resource`, provided by `desktop-file-utils` and `xdg-utils`.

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

Open Accordance from the application menu. The desktop environment decides
whether to show the icon in the title bar.

## Install with Docker Compose

You’ll need Docker with the Compose plugin, a domain that points to your Docker host,
and access to its firewall or router. The example runs Caddy for HTTPS and WebSockets.

1. Download or check out the source for the release. From its root, open
   [docker/compose.yaml](docker/compose.yaml) and [docker/Caddyfile](docker/Caddyfile).
2. Set the Accordance image tag in Compose to the release version without the leading
   `v`, or use `zazen9/accordance:latest` for the current tagged release. The
   example Compose file defaults to `rust-server-dev` for development.
3. Replace `chat.example.com` in both files with your domain. Open TCP ports
   `80` and `443` for Caddy and TCP and UDP port `40000` for voice and screen
   sharing. UDP `443` enables HTTP/3. Keep the internal HTTP port `4991` behind
   the proxy.
4. Start the containers:

   ```sh
   docker compose -f docker/compose.yaml up -d
   docker compose -f docker/compose.yaml logs accordance
   ```

5. Open `https://your-domain` and sign in. On an empty volume, Accordance initializes
   the database and writes a one-time setup message with the server claim token to the
   container logs. Keep the token private.
6. Once signed in on the main web page, paste the token into **Claim server** in
   the left sidebar and submit. The app opens
   Server Settings for the new owner. The form disappears after the first claim, and
   the setup token can no longer claim ownership.

For other reverse proxies and network layouts, see the [reverse proxy guide](docs/REVERSE_PROXY.md).
For Unraid, see the [container template](templates/accordance.xml).

## Back up, update and restore

See [Run or update the Docker server](website/docs/clients/docker.md). Back up the data
and uploads together before every update.

## Verify a fresh installation

- Start with empty volumes. Claim the server with the first account, restart the
  containers, and verify that the same account still has access to server settings.
- Sign in from the web and desktop apps over HTTPS. Send a message from one app and
  verify it appears in the other.
- Join a call from both apps using the server’s public DNS name. Check audio in both
  directions and confirm that a screen share appears in the receiving app.
- Change the server name in Settings and check that the server writes it to
  `config.ini`. Edit the name in `config.ini` and verify the change reaches the apps.

## Release scope

The first Rust release focuses on built-in features. Third-party plugins, server
metrics, and in-app server update checks are deferred. Update a Docker deployment by
selecting the new image tag, pulling it, and starting Compose again.

## Project website

The static site and documentation are in [website/](website/). Run **Package
Website** in GitHub Actions to export a ZIP for your static host. Version tags
also attach the ZIP to the corresponding GitHub Release. See
[preview and publishing instructions](website/PLAN.md#preview-and-publish).
