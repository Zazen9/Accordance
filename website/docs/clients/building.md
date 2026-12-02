# Build from source

For a deployment, use the published Docker image. For a local server build from a checkout, start with the same Dockerfile the release workflow uses.

```sh
docker build -f docker/server.Dockerfile -t accordance:local .
```

The Dockerfile builds the Dioxus web bundle and the Rust server with its native mediasoup worker. To try the resulting image with Compose, set the Accordance service image to `accordance:local` and follow the [server setup guide](docs.html?page=setup%2Findex.md).

For Rust development, use the toolchain and platform dependencies in the [CI workflow](https://github.com/Zazen9/accordance-rs/blob/main/.github/workflows/ci.yml). The desktop packaging workflow also documents the Linux dependencies and the Dioxus CLI version for building the [Linux AppImage](https://github.com/Zazen9/accordance-rs/blob/main/.github/workflows/linux-appimage.yml).
