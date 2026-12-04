# Project working guidelines

Standing engineering rules for the Rust Accordance rebuild. Product goal,
decisions and status are in `docs/PLAN.md`; this file holds only rules that
prevent recurring mistakes. Use `../accordance` as a behavioral reference
where the plan calls for compatibility.

## Product

- Keep the plan's hard requirements: one Rust-first client for web and
  desktop, native desktop media, browser-native web media, Windows and macOS
  viability, readable 1080p30 sharing, Docker as the server distribution.
  Never trade them for a local benchmark.
- Prove the current step's riskiest assumption before building on it. Do not
  start later-phase work unless the plan or user brings it forward.
- Observable compatibility with the existing server and client is a
  requirement. Do not "clean up" odd signaling, parameter or SDP behavior
  without proving it stays equivalent against the fixtures.

## Runtime performance

- Measure before optimizing. For media, report resolution, fps, drops, added
  latency, CPU and memory, with machine, OS, codec and source.
- Keep real-time paths bounded: no unbounded queues, no state that grows with
  session length, no blocking work on UI, WebRTC or audio callbacks. Prefer
  the latest frame for display and document any drop policy.
- Avoid frame copies and format conversions; respect stride and convert only
  at a measured boundary.
- Never hold a lock or UI borrow across `.await`, a callback into another
  subsystem, or blocking work.
- Release tracks, consumers, timers and tasks on leave or close. Verify
  repeated join/leave and share cycles, not just the first.
- Update UI only when visible state changes. Poll media levels at a modest
  cadence.
- Probe codecs, accelerators and OS features rather than assuming them, and
  keep the required fallback.

## Portability

- Keep platform code behind small `cfg`-selected modules. Keep signaling,
  product logic and transformations platform-neutral.
- When changing a shared crate, check native and `wasm32-unknown-unknown`.
  Keep native-only dependencies target-scoped.
- Add a dependency only when the existing stack cannot do the job, it builds
  on every target, and its cost is justified.

## Security and privacy

- HTTPS/WSS and WebRTC encryption stay on; no insecure fallback for
  convenience. Never weaken TLS, authentication, authorization or encryption
  to make a test pass.
- Never log, fixture, expose or persist credentials, tokens, private messages
  or media without a reviewed need. Use test-only accounts.
- Authorize every operation at the server. A hidden control or a known ID is
  not authorization.
- Never describe the SFU path as end-to-end encrypted.
- Security-sensitive changes need a threat model and focused tests.

## Builds and validation

- Never run `cargo clean` unless stale artifacts are the demonstrated cause.
- Start with the narrowest check for the change; widen when it crosses crate,
  platform, protocol or release boundaries. Validate with `--locked` and do not
  update dependencies incidentally.
- Say which manual, live or platform checks were not run. Never imply they
  passed.
- Do not repeat a passing expensive check without a reason. Record commands
  and outcomes that a decision depends on in `docs/PLAN-NOTES.md`.
- Do not leave per-frame or per-packet logging on in normal operation.

## Working

- Check the working tree before editing and preserve unrelated changes.
- Make the smallest coherent change that advances the current step. Use `rg`
  before opening large files.
- Add a rule here only when it prevents a recurring class of mistake.
