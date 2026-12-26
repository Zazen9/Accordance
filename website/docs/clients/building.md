# Build from source

For a deployment, use the published Docker image. For a local server build from a checkout, start with the same Dockerfile the release workflow uses.

```sh
docker build -f docker/server.Dockerfile -t accordance:local .
```

The Dockerfile builds the Dioxus web bundle and the Rust server with its native mediasoup worker. To try the resulting image with Compose, set the Accordance service image to `accordance:local` and follow the [server setup guide](docs.html?page=setup%2Findex.md).

For Rust development, use the toolchain and platform dependencies in the [CI workflow](https://github.com/Zazen9/Accordance/blob/main/.github/workflows/ci.yml). The desktop packaging workflow also documents the Linux dependencies and the Dioxus CLI version for building the [Linux AppImage](https://github.com/Zazen9/Accordance/blob/main/.github/workflows/linux-appimage.yml).

On Ubuntu x64, install `libva-dev` before compiling the desktop client. Run `pkg-config --modversion libva libva-drm` to check that WebRTC can find the development files for its VA-API H.264 encoder. Screen sharing uses FFmpeg separately and probes GPU support at runtime.
