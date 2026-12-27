#!/usr/bin/env python3
"""Renders docs/design.md the way GitHub shows it, into one tall PNG, for checking a change.

    python3 tools/preview_design.py [out.png]

GitHub renders the Markdown, the Mermaid blocks and the SVG figures itself; nothing here is
needed to publish. This is for looking at the page from a shell: pandoc turns the Markdown
into HTML, GitHub's own stylesheet and Mermaid come from a CDN, and headless Chrome draws the
result. Needs pandoc, Chrome or Chromium, and the network. The browser is looked for at its
macOS place and then on PATH; set CHROME to name another. Crop the PNG into pieces before
reading it; at 1000 px wide the whole page is several screens tall.
"""
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile

root = pathlib.Path(__file__).resolve().parent.parent
out = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "design-preview.png").resolve()
mac_chrome = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
chrome = os.environ.get("CHROME") or (mac_chrome if os.path.exists(mac_chrome) else None) or next(
    (found for name in ("google-chrome", "chromium", "chromium-browser") if (found := shutil.which(name))), None)
if not chrome:
    sys.exit("no Chrome or Chromium found; set CHROME to its path")

body = subprocess.run(
    ["pandoc", "-f", "gfm", "-t", "html", str(root / "docs" / "design.md")],
    capture_output=True, text=True, check=True).stdout

page = f"""<!doctype html>
<html><head><meta charset="utf-8">
<base href="file://{root / 'docs'}/">
<link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/github-markdown-css@5/github-markdown-light.min.css">
<style>
  body {{ margin: 0; background: #fff; }}
  .markdown-body {{ box-sizing: border-box; max-width: 980px; margin: 0 auto; padding: 32px; }}
</style>
</head><body><article class="markdown-body">
{body}
</article>
<script type="module">
  import mermaid from "https://cdn.jsdelivr.net/npm/mermaid@11/dist/mermaid.esm.min.mjs";
  for (const pre of document.querySelectorAll("pre.mermaid")) {{
    const div = document.createElement("div");
    div.className = "mermaid";
    div.textContent = pre.textContent;
    pre.replaceWith(div);
  }}
  await mermaid.run({{ querySelector: ".mermaid" }});
  document.title = "mermaid-done";
</script>
</body></html>"""

with tempfile.TemporaryDirectory() as tmp:
    html = pathlib.Path(tmp) / "design-preview.html"
    html.write_text(page)
    # First pass: the DOM after Mermaid ran, to count diagrams and catch syntax errors.
    probe = subprocess.run(
        [chrome, "--headless=new", "--virtual-time-budget=15000", "--window-size=1000,800",
         "--dump-dom", f"file://{html}"],
        capture_output=True, text=True).stdout
    # Second pass: the picture. Tall enough for the whole page; the tail is blank.
    subprocess.run(
        [chrome, "--headless=new", "--virtual-time-budget=15000", "--hide-scrollbars",
         "--window-size=1000,16000", f"--screenshot={out}", f"file://{html}"],
        capture_output=True, text=True, check=True)
    diagrams = probe.count('<div class="mermaid"')
    drawn = probe.count('<svg')
    errors = probe.count("Syntax error in text")
print(f"{out}: {diagrams} mermaid blocks, {errors} with syntax errors; {drawn} inline svg elements after render")
if errors or not diagrams:
    sys.exit(1)
