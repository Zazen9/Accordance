# Project working guidelines

These rules apply across the Rust Accordance rebuild. Read `docs/PLAN.md` first: it is the
source of truth for the product goal, current phase, decisions, risks, and resume point.
Use the existing TypeScript project at `../accordance` as a behavioral reference when the
plan calls for compatibility.

## Optimize for the product goal

- Preserve the hard requirements in the plan: one Rust-first client for web and desktop,
  native desktop media, browser-native web media, Windows and macOS viability, and readable
  1080p@30fps screen sharing. The backend must be deployable and supported as a Docker
  container; standalone binaries are additional outputs. Do not trade away required
  behavior for a local benchmark.
- Keep prototype work narrow. Prove the current phase's riskiest assumption before building
  product features on top of it. Do not start later-phase work unless the plan or user
  explicitly brings it forward.
- Treat observable compatibility with the existing server/client as a requirement. For
  mediasoup signaling, use captured inputs and reference fixtures; do not “clean up” odd
  parameter or SDP behavior without proving it remains equivalent.

## Runtime performance

- Measure before optimizing. For media work, report resolution, frame rate, dropped frames,
  added latency, CPU use, and memory use. Include the exact machine, OS, codec, and test
  source when results could vary by platform.
- Keep real-time media paths bounded and predictable. Avoid unbounded queues, work that can
  grow with session duration, and blocking I/O or long computation on UI, WebRTC, or audio
  callbacks. Prefer latest-frame behavior for display paths when stale frames are less
  useful than current ones; document any queueing or dropping policy.
- Avoid unnecessary frame copies and format conversions. Keep frames in native/WebRTC
  buffers as long as practical, respect stride and pixel format, and convert only at a
  measured boundary. Do not send raw 1080p frames through a high-frequency WebView bridge
  without measurement; account for copy bandwidth as well as encode/decode CPU.
- Keep the browser media path browser-native and the desktop media path native. Share
  protocol and product logic where useful, but do not add abstractions that force either
  platform through a slower or unsupported media path.
- Keep UI updates proportional to visible changes. Poll media levels at a modest cadence,
  avoid rerendering large trees for every sample, and update participant or channel state
  only when it changes.
- Bound retained media state. Stop tracks, consumers, callbacks, timers, and worker tasks
  when leaving a channel or closing a view. Verify repeated join/leave and screen-share
  start/stop cycles, not only the first session.
- Keep locks short. Never hold a mutex, `RwLock`, or UI borrow across an `.await`, callback
  into another subsystem, or potentially blocking operation. Avoid work on a shared media
  thread when it can run elsewhere safely.
- Do not assume a codec, hardware accelerator, graphics API, device, or OS behavior exists
  everywhere. Probe capabilities, retain a supported fallback where the product requires
  it, and record limitations in the plan.

## Architecture and portability

- Keep platform-specific code behind small modules or interfaces selected with `cfg`; keep
  signaling, application behavior, and testable transformations platform-neutral.
- Check both native and `wasm32-unknown-unknown` implications when changing shared crates.
  Keep native-only dependencies target-scoped and avoid pulling desktop libraries into the
  browser build.
- Minimize dependencies. Before adding one, check whether the existing stack already does
  the job, whether it builds on all intended targets, and whether its runtime or build cost
  is justified. Pin and lock dependencies as the repository already does.
- Keep media engine ownership and shutdown explicit. Respect known libwebrtc constraints in
  `docs/PLAN.md` (including isolated capability probes and a factory per voice session)
  unless a focused reproduction proves the constraint has changed.
- Keep test hooks, diagnostics, and examples useful for reproducing real failures. Do not
  leave verbose per-frame or per-packet logging enabled in normal operation.

## Security and privacy

- Protect production client-server traffic with HTTPS/WSS. Keep WebRTC media transport
  encryption enabled and validate the server-provided connection parameters; never add an
  insecure fallback for convenience.
- Treat credentials, JWTs, handshake material, private messages, and media as sensitive.
  Do not log them, check them into fixtures, expose them in diagnostics, or persist them on
  the client without a reviewed need. Use test-only accounts and data in local integration
  checks.
- Validate and authorize every server operation at the server boundary. A client-side
  check, hidden UI control, or possession of an object ID is not authorization.
- Minimize collection, retention, and sharing of user and diagnostic data. Make permissions
  and device/capture activity visible to the user; stop capture and release media resources
  promptly when sharing ends or the user leaves.
- State the media privacy boundary accurately: DTLS-SRTP protects each client-to-SFU leg,
  but a mediasoup SFU can access media while forwarding it. Do not describe this as
  end-to-end encryption. Before production voice/video, decide whether E2EE is required;
  if it is, design key distribution, device changes, moderation/recording implications,
  and supported browser/desktop transforms before committing to the media architecture.
- Add security-sensitive behavior only with a threat model and focused tests. Never weaken
  TLS, authentication, authorization, or encryption to make a test pass; use local test
  certificates or explicit test fixtures instead.

## Build and validation efficiency

- Preserve Cargo's incremental build cache. Do not run `cargo clean` or rebuild the whole
  workspace to check a local change unless stale artifacts are the demonstrated cause.
- Start with the narrowest useful check for the changed code, then run broader checks when
  the change crosses crate, platform, protocol, or release boundaries. Use `--locked` for
  validation and do not update dependencies incidentally.
- Expensive live-server, browser, native WebRTC, and GUI checks should target the behavior
  that changed. State required services, accounts, devices, and manual steps; do not imply a
  manual or platform-specific check passed when it was not run.
- For performance claims, use repeatable examples or harnesses and record baseline and
  result under comparable conditions. Avoid adding a benchmark framework for a one-off
  measurement unless repeated comparisons justify its maintenance cost.
- Keep CI work incremental: retain the existing workspace and wasm checks, add an OS or
  target job when that platform is first implemented, and avoid duplicate expensive jobs
  without a clear coverage benefit.

## Keep work resumable and low-overhead

- At the start of a session, read `docs/PLAN.md`, inspect its in-progress step, and check
  the working tree before editing. Preserve unrelated user changes.
- Work on the smallest coherent change that advances the current plan step. Prefer a focused
  reproduction and a small patch over broad searches, refactors, or speculative scaffolding.
- Read only the files needed for the task; use `rg` to locate symbols before opening large
  files. Reuse existing fixtures, examples, commands, and decisions instead of rediscovering
  them.
- Do not repeat successful validation without a reason. Record exact commands and outcomes
  when they affect a decision or let the next session resume without rerunning expensive
  work.
- Update `docs/PLAN.md` in the same change when a phase, decision, scope, risk, or open
  question changes. After each completed step, update **Immediate next steps** with the
  current checkpoint, unfinished work, and one concrete next action. Add a status-log line
  for meaningful progress. `CLAUDE.md` also requires this.
- Keep this file concise and actionable. Add a rule only when it prevents a recurring class
  of waste, performance regression, portability issue, or lost context; put project status
  and changing technical findings in `docs/PLAN.md` instead.
