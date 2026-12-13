"""Check the root index, local links and heading fragments throughout docs/."""

import re
from pathlib import Path
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]


def check_docs(root):
    root = root.resolve()
    documents = sorted(root.glob("*.md")) + sorted((root / "docs").rglob("*.md"))
    links = []
    headings = {}
    errors = []
    for page in documents:
        headings[page] = set()
        fence = None
        for number, line in enumerate(page.read_text(encoding="utf-8").splitlines(), 1):
            if fence:
                if line.strip() == fence:
                    fence = None
                continue
            block = re.match(r"^\s*(\x60{3,}|~{3,})", line)
            if block:
                fence = block[1]
                continue
            heading = re.match(r"^#{1,6}\s+(.+)", line)
            if heading:
                base = re.sub(r"[^\w -]", "", heading[1].lower()).strip().replace(" ", "-")
                slug = base
                suffix = 0
                while slug in headings[page]:
                    suffix += 1
                    slug = f"{base}-{suffix}"
                headings[page].add(slug)
            for raw in re.findall(r"\]\(([^)]+)\)", re.sub(r"\x60[^\x60]*\x60", "", line)):
                target = urlsplit(raw)
                if target.scheme or target.netloc:
                    continue
                path = (page.parent / unquote(target.path)).resolve() if target.path else page
                links.append((page, number, path, unquote(target.fragment)))
        if fence:
            errors.append(f"{page.relative_to(root)}: unclosed code fence")
    index = root / "README.md"
    listed = {target for page, _, target, _ in links if page == index}
    for path in documents:
        if path not in listed and path not in {index, root / "AGENTS.md"}:
            errors.append(f"README.md: missing entry for {path.relative_to(root)}")
    for page, number, target, anchor in links:
        label = f"{page.relative_to(root)}:{number}"
        if not target.is_relative_to(root) or not target.is_file():
            errors.append(f"{label} missing project file {target.name}")
        elif anchor and target in headings and anchor not in headings[target]:
            errors.append(f"{label} missing heading {target.name}#{anchor}")
    if errors:
        raise SystemExit("\n".join(errors))
    print(f"Checked {len(documents)} Markdown files and {len(links)} local links.")


if __name__ == "__main__":
    check_docs(ROOT)
