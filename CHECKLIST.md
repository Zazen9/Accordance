# Release acceptance checklist

Open first-release checks. An item passes when seen on the packaged build
against the Rust Docker image, with disposable accounts and data. Priority:
[the plan](docs/PLAN.md). Evidence goes in [PLAN-NOTES](docs/PLAN-NOTES.md);
remove an item once it passes and the plan's status log links its record.

## Server and Docker

- [ ] Upgrade a copy of the Unraid database and upload volumes. The legacy
  deleted-user placeholder and its content disappear; other accounts remain.
- [ ] First-owner claim and restart on a fresh instance.
- [ ] Link-only invite in a second browser profile, invite expiry,
  private-channel overrides, moderation, role defaults and quotas, owner
  restrictions, emoji upload, and a reversible server-name change in Settings
  and `config.ini`.
- [ ] Exercise edits, reactions, pins, threads and search through the API,
  separately from the UI checks.
- [ ] On Unraid: NGINX HTTPS is the only route to port 4991, trusted proxies
  are scoped to that proxy, and port 40000 forwards over TCP and UDP (check
  each). Scan the deployed image by digest.
- [ ] Through NGINX: anonymous attachment requests and legacy signed URLs are
  denied, an authorized browser signs in, and authenticated video range
  requests work. Purge cached attachment responses before rollout.
- [ ] The server log's `voice: WebRTC on … announcing …` line matches the DNS
  name, and a signed-in call works over LAN and WAN.
- [ ] Build, release and recovery work without Bun. Decide the fate of
  `tools/fixtures/replay.ts` and `tools/video-sender` before discarding the
  TypeScript checkout.

## Web and Linux clients

Linux x64 on native Wayland and a browser, then one client outside the LAN,
then Firefox. Repeat the smoke test on ARM64 when hardware is available.

- [ ] Sign in, chat with history paging, send an attachment and a DM, keep
  chatting while in voice.
- [ ] Two-way audio, mute, deafen, device choice and repeated join/leave.
  Rejoin after a proxy drop, a graceful close, and with two sessions open.
- [ ] Firefox joins from inside and outside the LAN. Unraid announces the
  public hostname plus the LAN IPv4.
- [ ] Share a text-heavy screen at readable 1080p30 both ways, with share
  audio, share mute, A/V sync, and repeated stop/start cleanup.
- [ ] A channel with one message starts below the header with normal padding
  (native Wayland).
- [ ] Delete a disposable account while another client watches shared chat
  and their DM. The account, its messages, uploads and DM disappear live.
- [ ] Two accounts: the member sidebar, opening a DM from it, and the narrow
  window's members drawer. Idle five minutes, resume, disconnect: yellow,
  green, gray within one presence refresh (15 s).
- [ ] Member list updates live on join, leave and rename.
- [ ] Dynamic activity: sign in to the same server on desktop and web.
  Play Spotify on desktop and watch the track appear in the web member list.
  Start a Steam game from another library and check that the Steam logo
  and game name replace the track. Close the game and check that the track returns.
- [ ] Soundboard: play each clip in a mixed desktop/browser call. Only the
  current room hears it, deafening stops it, and a second click inside the
  cooldown is rejected.
- [ ] Member card volume: in desktop and browser calls, check 0%, 100% and
  150%, mute and restore, separate settings for two members, and the saved
  value after rejoining.
- [ ] Playback dynamics: rejoin with each Audio switch enabled separately.
  Loud peaks are quieter with the compressor and low-level sounds are
  quieter with the expander. Check speaker selection and deafen in both clients.
- [ ] Commander: a moderator sees outlined crowns on every voice tile and a
  plain member sees none. Picking one turns it gold for everyone; picking
  another switches it; picking the gold one clears it; the Commander
  leaving clears it. While the Commander talks, the others are clearly
  quieter for the listeners, and back to normal within about half a second
  (desktop and web).
- [ ] Sign in with a disposable account on desktop and web. A direct HTTPS
  endpoint works, and a redirect is refused with a message to use the final
  server address.
- [ ] Desktop signs in automatically on launch, and Sign out returns to the
  sign-in screen.
- [ ] Theme switching including System in light and dark, settings
  persistence, and server name/logo save and reset seen live in a second
  client. Members without Manage Settings are refused.

## Linux AppImage

- [ ] A real microphone: device choice, noise gate checked by a second
  listener, settings kept after relaunch. Echo cancellation and voice
  isolation apply on the next join.
- [ ] Real portal sharing with full screen, collapse, multiple shares, and the
  accent frame in each theme. Software fallback with VA-API unavailable.
- [ ] Share audio on PulseAudio and PipeWire: capture, mute, stop and restart.
- [ ] Native Wayland: close to tray during a call, a generic DM notification,
  restore, Quit, panel restart, launcher icon, and exit without a tray host.
  Recheck the EGL teardown SIGSEGV.
- [ ] Narrow multi-line chat, share tile backgrounds, profile image picking,
  the voice dock in and out of a call, and saved-server switching with a
  locked wallet or expired sign-in.
- [ ] Receiver memory stays flat across repeated shares with the tile mounted.

## Windows x64

- [ ] Sign in, restart and stay signed in (Credential Manager). Chat, file
  picking, themes and window size.
- [ ] Two-way voice with microphone permission allowed and denied, device
  choice, mute, deafen, noise gate, repeated join/leave.
- [ ] Watch a remote 1080p30 share, switch between two sharers, collapse,
  full screen, and a share ending while watched. Voice backgrounds have no
  black bars.
- [ ] Send a screen and a window to a browser at readable 1080p30, including
  cancel, closing the shared window, stop and restart. Record fps, drops,
  delay, CPU and memory.
- [ ] NVENC on a real share: `ACCORDANCE_DEBUG_ENCODE=1` shows
  `h264_nvenc, CUDA scaling`; a browser shows readable 1080p30 with fast
  motion. Without an NVIDIA GPU or FFmpeg's DLLs, sharing still works
  (software H.264).
- [ ] Close to tray during a call, see the DM alert, restore, Quit.
- [ ] Install, upgrade and uninstall on a clean Windows 11 PC.
- [ ] Release signing, then the Windows download on the website and README.

## Updates

Install the previous tagged release, then publish a newer pre-release.

- [ ] Settings → About shows the tag's version, "Release build" and the
  commit; the server line shows the server's tag version.
- [ ] Within a minute of launch the notice offers the newer version; Later
  hides it until the next launch; Skip this version hides it for good.
- [ ] Windows: Update now downloads, quits, installs silently and restarts on
  the new version; settings and sign-in are kept.
- [ ] AppImage: Update now replaces the file in place and restarts on the
  new version.
- [ ] During a call, Update now asks before leaving it.
- [ ] Turning off "Check automatically" stops the checks (no request to
  api.github.com after a restart).

## After the first release

Camera, richer chat, Spotify, macOS, and mobile are in the plan's
[deferred work](docs/PLAN.md#deferred-product-work) and the
[mobile roadmap](docs/MOBILE_ROADMAP.md).
