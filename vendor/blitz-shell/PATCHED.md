# blitz-shell 0.2.3, patched for accordance-rs

Unmodified copy of `blitz-shell` 0.2.3 from crates.io (MIT OR Apache-2.0,
<https://github.com/dioxuslabs/blitz>) with changes applied through
`[patch.crates-io]` in the workspace `Cargo.toml`:

- `set_window_event_hook`: the app registers a function that sees each window event
  with its `winit` window before Blitz handles it (`lib.rs`, called from
  `application.rs` `window_event`). Blitz keeps its windows private, so without this
  the app cannot remember whether the window was maximized or how large it was.
  Returning true consumes the event so the app can minimize without dropping
  the view.
- Linux and Windows tray events wake the UI event loop to show a window or quit by dropping
  the views and exiting the event loop.
- Retain winit's owned Wayland display until Dioxus drops the renderer clone it
  keeps outside the event loop, so Mesa EGL can finish tearing down on quit.
- Enable arboard's Wayland data-control backend on Linux and retain its
  clipboard owner for text shortcuts and copy actions. X11 remains a fallback.
- Re-export the Linux window naming extension from the same winit version Blitz
  uses so the app can match its Wayland ID and X11 class to the desktop entry.
- Re-export winit's window `Theme`, so the app can match colours it draws itself (the
  screen-share frame) to the theme that drives `prefers-color-scheme`.
- Enable Blitz DOM autofocus so the inline chat editor takes focus when opened.

Every edit is marked `accordance-rs patch`. Drop this copy when Blitz offers window
access to apps, or re-apply when updating Blitz.
- `mark_change` prints how long the next redraw takes, for `ACCORDANCE_DEBUG_LIGHT`.
