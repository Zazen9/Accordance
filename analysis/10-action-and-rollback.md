# Accordance quick wins and rollback plan

[Architecture atlas](README.md) · [Original findings](09-priorities.md) · [Build and test guide](08-rebuild.md)

**Decision proposed for c25f064.** Start with two changes that leave runtime behavior intact. Then test one Linux-specific error path and measure the size of the actual release package. Keep the current Rust architecture and existing wire and data formats. This is a draft. No implementation or deployment has taken place.

## Ranked work

Estimates are hands-on engineering time for someone familiar with the checkout. Builds, device access and review can add elapsed time. Each row can be accepted or rejected independently.

| Order | Change | Benefit | Main downside | Estimate |
|---|---|---|---|---|
| 1 | Run the existing browser audio worklet checks in CI | Catch broken Wasm loading, processing and fallback before release | Extra CI time and Node tooling | 30–60 min |
| 2 | Correct the image recompression help text | Admins know whether uploads will actually shrink | Wording must account for older servers | 15–30 min |
| 3 | Check the Linux share-audio helper exit status | Detect a broken helper before attempting audio capture | A working installation might report an unusual version status | 30–90 min |
| 4 | Compare packaged Linux builds with and without static symbols | Find out whether downloads can shrink without changing application logic | Less useful crash traces unless matching symbols are archived | 1–2 h for comparison |
| 5 | Add a regression case for rejected screen publication | Protect against stale capture and blocked restarts | May need a small test seam or live harness work | 2–4 h initial investigation |

**Suggested first batch** is items 1 and 2, about 45–90 minutes of editing and focused checks. Start item 5 early if the release candidate is already undergoing screen-share testing. Do not defer a confirmed capture privacy problem to pursue packaging savings. Keep the [current restore and device checks](../docs/PLAN.md) on the release schedule.

## Implementation and acceptance

### 1. Exercise the browser audio worklet in CI

The [Wasm job](../.github/workflows/ci.yml#L151) lints the web crates. The [existing Node harness](../tools/web-voice-check/check-worklets.mjs) also exercises the JavaScript processor against the compiled worklet. [Voice engine build.rs](../crates/voice-engine/build.rs) puts its nested output in a private build directory, so the harness needs an explicitly located artifact.

- Add a separate step in the existing Wasm job with a known supported Node version. From the workspace root run the following commands in order.

```sh
cargo build --locked --release -p rnnoise-worklet --target wasm32-unknown-unknown
node tools/web-voice-check/check-worklets.mjs target/wasm32-unknown-unknown/release/rnnoise_worklet.wasm
```

- Require a clean build, zero harness errors, the expected 48 kHz readiness and 44.1 kHz fallback, and a recorded change in job duration. If it fails on the unchanged baseline, investigate before making it a required gate. Device and browser checks remain separate.
- **Rollback** if the runner setup is unreliable or the step is unsuitable for every PR. Revert only the workflow commit and retain the manual harness command. Preserve any failing test evidence.

### 2. Correct image storage expectations

[Storage settings](../crates/app/src/settings.rs#L2840) currently promise smaller images. [Server save_file](../crates/server/src/files.rs#L487) keeps the original. Thumbnails are independent.

- Replace the promise with version-aware help, for example “The current Rust server stores original uploads. Recompression and quality settings only affect servers that support them.” Keep existing keys, values and serialization. Defer hiding controls until the client has reliable capability information.
- Check the web and packaged desktop layouts. Open with both saved toggle values. Save an unrelated setting and confirm that neither image setting is sent or reset. Confirm thumbnail behavior is unchanged.
- **Rollback** if the text is inaccurate for supported servers or breaks the form. Revert the text change and rebuild only affected clients. No setting or upload needs restoration.

### 3. Recognize a failing Linux recorder probe

[share_audio::check](../crates/voice-engine/src/share_audio.rs#L144) handles failure to launch parec but ignores a nonzero exit. The adjacent pactl probe already checks status.

- Require successful completion of the version probe. Return a short actionable error on failure. Document the need for pactl and parec on Linux. Preserve exclusions for unknown and Accordance-owned streams and the [picture-only fallback](../crates/app/src/server.rs#L1427).
- Exercise success, missing executable and nonzero exit with isolated test doubles. Check a real supported Linux host. Share with audio twice, then disable the helper in the test environment and confirm that the picture and microphone continue and the UI reports the audio failure.
- **Rollback** if a supported host loses working audio. Revert the probe change alone and reproduce the version behavior on that host. This change does not address a hung subprocess. Handle deadlines and child cleanup separately.

### 4. Measure the actual Linux package before changing release flags

Read-only inspection of the existing local ARM64 ELF at `target/release/accordance` found 101,228,336 bytes (96.5 MiB), unstripped. Its static symbol and string tables total 26,997,814 bytes (25.7 MiB, about 27%). These are file sections, not a measured saving in download size or working memory. The artifact's build revision and feature set were not established.

1. Use the [AppImage workflow](../.github/workflows/linux-appimage.yml#L83) as the baseline. Inspect the executable **inside** a matching packaged build. If already stripped, stop this experiment.
2. Keep a pristine baseline and matching symbols by build ID. Make a second isolated Linux package differing only in symbol stripping of its executable before bundling. Avoid workspace-wide profile changes. Generate checksums after packaging.
3. Compare compressed AppImage bytes and extracted ELF bytes on the same architecture and feature set. Confirm symbolication using the retained original, then test launch, sign-in, repeated join/leave and 1080p30 share restart on both Linux architectures before promotion.
4. **Decision rule proposed for review** — adopt only if the compressed package shrinks by at least 5% on the target architecture and all diagnostic and functional checks pass. Otherwise keep the baseline. Never count on a RAM or FPS gain from stripping.
5. **Rollback** if crash diagnosis, startup, updating or media regresses. Discard the candidate before release. After release restore the previous packaging workflow, rebuild known-good code as a newer patch release, regenerate matching checksums and verify the updater sees the replacement. Keep the matching symbols for every published build.

### 5. Protect the failed screen-share start path

[Native send](../crates/voice-engine/src/native.rs#L1879) registers a local track before the publication reply. [ServerView](../crates/app/src/server.rs#L1400) can return to idle after an error. The [live tests](../crates/voice-engine/tests/live.rs) already cover normal share restart and have a relay harness.

- Start with a synthetic source and two disposable accounts. In an isolated harness reject the first screen publication while keeping the call connected. Observe capture cancellation, local track registration, server producer state, the UI and whether the next start succeeds. Then test loss of the reply after a successful server commit separately.
- Require continued microphone audio, no continuing failed capture, no stale producer, no delayed close affecting a replacement and a successful second share after cleanup. A synthetic test alone cannot verify an OS capture indicator.
- **Decision** — if reproduced, prioritize a bounded cleanup fix in a separate change using the existing [shutdown logic](../crates/voice-engine/src/share_shutdown.rs). Keep the reproduction and fix together for release acceptance. If the harness is unreliable, keep it isolated while improving it. Never treat an unreliable test as proof that capture stops.
- **Rollback** a faulty harness independently. If a future fix regresses calls, withdraw the affected candidate and use a previously verified build. If capture remains active unexpectedly, stop sharing, leave the call and quit the client. Verify that the OS capture indicator has cleared before resuming.

## Common rollout and rollback

1. Record the source revision, target, build features and current artifact hashes. Retain known-good installers, AppImages and the matching web/server image digest. Confirm the prior build is compatible with the same data. Use disposable test accounts and volumes.
2. Use one focused commit per item. Keep schema, dependency, protocol and release-version changes outside these commits. Run narrow checks first, then [native and Wasm checks](08-rebuild.md) for shared changes. Record future results in the project's normal [evidence log](../docs/PLAN-NOTES.md).
3. Test an isolated candidate before publishing. A CI-only change needs no deployment. For web changes ship the matching bundle with the server image. Do not replace an image between unrelated releases just to undo a copy edit.
4. On regression, stop promotion. Identify the smallest responsible commit. Revert it on a review branch, rerun its acceptance checks and redeploy the verified artifact through the normal channel. For a bundled web rollback, pin the prior compatible digest and check the refreshed bundle. For desktop automatic updates use a newer fixed release. Avoid overwriting a published asset in place.
5. Verify the affected behavior and sign-in after rollback. For media changes verify a second join and share cycle. No proposed quick win requires reversing database migrations, restoring live data or clearing preferences. If a candidate includes unrelated data changes, stop and follow the [paired-volume restore guide](07-delivery.md).

## Work to keep separate

Bounded client queues need an overflow and resynchronization policy. Shutdown changes need testing with active sockets. Settings-file atomicity and storage reconciliation need interruption tests. A broad UI split, codec changes, LTO and a language rewrite each introduce more variables than this first batch warrants. See [priorities](09-priorities.md) for the larger work.
