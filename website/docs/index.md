# Accordance documentation

Accordance is a self-hosted server for text channels, direct messages, voice calls, and screen sharing. The Rust server includes the web client. Linux and Windows desktop clients connect to the same servers.

## If you’re joining a server

Ask the administrator for its HTTPS address or an invite link. Open it in your browser and sign in. If you received an invite, open the full link before signing in so the server sees the invitation.

- [Use the web client and compare desktop features](docs.html?page=web%2Findex.md)
- [Install the Linux or Windows desktop client](docs.html?page=clients%2Findex.md)
- [Set up your microphone and share sound](docs.html?page=web%2Fbrowser-support.md)
- [Get help with sign-in or calls](docs.html?page=faq%2Findex.md)

## If you’re hosting a server

Start with a fresh Docker installation. Put a reverse proxy in front of the web service for HTTPS, and publish the media port directly for calls and screen sharing.

- [Set up an Accordance server](docs.html?page=setup%2Findex.md)
- [Install on Unraid](docs.html?page=setup%2Funraid.md)
- [Install on TrueNAS SCALE](docs.html?page=setup%2Ftruenas.md)
- [Configure networking and storage](docs.html?page=setup%2Fconfig.md)
- [Manage your server](docs.html?page=setup%2Fadmin.md)
- [Back up, update, or restore Docker volumes](docs.html?page=clients%2Fdocker.md)

## What your server can see

HTTPS protects traffic between clients and the reverse proxy. Voice and screen sharing use DTLS-SRTP between each client and the media server. Your server handles messages and can access media while forwarding it. Keep server access and backups restricted to administrators you trust.
