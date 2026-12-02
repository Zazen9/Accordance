# Manage your server

## Claim a new server

Start with an empty data volume. Open the web client on your server's HTTPS address and sign in with the account you want to make the owner. Copy the one-time setup token from the container's first-start logs. Paste it into **Claim server**.

On success, Server Settings opens and the claim form disappears. The server retires the token after the first claim. Store the data volume persistently so ownership survives container replacement.

## Organize channels and access

Start with a text channel and a voice channel. In **Server Settings › Channels**, you can rename channels, group them into categories, and make a channel private. Use the permissions editor on a private channel to choose which members and roles can access it.

In **Roles**, give members only the server permissions they need. Use **Invites** to create a link with an optional expiration, use limit, and assigned role. Copy the full link when sharing it so the recipient can open it and sign in.

## Manage members and storage

- **Moderation** lists members and their sessions. Use session disconnect to close a specific connection, or use the member-level actions to kick, ban, or remove the account.
- **Storage** controls upload sizes, quotas, and signed links. If uploads fail for one member, check the server limits and any quota applied to their role.
- **Overview** controls the server name, sign-ups, direct messages, and other server-wide settings.

For network and storage paths, see [Configuration](docs.html?page=setup%2Fconfig.md). For common problems, see [Troubleshooting](docs.html?page=faq%2Findex.md).
