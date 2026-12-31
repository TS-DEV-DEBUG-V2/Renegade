"""Puts the pages together: python build.py. Every page is one of pages/ inside of the same frame."""
import pathlib

here = pathlib.Path(__file__).parent
REPO = "https://github.com/TS-DEV-DEBUG-V2/Renegade"
PAGES = {
    "index": ("Renegade, a Nintendo Switch emulator written in Rust", "Home"),
    "guides": ("Guides for Renegade", "Guides"),
    "compatibility": ("What runs in Renegade", "Compatibility"),
}
ABOUT = "Renegade is a free Nintendo Switch emulator written from scratch in Rust. For homebrew, and games from your own console."

for name, (title, _) in PAGES.items():
    links = "".join(
        f'<a href="{other}.html"{" aria-current=page" if other == name else ""}>{label}</a>' for other, (_, label) in PAGES.items()
    )
    body = (here / "pages" / f"{name}.html").read_text(encoding="utf-8")
    (here / f"{name}.html").write_text(f"""<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<meta name="description" content="{ABOUT}">
<meta property="og:title" content="{title}">
<meta property="og:description" content="{ABOUT}">
<meta property="og:image" content="https://ts-dev-debug-v2.github.io/Renegade/media/banner.png">
<link rel="icon" href="media/logo.svg" type="image/svg+xml">
<link rel="stylesheet" href="site.css">
</head>
<body>
<a class="skip" href="#main">Skip to the content</a>
<header class="top"><div class="wrap">
<a class="brand" href="index.html"><img src="media/logo.svg" alt="">RENEGADE</a>
<nav aria-label="Pages">{links}<a href="{REPO}">GitHub</a></nav>
</div></header>
<main id="main">
{body}</main>
<footer><div class="wrap">
<p>Renegade does not enable piracy. It contains no games, no keys, no firmware and no code of Nintendo, and it does not decrypt anything. It is not affiliated with, or endorsed by, Nintendo. Nintendo Switch is their trademark.</p>
<p>Copyright 2026 TS-DEV-DEBUG-V2. Free software under the <a href="{REPO}/blob/main/LICENSE">AGPL 3.0</a>.</p>
</div></footer>
</body>
</html>
""", encoding="utf-8", newline="\n")
