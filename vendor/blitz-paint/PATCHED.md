# blitz-paint 0.2.1, patched for accordance-rs

Unmodified copy of `blitz-paint` 0.2.1 from crates.io (MIT OR Apache-2.0,
<https://github.com/dioxuslabs/blitz>) with these changes, applied through
`[patch.crates-io]` in the workspace `Cargo.toml`:

- `<input type="password">` paints a dot per glyph instead of the text
  (`render.rs` `draw_text_input_text`, `text.rs` `stroke_masked_text`). Blitz 0.2.4
  otherwise shows passwords in clear text, a release blocker for the desktop renderer
  (see `docs/PLAN.md`).

- The text caret uses the element's text colour instead of black, which is invisible
  on dark themes (`render.rs` `draw_text_input_text`).

- A border edge with zero width is not painted (`render.rs` `draw_border_edge`).
  Upstream fills every edge's shape, and a zero-height one anti-aliases into a faint
  hairline in the text colour under headings, names and buttons.

- `background-size: cover` always fills the box and `contain` always fits inside it
  (`render/background.rs` `compute_background_size`). Upstream swaps them when the image
  is larger than the box, which left bars on voice tile backgrounds.

- The growing chat textarea paints its scrollbar thumb above the clipped text
  (`render.rs` `render_element`). The DOM patch handles scrollbar interaction.

Upstream Blitz 0.2.4 also ignores `font-family` inside inputs (its editor copies only
font size, line height and colour), so the masked dots are spaced evenly rather than
by glyph advance.

Every edit is marked `accordance-rs patch`. Drop this copy when upstream masks password
fields, or when updating Blitz (re-apply or retire the change then).
