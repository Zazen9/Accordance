# Accordance Rust handover

December 3, 2026. The changes on `dev` since `14baf45` cover the Linux tray, microphone settings, voice dock, and native ICE hostname handling. The current local CachyOS x64 build is `target/accordance-tray-x64.AppImage` and includes all four changes. It is a repackaged local AppImage. Use the [Linux AppImage workflow](../.github/workflows/linux-appimage.yml) for release artifacts. [PLAN.md](PLAN.md) is the source of truth for project status.

## Start here

1. Run the latest AppImage under native Wayland on Plasma with a disposable account. Join a voice channel, click **X**, and send a DM from a second account. Verify that the session stays connected and a generic notification appears without the sender or message text. Restore from the tray. If the compositor declines activation, restore from the taskbar. Right-click the tray and choose **Quit Accordance**. Record whether exit is clean given the previously observed Wayland EGL shutdown crash.
2. In the same call, open **Settings → Audio**. Confirm the checkboxes toggle and persist after relaunch. Move the threshold above and below the live input level and confirm with a second listener that it gates and restores speech without rejoining. Echo cancellation and voice isolation take effect on the next join. Check browser audio behavior separately.
3. If voice joins fail on Unraid again, capture the running image tag or digest and only the `voice: WebRTC on … announcing …` startup line. Use a disposable account to compare the browser and desktop against the same channel. Verify that the effective announced hostname matches the server's DNS name and that the container publishes the configured media port on UDP and TCP.

## Changes and verification

- **Linux tray.** A registered tray host allows **X** to hide the window on X11 or minimize it on Wayland. The live application remains running. The tray menu shows **Show Accordance** and **Quit Accordance**. Incoming DMs can show a generic desktop notification while unfocused. On Plasma XWayland, the extracted AppImage restored the same window twice and exited cleanly via the D-Bus tray menu. In a session with no tray host, **X** exited cleanly. Native Wayland restoration and live DM delivery remain open. [Tray implementation](../crates/app/src/tray.rs)
- **Microphone settings.** The desktop renderer emits an input event for checkboxes. The settings page now handles it. The −72 to 0 dBFS threshold and gate toggle apply in a call, and the live meter reads after microphone processing and before gating. The Linux `mic_stress` example passed all 16 join and mute combinations with a PipeWire virtual microphone. While the gate was closed, the meter read 0.0437 RMS and the listener read 0.0000. Lowering the threshold restored the listener level to 0.0575. The web build and a Node check of the worklet passed. A real microphone and a live browser call remain open. [Audio settings](../crates/app/src/settings.rs)
- **Voice dock.** The channel list scrolls above a separate bottom row. The dock buttons are centered and use 44×44 px targets with 24 px icons. A user screenshot confirmed the bottom position and a connected desktop call before the button sizing change. [Dock styles](../crates/app/assets/main.css)
- **Voice connectivity.** A local native two-client call failed with `localhost` announced and passed with `127.0.0.1`. It also passed with `localhost` after desktop began resolving named ICE candidates before passing them to libwebrtc. On Unraid, both web and desktop initially failed, and a later desktop screenshot showed a successful join. The cause of the deployment failure remains unconfirmed. HTTPS and TCP 40000 answered from the affected computer. The unauthenticated UDP probe gave no verdict. The mediasoup worker deadlock fix is in commit `dc9a26a`. The plan records it as undeployed. [Deployment checkpoint](PLAN.md#immediate-next-steps)

## Build checks

```sh
cargo check --locked -p app --no-default-features --features native,vaapi
cargo check --locked -p app --target wasm32-unknown-unknown --no-default-features --features web
cargo build --locked --release -p app --no-default-features --features native,vaapi
cargo fmt --all --check
git diff --check
```
