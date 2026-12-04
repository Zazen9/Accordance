# blitz-dom 0.2.4

Vendored from crates.io under MIT OR Apache-2.0. The workspace patch adds
wrapped, content-sized layout for textareas marked with `data-grow`. The
composer supplies the height limit in CSS. The renderer measures with the
same editor used for selection and typing, exposes scroll overflow, and
keeps the caret visible after edits. The native scrollbar supports wheel,
track clicks, and dragging. Multiline Enter dispatches an input event so
Shift+Enter updates the controlled chat draft.

It also drops a dead `*anonymous_block_id = None` in `layout/construct.rs`
that newer rustc flags as `unused_assignments` under `-D warnings`.
