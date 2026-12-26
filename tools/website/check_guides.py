#!/usr/bin/env python3
"""Smoke-test the extracted website using Chrome's offline file viewer."""

import json
import re
import shutil
import subprocess
import sys
from html import escape
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.parse import parse_qs, quote, urljoin, urlsplit
from zipfile import ZipFile

from package import HtmlLinks, NOTICES, SITE


def check_guides(root):
    chrome = shutil.which("google-chrome") or shutil.which("google-chrome-stable")
    if not chrome:
        raise SystemExit("Google Chrome is required for the offline guide test")
    licenses = (root / "licenses.html").read_text(encoding="utf-8")
    # The website covers every platform, including notices behind Rust cfg flags.
    about = (SITE.parent / "crates/app/src/settings/licenses.rs").read_text(encoding="utf-8")
    sources = re.findall(r'notice!\(\s*"[^"]+"\s*,\s*"([^"]+)"', about)
    if not sources or len(sources) != about.count("notice!("):
        raise SystemExit("Could not read all notice paths from Settings → About")
    sources.append("licenses/rust.txt")  # About embeds a subset for each product.
    missing = set(sources).difference(NOTICES.values())
    if missing:
        raise SystemExit(f"About notices missing from the website: {sorted(missing)}")
    for title, path in NOTICES.items():
        body = (SITE.parent / path).read_text(encoding="utf-8")
        if f"<summary>{escape(title)}</summary><pre>{escape(body)}</pre>" not in licenses:
            raise SystemExit(f"Missing or changed license text for {title}")
    print(f"Verified {len(NOTICES)} packaged notices against repository files.")
    docs = root / "docs"
    if (docs / "docs-data.js").read_bytes() != (SITE / "docs/docs-data.js").read_bytes():
        raise SystemExit("Stale docs-data.js. Run tools/website/package.py with --refresh-docs.")
    index = json.loads((docs / "docs.json").read_text(encoding="utf-8"))
    viewer = (docs / "docs.html").as_uri()
    headings = {}
    guide_links = HtmlLinks((root / "index.html").read_text(encoding="utf-8")).links
    for page in (item["page"] for group in index.values() for item in group["items"]):
        source = (docs / page).read_text(encoding="utf-8")
        title = escape(source.splitlines()[0].removeprefix("# "), quote=False)
        result = subprocess.run(
            [chrome, "--headless", "--disable-background-networking", "--no-first-run",
             f"--user-data-dir={root / 'profile'}", "--dump-dom", viewer + "?page=" + quote(page, safe="")],
            capture_output=True, text=True, timeout=20,
        )
        if result.returncode:
            raise SystemExit(f"{page}: Chrome failed\n{result.stderr}")
        article = re.search(r"<article\b[^>]*>(.*?)</article>", result.stdout, re.S)
        if not article or f"<h1>{title}</h1>" not in article[1]:
            raise SystemExit(f"{page}: guide failed to render")
        rendered = HtmlLinks(article[1])
        headings[page] = rendered.ids
        guide_links.extend(rendered.links)
        for href in re.findall(r"\]\((docs\.html[^)]*)\)", source):
            if urljoin(viewer, href) not in rendered.links:
                raise SystemExit(f"{page}: missing offline link to {href}")
        for link in rendered.links:
            url = urlsplit(link)
            if url.scheme == "file" and url._replace(query="", fragment="").geturl() != viewer:
                raise SystemExit(f"{page}: unexpected local file link")
        if "| --- |" in source and ("<thead>" not in article[1] or "<tbody>" not in article[1]):
            raise SystemExit(f"{page}: table failed to render")
    for link in guide_links:
        url = urlsplit(link)
        if url.path.endswith("/docs.html") and url.fragment:
            target = parse_qs(url.query).get("page", ["index.md"])[0]
            if url.fragment not in headings.get(target, set()):
                raise SystemExit(f"Missing guide heading for {link}")
    print(f"Verified {len(headings)} offline guides in Chrome.")


if __name__ == "__main__":
    with TemporaryDirectory() as directory, ZipFile(sys.argv[1]) as archive:
        archive.extractall(directory)
        check_guides(Path(directory))
