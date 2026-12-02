# Run or update the Docker server

The Docker image includes the server and web client. Start with the [fresh installation guide](docs.html?page=setup%2Findex.md) if this is your first deployment.

## Before updating

Record the image tag you are running. Back up the persistent data volume and any separate uploads volume together. Stop the application during a file-level backup to avoid copying the SQLite database and uploads mid-write.

## Pull and restart

Set the desired image tag for the Accordance service in your Compose file, then run:

```sh
docker compose -f docker/compose.yaml pull accordance
docker compose -f docker/compose.yaml up -d accordance
docker compose -f docker/compose.yaml logs --tail=80 accordance
```

Reuse your existing volumes. After restart, sign in and check a recent message, a file attachment, and a voice call. Keep the previous image tag and the pre-update backup together in case a rollback needs both.

On Unraid, use the [Accordance template](https://github.com/Zazen9/accordance-rs/blob/main/templates/accordance.xml). Keep the same appdata and storage mappings when replacing the container.
