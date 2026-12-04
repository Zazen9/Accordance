# Repository Code Analysis

Read-only audit of git-tracked code across `crates/`, `.github/`, `docker/`, `packaging/`, `templates/`, `tools/`, `website/`, and `vendor/*/PATCHED.md`. Items already tracked in `CLEANUP.md` are omitted unless adding new detail.

---

## 1. Errors, Bugs, Security & Resource Leaks

### Server — Auth, Authorization & Privacy
- **Privilege escalation to owner via `roles.setDefault`** (`crates/server/src/trpc/roles.rs:407-457`): Checks only `MANAGE_ROLES` without `assert_can_modify_owner_role` or `has_all`. A non-owner with `MANAGE_ROLES` can set `OWNER_ROLE_ID` (`1`) as the default role and gain owner permissions via a new account or role deletion fallback (`roles.rs:382`). Also `roles::update` (`roles.rs:281-290`) lets `MANAGE_ROLES` set per-role storage quotas up to 100 GiB without `MANAGE_STORAGE`.
- **Private channel & DM data leaks**:
  - `queries::get_all_channel_user_permissions` (`crates/server/src/queries.rs:216-288`) emits entries keyed by channel ID for private channels the caller cannot view and other users' DMs.
  - `queries::get_channels_read_states_for_user` (`crates/server/src/queries.rs:292-328`) omits `VIEW_CHANNEL` filtering on private channels, leaking channel IDs and unread counts.
  - `users.getInfo` (`crates/server/src/trpc/routes.rs:70-79`, `queries.rs:548-569`) requires only `MANAGE_USERS`, returning all non-DM messages across private channels (without `VIEW_CHANNEL`) and all uploaded file metadata (including DMs) with no `LIMIT`.
  - `channels.get` / `update` / `delete` / `categories.delete` (`crates/server/src/trpc/channel_admin.rs:186-358`) omit `assert_channel_access`; a `MANAGE_CHANNELS` holder denied `VIEW_CHANNEL` can read private/DM channel metadata or flip `private: false` to expose history.
- **Revoked voice permissions leave active audio/listeners & trap in-call users**:
  - `stop_revoked_streams` (`crates/server/src/trpc/voice.rs:567-653`) revokes only `WEBCAM` and `SHARE_SCREEN`, leaving `SPEAK` / `VIEW_CHANNEL` / `JOIN` / `JOIN_VOICE_CHANNELS` users active in voice.
  - `voice.leave` and `voice.closeProducer` (`crates/server/src/trpc/voice.rs:102-104, 229-231, 447-449`) require `JOIN_VOICE_CHANNELS`, blocking an in-call user from leaving or stopping a share if that permission is revoked mid-call.
- **Proxy header spoofing & IPv6 rate-limit DoS**:
  - `forwarded_proto` (`crates/server/src/client_address.rs:90-108`) reads the leftmost value of the first header, letting a client spoof `X-Forwarded-Proto: https` behind appending proxies to bypass `transport_security`.
  - `ClientAddress::resolve` (`client_address.rs:131-191`) falls back to `peer` (typically local/private) when `X-Forwarded-For` has `> 20` entries or `> 2048` bytes—allowing `transport_security` bypass and collapsing into the proxy's rate-limit bucket—and silently skips unparseable hops instead of stopping the right-to-left walk.
  - `LoginLimits` and `RateLimits` (`crates/server/src/login_limits.rs:60-90`, `rate_limits.rs:195-196, 283-297`) key on full IPv6 `/128` with a 10,000-entry cap; rotating `/128`s in a `/64` fills the table and rejects all new IPs (or stops tracking failing logins when all slots are actively locked).
- **Sanitizer `ALLOWED_IMAGE_HOSTS` bypass** (`crates/server/src/sanitize.rs:38-70`): Manual URL splitting via `rsplit('@')` lets `https://attacker.example\@cdn.jsdelivr.net/pixel.png` pass as `cdn.jsdelivr.net`, while browsers normalize `\` to `/` and fetch `attacker.example`. Parse with `reqwest::Url::parse`.
- **Unchecked emoji uploads & extension-only image validation**: `emojis::add` (`crates/server/src/trpc/emojis.rs:162-168`) calls `files::save_file` with no `image/*` MIME check or size cap; `save_replacement_image` (`crates/server/src/files.rs:728-738`) checks extension via `mime_guess` rather than magic bytes.
- **Media proxy auth/streaming flaws** (`crates/server/src/media_preview.rs:34-43, 100-103, 193-257`): Proxy URLs have no expiry/auth and return `Cache-Control: public` even for private-channel/DM links; `ClientBuilder::timeout(10s)` aborts large streams mid-body; `Content-Range: bytes 0-.../*` bypasses the `Content-Length` cap check.

### Server — State, Concurrency, DB & Files
- **Spurious unread count increments on every message update** (`crates/server/src/publishers.rs:13-55`): `publish_message` emits `CHANNEL_READ_STATES_DELTA` (`delta: 1`) whenever `!is_reply`, without checking `create`; every edit, pin, reaction, attachment removal, and link-preview enrichment increments unread counts.
- **Orphaned mediasoup objects & $O(K^2)$ duplicate `VOICE_PRODUCER_CLOSED`**:
  - `create_user_transport`, `produce`, and `consume` (`crates/server/src/voice/runtime.rs:351-448, 527-541, 571-606`, `trpc/voice.rs:348-359, 409-429`) insert created handles after `.await` without checking that the user/producer is still in the room, and drop `self.room.lock()` before `drop_transport_streams`, risking clobbering a newer transport's streams.
  - `add_consumer` (`runtime.rs:582-595`) attaches an `on_producer_close` callback per consumer that broadcasts to the entire room; combined with explicit publishes in `close_producer`/`stop_revoked_streams`, $K$ consumers trigger $K + 1$ broadcasts to every room member.
  - `voice.onNewProducer` / `onProducerClosed` (`crates/server/src/trpc/routes.rs:712-725`) snapshot `session.voice_channel()` once at subscribe time (leaking private room events after leave, or resolving to `pending()` if pipelined with `voice.join`).
  - `destroy_room` (`trpc/voice.rs:542-563`, `channel_admin.rs:305-347`) runs after `DELETE FROM channels` (so `affected_online_user_ids` returns empty and viewers miss `USER_LEAVE_VOICE`) and never clears `voice_channel_id` in `Presence`.
- **`others.joinServer` re-entrancy & disconnect race** (`crates/server/src/trpc/routes.rs:844-1052`, `trpc/mod.rs:439-471`): Calling `joinServer` twice overwrites `Connection` in `Presence::add` (resetting `voice_channel_id` to `None`); disconnecting during `joinServer`'s DB awaits lets `on_close` publish `USER_LEAVE` before `joinServer` publishes `USER_JOIN` and records IP.
- **`Presence` ignores `socket.closing`** (`crates/server/src/state.rs:348-425`): `session_counts`, `online_user_ids`, and `is_online` include closing sockets; an immediate `disconnect_user` (ban) skips sockets already marked `closing` by a 1 s `disconnect_user_after`.
- **SQLite `BEGIN DEFERRED` write-upgrade deadlock** (`crates/server/src/threads.rs:413`, `http/login.rs:403`, `db/seed.rs:68`, `trpc/roles.rs:433`): Read-then-write transactions on a multi-connection WAL pool fail immediately with `SQLITE_BUSY` instead of honoring `busy_timeout`; use `BEGIN IMMEDIATE`.
- **Upload / cleanup races & leaks** (`crates/server/src/files.rs:290-365, 475-595`, `jobs.rs:80-107`, `db/account_deletion.rs:41-71`) *(beyond `CLEANUP.md`)*:
  - `POST /upload` has no per-user/global temp-storage cap; neither startup nor `jobs.rs` sweeps `uploads/` or `tmp/`; `save_file` has a `temp_files.get` -> `take` TOCTOU and can leak 0-byte reservations in `public/`; quota addition (`used + size`) can overflow `i64`.
  - `jobs::cleanup_files` runs an unconditional `DELETE FROM files WHERE id = ?` after `SELECT`, risking deletion of a newly referenced file.
  - `account_deletion` uses `user_id <> ?1` (failing to preserve plugin replies where `user_id IS NULL`) and deletes all files owned by the user without sparing `settings.logo_id`.
- **Settings `NaN` / float-storage bypass** (`crates/server/src/trpc/procedures.rs:526-574, 706-716`): `NaN` bypasses `n < min || n > max`, causing `INTERNAL_SERVER_ERROR`; byte-quota fields allow floats (`int: false`), storing `SQLITE_FLOAT` that `as_i64().unwrap_or(0)` reads as `0` (disabling quotas).
- **Unbounded WS frames / batch length / subscriptions & out-of-order batches** (`crates/server/src/http/mod.rs:244`, `trpc/mod.rs:268-277, 383-430`, `trpc/routes.rs:705-739`): Batch elements spawn concurrently (racing `[joinServer, ...]`), subscription count and batch length are unbounded, and `subscribe` skips `check_rate_limit`.
- **Moderation & account edge cases**: Owner can delete system user `id = 1` (`trpc/accounts.rs:140-171`); `dms.open` allows DMs with user `1` (`procedures.rs:396-400`); `kick`/`ban` don't immediately remove the user from `VoiceRuntime` (`routes.rs:241-277`); `update_password` calls unversioned `disconnect_user` after `yield_now()` (`profile.rs:164-183`).
- **Miscellaneous server bugs**:
  - `CORS` `access-control-allow-methods` omits `DELETE` needed by `/attachment-session` (`http/mod.rs:51-53, 171-174`).
  - Direct `serde_json::Map` indexing panics if keys are absent (`media_preview.rs:160, 184, 188, 192, 222, 509`, `http/mod.rs:256-260`, `messages.rs:503, 541`, `threads.rs:230`).
  - `SqliteConnectOptions::from_str("sqlite://...")` breaks on paths with `?`/`#` (`db/mod.rs:26`); unbracketed IPv6 `server.host` fails to bind, and `healthcheck` hardcodes `127.0.0.1` while mutating dirs/`config.ini` (`main.rs:46, 78`).
  - `threads::publish_followers` sends `"thread": null` to all followers if `followers.first()` unfollows between queries; `follow_on_reply` can move `last_reply_at`/`last_read_message_id` backwards (`threads.rs:254-278, 329-365`).
  - `voice/mod.rs:98-102` + `runtime.rs:127-148`: `internal_announced_address` without `announced_address` still binds `127.0.0.1`; `consume_move_grant` isn't keyed to `channel_id` and hidden-channel `CHANNEL_CREATE` is never retracted on grant expiry (`trpc/voice.rs:156, 205, 831-832`).

### Shared Client Crates (`trpc-client`, `accordance-api`, `mediasoup-signaling`)
- **Inverted H.264 `L1_B` level comparison** (`crates/mediasoup-signaling/src/h264.rs:176-178`): `is_less_level(a, L1_B)` returns `a != Level::L1` instead of `a == Level::L1`, inverting `min_level` whenever `L1_B` is involved.
- **WASM WebSocket closure leak per connection** (`crates/trpc-client/src/transport.rs:158-160`): `on_message`/`on_open`/`on_close` call `.forget()`, permanently leaking 3 JS closures and captured channels on every `Session::reconnect()` or re-login.
- **Client URL parser bypasses & query corruption** (`crates/accordance-api/src/lib.rs:30-120`): Empty hosts (`http://:8080`) and `http://evil.com\@localhost` pass `is_local_host`; `websocket()` appends `/` after query strings; uppercase schemes (`HTTPS://`) are rejected.
- **Cancelled `Client::call()` leaks pending map entries** (`crates/trpc-client/src/lib.rs:202-235`): No drop guard removes `id` from `state.calls` if the future is dropped/timed out.
- **Malformed tRPC frames resolve as `null`** (`crates/trpc-client/src/protocol.rs:115-133`): Frames with `id` but neither `result` nor `error` fall through to `ResultKind::Data(Value::Null)`. Startup errors (`trpc-client/src/lib.rs:369-374`) end subscriptions with `None` instead of `Err` and leave the socket open.
- **Signaling handler recovery & mid bugs**:
  - `SendHandler`/`RecvHandler` set `transport_ready = true` before `connect*Transport` RPCs run (`crates/mediasoup-signaling/src/handler.rs:248-255, 451-457`), making failed transport setup unretryable.
  - `RecvHandler::prepare_receive` (`handler.rs:400-403, 459`) reuses `self.receivers.to_string()` fallback `local_id` if pipelined or after failure before `complete_receive`.
  - `RemoteSdp::replace_media_section` (`remote_sdp.rs:852-879`) can leave `first_mid` stale when reusing section `0`.
- **`attachment_preview` rejects parameterized/uppercase `Content-Type`** (`crates/accordance-api/src/http.rs:289-307`): Exact string match rejects `image/png; charset=binary` or `IMAGE/JPEG`.

### Voice Engine & Blitz Screen
- **Async mutexes held across `.await` & incomplete `stop()` cleanup**:
  - `web.rs:1106-1149` holds `inner.sending` across the `getDisplayMedia` prompt; `native.rs:1259-1569` holds `inner.sending` across `connect_producer_transport` / `produce()` and spawns capture/encode/`parec` threads before `produce()` succeeds (leaking them on error); `diagnostics()` holds `inner.receiving` across `get_stats().await` (`native.rs:878-981`, `web.rs:629-670`).
  - `Voice::stop()` (`native.rs:1028-1048`, `web.rs:810-840`) uses `try_lock()`; if an aborted task still holds `sending`/`receiving`, tracks/threads and `receiving.pc` are silently skipped.
- **Non-retryable `stop_video` on native & duplicate transceiver leaks**:
  - `native.rs:1158-1195` removes `SentTrack` before `stop_send` and `close_producer` (same class as `CLEANUP.md`'s web item).
  - `web.rs:1342-1399` (`send_screen_audio`) doesn't guard against duplicate calls and sets `audio_sent` before `produce().await?`; `native.rs:1201-1259` (`send_video`) has a check-then-lock TOCTOU; `web.rs:1168, 1260-1266` leaks `onended` handler/transceiver on error.
- **FFI / unsafe / bounds / zero-size panics**:
  - `crates/voice-engine/src/vaapi.rs`: missing null/negative check on `p.data`/`p.size` (`:363`), missing null checks on `av_buffer_ref` (`:285`) and `avfilter_get_by_name` (`:600-606, 654-662`), `source_height - 1` underflow (`:721, 895`), and `(*cpu.0).data[0]` not cleared on error (`:735-754`).
  - Missing buffer/stride/zero-dimension checks in `camera.rs:168-217`, `native.rs:338-347`, `screen/windows.rs:122-139`, and `crates/blitz-screen/src/lib.rs:94, 350-375`.
  - `1.0 / f64::from(fps)` panics if `fps == 0` (`screen/linux.rs:334`, `screen/windows.rs:210`, `native.rs:1690, 1780`).
  - `crates/voice-engine/src/noise_gate.js:12-16` throws `TypeError` if `outputs[0][0]` is `undefined` during teardown.
- **`share_audio.rs` stale scan & tight respawn loop** (`crates/voice-engine/src/share_audio.rs:178-193`): In-flight `playing()` scan can overwrite `found` after `live` turns `false`; failing `parec` children respawn every 1 s with no backoff.

### App UI (`crates/app`)
- **Subscription loops exit permanently on any single `Err`** (`crates/app/src/server.rs:272, 302, 330`): `while let Some((what, Ok(value)))` aborts live channel/category/DM updates on the first transient error.
- **Storage settings `NaN`/`inf` bypass** (`crates/app/src/settings.rs:2300-2310`): `"NaN"` passes range checks and casts to `0`; `"inf"` saturates to `i64::MAX` when `max` is `None`.
- **`ClaimServer` uses `<form onsubmit>`, which Blitz breaks** (`crates/app/src/server.rs:1970-1990`): Blitz navigates instead of firing `onsubmit`, and `:1978` clears `token` before the async call finishes.
- **"Load earlier messages" evicts newly fetched older messages** (`crates/app/src/chat.rs:68-73, 445-450`): `insert_message` calls `pop_first()` past `MAX_MESSAGES` (500), dropping the oldest newly loaded messages while advancing `cursor`.
- **Voice & reconnect async races**:
  - `start_share` sets `sharing = true` even if the user left voice mid-await (`server.rs:775-833`); `stop_share` clears `sharing = false` before `stop_video` succeeds (`:835-861`); `join` retries cannot be cancelled by Leave (`:610-679, 920`); `toggle_deafen` consumes `restore_mic` before `set_state` succeeds (`:736-763`).
  - On `KICKED | BANNED`, `remembering` isn't cancelled (`main.rs:337-345`); `remembering.set(Some(spawn(...)))` leaks prior tasks (`:381, 409`); WASM reconnect skips `attachment_browser_session(true)` (`:378-383`).
- **Stale snapshots & un-synced form state**: `first_text` (`server.rs:139-145`), `dms_enabled` / DM file sharing (`:186, 1250, 1570`), and `roles` in `NewInviteForm`/`ModerationPage`/`ChannelPermissionsEditor` (`settings.rs:821, 1482, 3041`) stay frozen at initial `joinServer`; child editors (`settings.rs:504, 1171, 1978, 2663, 2856, 3200`) don't resync on prop changes or Cancel.
- **Platform/input edge cases**: `Enter` on `.card` submits login when activating a saved-server button (`login.rs:275-279`); Wayland first-run sizing marks `settled = true` when `current_monitor()` is still `None` (`window_state.rs:95-106`, `main.rs:224-245`); Windows tray never calls `NIM_DELETE` on normal exit and `fill` can split UTF-16 surrogate pairs (`tray/windows.rs:86-91, 228`); Linux notification task exits permanently if the daemon starts late (`tray/linux.rs:284-294`).

### CI, Docker, Packaging, Tools & Website
- **Website docs links broken over `file://`** (`website/docs/docs.js:43-49`): Allowing only `http:`/`https:` strips relative links when opening the packaged ZIP locally.
- **Parallel release-creation race on `v*` tags** (`.github/workflows/linux-appimage.yml:182-186`, `windows-installer.yml:117-128`): Both workflows race `gh release view` / `gh release create` under separate concurrency groups.
- **Docker & packaging bugs**:
  - `rust-server-docker.yml:106-114` pushes `:latest` on pre-release `v*` tags and uses unquoted word splitting.
  - `docker/entrypoint.sh:16-29` allows `PUID=0`/`PGID=0`, ignores partial `PUID`/`PGID`, and runs up to three `chown -R` passes on every start.
  - `docker/server.Dockerfile:73` omits `--chmod=755` on `/entrypoint.sh`.
  - `packaging/windows/accordance.nsi:15` (`VIProductVersion "${VERSION}.0"`) fails `/WX` on pre-release semver.
- **Security & tooling bugs**:
  - All workflows pin actions to floating major tags; `ci.yml:63-64` and `linux-appimage.yml:55-56` use plaintext `http://apt.llvm.org/noble/` and `/etc/apt/trusted.gpg.d/`.
  - `website/styles.css:88`: typo `-webkit-text-fill-text` (should be `-webkit-text-fill-color`).
  - `tools/sdp-capture/server.ts:15-24` accepts cross-origin `POST /save/:name` without `Origin`/`Content-Type` checks.
  - Minor tool bugs: `tools/video-sender/server.ts:21` truncates env values with `=`; `page.ts:7-9, 45, 301` lacks param validation, leaks object URL, and unguarded `getStats`; `client.ts:15-24, 83` hangs `#pending` on close; `viewer.ts:78-103` has unhandled rejections; `tools/docs/check_links.py:7, 19` ignores exit codes and matches inside fenced code; `tools/blitz-video/src/main.rs:45` and `tools/web-voice-check/src/lib.rs:32` panic on missing keys.

---

## 2. Inconsistencies

- **Server config keys defined but never enforced** (`crates/server/src/config.rs:120-221, 286-306`): `server.debug`, `server.maxRequestBodyBytes`, `server.allowedOrigins[]` (`http/mod.rs:170` hardcodes `*`), and `webRtc.announcedAddressV6` are written to `config.ini` / env overrides but ignored; `backupDatabase` uses `!= "false"` instead of `boolean()`; invalid `trustedProxies` are silently dropped.
- **Server permission, ownership & validation mismatches**:
  - `channel_user_can` requires `VIEW_CHANNEL` + `permission` on private channels, whereas `affected_user_ids` ignores `VIEW_CHANNEL` denials (`permissions.rs:122-165, 236-309`).
  - `db/ownership.rs:25, 38, 60, 66` hardcodes `user_id != 1`, contradicting `db/system_user.rs:8-9` which allows a human `id = 1`.
  - Login (`http/login.rs:133-287`) returns `500` on malformed JSON or registration races, lacks `identity` max-length (present in `attachment_session.rs:188`), skips `DUMMY_HASH` on wrong legacy SHA-256 passwords (timing oracle), and hashes+verifies Argon2 twice for newly registered users.
  - Length checks mix `.chars().count()` (`procedures.rs:154, 720, 937`) with UTF-16 (`validation.rs:86, 97`); `add_channel` allows `1..=27` chars while `update_channel` requires `2..=27` (`channel_admin.rs:139, 200`); `emojis::add` normalizes to 24 chars while `emojis::update` allows raw 32 chars (`emojis.rs:69-89, 210`).
  - Missing channels return `FORBIDDEN` in `get_messages`/`get_permissions`/`delete_permissions` (making `procedures.rs:96-100` dead code) vs `NOT_FOUND` in `update_permissions`/`update_channel`/`voice.join`.
  - Numeric IDs accept `f64` in several procedures (`queries.rs:486`, `routes.rs:60, 193`, `accounts.rs:40`, `invites.rs:162`); `positive_id` is applied inconsistently across sibling admin routes; invalid voice SDP/RTP params return `INTERNAL_SERVER_ERROR` while invalid `rtpCapabilities` returns a video-specific error even for audio (`trpc/voice.rs:289-404`).
  - `crates/server/build.rs:11` omits `rerun-if-changed` on `migrations/meta/_journal.json`; `crates/server/Cargo.toml:28, 38, 41` has unused `thiserror`/`tokio-util` and unscoped Unix-only `rustix`.
- **Client & signaling inconsistencies**:
  - `mediasoup-signaling` serializes valueless `fmtp` as `"null"` in `sdp_utils.rs:268-274` vs `"undefined"` in `remote_sdp.rs:585-591`; `ortc.rs:64` has a typo `[key:{key}s, ...]`.
  - `accordance-api/src/http.rs` redacts URLs with `without_url()` only in `attachment_preview`, not `post_json`/`get_text`/`post_upload`; `admin.rs` and `lib.rs` bypass `mutation_without_output`; `upload_file` and `upload_message_file` are duplicates.
  - `voice-engine`: `CAMERA_SUPPORTED` is `true` on `wasm32` (`lib.rs:66-69`) but `web.rs:710-718` rejects camera; `web.rs` lacks `watch_share` and doesn't zero `mic_level()` when muted (`web.rs:622` vs `native.rs:863`); `native.rs` fails `join` on existing share consume error and skips `channel_id` filtering on producer events (`native.rs:614-659` vs `web.rs:501-552`); Linux vs Windows screen capture diverge on `FIRST_FRAME_WAIT`, `REPEAT_AFTER`, and `SMALLEST`.
- **App feature-gate, CSS & limit mismatches**:
  - `crates/app` mixes `cfg(feature = "native")` with `all(feature = "native", not(feature = "desktop"))`, breaking builds with `--features native` (without `--no-default-features`) or `--all-features`.
  - `settings.rs:718-754` uses `document::eval("navigator.clipboard...")` on Blitz and reports `"(copied)"` even though it silently fails.
  - `assets/main.css:670, 1635, 1721` uses `vw`/`vh` despite `:193-196` warning Blitz does not recompute viewport units on resize; dead/duplicate CSS classes remain (`:480, 520, 567, 1261-1284, 1506-1523`).
  - Client upload limits (`chat.rs:19`, `brand.rs:24`, `settings.rs:1815, 3282`) are hardcoded instead of using server settings; `DELETED_USER_NAME` formatting is inconsistent (`server.rs:891`, `voice.rs:414` show raw sentinel).
- **CI, docs & vendor patch drift**:
  - `ci.yml:89-92` tests only `desktop` (WebKitGTK), never `--no-default-features --features "native vaapi"` that `linux-appimage.yml` ships; CI uses `@stable` while Dockerfile pins `rust:1.100`.
  - `vendor/webrtc-sys/PATCHED.md` omits `PreEncoded` video and ADM patches; `vendor/libwebrtc` has no `PATCHED.md`; `vendor/blitz-paint/PATCHED.md` mixes `0.2.1` and `0.2.4`.
  - `website/docs/clients/index.md:9` omits the ARM64 AppImage; `website/docs/web/browser-support.md:3` omits the Firefox caveat from `README.md:51`; `docker/compose.yaml` omits env vars exposed in `templates/accordance.xml:24-25`; `tools/web-voice-check/build.sh:6` omits `--locked`.

---

## 3. Improvement Options

- **Server resilience**:
  - Bind `TcpListener` before logging `SERVER_STARTED` and spawning background tasks; drain `ActivityLog` and call `pool.close().await` on shutdown (`main.rs:67-96`, `activity_log.rs:34-57`).
  - Replace `std::process::exit(1)` on mediasoup worker death (`voice/mod.rs:88-96`) with in-process worker/router recreation and room teardown.
  - Avoid `.lock().unwrap()` poison cascades across `server`, `trpc-client`, and `voice-engine` (use `unwrap_or_else(|e| e.into_inner())`).
  - Fix `settings_file.rs` edge cases (clearing `description=""`, `[section] ; comment`, mtime-only change detection at `:244, 266, 341`); fix `attachment_session.rs:83-90` shadowed cookie lookup; chunk dynamic `IN (?, ...)` clauses (`threads.rs`, `queries.rs`, `permissions.rs`).
  - Enqueue deleted channel/category attachments in `account_file_deletions` immediately (`channel_admin.rs:305-342`) so quotas update before the 15-min cron.
  - Fix `sanitize.rs:72-73, 132, 157-161` (apply heading/list normalization after `ammonia`, decode HTML entities for search) and `messages::search` `LIMIT + 1` truncation check (`messages.rs:141-142`).
  - Guard `media_preview::enqueue` (`media_preview.rs:498-518`) to check `enableLinkPreviews` and skip emoji CDN `<img>` URLs before consuming one of the 4 global permits.
- **Client & voice robustness**:
  - Share a single `LazyLock<reqwest::Client>` with `redirect::Policy::none()` and request timeouts in `accordance-api/src/http.rs` (also rename `LoginError` to `HttpError` for non-login endpoints).
  - Add bounded queues/drop policy to `trpc-client` `Subscription` channels (`trpc-client/src/lib.rs:60, 161`) and clean task shutdown on drop.
  - Make `Voice::leave` await `sending`/`receiving` locks instead of `try_lock()`, roll back `SentTrack`/transceivers on `produce()` failure, and cap `video_errors` (`voice-engine/src/native.rs:412, 802`).
  - Deduplicate `fit()` in `voice-engine/src/screen/mod.rs`, `HEX_COLOR`/emoji/replacement-file helpers in `crates/server/src/trpc/`, and `MIME_TYPE`/`RTX` regexes in `mediasoup-signaling`.
- **App maintainability & UX**:
  - Split `crates/app/src/settings.rs` (3,515 lines) into per-page submodules and deduplicate repeated status banners and member-name helpers.
  - Surface mute errors (`server.rs:772`, `voice.rs:461`) and log persistence errors outside `stderr` (hidden on Windows `windows_subsystem = "windows"`).
  - Add Escape/click-outside dismissal and focus management to `Modal`, `BrandingDialog`, and `ServerMenu`; add Cancel to two-step deletes; add `block_password_copy` to `ClaimServer`.
- **CI & packaging hygiene**:
  - Add `--check` mode to `tools/website/package.py` to verify `docs-data.js` freshness and `#section` anchors in CI; share a release concurrency group across tag workflows; harden `docker/server.Dockerfile` (`--shell /usr/sbin/nologin`) and `entrypoint.sh` (non-zero numeric `PUID`/`PGID`); add `dist/` to `.gitignore` and `EstimatedSize` to `accordance.nsi`.

---

## 4. Optimizations

### Server
- **Multiplex PubSub through one receiver per WebSocket** (`crates/server/src/trpc/mod.rs:407-429`, `routes.rs:752-784`, `state.rs:500-538`): Currently ~35 tasks per client each subscribe to the global broadcast, waking $35C$ tasks per event, linearly scanning `targets: Vec<i64>`, cloning `Value`, and re-serializing per socket. One receiver per session + `HashSet`/sorted targets + pre-serialized payloads eliminates most wakeups and allocations.
- **Move blocking filesystem I/O off Tokio workers**: `settings_file.rs` (`std::fs` + `ini` every 3 s), `http/interface.rs` (`current_exe()`/`is_file()` on every fallback and `imagesize::size` on every `/manifest.json` — cache `interface_path` and logo dimensions), and `trpc/server_admin.rs:139-149` (`statvfs`/mounts).
- **Reuse `reqwest::Client` in `media_preview.rs:100-115`**: Rebuilds TLS config on every preview and redirect hop; use a shared client with a custom DNS resolver enforcing public IPs.
- **Eliminate full-table scans & N+1 queries**:
  - Cache the single `settings` row in an `RwLock` (`settings.rs:8-20`) and merge the two startup queries in `state.rs:50-60`.
  - Replace full-table fetches + HMAC-all-assets-then-`.find()` in `publish_user` (`publishers.rs:58-92`), `publish_dm_conversation` (`publishers.rs:150-167`), `emojis::get_emoji` (`trpc/emojis.rs:93-103, 188`), `roles::get_role` (`trpc/roles.rs:35-43`), and `mark_as_read` (`procedures.rs:1366-1370`).
  - Gate `voice.updateState` permission checks on `is_some()` (`trpc/voice.rs:488-496`), fetch actor permissions once in `roles::has_all` (`trpc/roles.rs:57-69`), batch multi-row inserts/updates in `channel_admin.rs`/`roles.rs`, parallelize `messages::join_relations` with `tokio::try_join!`, and track `user_id -> channel_id` in `Voice` to avoid nested locks (`voice/mod.rs:209-216`).
  - Avoid `path.to_owned()` on every tRPC call (`rate_limits.rs:237`), `format!` when `prefix.is_empty()` (`schema.rs:91`), and copying `Message::Text` to `String` (`trpc/mod.rs:244`).
  - Consider SQLite FTS5 for `messages::search` (`messages.rs:65-118`) and `(created_at, id)` row-value index support for pagination (`messages.rs:512`).

### Signaling & Client Crates
- **Eliminate double SDP regex matching & double deep-cloning**: Use `find_map(|r| r.reg.captures(...))` (and `a=` prefix dispatch) in `crates/mediasoup-signaling/src/sdp.rs:816-821`; borrow `&Object` in `sdp::write` (`sdp.rs:908-929`, `remote_sdp.rs:837-849`) to avoid cloning the entire SDP tree twice per `get_sdp()`.
- **Cut allocations in `trpc-client`, `accordance-api`, and `mediasoup-signaling`**: Serialize borrowed request structs directly in `trpc-client/src/protocol.rs:37-53`; pre-allocate and `encode_string` into one buffer in `accordance-api/src/http.rs:319-326` (saves ~13 MB peak per max-size preview); replace `MIME_TYPE`/`RTX` regexes and `to_lowercase()` allocations in `ortc.rs:20-22, 377-395` and `h264.rs:69-77`.

### Voice Engine & Blitz Screen
- **Eliminate per-frame video & 10 ms audio heap allocations**:
  - Pool `Vec<u8>` buffers in `native.rs:293-335` (`pack_i420`, ~90–180 MB/s churn at 1080p30–60).
  - Reuse FFmpeg `AVFrame` structs in `vaapi.rs:502, 735-761` and avoid the extra full-frame BGRA copy in `CpuScreenEncoder` (`vaapi.rs:907-913`).
  - Reuse `I420Buffer` scratch buffers in `screen/windows.rs:123-146` and `camera.rs:156-206`.
  - Reuse `AudioFrame` buffers outside the 100 Hz loops in `share_audio.rs:214` and `native.rs:1826`.
  - Use a stack `[u8; 32]` and cache `Output.view` (`wgpu::TextureView`) in `crates/blitz-screen/src/lib.rs:392, 396`.
- **Drop redundant media polling**: Skip `AnalyserNode` + 20 Hz loop for `ScreenAudio` on web (`web.rs:1515-1522`); skip 100 ms `send_pc.get_stats()` when using `AudioInput::Microphone` or muted (`native.rs:2073-2088`); make `Consumer.meter` `Option<JoinHandle<()>>` (`native.rs:1910-1912`).

### App UI
- **Reduce high-frequency polling**: Replace 4 ms (250 Hz) `ScreenPicture` polling (`blitz_screen_stage.rs:256-290`) with frame-ready notification; pause 30 ms speaking polling (`server.rs:485-580`) and 100 ms `NoiseGateThreshold` polling (`settings.rs:302-315`) when not in voice; only call `watch_share` on change (`blitz_screen_stage.rs:71-99`); make `use_server_preview` reactive instead of 500 ms polling (`brand.rs:105-145`).
- **Scope Dioxus re-renders & cloning**: Move the chat composer (`draft` signal) into a child component so typing doesn't re-render 500 messages (`chat.rs:252-360`); avoid writing signals when state didn't change (`chat.rs:125, 144, 163`, `server.rs:426`, `brand.rs:90`); memoize sorted channel/DM lists and settings collections (`server.rs:869-880, 954-968`, `settings.rs`).

### Build, Docker & Website
- **Shrink Docker context, CI time & binary size**: Exclude `docs/`, `packaging/`, `templates/`, `.github/`, `tools/fixtures/`, `README.md`, and `CLEANUP.md` in `.dockerignore`; add `[profile.release] strip = "symbols"` in `Cargo.toml`; stop installing Ubuntu `clang` right before `clang-21` in `ci.yml`/`linux-appimage.yml`; skip redundant `chown -R` in `docker/entrypoint.sh` when ownership already matches.
- **Remove dead website CSS**: Prune ~550 lines of unused legacy selectors from `website/styles.css:46-604`.
