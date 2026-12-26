# Linux check: server version stamping (commit `2c7f564`)

For an agent on Linux (Ubuntu 24.04 or similar, x86_64 or arm64). The server
could not be compiled on Windows, because mediasoup's worker does not build
there. Check that it compiles and reports the right version on Linux. While
you are there, also build the shared client code, which changed in the same
commits.

Report the results, but change nothing unless a step fails. Commit nothing and
push nothing.

## What changed

- `crates/server/build.rs`: the new `stamp_version()` emits
  `ACCORDANCE_SERVER_VERSION`. It comes from `ACCORDANCE_VERSION` with a
  leading `v` removed, or else falls back to `CARGO_PKG_VERSION`. It reruns
  when `ACCORDANCE_VERSION` changes.
- `env!("CARGO_PKG_VERSION")` became `env!("ACCORDANCE_SERVER_VERSION")` in:
  - `crates/server/src/http/mod.rs`: the `x-accordance-version` and
    `x-sharkord-version` headers on every response
  - `crates/server/src/main.rs`: the startup log line
  - `crates/server/src/trpc/routes.rs`: `serverVersion` in `others.handshake`
- `docker/server.Dockerfile`: `ARG ACCORDANCE_VERSION=` in both the `web`
  stage and the `build` stage.
- `.github/workflows/rust-server-docker.yml`: passes the tag as that build-arg.
- Client code that Linux has not compiled yet:
  - `crates/app/src/update.rs` (the AppImage install path)
  - `crates/app/build.rs`
  - `crates/voice-engine` NVENC gating (commit `32bd20e`)

## Get the code

The commits are on branch `windows` of `github.com/zazen9/Accordance`: the
three newest are `32bd20e`, `4713509` and `2c7f564`. If the branch has been pushed:

```sh
git fetch origin windows && git switch --detach origin/windows
git log --oneline -3   # expect 2c7f564 at the top
```

If it has not been pushed, ask the user for a bundle. They make it on Windows
with `git bundle create accordance-windows.bundle origin/main..windows`. Then
run `git fetch /path/accordance-windows.bundle windows:windows-check` and
`git switch windows-check`.

## Toolchain (as in `.github/workflows/ci.yml`)

```sh
sudo apt-get update
sudo apt-get install -y clang pkg-config libasound2-dev libwebkit2gtk-4.1-dev \
  libxdo-dev python3-venv python3-pip \
  libavcodec-dev libavfilter-dev libavutil-dev libswscale-dev libva-dev libclang-dev
# webrtc-sys needs clang 21+; Ubuntu 24.04 ships 18
wget -qO- https://apt.llvm.org/llvm-snapshot.gpg.key | sudo tee /etc/apt/trusted.gpg.d/apt.llvm.org.asc
echo "deb http://apt.llvm.org/noble/ llvm-toolchain-noble-21 main" | sudo tee /etc/apt/sources.list.d/llvm-21.list
sudo apt-get update && sudo apt-get install -y clang-21 lld-21
export CC=clang-21 CXX=clang++-21
# mediasoup-sys pip-installs its build tools; give it its own Python
python3 -m venv ~/mediasoup-python && export PYTHON=~/mediasoup-python/bin/python
rustup component add rustfmt clippy
```

For less disk use, set `CARGO_PROFILE_DEV_DEBUG=0` and `CARGO_INCREMENTAL=0`.
The first build compiles mediasoup and libwebrtc, which takes a while.

## Checks

1. **Lint and test, as CI does:**

   ```sh
   cargo fmt --all --check
   RUSTFLAGS="-D warnings" cargo clippy --workspace --all-targets --locked
   cargo test --workspace --locked
   ```

2. **The Linux client with VA-API, as the AppImage builds it:**

   ```sh
   RUSTFLAGS="-D warnings" cargo clippy --locked -p app --no-default-features \
     --features "native vaapi" --all-targets
   cargo test --locked -p app --no-default-features --features native update::
   ```

3. **The server's version, with and without a tag.** First without one:

   ```sh
   cargo build --locked --release -p server
   ACCORDANCE_DATA_PATH=$(mktemp -d) ./target/release/accordance-server &
   sleep 5; curl -sI http://127.0.0.1:4991/ | grep -i x-accordance-version
   kill %1
   ```

   Expect `x-accordance-version: 0.1.0` (the package version), and the startup
   log reading `Accordance server v0.1.0`.

   Then with a tag:

   ```sh
   ACCORDANCE_VERSION=v0.2.0-beta.1 cargo build --locked --release -p server
   ```

   Run it the same way. Expect `x-accordance-version: 0.2.0-beta.1` and the
   log reading `v0.2.0-beta.1`. The value must change without
   `cargo clean`, which shows that `rerun-if-env-changed` works. If 4991 is
   taken, read the port from the startup log.

4. **Optional, the Docker image** (slow; it also builds the web client):

   ```sh
   docker build -f docker/server.Dockerfile --build-arg ACCORDANCE_VERSION=v0.2.0-beta.1 -t accordance-check .
   docker run --rm -d -p 4991:4991 --name accordance-check accordance-check
   sleep 5; curl -sI http://127.0.0.1:4991/ | grep -i x-accordance-version; docker stop accordance-check
   ```

   Expect `0.2.0-beta.1`.

## Report

For each check, report pass or fail, with the first error in full if one
fails. Also give the two version values seen in check 3.

Likely failure points:
- `cargo::` versus `cargo:` syntax in `crates/server/build.rs` (the file
  already used `cargo::`)
- an unused-item warning in `crates/app/src/update.rs` under `-D warnings` on
  Linux
- an import that only Windows uses in `crates/voice-engine/src/vaapi.rs`
