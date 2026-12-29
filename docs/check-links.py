#!/usr/bin/env python3
"""Checks the relative links of the repository's Markdown and of the built site.

Run it after docs/build.sh. External URLs are not fetched.
"""

import pathlib
import re
import subprocess
import sys

REPO = pathlib.Path(__file__).resolve().parent.parent
SITE = REPO / "docs/site"
ON_GITHUB = re.compile(r"https://github\.com/chris-zen/noctum-synth/(?:blob|tree)/main/([^#?]+)")
EXTERNAL = re.compile(r"^[a-z][a-z0-9+.-]*:")


def markdown():
    """Links of Markdown files to files of the repository."""
    listed = subprocess.run(
        ["git", "ls-files", "--cached", "--others", "--exclude-standard", "*.md"],
        cwd=REPO, capture_output=True, text=True, check=True,
    ).stdout.splitlines()
    for name in listed:
        path = REPO / name
        if name.startswith(("plans/", "bench/", ".cursor/plans/")) or not path.is_file():
            continue
        for link in re.findall(r"\]\(([^)\s]+)\)", path.read_text()):
            # A link to this repository on GitHub must name a file that is here.
            here = ON_GITHUB.match(link)
            if here:
                if not (REPO / here[1]).exists():
                    yield f"{name}: {link}"
                continue
            target = link.split("#")[0]
            # Links between the two books are checked in the built site.
            between_books = target.endswith(".html") and re.search(r"/(developers|guide)/", target)
            if target and not EXTERNAL.match(target) and not between_books:
                if not (path.parent / target).exists():
                    yield f"{name}: {link}"


def site():
    """Links, pictures and sounds of the built pages, with their anchors."""
    anchors = {}
    for page in SITE.rglob("*.html"):
        # mdBook's own pages repeat or move the links of the others.
        if page.name in ("print.html", "toc.html", "404.html"):
            continue
        for link in re.findall(r'(?:href|src)="([^"]*)"', page.read_text()):
            if EXTERNAL.match(link):
                continue
            target, _, anchor = link.partition("#")
            target = target.partition("?")[0]
            found = (page.parent / target).resolve() if target else page
            if found.is_dir():
                found = found / "index.html"
            broken = not found.exists()
            if not broken and anchor and found.suffix == ".html":
                if found not in anchors:
                    anchors[found] = set(re.findall(r'id="([^"]+)"', found.read_text()))
                broken = anchor not in anchors[found]
            if broken:
                yield f"site/{page.relative_to(SITE)}: {link}"


if not SITE.is_dir():
    sys.exit("docs/site is missing: run docs/build.sh first")
broken = sorted(set(markdown()) | set(site()))
print("\n".join(broken) or "all links resolve")
sys.exit(bool(broken))
