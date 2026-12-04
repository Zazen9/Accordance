# Accordance Rust handover

December 3, 2026. The local x64 AppImage contains the chat spacing fix and opened on Plasma XWayland. Permanent account deletion is implemented and tested on disposable server data. Both changes are in the working tree and still need release and deployment verification. [Project plan](PLAN.md)

## Resume from this checkout

The local AppImage checksum was reconfirmed and KWin acknowledged a native
Wayland window with `DISPLAY` unset. The active-window capture selected a
different Accordance window, so the Wayland spacing check is still open.
The candidate server purged a legacy account, its message and its stored
file at startup on a copied disposable database and storage fixture.
Both unrelated fixture accounts remained. The Unraid volume check and
two-client UI check remain open. GitHub SSH access returned
`Permission denied (publickey)`.

1. Launch the local x64 AppImage below and confirm a channel with one message has normal top padding. Record the tag or hash of the Linux build that showed the gap. The packaged XWayland check passed, while the installed build reported by the user and native Wayland remain unverified.
2. Test the server upgrade with copied Unraid database and upload volumes. Check that the legacy placeholder and its content disappear. Delete a disposable account while a second client is viewing shared chat or its DM. Verify that both desktop and web remove the account and its content from the open view.
3. Review and commit the intended changes before tagging. For release assets, run **Linux AppImage** from a new tag containing the icon fix, the chat fix, and the release-upload workflow. A rerun of an old workflow uses the old commit. Confirm both architecture jobs pass and verify the release checksums. [Linux AppImage workflow](../.github/workflows/linux-appimage.yml)

The checked-out branch is `linux` at `f11d014`, also the local tracking ref for `origin/linux`. The local tracking ref for `origin/main` is `7500666` and contains the tray icon fix `79fbc9c`. `f11d014` requires expiring signatures for message attachments. The working tree also contains the 60-second WebSocket sign-in deadline, client changes for live account removal, and plan updates. The new `crates/server/src/db/account_deletion.rs` file is untracked and belongs with the account deletion changes.

## Linux chat spacing

Blitz counted Dioxus comment placeholders in the timeline's flex gap. The stylesheet now applies spacing between adjacent elements. The headless Blitz check reduced top padding from 156 to 24 CSS pixels and measured 22 CSS pixels between message elements. A fresh x64 AppImage built with the workflow's pinned Dioxus CLI and runtime opened with its window icon on CachyOS and Plasma XWayland. In the packaged chat screenshot, the first message avatar began 36 physical pixels below the header divider. The OCR script initially flagged a 305 px gap because it measured the second message, after the date separator. The first message position was verified from the saved capture. [Timeline styles](../crates/app/assets/main.css)

- Local artifact on this machine: `/tmp/accordance-account-fix-package/accordance_0.1.0_x86_64.AppImage`
- SHA-256: `7427d388bc7d0c9619a471700e7b0daad4b814695a5f9a7b876ac9570a042616`
- Disposable window capture: `/tmp/accordance-account-fix-gui.8ErFTk/window.png`

Use the release workflow to reproduce the package if the temporary files are gone. The prior CI compile error contained `../assets/icons/32x32.png` in `src/tray/linux.rs`. The fixed commit uses `../../assets/icons/32x32.png`.

## Permanent account deletion

Both server removal routes purge the account, authored messages, owned files, reactions, and its DM conversations. An old client can still send `wipe: false`, but the server applies the same purge. When a deleted message was a thread parent, replies by other members remain as standalone messages in shared channels. DM removal deletes the entire conversation. The Rust server purges the exact legacy `__deleted_user__` account at database initialization and, when that account exists, removes orphaned DM channels left behind by older removals. Existing backups retain whatever data they held at backup time. [Removal RPC](../crates/server/src/trpc/accounts.rs) · [Database purge](../crates/server/src/db/account_deletion.rs)

The database transaction removes access and records stored filenames for disk cleanup. The running server attempts the unlink promptly and retries failed removals. The client removes the account from Server members and Moderation, hides the legacy placeholder in DM navigation, and handles the deletion event for open chat. [Storage cleanup](../crates/server/src/jobs.rs) · [Client member handling](../crates/app/src/server.rs)

All 45 server tests passed with loopback sockets available. A disposable API check confirmed that a regular member was denied, an administrator's legacy `wipe: false` request purged the account and its DM, the owned file was unlinked, and no placeholder was created. The focused database tests also covered startup cleanup, retaining another member's message and file, and retrying a failed unlink. Local native and WASM checks passed. Live two-client UI behavior and an Unraid upgrade remain to be checked.

```sh
cargo test --locked -p server --bin accordance-server
cargo check --locked -p app --bin accordance --no-default-features --features native
cargo check --locked -p app --bin accordance --no-default-features --features web --target wasm32-unknown-unknown
git diff --check
```

## Deployment security

The reported topology uses NGINX HTTPS and WSS on 443 with the Accordance HTTP port 4991 private. NGINX Stream forwards TCP and UDP 40000 for WebRTC. Before wider exposure, verify the deployed image digest and signed attachment behavior, purge cached attachment responses if applicable, and keep signed query strings out of logs. Signed links are usable by their holders until expiry. The WebSocket sign-in deadline is in the working tree. Connection and queue limits remain open. [Reverse proxy guide](REVERSE_PROXY.md) · [Deployment plan](PLAN.md#deployed-server-and-client-validation)

## Earlier desktop and media checkpoint

December 3, 2026. The earlier changes on `dev` since `14baf45` covered the Linux tray, microphone settings, voice dock, and native ICE hostname handling. Those four changes were tested using the repackaged `target/accordance-tray-x64.AppImage`.

### Remaining media checks

1. Run the latest AppImage under native Wayland on Plasma with a disposable account. Join a voice channel, click **X**, and send a DM from a second account. Verify that the session stays connected and a generic notification appears without the sender or message text. Restore from the tray. If the compositor declines activation, restore from the taskbar. Right-click the tray and choose **Quit Accordance**. Record whether exit is clean given the previously observed Wayland EGL shutdown crash.
2. In the same call, open **Settings → Audio**. Confirm the checkboxes toggle and persist after relaunch. Move the threshold above and below the live input level and confirm with a second listener that it gates and restores speech without rejoining. Echo cancellation and voice isolation take effect on the next join. Check browser audio behavior separately.
3. If voice joins fail on Unraid again, capture the running image tag or digest and only the `voice: WebRTC on … announcing …` startup line. Use a disposable account to compare the browser and desktop against the same channel. Verify that the effective announced hostname matches the server's DNS name and that the container publishes the configured media port on UDP and TCP.

### Media changes and verification

- **Linux tray.** A registered tray host allows **X** to hide the window on X11 or minimize it on Wayland. The live application remains running. The tray menu shows **Show Accordance** and **Quit Accordance**. Incoming DMs can show a generic desktop notification while unfocused. On Plasma XWayland, the extracted AppImage restored the same window twice and exited cleanly via the D-Bus tray menu. In a session with no tray host, **X** exited cleanly. Native Wayland restoration and live DM delivery remain open. [Tray implementation](../crates/app/src/tray.rs)
- **Microphone settings.** The desktop renderer emits an input event for checkboxes. The settings page now handles it. The −72 to 0 dBFS threshold and gate toggle apply in a call, and the live meter reads after microphone processing and before gating. The Linux `mic_stress` example passed all 16 join and mute combinations with a PipeWire virtual microphone. While the gate was closed, the meter read 0.0437 RMS and the listener read 0.0000. Lowering the threshold restored the listener level to 0.0575. The web build and a Node check of the worklet passed. A real microphone and a live browser call remain open. [Audio settings](../crates/app/src/settings.rs)
- **Voice dock.** The channel list scrolls above a separate bottom row. The dock buttons are centered and use 44×44 px targets with 24 px icons. A user screenshot confirmed the bottom position and a connected desktop call before the button sizing change. [Dock styles](../crates/app/assets/main.css)
- **Voice connectivity.** A local native two-client call failed with `localhost` announced and passed with `127.0.0.1`. It also passed with `localhost` after desktop began resolving named ICE candidates before passing them to libwebrtc. On Unraid, both web and desktop initially failed, and a later desktop screenshot showed a successful join. The cause of the deployment failure remains unconfirmed. HTTPS and TCP 40000 answered from the affected computer. The unauthenticated UDP probe gave no verdict. The mediasoup worker deadlock fix is in commit `dc9a26a`. The plan records it as undeployed. [Deployment checkpoint](PLAN.md#immediate-next-steps)

### Earlier build commands

```sh
cargo check --locked -p app --no-default-features --features native,vaapi
cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web
cargo build --locked --release -p app --no-default-features --features native,vaapi
cargo fmt --all --check
git diff --check
```
