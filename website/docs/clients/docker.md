# Run or update the Docker server

The Docker image includes the server and web client. Start with the [fresh installation guide](docs.html?page=setup%2Findex.md) if this is your first deployment.

## Back up both volumes

Before updating the server, record the exact image tag you are running. A full backup needs both volumes: **Appdata** contains the SQLite database and `config.ini`, and **Storage** contains attachments, avatars, emojis, and other uploaded files.

From the folder that holds `docker/`, stop Accordance and create a dated, gzip-compressed archive. Keep the container stopped until the archive passes verification.

```sh
(
  set -eu
  umask 077
  archive="accordance-backup-$(date -u +%Y%m%dT%H%M%SZ)-$$.tar.gz"
  partial="$archive.partial"
  trap 'rm -f "$partial"' EXIT

  docker compose -f docker/compose.yaml stop accordance
  docker compose -f docker/compose.yaml run --rm --no-deps -T --entrypoint tar accordance \
    -czf - -C / home/bun/.config/accordance storage > "$partial"
  gzip -t "$partial"
  tar -tzf "$partial" >/dev/null
  mv "$partial" "$archive"
  printf 'Saved %s\n' "$archive"
  docker compose -f docker/compose.yaml start accordance
)
```

If backup or verification fails, the container stays stopped. Resolve the error and rerun the backup before upgrading. Keep a private copy of the archive off the server alongside the image tag. The archive contains private messages, account data, and server secrets.

## Automatic database snapshots

When `backupDatabase` is enabled, Accordance creates a fresh snapshot before applying pending database migrations. It checks the snapshot's SQLite integrity and publishes the completed file in the Appdata `backups/` directory. A failed snapshot stops the upgrade. Files ending in `.partial` are incomplete snapshots and can be removed while the server is stopped.

These snapshots are uncompressed `.sqlite` files. They contain the database only. Use the full archive above to recover the database, configuration and uploaded files together.

## Pull and restart

Set the desired image tag for the Accordance service in your Compose file, then run:

```sh
docker compose -f docker/compose.yaml pull accordance
docker compose -f docker/compose.yaml up -d accordance
docker compose -f docker/compose.yaml logs --tail=80 accordance
```

Reuse your existing volumes. After restart, sign in and check a recent message, a file attachment, and a voice call. Keep the previous image tag and its backup together.

## Rehearse a restore or roll back

Use the image tag recorded with the archive. Restore into fresh volumes so the active data remains available. For a rehearsal, use a separate host or change the test ports and hostname to avoid collisions. For a rollback on the same host, stop the current deployment and back up its latest data first. The recovered server starts from the time of the archive.

In a copy of the Compose configuration, set the recorded image tag. Use a new project name that has never had volumes attached. Keep the volume definitions from the supplied Compose file so the project name creates separate volumes. Run these commands from the recovery copy, with the archive accessible at the path you set:

```sh
(
  set -eu
  archive="/path/to/accordance-backup-YYYYMMDDTHHMMSSZ-PID.tar.gz"
  recovery_project="accordance-recovery"
  gzip -t "$archive"
  tar -tzf "$archive" >/dev/null
  docker compose -p "$recovery_project" -f docker/compose.yaml run --rm --no-deps -T \
    --entrypoint tar accordance -xzf - -C / < "$archive"
  docker compose -p "$recovery_project" -f docker/compose.yaml up -d
)
```

Sign in and open an older message and an attachment to verify the restore. If extraction fails, fix the cause and retry with another fresh project name.

## Unraid

On Unraid, use the [Accordance template](https://github.com/Zazen9/Accordance/blob/main/templates/accordance.xml). Keep the same Appdata and Storage mappings for a routine image update.

For a backup, stop the container, record its image tag, and copy both mapped folders. The folder copies are uncompressed unless you archive them separately. For a restore, copy the backup into fresh directories, set the corresponding Appdata and Storage mappings on the recovery container, and start the recorded image tag. Leave your current directories available until you have checked sign-in, an older message, and an attachment.
