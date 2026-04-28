"""Bundle examples/manga-site/ into a single self-contained HTML file with
the manga PNG inlined as a base64 data URL. Output: examples/manga.html.
"""
import base64
import os

ROOT = "/home/riddim/projekte/ant-browser"
SITE = os.path.join(ROOT, "examples", "manga-site")
OUT  = os.path.join(ROOT, "examples", "manga.html")

with open(os.path.join(SITE, "manga.png"), "rb") as f:
    png_b64 = base64.b64encode(f.read()).decode("ascii")
img_data_url = f"data:image/png;base64,{png_b64}"

with open(os.path.join(SITE, "style.css"), "r", encoding="utf-8") as f:
    css = f.read()

with open(os.path.join(SITE, "app.js"), "r", encoding="utf-8") as f:
    js = f.read()

with open(os.path.join(SITE, "index.html"), "r", encoding="utf-8") as f:
    html = f.read()

# 1. Drop external <link rel="stylesheet"> and <script src=...>; replace
#    with inline <style> and <script>.
html = html.replace(
    '<link rel="stylesheet" href="style.css" />',
    f'<style>\n{css}\n</style>',
)
html = html.replace(
    '<script src="app.js"></script>',
    f'<script>\n{js}\n</script>',
)
# 2. Replace the <img src="manga.png"> with the inline data URL.
html = html.replace('src="manga.png"', f'src="{img_data_url}"')

with open(OUT, "w", encoding="utf-8") as f:
    f.write(html)

size_mb = os.path.getsize(OUT) / 1024 / 1024
print(f"wrote {OUT} ({size_mb:.2f} MB)")
