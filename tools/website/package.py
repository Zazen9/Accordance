#!/usr/bin/env python3
"""Validate the public website and package it for a static host."""

import argparse
import json
import re
from html import escape
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import parse_qs, unquote, urlsplit
from zipfile import ZIP_DEFLATED, ZipFile

SITE = Path(__file__).resolve().parents[2] / "website"

# Only these public files may be included from outside the website.
NOTICES = {
    "Accordance source · MIT": "LICENSE",
    "mediasoup server · ISC": "licenses/mediasoup.txt",
    "mediasoup worker dependencies": "licenses/worker.txt",
    "mediasoup-client, sdp-transform and H.264 signaling": "crates/mediasoup-signaling/NOTICE",
    "NVIDIA API headers and SDK samples": "licenses/native/nvidia.txt",
    "Silero VAD · MIT": "crates/speech-gate/SILERO-LICENSE",
    "GigaEdge Enhance · MIT": "crates/rustyedge-ultra/weights/LICENSE-GigaEdge.txt",
    "nnnoiseless and RNNoise · BSD": "licenses/nnnoiseless.txt",
    "OpenMoji · CC BY-SA 4.0": "crates/app/assets/openmoji/README.md",
    "Atkinson Hyperlegible Next · OFL": "crates/app/assets/fonts/atkinsonhyperlegiblenext-OFL.txt",
    "Inter · OFL": "crates/app/assets/fonts/inter-OFL.txt",
    "Source Sans 3 · OFL": "crates/app/assets/fonts/sourcesans3-OFL.txt",
    "Rust dependencies and source downloads": "licenses/rust.txt",
    "Blitz · MIT": "licenses/native/blitz-MIT.txt",
    "LiveKit bindings · Apache 2.0": "vendor/libwebrtc/LICENSE",
    "LiveKit patches, bindings and Implib.so": "vendor/webrtc-sys/NOTICE.md",
    "WebRTC and codecs · Linux ARM64": "licenses/native/webrtc/linux-arm64-release-LICENSE.md",
    "WebRTC and codecs · Linux x64": "licenses/native/webrtc/linux-x64-release-LICENSE.md",
    "WebRTC and codecs · Windows x64": "licenses/native/webrtc/win-x64-release-LICENSE.md",
    "AppImage runtime": "licenses/native/appimage-runtime.txt",
    "FFmpeg, x264, x265 and ZVBI · Linux ARM64 v0.2.5": "licenses/native/linux-media-v0.2.5.txt",
    "Mozilla Public License 2.0": "licenses/supplemental/MPL-2.0.txt",
    "GNU LGPL 2.1": "licenses/LGPL-2.1.txt",
    "GNU LGPL 3": "licenses/LGPL-3.0.txt",
    "GNU GPL 2": "licenses/GPL-2.0.txt",
    "GNU GPL 3": "licenses/GPL-3.0.txt",
    "Distribution review and source locations": "LICSPLIT.md",
}


def license_page():
    template = (SITE / "licenses.html").read_text(encoding="utf-8")
    entries = []
    for name, source in NOTICES.items():
        path = (SITE.parent / source).resolve()
        if not path.is_relative_to(SITE.parent):
            raise SystemExit(f"Invalid notice path {source}")
        text = path.read_text(encoding="utf-8")
        entries.append(f"<details><summary>{escape(name)}</summary><pre>{escape(text)}</pre></details>")
    return template.replace("<!-- notices -->", "\n".join(entries))


class HtmlLinks(HTMLParser):
    def __init__(self, html):
        super().__init__()
        self.links = []
        self.ids = set()
        self.feed(html)

    def handle_starttag(self, tag, attrs):
        for name, value in attrs:
            if value is None:
                continue
            if name in {"href", "src"}:
                self.links.append(value)
            if name == "id":
                self.ids.add(value)


def site_files():
    paths = [SITE / name for name in ("index.html", "licenses.html", "styles.css", "landing.css", "themes.css")]
    for directory in ("assets", "docs"):
        paths.extend(
            path
            for path in (SITE / directory).rglob("*")
            if path.is_file() and not any(part.startswith(".") for part in path.relative_to(SITE).parts)
        )
    return set(paths)


def validate(files):
    errors = []
    html_pages = {}
    for path in sorted(files):
        if not path.is_file() or not path.resolve().is_relative_to(SITE.resolve()):
            errors.append(f"{path.relative_to(SITE)}: missing or outside the website")
        elif path.suffix == ".html":
            html_pages[path] = HtmlLinks(path.read_text(encoding="utf-8"))

    config = json.loads((SITE / "docs/docs.json").read_text(encoding="utf-8"))
    indexed = [item["page"] for group in config.values() for item in group["items"]]
    actual = {path.relative_to(SITE / "docs").as_posix() for path in files if path.suffix == ".md"}
    if len(indexed) != len(set(indexed)):
        errors.append("docs/docs.json: duplicate guide")
    for name in sorted(set(indexed) ^ actual):
        errors.append(f"docs/docs.json: {name} is missing from the index or the site")
    viewer = SITE / "docs/docs.html"
    fallback = re.search(r"<noscript>(.*?)</noscript>", viewer.read_text(encoding="utf-8"), re.S)
    fallback_links = HtmlLinks(fallback[1]).links if fallback else []
    for name in sorted(actual):
        if name not in fallback_links:
            errors.append(f"docs/docs.html: missing no-script link for {name}")
        if not (SITE / "docs" / name).read_text(encoding="utf-8").startswith("# "):
            errors.append(f"docs/{name}: expected a document title")

    links = [(path, path, page.links) for path, page in html_pages.items()]
    for name in sorted(actual):
        path = SITE / "docs" / name
        markdown = path.read_text(encoding="utf-8")
        markdown = re.sub(r"```[^\n]*\n[\s\S]*?```", "", markdown)
        links.append((path, SITE / "docs/docs.html", re.findall(r"\]\(([^)]+)\)", markdown)))

    for source, base, urls in links:
        for url in urls:
            parsed = urlsplit(url)
            if parsed.scheme or parsed.netloc:
                continue
            target = (base.parent / unquote(parsed.path)).resolve() if parsed.path else base
            if target.is_dir():
                target /= "index.html"
            if target not in files:
                errors.append(f"{source.relative_to(SITE)}: missing target {url}")
                continue
            if target == SITE / "docs/docs.html":
                for requested in parse_qs(parsed.query).get("page", []):
                    if requested not in indexed:
                        errors.append(f"{source.relative_to(SITE)}: unknown guide {url}")
            elif parsed.fragment and target in html_pages and unquote(parsed.fragment) not in html_pages[target].ids:
                errors.append(f"{source.relative_to(SITE)}: missing anchor {url}")

    if errors:
        raise SystemExit("\n".join(errors))
    print(f"Validated {len(indexed)} guides and local site links.")


def docs_bundle():
    docs = SITE / "docs"
    index = json.loads((docs / "docs.json").read_text(encoding="utf-8"))
    guides = {
        item["page"]: (docs / item["page"]).read_text(encoding="utf-8")
        for group in index.values()
        for item in group["items"]
    }
    payload = json.dumps({"index": index, "guides": guides}, ensure_ascii=True)
    return "// Generated by tools/website/package.py. Edit the Markdown sources.\n" + (
        f"window.accordanceDocs = {payload};\n"
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="path to the output ZIP")
    parser.add_argument("--refresh-docs", action="store_true", help="also refresh the offline guide bundle in website/docs")
    args = parser.parse_args()
    files = site_files()
    validate(files)
    bundle = docs_bundle()
    if args.refresh_docs:
        (SITE / "docs/docs-data.js").write_text(bundle, encoding="utf-8")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with ZipFile(args.output, "w", compression=ZIP_DEFLATED) as archive:
        for path in sorted(files):
            relative = path.relative_to(SITE)
            if relative.as_posix() == "docs/docs-data.js":
                archive.writestr(relative.as_posix(), bundle)
            elif relative.as_posix() == "licenses.html":
                archive.writestr("licenses.html", license_page())
            else:
                archive.write(path, relative)
    print(f"Packaged {len(files)} files in {args.output}.")


if __name__ == "__main__":
    main()
