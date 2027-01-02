"""Refresh the searchable reference after editing docs/llms.txt."""

from html import escape
from pathlib import Path
import re
import sys
from textwrap import dedent

docs = Path(__file__).resolve().parents[1] / "docs"
page = docs / "reference.html"
template = page.read_text()
marker = "<!-- Generated from docs/llms.txt by scripts/render-reference.py -->"
prefix, tail = template.split(marker)
suffix = tail[tail.index("\n      </div>"):]
anchors = re.findall(r'<a href="#([a-z]+)">', prefix)
sections = re.split(r"^## ", (docs / "llms.txt").read_text(), flags=re.M)[1:]


def inline(text):
    return re.sub(r"`([^`]+)`", r"<code>\1</code>", escape(text, quote=False))


def render(section, anchor):
    title, body = section.strip().split("\n", 1)
    title = re.sub(r"^\d+\. ", "", title)
    yield f'<section id="{anchor}"><h2>{escape(title)}</h2>'
    # The source uses paragraphs, numbered rules, bullet items and fenced Axiom.
    for i, chunk in enumerate(re.split(r"^ *`{3}(?:axiom)? *$", body, flags=re.M)):
        if i % 2:
            yield f"<pre><code>{escape(dedent(chunk).strip())}</code></pre>"
            continue
        for entry in re.split(r"\n\s*\n|\n(?=- |\d+\. )", chunk.strip()):
            if entry.startswith("### "):
                yield f"<h3>{inline(entry[4:])}</h3>"
            elif entry:
                text = re.sub(r"^(?:- |\d+\. )", "", entry)
                yield "<p>" + inline(re.sub(r"\n +\- ", "\n• ", text)).replace("\n• ", "<br>• ") + "</p>"
    yield "</section>"


lines = [line for section, anchor in zip(sections, anchors, strict=True)
         for line in render(section, anchor)]
result = prefix + marker + "\n        " + "\n        ".join(lines) + suffix
if "--check" in sys.argv:
    if template != result:
        sys.exit("Reference out of date. Run python3 scripts/render-reference.py")
else:
    page.write_text(result)
