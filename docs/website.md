# The website

The Web Horizon site is the launcher plus a few pages in the launcher's look: **Get it**, **Mods**, **Docs**, **Legal** and
the page that shows one doc. They live in `web/` beside `index.html` (the launcher), and they read two generated files.

| File | What it is |
|---|---|
| `web/get.html`, `mods.html`, `docs.html`, `legal.html`, `doc.html` | One small page each; they load `site.css` and `site.js` |
| `web/site.js` | The shared side bar and the page views (plain DOM, no libraries) |
| `site.css` | Generated: the design tokens, the launcher's `style.css` and its fonts, and the site's own rules |
| `site.json` | Generated: every Markdown page of the repository as HTML, the doc groups, the legal list and the mod catalogue |

## Build and serve

```sh
python3 tools/build_site.py --pages dist/site-pages --catalogue catalogue.json
cp web/get.html web/mods.html web/docs.html web/legal.html web/doc.html web/site.js dist/site-pages/
python3 -m http.server --directory dist/site-pages
```

Put the built client (`index.html` and the files it loads) in the same folder to serve the whole site. `catalogue.json` is the
mod build's catalogue; without it the Mods page says so. `web build all` builds `site.json` and `site.css` and attaches them,
and `web-site.html`, to the client release.

`python3 tools/build_site.py --out site.html` makes the whole site as one file instead (used for a quick preview or a host
that takes a single page).

## What goes in

Every `.md` file of the repository (the README, CONTRIBUTING, ROADMAP, THIRD_PARTY_NOTICES and `docs/**`) becomes a page; links
between them keep working, images are left out, and anything that is not a repository Markdown file is shown as plain text.
Nothing is loaded from another site and nothing from Minecraft is in the site.
