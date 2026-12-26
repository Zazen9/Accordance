# Engineering rules

Rules that prevent recurring mistakes. Goal, decisions and status are in
`docs/PLAN.md`. Add a rule only for a recurring class of mistake.

## Product

- Preserving existing functionality is a top priority. Before changing any
  code, trace its callers and shared dependencies across features and
  platforms. Identify the behavior each relies on and plan regression
  checks. Run those checks after the change and flag any unverified impact.
- Never trade the plan's hard requirements (one Rust client for web and
  desktop, native desktop media, browser-native web media, Windows/macOS
  viability, readable 1080p30 sharing, Docker server) for a local benchmark.
- Prove the current step's riskiest assumption before building on it. No
  later-phase work unless the plan or user brings it forward.
- Wire compatibility with the existing server and client is required. Don't
  "clean up" odd signaling, parameter or SDP behavior without proving
  equivalence against the fixtures.

## Runtime performance

- Measure before optimizing. Media reports: resolution, fps, drops, added
  latency, CPU, memory, plus machine, OS, codec and source.
- Real-time paths stay bounded: no unbounded queues, no state growing with
  session length, no blocking on UI, WebRTC or audio callbacks. Prefer the
  latest frame for display; document any drop policy.
- Avoid frame copies and format conversions; respect stride.
- Never hold a lock or UI borrow across `.await`, a cross-subsystem callback,
  or blocking work.
- Release tracks, consumers, timers and tasks on leave/close. Verify repeated
  join/leave and share cycles, not just the first.
- Update UI only on visible state change; poll media levels modestly.
- Probe codecs, accelerators and OS features; keep the fallback.

## Portability

- Platform code in small `cfg`-selected modules; signaling, product logic and
  transforms stay platform-neutral.
- Changing a shared crate: check native and `wasm32-unknown-unknown`. Keep
  native-only dependencies target-scoped.
- Add a dependency only if the existing stack can't do it, it builds on every
  target, and the cost is justified.

## Security and privacy

- HTTPS/WSS and WebRTC encryption stay on. Never weaken TLS, auth or
  encryption to pass a test.
- Never log, fixture, expose or persist credentials, tokens, private messages
  or media without a reviewed need. Test-only accounts.
- Authorize every operation at the server; a hidden control or known ID is
  not authorization.
- Never call the SFU path end-to-end encrypted.
- Security-sensitive changes need a threat model and focused tests.

## Builds and validation

- No `cargo clean` unless stale artifacts are the proven cause.
- Narrowest check first; widen across crate, platform, protocol or release
  boundaries. Use `--locked`; don't update dependencies incidentally.
- State which manual, live or platform checks were not run. Never imply they
  passed. Don't rerun a passing expensive check without reason.
- Record commands and outcomes a decision depends on in `docs/PLAN-NOTES.md`.
- No per-frame or per-packet logging in normal operation.

## Working

- Check the working tree first and preserve unrelated changes.
- Smallest coherent change for the current step. `rg` before opening large
  files.
