# Install Accordance on TrueNAS SCALE

Use the [Accordance app YAML](../docker/truenas.yaml) with **Install via YAML**
on a Docker-based TrueNAS SCALE release (24.10 or newer). The app uses the
published Accordance server image, which also serves the browser client.
[TrueNAS Custom App instructions](https://apps.truenas.com/managing-apps/installing-custom-apps/)

1. Select an Apps pool in TrueNAS. Create two datasets, such as
   `tank/accordance/appdata` for the database and configuration and
   `tank/accordance/storage` for uploads, avatars and other media.
2. In the YAML, change both `/mnt/tank/…` paths to your datasets. The example
   uses UID and GID `568` (`apps`). Change `PUID` and `PGID` if you use a
   different account, and ensure it can write to both datasets.
3. Replace `chat.example.com` in `ACCORDANCE_WEBRTC_ANNOUNCED_ADDRESS` with the
   hostname that clients reach on the NAS's media port. Keep `40000` on both
   TCP and UDP through any firewall or router. If LAN clients cannot reach the
   public media address, set `ACCORDANCE_WEBRTC_INTERNAL_ANNOUNCED_ADDRESS`
   to the NAS's reachable LAN address.
4. Configure your [HTTPS reverse proxy](REVERSE_PROXY.md) for the web client
   and WebSockets. The YAML binds the HTTP upstream to `127.0.0.1:4991` on the
   NAS. A proxy running on another host or in a separate bridge-networked
   container cannot reach that loopback address. For that setup, replace
   `127.0.0.1` in the port mapping with the NAS's LAN IP, point the proxy at
   that address, and restrict access to port `4991` to the proxy. Set
   `ACCORDANCE_TRUSTED_PROXIES` to the proxy address as seen by Accordance.
   Forward the media port directly and keep `4991` off the public network.
5. Go to **Apps → Discover Apps → ⋮ → Install via YAML**, name the app
   `accordance`, and paste the edited YAML into **Custom Config**. Save and
   wait for the app to become healthy. The image includes its own health check.
6. Open your HTTPS address and create an account. Read the one-time claim
   token privately from the app log and paste it into **Claim server**.

## Updates and migration

Keep the same two dataset mounts when updating. Snapshot or back up both
before replacing the container. The YAML uses `latest`; use a version tag in
the `image` line if you want to choose when to upgrade.

For an Unraid migration, stop the old server before copying the contents of
both its Appdata and Storage folders into the corresponding TrueNAS datasets.
Keep the `public` directory inside the Storage dataset so database records can
still find their uploads. If the old server kept uploads inside Appdata,
copy its `public` directory into the new Storage dataset before starting.
