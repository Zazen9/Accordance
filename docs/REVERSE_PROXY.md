# Running Accordance behind a reverse proxy

Every connection to an Accordance server is encrypted. The server itself speaks plain
HTTP; a reverse proxy in front of it (Caddy, nginx, Traefik) provides HTTPS and secure
WebSockets. Voice and video do not go through the proxy: they use their own port and
are already encrypted (DTLS-SRTP).

```
clients ──HTTPS / WSS──▶ reverse proxy ──HTTP──▶ Accordance :4991
clients ──────── voice and video (UDP/TCP, DTLS-SRTP) ─────▶ Accordance :40000
```

## What the server enforces

- A request counts as secure when it comes from an address in `trustedProxies[]` (in
  `config.ini`) and that proxy reports `X-Forwarded-Proto: https` (or `Forwarded:
  proto=https`). Secure responses carry `Strict-Transport-Security`.
- Plain HTTP is accepted from the server's own machine and network: loopback, private
  ranges (10/8, 172.16/12, 192.168/16, fc00::/7), link-local, and 100.64/10
  (Tailscale and other carrier-grade NAT).
- Plain HTTP from a public address is refused with 403, whether it arrives directly or
  through a proxy that received it over HTTP. `allowInsecureHttp=true` in `[server]`
  turns this off; don't.
- `/healthz` answers either way, for uptime checks.

The Accordance apps refuse `http://` addresses on the internet, and show a warning when
you connect to an `http://` server on your own network.

## Caddy (recommended)

Caddy gets and renews a certificate automatically. `docker/compose.yaml` and
`docker/Caddyfile` run the server and Caddy together:

1. Point your domain's DNS at the machine, and open ports 80, 443 (TCP and UDP) and
   40000 (UDP and TCP).
2. Put your domain in `docker/Caddyfile` and in `ACCORDANCE_WEBRTC_ANNOUNCED_ADDRESS`
   in `docker/compose.yaml`, in place of `chat.example.com`.
3. `docker compose -f docker/compose.yaml up -d`
4. Connect the apps to `https://your.domain`.

Caddy reaches the server over the compose network (172.16.0.0/12), which the default
`trustedProxies[]` already includes.

## nginx

```nginx
server {
    listen 443 ssl;
    http2 on;
    server_name chat.example.com;

    ssl_certificate     /etc/letsencrypt/live/chat.example.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/chat.example.com/privkey.pem;

    # uploads: at least the server's largest upload (admin panel, Storage)
    client_max_body_size 2g;

    location / {
        proxy_pass http://127.0.0.1:4991;
        proxy_http_version 1.1;

        # the live connection is a WebSocket
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection "upgrade";
        proxy_read_timeout 1h;
        proxy_send_timeout 1h;

        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;

        # stream uploads instead of buffering them on disk first
        proxy_request_buffering off;
    }
}

server {
    listen 80;
    server_name chat.example.com;
    return 301 https://$host$request_uri;
}
```

If nginx runs on another machine, add its address to `trustedProxies[]`.

## Checklist

- The proxy's address is in `trustedProxies[]` and only proxies are listed there.
- The proxy sends `X-Forwarded-For` and `X-Forwarded-Proto`.
- WebSocket upgrade is allowed on `/`, with a long read timeout.
- The upload size limit is at least the server's largest upload.
- Forward `/public/` and `/attachment-session` to the Accordance server,
  including `Cookie`, `Authorization`, `Set-Cookie`, and `Range`. Keep
  attachment responses out of proxy and CDN caches and purge older cached
  responses on upgrade. Production browser sign-in should set a `Secure`
  attachment cookie over HTTPS.
- Port 40000 (UDP and TCP) is published directly, and `webRtc.announcedAddress` (or
  `ACCORDANCE_WEBRTC_ANNOUNCED_ADDRESS`) is set to the server's DNS name. It is the only
  source of the media address: the server looks nothing up, and without it calls
  work on the server's own machine only. Clients resolve the name themselves, so
  dynamic DNS keeps calls working when a home IP changes.
- HTTP port 4991 is not published to the internet; only the proxy should reach it.
