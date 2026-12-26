# Release acceptance checklist

Open first-release checks. An item passes when seen on the packaged build
against the Rust Docker image, with disposable accounts and data. Priority:
[the plan](docs/PLAN.md). Evidence goes in [PLAN-NOTES](docs/PLAN-NOTES.md);
remove an item once it passes and the plan's status log links its record.

## Server and Docker

- [ ] Run `docker stop --time 10` on the candidate with an HTTP request
  in progress and a WebSocket open. Verify the request finishes, the socket
  receives code 1001 and the container exits 0. Restart with the same
  disposable volumes and verify the saved settings and sign-in.
- [ ] Upgrade a copy of the Unraid database and upload volumes. The legacy
  deleted-user placeholder and its content disappear; other accounts remain.
- [ ] First-owner claim and restart on a fresh instance.
- [ ] Throttle one WebSocket client. Verify normal sign-in, rapid channel
  switching, voice handoff, and screen share. Confirm a brief read stall
  recovers, a sustained full queue disconnects and resyncs, and a second
  client keeps receiving events. Verify subscription stop works at capacity.
- [ ] Link-only invite in a second browser profile, invite expiry,
  private-channel overrides, moderation, role defaults and quotas, owner
  restrictions, emoji upload, and a reversible server-name change in Settings
  and `config.ini`.
- [ ] Set Largest upload above 10 MiB and send a file between those limits
  from desktop and web. Fill a disposable server quota and verify that a
  recent attachment stays available and an upload is refused if reclaiming
  older attachments would free too little space.
- [ ] Open chat history containing an existing PNG or JPEG over 512 KiB.
  Confirm it shows a thumbnail on desktop and web without reposting, and
  that an account outside the private channel cannot fetch the thumbnail.
- [ ] Exercise edits, reactions, pins, threads and search through the API,
  separately from the UI checks.
- [ ] React to the same message on two accounts. Change one member’s emoji
  and verify their old reaction is replaced without changing the other
  member’s reaction. Hover and keyboard-focus the reaction chips to check
  names, and search for a built-in and a custom emoji.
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

- [ ] Search for text and filenames across channels. Check a reply attachment,
  a deleted result, disabled search, empty and truncated results. Confirm DMs
  and inaccessible channels are excluded. Switch searches and return to the
  live chat with a draft intact.
- [ ] Pin and unpin a root message with an authorized account. Check the
  second client's timeline, reopen Pins, and test a stale Unpin action.
  Verify a restricted account cannot change pins.

- [ ] Two accounts with distinct names: type `@` in a channel and choose
  the recipient. Confirm the recipient sees the mention after reloading.
  With the recipient's app unfocused, verify a generic native alert or
  enable browser notifications in Settings and verify the browser alert.
  Repeat with a muted channel, with the cooldown active, and with browser
  permission denied. Verify plain text, self-mentions and unrelated accounts
  produce no alert. Check that a private channel's mentions are delivered
  only to authorized members.

- [ ] Sign in, chat with history paging, send an attachment and a DM, keep
  chatting while in voice.
- [ ] In a channel and a DM, receive a new message at the bottom and while
  reading older messages. Check that the former follows the new message,
  the latter holds its place, and returning to the bottom resumes following.
- [ ] Copy a message in a channel and DM on desktop and web. In the
  desktop composer, drag to select several characters, including outside
  the field, then copy or replace the selection. Check Shift+click too.
- [ ] Paste a screenshot into a channel and a DM on web and desktop. Check
  that it stages without uploading, preserves draft text, can be removed,
  and sends with or without a message. Check plain-text paste, the upload
  limit, and a role without attachment permission.
- [ ] Two-way audio, mute, deafen, device choice and repeated join/leave.
  Rejoin after a proxy drop, a graceful close, and with two sessions open.
- [ ] Keep one account speaking while another leaves and immediately
  attempts to rejoin the same channel. Repeat on desktop and web. Wait for
  leave to finish, then verify two-way audio resumes without either account
  toggling mute or reconnecting.
- [ ] In a disposable call, interrupt stream discovery on join and after a
  remote share restart. Verify the call stays connected and working voices
  stay audible. After three retries, check the notice, Retry and Dismiss.
  Confirm the notice clears when the stream returns or ends. Check that an
  unsupported codec is explained without repeated retries.
- [ ] Leave or transfer the call during recovery. Confirm the old call stops
  retrying and the new call receives voice and shares. Check per-member
  volume, share mute and deafen during stream replacement.
- [ ] Verify audio isolation with two accounts and headphones. Mute the
  sharing client's mic and confirm a third-party tab or Linux program is
  audible, while received voices, call cues and the local soundboard
  preview stay out of Screen Audio. On web, also try sharing the Accordance
  tab or an entire screen and confirm no share audio is sent.
- [ ] Sign in with the same account on desktop and web. Join voice on
  desktop, then join the same room on web. Verify the desktop shows
  “Voice moved to another device” and can still chat. Repeat across rooms,
  then close or reconnect the displaced client and verify the call stays on
  the new device. Use a third account to confirm only one device is audible.
- [ ] Firefox joins from inside and outside the LAN. Unraid announces the
  public hostname plus the LAN IPv4.
- [ ] Share a text-heavy screen at readable 1080p30 both ways, with share
  audio, share mute, A/V sync, and repeated stop/start cleanup.
- [ ] In disposable desktop and browser calls, drop one `voice.closeProducer`
  reply for video and separately for share audio. Verify both captures stop
  immediately, voice continues both ways, mute stays unchanged and automatic
  retry clears the share. Repeat with the browser's own stop button.
- [ ] Fail all three attempts. Confirm **Retry stopping share** blocks a new
  share until cleanup succeeds. Retry, then share again. Leave or transfer
  the call during a retry and verify the next call's share survives.
- [ ] A channel with one message starts below the header with normal padding
  (native Wayland).
- [ ] On a disposable server, open Make sole owner from Moderation. Close
  the verification dialog and check that ownership stays put. Reopen it,
  type the selected member's name, and confirm. Verify the new account is
  the sole owner.
- [ ] Delete a disposable account while another client watches shared chat
  and their DM. The account, its messages, uploads and DM disappear live.
- [ ] Two accounts: the member sidebar, opening a DM from it, and the narrow
  window's members drawer. On desktop, use another app for more than five
  minutes and check that the dot stays green. Stop using the computer for
  five minutes, resume in the other app, then disconnect: yellow, green,
  gray within one presence refresh (15 s). On web, repeat using the Accordance
  tab for the input checks.
- [ ] Member list updates live on join, leave and rename.
- [ ] Dynamic activity: sign in to the same server on desktop and web.
  Play Spotify on desktop and watch the track appear in the web member list.
  Start a Steam game from another library and check that the Steam logo
  and game name replace the track. Close the game and check that the track returns.
- [ ] From a voice channel, ring a signed-in member. Verify only that member
  gets the prompt and ring, Accept joins the caller's channel, and Decline or
  timeout leaves them where they are. Check deafen, Appear offline, a private
  channel the recipient cannot join, and repeated rings during the cooldown.
- [ ] Call cues: joining gives a rising chime and leaving gives a falling
  chime on desktop and browser. Other members hear a quieter, higher
  variation of each cue once.
  A state change, activity in another room, or a deafened listener stays quiet.
- [ ] In the voice screen, hover the icon-only call controls and header
  buttons. Verify the labels follow mute and deafen state, and the disabled
  camera shows its unavailable label. Check keyboard focus in the browser.
- [ ] Soundboard: play each clip in a mixed desktop/browser call. Only the
  current room hears it, deafening stops incoming clips, and a second click
  inside the cooldown is rejected. The person who played it hears the clip
  once, including when they are alone, without hearing their own microphone.
- [ ] Member card volume: in desktop and browser calls, check 0%, 100% and
  150%, mute and restore, separate settings for two members, and the saved
  value after rejoining.
- [ ] Choose F8 in Settings → Audio, then join with a listener. Check
  silence until held, release while typing, switch windows or tabs while
  held and return without pressing again. Check focus loss, deafen,
  moderator mute, private mic test and rejoining cannot reopen the mic.
  Repeat with F9. Check that Off restores the usual mute controls after
  rejoining. Try desktop, web and a keyboard with media keys.
- [ ] In Settings → Audio on desktop and web, choose a test input and
  output. Record five seconds, then stop a second recording early.
  Compare original and processed playback after changing the gates.
  Check that deleting, changing input or closing Audio clears the clip.
  Cancel during permission, capture and playback, then retest.
- [ ] With a second listener, confirm testing requires a muted mic and
  no screen share. Verify silence remotely throughout capture and both
  playbacks, then unmute and verify normal voice. Start and stop a share
  twice while talking and verify the listener still hears you.
  Check permission denial, device disconnect and unmuting during playback.
- [ ] In a desktop and web call, check that a clipped microphone input
  shows the warning in call controls and at the Settings audio meter,
  including with the compressor on. Lower input gain and confirm the
  warning clears. Check mute, leave, and rejoin.
- [ ] Microphone dynamics: rejoin with each Audio switch enabled separately.
  A second client hears reduced loud peaks with compression and reduced
  quiet background sound with expansion. The local incoming feed stays unchanged.
- [ ] Verify Automatic mic gain and Noise cancellation can be switched
  independently. With the level gate and Noise cancellation off, enable
  the Speech-aware gate, rejoin, and compare isolated keypresses with
  normal and quiet speech. Listen for clipped first consonants on desktop
  and in the browser.
- [ ] Speech-aware gate on by default: on a fresh profile and on an older
  profile that saved it off, Settings → Audio shows it on. Turn it off,
  restart, and verify it stays off. A second listener hears no keyboard or
  mouse clicks between sentences and no clipped first syllables or word
  endings. With the level gate also on, a TV or a voice across the room
  stays out while your own normal speech comes through (desktop and web).
- [ ] Enhanced voice isolation (desktop, noise cancellation and speech-aware
  gate on): in a call with a fan or keyboard going, switch it on and off in
  Settings → Audio while a second listener compares voice clarity, clipped
  syllables, noise under speech and noise in pauses. No click or repeated old
  audio when switching. Compare CPU use, also on an x86 Windows machine, and
  check that the choice survives a restart.
- [ ] Soundboard settings: a role with Manage soundboard can add a short WAV,
  replace it, and remove it. A member without the permission can play clips
  in voice but cannot modify the catalog.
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
- [ ] Drag either sidebar divider and reopen the app. Verify that both
  sidebars and Settings remember the same width. Use the arrow keys to
  resize and double-click to reset. At 960–1199 px toggle members.
  At 720–959 px open members over chat. Below 720 px open each sidebar
  over chat. Check Escape and clicking outside each panel.
  With members hidden, open Settings from the toolbar gear in a text
  channel, a DM and an active call. Dock members and check that only
  the sidebar gear remains.
- [ ] Open Settings with a normal member and a server owner. Check that
  the channel and member sidebars give way to Settings. At 720 px and
  above, compare all three sidebar widths. Below 720 px, scroll the
  tabs to the last allowed page. Switch pages after scrolling to the
  bottom and verify each starts at its heading. Check the same content
  width and height across pages, including long device names. Confirm
  Close and Escape return to the workspace and leave a call connected.
- [ ] In a short window, open Edit display name and Server branding.
  Check that the dialog title and Close button stay visible while the
  form scrolls, and that Cancel and Save remain reachable. In Voice
  devices on Blitz, open a picker. Escape should dismiss the options
  first, then the dialog. Check long device names and disabled controls.
- [ ] Theme switching including System in light and dark, settings
  persistence, and server name/logo save and reset seen live in a second
  client. Members without Manage Settings are refused.

## Linux AppImage

- [ ] On a clean desktop profile, open the AppImage once and verify
  Settings → About shows Launch at sign-in on. Sign out and back in.
  Turn the setting off, open Accordance manually, and verify it stays off
  across another sign-in. Repeat with the Windows installer.

- [ ] Focus a text field in Settings, switch sections several times, and
  focus or tab to a field on the new page. Repeat with Escape and during a
  call. Verify the client stays open and keyboard input reaches the new field.

- [ ] A real microphone: device choice, noise gate checked by a second
  listener, settings kept after relaunch. Echo cancellation and voice
  isolation apply on the next join.
- [ ] Echo cancellation on speakers, with a second listener, on Linux and on
  Windows: an ordinary call, right after unmuting, after the other person
  leaves and rejoins, and during a soundboard clip, which must still be heard
  locally. Repeat on wireless speakers. On Linux also before, during and after a share with
  sound, without muting in between.
- [ ] Muted microphone: the other side hears nothing, and other programs can
  still use the microphone.
- [ ] Real portal sharing with full screen, collapse, multiple shares, and the
  accent frame in each theme. Software fallback with VA-API unavailable.
- [ ] Share audio on PulseAudio and PipeWire: capture, mute, stop and restart.
- [ ] Native Wayland: close to tray twice during a call. Check audio continues,
  a DM and a mention each produce a generic popup and sound, and muted
  chats stay quiet. Restore by icon and by Show Accordance. Check Quit,
  panel restart, launcher icon, and exit without a tray host.
  Recheck the EGL teardown SIGSEGV.
- [ ] Narrow multi-line chat, share tile backgrounds, profile image picking,
  the voice dock in and out of a call, and saved-server switching with a
  locked wallet or expired sign-in.
- [ ] Receiver memory stays flat across repeated shares with the tile mounted.

## Windows x64

- [ ] With two microphones connected, select the Yeti GX in Voice devices
  while another mic is the Windows default communications device. Confirm
  the Yeti is the input after joining and rejoining. Unplug it and check that
  Accordance reports an unavailable selection.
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
- [ ] Watch two simultaneous screen shares with Stack shares enabled.
  Check participant cards on the left at wide widths, both shares updating,
  entering and leaving full screen, and one share ending. Disable the
  layout and confirm the usual view returns.
- [ ] In Voice devices, confirm that microphone and speaker selection still
  work and the option to transmit a test tone is gone. Verify mute, deafen,
  push-to-talk and the private microphone test across a reconnect.
- [ ] With a desktop and a web client in voice, confirm Share diagnostics
  is hidden by default. Enable Show share diagnostics in Server Settings
  → Overview and save. Check both clients without leaving the call.
- [ ] While a 1080p30 screen share is active, open Share diagnostics on the
  sender and a viewer. Check the capture and encoder figures, the receive
  and drop counters, and both copy buttons. Confirm the copied reports
  contain no user names, capture titles, addresses or credentials. Set
  `showShareDiagnostics=false` under `[settings]` in `config.ini`. Check that
  the dialogs close and buttons disappear while voice and sharing continue.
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
- [ ] Windows: exercise Update now from the banner and from Settings → About
  on separate upgrades. Confirm the installed executable matches the new
  release, exactly one process reopens on the new version, and settings and
  sign-in are kept. Launch a second copy while the first is in the tray:
  the first copy's window comes forward and no second process stays.
- [ ] Windows: Update now during a call and with a screen share running.
  Task Manager shows no `accordance.exe` left from the old version, and the
  new version opens within about 20 s. Repeat from the previous release
  (which ignores the installer's quit request) to check the forced close.
- [ ] Windows: run the installer by hand while Accordance is in the tray.
  It offers to close Accordance; OK installs, Cancel leaves it running.
  Uninstall while it runs behaves the same.
- [ ] AppImage: Update now replaces the file in place and restarts on the
  new version.
- [ ] During a call, Update now in the banner and About, and Try again
  after a failed update, all ask before leaving it. Verify Cancel keeps
  the call active.
- [ ] Turning off "Check automatically" stops the checks (no request to
  api.github.com after a restart).

## After the first release

Camera, richer chat, Spotify, macOS, and mobile are in the plan's
[deferred work](docs/PLAN.md#deferred-product-work) and the
[mobile roadmap](docs/MOBILE_ROADMAP.md).
