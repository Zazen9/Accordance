# Mobile and console roadmap

Deferred until desktop (Windows, macOS) and the Docker server are
production-ready. Then: Android MVP, gauge demand, native iOS only if
justified, console only on demand.

| Platform | Feasibility | Approach | Needs | Estimate |
| --- | --- | --- | --- | --- |
| Android | Medium-high | Kotlin shell, WebView with the Dioxus web build, native bridge (MediaProjection for screen, AudioRecord for mic). WebView apps are fine on Play Store. | Android Studio, devices, Play account ($25) | 6–12 weeks |
| iOS/iPad | Low without iOS expertise | MVP: WKWebView + Dioxus web + native media bridge. Production: Swift UI over Rust FFI, WebRTC with VideoToolbox. | Mac + Xcode, devices, Apple Developer ($99/yr), Swift skills | MVP 4–8 weeks; native 3–6 months |
| Xbox | Medium | Windows app via Windows on Xbox with controller navigation, or a UWP app. | Dev-mode Xbox, Windows SDK, MS Developer Program | — |

iOS hurdles: App Store expects native UI, WebRTC capture is restricted, full
screen capture needs a system extension.

Code reuse: keep `accordance-api` and `server` unchanged, add mobile UI
wrappers around `app`, share `voice-engine` media logic where possible.
