# Accordance Website Plan

This document tracks the plan for building the Accordance chat client website.

**Last updated:** 2026-12-02

Updated documentation:
- Responsive documentation shell styled to match the landing page.
- Sidebar links to every published guide, with a collapsible menu on narrow screens.
- Shareable guide links, section anchors, and previous and next navigation.
- Local Markdown rendering with a direct-file fallback when JavaScript is disabled.

## Status

### Landing Page ✓
- [x] Create main structure with navigation
- [x] Hero section highlighting key features
- [x] Get Accordance section for web, Linux release assets, and Docker setup
- [x] Actual web-client screenshots for chat, voice, and administration
- [x] Interactive workspace preview for every theme, using the client palettes
- [x] Features list (private, self-hosted, Rust codebase, quick, open source, good vibes)
- [x] Ko-fi support link in the footer
- [x] Responsive design for all screen sizes

### Documentation Section ✓
- [x] Create docs directory structure with subdirectories (setup, clients, web, faq)
- [x] Build markdown-based docs with left sidebar navigation
- [x] Responsive sidebar, article, and desktop section outline
- [x] No page reloads when viewing docs - dynamic content loading
- [x] Docker server setup guide with Docker Compose examples
- [x] Client installation for Linux desktop and web
- [x] Web browser usage instructions with browser requirements
- [x] FAQ section with common questions
- [x] Styled consistently with main site

## Features to Highlight

- Private & secure communications
- Self-hosted server (Rust codebase)
- Open source
- Quick setup
- Cross-platform (Web, Desktop)
- Open voice channels
- Direct messages
- Screen sharing

## Design Reference

Based on Archsage Sapphire theme from the Accordance workspace:
- Primary accent: `#a5bbff` (light blue)
- Dark theme canvas: `#191d25`
- Sidebar: `#20252e`
- Panel: `#262d38`
- Selected: `#364254`
- Text: `#f4f6fa`

## Tech Stack

- Static HTML/CSS/JS (no framework for simplicity)
- Client-side markdown processing via JavaScript
- GitHub Pages deployment ready

## Files Created

Website sources live in `website/` in the main Accordance repository.

### Main Site Files
- `index.html` - Landing page with hero, features, download sections
- `styles.css` - Shared site and documentation styles
- `landing.css` - Landing page layout and screenshot gallery
- `themes.css` - Interactive preview with palettes copied from the client stylesheet
- `PLAN.md` - This document

### Documentation Files
- `docs/docs.html` - Documentation page with sidebar navigation
- `docs/index.md` - Documentation home
- `docs/setup/index.md` - Server setup guide (Docker, building from source)
- `docs/setup/config.md` - Configuration file reference
- `docs/clients/index.md` - Linux desktop and web client installation
- `docs/clients/docker.md` - Docker deployment details
- `docs/clients/building.md` - Building from source guide
- `docs/web/index.md` - Web browser usage
- `docs/web/browser-support.md` - Browser compatibility
- `docs/faq/index.md` - Frequently asked questions
- `docs/README.md` - Docs directory README

## Preview and publish

From the repository root, run `python3 -m http.server 8000 --directory website`
and open `http://localhost:8000`. The packaged site also works if you open
`index.html` directly from the extracted ZIP.

Run **Package Website** manually in GitHub Actions to get a build for the selected
branch or tag. Download the **accordance-website** artifact and extract the
`accordance-website.zip` inside it. A pushed `v*` tag also attaches the ZIP to
the matching GitHub Release. If no release exists, the workflow creates a draft.

To package locally, run
`python3 tools/website/package.py /tmp/accordance-website.zip` from the repository
root. Add `--refresh-docs` after editing Markdown to update the repository’s
offline documentation preview. Extract the ZIP into your host's public directory, with `index.html` at the
root. Keep the `assets/` and `docs/` directories alongside it.

## Next Actions

- [ ] Verify the public GitHub release and Docker links once the first release is published
- [ ] Add support for additional platforms (e.g., specific Linux package managers)
- [ ] Create a demo video or GIF
- [x] Document first-run ownership, permissions, Docker updates, and common connection problems
- [ ] Expand platform-specific documentation as native builds are released
- [ ] Consider adding search functionality to docs
- [ ] Verify the ZIP on the production static host
