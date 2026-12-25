# 7 · Builds, deployment and support tools

[Atlas](README.md) · [Media](06-media.md) · [Next — rebuild and change guides](08-rebuild.md)

## What ships

```mermaid
flowchart TB
  Repo[Workspace, lockfile and vendor patches] --> DX[Dioxus web build]
  Repo --> S[Server release build]
  Repo --> L[Linux native plus vaapi]
  Repo --> W[Windows native plus nvenc]
  DX --> Web[Web public directory]
  Web --> Docker[Docker image]
  S --> Docker
  Docker --> Host[Single server instance]
  Host --> Data[Appdata]
  Host --> Storage[Storage]
  Caddy[HTTPS and WSS proxy] -->|4991 TCP| Host
  Clients[Clients] -->|443| Caddy
  Clients <-->|40000 UDP or TCP| Host
  L --> AI[AppImage and checksums]
  W --> EXE[NSIS installer and checksum]
  Site[website directory] --> Zip[Separate website ZIP]
```

[Cargo.toml](../Cargo.toml) uses Rust 2024, resolver 3 and a shared [Cargo.lock](../Cargo.lock). Keep target-specific dependencies scoped. Some expensive DSP and bindgen dependencies have package-specific optimization settings even in development. Do not infer release performance from a default debug run.

| Output | Build and verification source | Details that affect reproduction |
|---|---|---|
| Web application | [Docker web stage](../docker/server.Dockerfile#L10), [app build script](../crates/app/build.rs), [worklet build](../crates/voice-engine/build.rs) | Dioxus CLI 0.7.10, wasm32-unknown-unknown, locked release web build from crates/app. Package `target/dx/accordance/release/web/public` including JavaScript, Wasm, hashed assets and styles. |
| Server | [Docker server stage](../docker/server.Dockerfile#L43), [server build script](../crates/server/build.rs) | Build `server` to `accordance-server`. mediasoup needs native tooling, rustfmt and a Python environment with pip. Embed journal SQL and release version. The server also includes client icon files at compile time. |
| Linux desktop | [AppImage workflow](../.github/workflows/linux-appimage.yml) | x86_64 and aarch64 jobs. Dioxus bundle with default features off and native plus vaapi. Includes checks for runtime, launch and checksums. Check actual driver and FFmpeg availability separately. |
| Windows desktop | [Installer workflow](../.github/workflows/windows-installer.yml), [FFmpeg preparation](../packaging/windows/get-ffmpeg.ps1), [NSIS](../packaging/windows/accordance.nsi) | MSVC x64 with native and nvenc. Preserve static CRT [flags](../.cargo/config.toml) when setting RUSTFLAGS. Bundle required DLLs. Workflow exercises install, startup, duplicate launch, replacement and uninstall. |
| Docker distribution | [Publishing workflow](../.github/workflows/rust-server-docker.yml) | Native amd64 and arm64 builds by digest, then combined manifest. Version tags can publish release and latest. Manual workflows can publish development tags. |
| Static website | [Website](../website), [packager](../tools/website/package.py), [workflow](../.github/workflows/website.yml) | Manually packaged ZIP with a tag release path. This site and [website docs](../website/docs) are separate from the Dioxus bundle served by Accordance. |

The workflow descriptions specify intended checks. They are not results from this review. For exact OS packages consult the workflow jobs. Linux CI includes ALSA, WebKit and Clang 21 for the WebRTC toolchain. Packaging adds FFmpeg development headers, graphics and AppImage runtime dependencies. Windows uses libclang and FFmpeg paths. For macOS, the plan still calls for build, permissions and packaging work. [Mobile planning](../docs/MOBILE_ROADMAP.md) is separate.

### Desktop shell and update handoff

- [Main](../crates/app/src/main.rs), [single_instance](../crates/app/src/single_instance.rs), [autostart](../crates/app/src/autostart.rs), [window_state](../crates/app/src/window_state.rs) and [tray adapters](../crates/app/src/tray) coordinate startup, window and process lifetime. A hidden window can still own a call. Test actual quit independently of close-to-tray.
- [App build metadata](../crates/app/build.rs#L91) distinguishes the package version from `ACCORDANCE_VERSION` and optional commit input. A release stamp controls update eligibility. [update.rs](../crates/app/src/update.rs) selects newer GitHub Releases, matches platform assets, checks SHA-256 and hands off to NSIS or replaces and restarts the AppImage. Unsupported install locations can link out instead. [exit.rs](../crates/app/src/exit.rs) supplies a five-second watchdog to prevent a stalled shutdown holding the install open.
- A checksum downloaded from the same release detects corruption but does not independently authenticate its publisher. The [existing backlog](../CLEANUP.md) calls for signed release metadata. [others.updateServer](../crates/server/src/trpc/server_admin.rs#L68) checks permission without installing a new server. Container replacement is a separate operation.

### Vendored implementation obligations

These five directories are patched dependencies excluded from workspace membership. They remain inputs through `[patch.crates-io]`.

| Patch | Behavior to check before removing or rebasing |
|---|---|
| [blitz-dom](../vendor/blitz-dom/PATCHED.md) | Wrapped growing editor, scrolling, caret visibility and controlled multiline input |
| [blitz-paint](../vendor/blitz-paint/PATCHED.md) | Password masking, dark caret, border and background sizing, textarea scrollbar |
| [blitz-shell](../vendor/blitz-shell/PATCHED.md) | Window events and desktop lifecycle hooks. Exercise tray, focus, keyboard and restore paths. |
| [libwebrtc](../vendor/libwebrtc) and [webrtc-sys](../vendor/webrtc-sys/PATCHED.md) | Paired binding changes for capture, speaker processing and private device tests. Check destruction order across Rust and C++. |

Preserve licenses for [signaling](../crates/mediasoup-signaling/NOTICE), [Silero](../crates/speech-gate/SILERO-LICENSE), [model weights](../crates/rustyedge-ultra/weights/LICENSE-GigaEdge.txt), [fonts](../crates/app/assets/fonts) and [emoji artwork](../crates/app/assets/openmoji/README.md) during redistribution.

## Operate a server

[Dockerfile](../docker/server.Dockerfile) copies the binary and web bundle into a slim runtime. [entrypoint.sh](../docker/entrypoint.sh) supports already non-root execution or maps PUID/PGID, prepares ownership and drops privileges. The historic `/home/bun` path preserves existing volumes. [Compose](../docker/compose.yaml) uses an image tag, not an automatic build of this checkout. Confirm the actual image digest before testing a source change.

| Configuration | Meaning |
|---|---|
| `ACCORDANCE_DATA_PATH` | Appdata. Docker default `/home/bun/.config/accordance` contains db.sqlite, config.ini and backups. [Paths](../crates/server/src/config.rs) also recognizes legacy locations. |
| `ACCORDANCE_STORAGE_PATH` | Defaults to Appdata. Compose uses `/storage` for public, tmp and uploads. |
| `ACCORDANCE_INTERFACE_PATH` | Docker uses `/usr/local/share/accordance/web`. Standalone fallback is web beside the executable. An absent bundle can yield a root 404 while API routes work. |
| `ACCORDANCE_HOST`, `ACCORDANCE_PORT`, `ACCORDANCE_TRUSTED_PROXIES` | Listener and proxy chain. Default HTTP port 4991. [Caddyfile](../docker/Caddyfile) proxies the app and WebSocket upgrade. Keep backend access restricted and set the actual trusted proxies. |
| `ACCORDANCE_WEBRTC_PORT`, `ACCORDANCE_WEBRTC_ANNOUNCED_ADDRESS` | Default 40000 UDP and TCP. Publish the media port directly. [Address resolution](../crates/server/src/voice/address.rs) uses loopback only when no announcement is configured. A configured DNS name gains current numeric candidates on new transports. |
| `ACCORDANCE_WEBRTC_INTERNAL_ANNOUNCED_ADDRESS`, `ACCORDANCE_WEBRTC_MAX_BITRATE` | Optional additional LAN address and server bitrate setting, default 30,000,000 b/s. Separate from the client's requested ceiling. |

For deployment instructions use [README](../README.md), [reverse proxy](../docs/REVERSE_PROXY.md), [TrueNAS guide](../docs/TRUENAS.md), [TrueNAS YAML](../docker/truenas.yaml) and [Unraid XML](../templates/accordance.xml). The bundled domain is an example. Match hostname, proxy and advertised media address to the installation. Keep TLS, certificate verification and WebRTC encryption enabled.

### Recovery rehearsal

1. Record image digest, platform, volume mappings and configuration provenance without exporting secrets into the report.
2. Follow the [backup and restore runbook](../README.md) for a consistent copy of **Appdata and Storage together**. Coordinate writers. Copying only the SQLite file during WAL activity or restoring its migration snapshot alone cannot recover all uploaded bytes.
3. Restore to isolated fresh volumes with a matching version and correct ownership. Keep traffic separate from the original. Verify migration status, sign-in, history, an authorized attachment and a denied attachment. Restart and repeat. Check media independently on a test network.
4. Rehearse rollback with the prior image and its matching pre-upgrade data. A binary downgrade does not reverse migrations. Record outcomes without using production conversations as fixtures.

## Tools and historical material

| Location | Appropriate use |
|---|---|
| [tools/fixtures](../tools/fixtures) | Checked-in signal inputs and expected outputs, migration ledger and chat reference. [Replay generator](../tools/fixtures/replay.ts) refers to a sibling historical checkout. Normal Rust fixture tests consume committed data. |
| [sdp-capture](../tools/sdp-capture), [video-sender](../tools/video-sender) | Browser probes and interoperability experiments. Inspect prerequisites before use. Keep test media and credentials isolated. |
| [web-voice-check](../tools/web-voice-check) | Browser voice harness, worklet checks and detector trials |
| [blitz-video](../tools/blitz-video), [blitz-mp4](../tools/blitz-mp4) | GPU playback, memory cycling and optional Linux FFmpeg clip experiment. MP4 requires the spike feature. |
| [silero-trial](../tools/silero-trial), [deepfilter-trial](../tools/deepfilter-trial) | Model evaluation utilities outside the main workspace package list |
| [Voice examples](../crates/voice-engine/examples) | Device enumeration, microphone chain, playout, loopback, capture, fixtures and codec probes |
| [Docs link checker](../tools/docs/check_links.py) | Checks tracked Markdown with explicit exclusions. Untracked analysis pages need their own link check. |

Use [PLAN](../docs/PLAN.md) for requirements, [PLAN-NOTES](../docs/PLAN-NOTES.md) for prior experiments, [CHECKLIST](../CHECKLIST.md) for manual acceptance and [CLEANUP](../CLEANUP.md) for existing issues. The older [root analysis](../ANALYSIS.md), archived notes and patch artifacts are historical context. Confirm current behavior in the executable paths above.
