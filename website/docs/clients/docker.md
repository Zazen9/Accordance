# Run or update the Docker server

The Docker image includes the server and web client. Start with the [fresh installation guide](docs.html?page=setup%2Findex.md) if this is your first deployment.

## Back up

Back up before every update. A backup holds the database, `config.ini` and uploaded files.

Note the image tag you are running. Then, from the folder that holds `docker/`, stop the server and copy its data:

```sh
docker compose -f docker/compose.yaml stop accordance
docker compose -f docker/compose.yaml run --rm --no-deps --entrypoint tar -v "$PWD:/backup" accordance -czf /backup/accordance-backup.tar.gz -C / home/bun/.config/accordance storage
docker compose -f docker/compose.yaml start accordance
```

The server must be stopped, or the copy may be damaged. Keep the file private: it holds passwords, messages and secret keys. Each backup replaces the last one, so move old ones elsewhere first.

## Pull and restart

Set the desired image tag for the Accordance service in your Compose file, then run:

```sh
docker compose -f docker/compose.yaml pull accordance
docker compose -f docker/compose.yaml up -d accordance
docker compose -f docker/compose.yaml logs --tail=80 accordance
```

Reuse your existing volumes. After restart, sign in and check a recent message, a file attachment, and a voice call. Keep the old image tag with its backup. You need both to go back.

## Restore or go back

To undo an update, set the old image tag in the Compose file first. An older server may not work with a database that a newer one has updated, so restore the backup too.

**This deletes everything saved since the backup.** Make a separate copy of the current data first if you may want it.

```sh
docker compose -f docker/compose.yaml stop accordance
docker compose -f docker/compose.yaml run --rm --no-deps --entrypoint sh -v "$PWD:/backup" accordance -ec 'tar -tzf /backup/accordance-backup.tar.gz >/dev/null; find /home/bun/.config/accordance /storage -mindepth 1 -delete; tar -xzf /backup/accordance-backup.tar.gz -C /'
docker compose -f docker/compose.yaml up -d accordance
```

The command checks that the backup can be read before it deletes anything. Afterwards, sign in and check an old message and an attachment.

## Unraid

On Unraid, use the [Accordance template](https://github.com/Zazen9/accordance-rs/blob/main/templates/accordance.xml). Keep the same appdata and storage mappings when replacing the container.

To back up on Unraid, stop the container and copy both the Appdata and Storage folders. To restore, stop it and put both copies back.
