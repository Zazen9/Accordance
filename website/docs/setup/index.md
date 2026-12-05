# Set up an Accordance server

Use Docker Compose for a fresh installation. Accordance serves its web client at the root of your server's HTTPS address.

For NAS deployments, use the [Unraid template guide](docs.html?page=setup%2Funraid.md) or [TrueNAS SCALE YAML guide](docs.html?page=setup%2Ftruenas.md).

## Before you start

- Install Docker and the Compose plugin.
- Point a domain at the Docker host. The example uses Caddy for HTTPS and WebSockets.
- Open TCP ports 80 and 443 for Caddy. Open TCP and UDP port 40000 for voice and screen sharing. Keep Accordance's internal HTTP port 4991 behind the reverse proxy.

## Start the server

Download the source for the release and open `docker/compose.yaml` and `docker/Caddyfile`. Replace `chat.example.com` in both files with your domain. In Compose, set the image to the published version tag or `zazen9/accordance:latest` for the latest tagged release. The test image uses `zazen9/accordance:rust-server-dev`.

From the source directory, run:

```sh
docker compose -f docker/compose.yaml up -d
docker compose -f docker/compose.yaml logs accordance
```

## Claim ownership

Open your server's HTTPS address and sign in. On the first start, the container logs contain a private setup token. Paste it into **Claim server** in the web client. Server Settings opens after a successful claim.

Restart the container and verify that the same account still has access to Server Settings. Then test chat, voice and screen sharing with a second account.

See the [release README](https://github.com/Zazen9/Accordance#run-a-server-with-docker) for the deployment checklist, the [reverse proxy guide](https://github.com/Zazen9/Accordance/blob/main/docs/REVERSE_PROXY.md) for other proxies, or the [Unraid template](https://github.com/Zazen9/Accordance/blob/main/templates/accordance.xml) for Unraid.
