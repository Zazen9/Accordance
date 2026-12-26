"""Generate licenses/rust.txt from the locked release trees. Run from the repo root."""

from collections import defaultdict
import os
from pathlib import Path
import re
import subprocess

LICENSES = Path("licenses")
CACHE = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")) / "registry/src"
BUILDS = [
    ("web", "wasm32-unknown-unknown", "app", "web"),
    ("web", "wasm32-unknown-unknown", "rnnoise-worklet", ""),
    ("windows", "x86_64-pc-windows-msvc", "app", "native,nvenc"),
]
for arch in ["x86_64", "aarch64"]:
    target = arch + "-unknown-linux-gnu"
    BUILDS.extend([("linux", target, "app", "native,vaapi"), ("server", target, "server", "")])


def inventory():
    packages = defaultdict(set)
    for product, target, package, features in BUILDS:
        args = [
            "cargo", "tree", "--offline", "--locked", "--target", target,
            "-p", package, "-e", "normal,no-proc-macro", "--prefix", "none",
            "--format", "{p}|{l}",
        ]
        if features:
            args.extend(["--no-default-features", "--features", features])
        for line in subprocess.check_output(args, text=True).splitlines():
            name, terms = line.removesuffix(" (*)").split("|")
            if " (" in name:  # workspace and vendor paths are reviewed in LICSPLIT.md
                if "git+" in name or "https://" in name:
                    raise ValueError(f"Review git dependency: {name}")
                continue
            if not terms:
                raise ValueError(f"Review undeclared license: {name}")
            packages[name, terms].add(product)
    return packages


def notices(package, terms):
    directory = package.replace(" v", "-")
    root = next(CACHE.glob(f"index.crates.io-*/{directory}"), None)
    if not root:
        raise FileNotFoundError(f"Run cargo fetch --locked for {package}")
    for path in sorted(root.rglob("*")):
        if path.is_file() and re.match(
            r"^(licen[cs]e|copyright|copying|notice|unlicense|authors|patents)\b",
            path.name, re.I,
        ):
            yield path
    # Some monorepos omit the workspace license from individual packages.
    if terms == "MPL-2.0":
        yield LICENSES / "supplemental/MPL-2.0.txt"
    elif terms == "ISC" and directory.startswith("mediasoup-"):
        yield LICENSES / "mediasoup.txt"
    elif "Apache-2.0" in terms:
        yield Path("vendor/libwebrtc/LICENSE")
    elif terms in {"CC0-1.0", "BSL-1.0", "WTFPL"}:
        yield LICENSES / "supplemental" / (terms + ".txt")
    elif terms == "MIT" and package.split()[0] in {
        "dioxus-logger", "taffy", "void", "sledgehammer_bindgen", "sledgehammer_utils", "zbus_xml"
    }:
        name = package.split()[0]
        yield LICENSES / "supplemental" / ((name if name in {"void", "taffy"} else "MIT") + ".txt")


def generate():
    index = [
        "Accordance • Rust dependency notices",
        "Locked normal dependencies by product, including optional upstream terms.",
        "Source archives for these versions, including MPL-covered files, are linked below.",
        "See LICSPLIT.md for local sources, other components and distribution obligations.",
        "Numbers in brackets refer to the full notices following the package list.\n",
    ]
    texts = {}
    for (package, terms), targets in sorted(inventory().items()):
        refs = set()
        for path in notices(package, terms):
            body = "\n".join(line.rstrip() for line in path.read_text(encoding="utf-8").strip().splitlines())
            if body:
                number, _ = texts.setdefault(" ".join(body.split()), (len(texts) + 1, body))
                refs.add(number)
        if not refs:
            raise ValueError(f"Missing notices for {package}")
        name, version = package.split(" v")
        index.append(f"{package} ({', '.join(sorted(targets))}) • {terms} {sorted(refs)}")
        index.append(f"https://crates.io/api/v1/crates/{name}/{version}/download")
    return "\n".join(index) + "".join(f"\n\n== [{i}]\n\n{body}" for i, body in texts.values()) + "\n"


if __name__ == "__main__":
    (LICENSES / "rust.txt").write_text(generate(), encoding="utf-8")
