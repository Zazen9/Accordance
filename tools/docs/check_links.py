#!/usr/bin/env python3
"""Check that relative links and #anchors in the directive Markdown resolve.

Run from the repository root. Skips vendor/, docs/archive/ and website/docs/
(the site resolves those through docs.html)."""
import re, sys, pathlib, subprocess
files = subprocess.run(["git","ls-files","*.md"],capture_output=True,text=True).stdout.split()
files = [f for f in files if not f.startswith(("vendor/", "docs/archive/", "website/docs/"))]
def slugs(p):
    s=set()
    for l in p.read_text().splitlines():
        if l.startswith("#"):
            t=l.lstrip("#").strip().lower()
            t=re.sub(r"[^\w\- ]","",t).replace(" ","-"); s.add(t)
    return s
bad=0
for f in files:
    p=pathlib.Path(f)
    for m in re.finditer(r"\]\(([^)\s]+)\)", p.read_text()):
        url=m.group(1)
        if re.match(r"[a-z]+:",url): continue
        path,_,anchor=url.split("?")[0].partition("#")
        tgt=(p.parent/path).resolve() if path else p.resolve()
        if not tgt.exists(): print(f"{f}: missing {url}"); bad+=1; continue
        if anchor and tgt.suffix==".md" and anchor not in slugs(tgt): print(f"{f}: no anchor {url}"); bad+=1
sys.exit(1 if bad else 0)
