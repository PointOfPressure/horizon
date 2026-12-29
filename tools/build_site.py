#!/usr/bin/env python3
"""The Web Horizon website as one HTML file, styled like the launcher.

    python3 tools/build_site.py --out dist/site/index.html [--catalogue catalogue.json]

It reuses the launcher's own stylesheet (web/style.css), design tokens and fonts (Pixelify Sans and Geist, SIL OFL), and its
shell: the same side bar, panels and buttons. Every Markdown file of the repository (README, CONTRIBUTING, docs/**) becomes a
page; the mod catalogue (the `catalogue.json` of the mod build) becomes the Mods page. Nothing is loaded from another site and
nothing from Minecraft is in it.
"""
from __future__ import annotations

import argparse
import base64
import html
import json
import os
import re
import sys

import markdown

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ROOT_DOCS = ["README.md", "CONTRIBUTING.md", "ROADMAP.md", "THIRD_PARTY_NOTICES.md"]
# Pages with a group of their own, in the order the Docs page shows them.
GROUPS = [
    ("Browser build and mods", ["docs/browser-", "docs/web-", "docs/native-mods", "docs/mods", "docs/mod-browser", "docs/modpacks", "docs/play-with-friends"]),
    ("Legal and policy", ["docs/legal-web", "docs/dmca", "docs/acceptable-use", "docs/trademarks", "docs/source-access", "docs/security", "THIRD_PARTY_NOTICES"]),
    ("Plans and roadmap", ["ROADMAP", "docs/FEATURES-PLAN", "docs/SODIUM-PLAN", "docs/browser-port-plan", "docs/browser-implementation-plan"]),
    ("Contributing", ["CONTRIBUTING", "docs/release-flow", "docs/parity-workflow", "docs/design-system", "docs/owners"]),
]
LEGAL = ["docs/legal-web", "docs/dmca", "docs/acceptable-use", "docs/trademarks", "docs/source-access", "docs/security", "THIRD_PARTY_NOTICES"]
RELEASES = "https://github.com/pxdns/Web-Horizon-Private/releases/latest"
FONTS = os.path.join(ROOT, "crates", "horizon-theme", "fonts")


def read(path: str) -> str:
    with open(os.path.join(ROOT, path), encoding="utf-8") as f:
        return f.read()


def collect() -> dict[str, str]:
    """Page id (the path without .md) -> path, for every Markdown file."""
    found = {}
    for name in ROOT_DOCS:
        if os.path.isfile(os.path.join(ROOT, name)):
            found[name[:-3]] = name
    for folder, _, files in os.walk(os.path.join(ROOT, "docs")):
        for name in sorted(files):
            if name.endswith(".md"):
                rel = os.path.relpath(os.path.join(folder, name), ROOT).replace(os.sep, "/")
                found[rel[:-3]] = rel
    return dict(sorted(found.items()))


def title_of(text: str, fallback: str) -> str:
    for line in text.splitlines():
        m = re.match(r"#\s+(.+?)\s*#*\s*$", line)
        if m:
            return re.sub(r"[`*_]", "", m.group(1))
    return fallback.rsplit("/", 1)[-1].replace("-", " ").replace("_", " ")


def render(path: str, ids: dict[str, str]) -> tuple[str, str]:
    text = read(path)
    title = title_of(text, path[:-3])
    body = markdown.markdown(text, extensions=["tables", "fenced_code", "sane_lists", "toc"], output_format="html")
    base = os.path.dirname(path)

    def link(m: re.Match) -> str:
        href = html.unescape(m.group(1))
        if href.startswith(("http://", "https://", "mailto:")):
            return f'href="{html.escape(href)}" target="_blank" rel="noopener noreferrer"'
        if href.startswith("#"):
            return 'href="#"'
        target, _, _frag = href.partition("#")
        full = os.path.normpath(os.path.join(base, target)).replace(os.sep, "/")
        if full.endswith(".md") and full[:-3] in ids:
            return f'href="#/doc/{full[:-3]}"'
        return 'data-src="1"'  # a source file or folder of the repository: shown as text

    body = re.sub(r'href="([^"]*)"', link, body)
    body = re.sub(r"<img[^>]*alt=\"([^\"]*)\"[^>]*>", lambda m: f"<em>{m.group(1)}</em>" if m.group(1) else "", body)
    body = re.sub(r"<img[^>]*>", "", body)
    if re.search(r"<script|<iframe|<object|<embed|onerror=|onload=", body, flags=re.I):
        sys.exit(f"{path}: has markup the site will not carry")
    return title, body


def group_of(page_id: str) -> str:
    for name, prefixes in GROUPS:
        if any(page_id == p or page_id.startswith(p) for p in prefixes):
            return name
    return "Game systems" if page_id.count("/") <= 1 else "Reference"


def fonts_css(css: str) -> str:
    def inline(m: re.Match) -> str:
        with open(os.path.join(FONTS, os.path.basename(m.group(1))), "rb") as f:
            return 'url("data:font/ttf;base64,' + base64.b64encode(f.read()).decode() + '")'

    return re.sub(r'url\("fonts/([^"]+)"\)', inline, css)


EXTRA_CSS = """
html, body { height: 100%; }
body { margin: 0; background: var(--page, #ece7f7); color: var(--ink, #1b1530); }
#launcher { height: 100%; }
.doc { max-width: 78ch; }
.doc h1 { font-size: clamp(28px, 4vw, 40px); margin: 0 0 var(--space-4, 16px); }
.doc h2 { margin: var(--space-6, 32px) 0 var(--space-3, 12px); font-size: 22px; }
.doc h3 { margin: var(--space-5, 24px) 0 var(--space-2, 8px); font-size: 18px; }
.doc h4 { margin: var(--space-4, 16px) 0 var(--space-2, 8px); font: 600 15px/1.3 var(--pixel, sans-serif); }
.doc p, .doc li { max-width: none; line-height: 1.6; }
.doc a { color: var(--accent, #5333c9); }
.doc code { font: 13px var(--mono, monospace); padding: 1px 5px; background: var(--well, #f3f0fb); border: 1px solid var(--rule, #e4ddf4); }
.doc pre { overflow-x: auto; padding: var(--space-3, 12px); background: var(--well, #f3f0fb); border: var(--block); }
.doc pre code { padding: 0; border: 0; background: none; }
.doc blockquote { margin: var(--space-3, 12px) 0; padding: var(--space-2, 8px) var(--space-4, 16px); background: var(--raised, #e9e3f8); border-left: 4px solid var(--accent, #5333c9); }
.doc blockquote p { margin: 0; }
.doc table { display: block; max-width: 100%; overflow-x: auto; border-collapse: collapse; margin: var(--space-3, 12px) 0; font-size: 14px; }
.doc th, .doc td { padding: 6px 10px; text-align: left; vertical-align: top; border: 1px solid var(--rule, #e4ddf4); }
.doc th { background: var(--raised, #e9e3f8); font-family: var(--pixel, sans-serif); }
.doc hr { border: 0; border-top: 2px solid var(--rule, #e4ddf4); margin: var(--space-5, 24px) 0; }
.doc [data-src] { color: inherit; text-decoration: underline dotted; }
.actions-row { display: flex; flex-wrap: wrap; gap: var(--space-3, 12px); margin-top: var(--space-4, 16px); }
.cards { display: grid; grid-template-columns: repeat(auto-fill, minmax(260px, 1fr)); gap: var(--space-3, 12px); }
.cards .panel { margin: 0; display: flex; flex-direction: column; gap: 6px; }
.cards h3 { margin: 0; font-size: 17px; }
.cards p { margin: 0; font-size: 14px; color: var(--ink-soft, #3b3354); max-width: none; }
.cards .meta { margin-top: auto; color: var(--muted, #585071); font: 12px var(--mono, monospace); }
.search { width: 100%; max-width: 420px; min-height: 40px; padding: 0 12px; margin-bottom: var(--space-4, 16px); font: 15px var(--font, sans-serif); color: var(--ink, #1b1530); background: var(--well, #f3f0fb); border: var(--block); }
.doclist { margin: 0 0 var(--space-5, 24px); padding: 0; list-style: none; columns: 2 320px; column-gap: var(--space-5, 24px); }
.doclist li { break-inside: avoid; margin: 0 0 6px; }
.doclist a { color: var(--accent, #5333c9); text-decoration: none; font-weight: 500; }
.doclist a:hover { text-decoration: underline; }
.doclist small { display: block; color: var(--muted, #585071); font: 11px var(--mono, monospace); }
.crumbs { margin-bottom: var(--space-3, 12px); font: 12px var(--mono, monospace); color: var(--muted, #585071); }
.crumbs a { color: var(--accent, #5333c9); }
.hero-title { font: 700 clamp(48px, 9vw, 96px)/0.95 var(--pixel, sans-serif); margin: 0; }
.tag { display: inline-block; margin: 0 6px 6px 0; padding: 2px 8px; font: 12px var(--mono, monospace); border: var(--block); background: var(--raised, #e9e3f8); }
@media (max-width: 760px) {
  #launcher { grid-template-columns: 1fr; grid-template-rows: minmax(0, 1fr) auto; }
  #nav { order: 2; flex-direction: row; padding: 6px; gap: 0; border-right: 0; border-top: var(--block); overflow-x: auto; }
  #nav .brand, #nav .nav-foot { display: none; }
  #nav .nav-list { flex-direction: row; width: 100%; justify-content: space-around; gap: 0; }
  #nav .nav-list a span { display: none; }
  #page { padding: 20px 16px 32px; }
  .doclist { columns: 1; }
}
"""

TEMPLATE = """<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<title>Web Horizon</title>
<style>
/*TOKENS*/
/*STYLE*/
/*EXTRA*/
</style>
</head>
<body>
<div id="launcher"></div>
<script type="application/json" id="data">/*DATA*/</script>
<script>
"use strict";
const DATA = JSON.parse(document.getElementById("data").textContent);
const el = (tag, attrs = {}, ...kids) => {
  const n = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === "html") n.innerHTML = v;
    else if (k.startsWith("on")) n.addEventListener(k.slice(2), v);
    else if (v !== false && v != null) n.setAttribute(k, v);
  }
  for (const k of kids.flat()) if (k != null) n.append(k.nodeType ? k : document.createTextNode(k));
  return n;
};
const ICONS = {
  home: ["..#..", ".###.", "#####", ".#.#.", ".###."],
  get: ["..#..", "..#..", "#####", ".###.", "..#.."],
  mods: ["##.##", "##.##", ".....", "##.##", "##.##"],
  docs: ["####.", "#..##", "#...#", "#...#", "#####"],
  legal: ["#####", ".###.", ".###.", "..#..", ".###."],
};
const icon = (id) => {
  const s = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  s.setAttribute("viewBox", "0 0 5 5");
  s.setAttribute("aria-hidden", "true");
  s.innerHTML = ICONS[id].map((row, y) => [...row].map((c, x) => (c === "#" ? `<rect x="${x}" y="${y}" width="1" height="1"/>` : "")).join("")).join("");
  return s;
};
const PAGES = [["home", "Home"], ["get", "Get it"], ["mods", "Mods"], ["docs", "Docs"], ["legal", "Legal"]];
const root = document.getElementById("launcher");
const nav = el("nav", { id: "nav", "aria-label": "Main" });
const page = el("main", { id: "page", tabindex: "-1" });
const links = {};
const list = el("ul", { class: "nav-list" });
for (const [id, label] of PAGES) {
  const a = el("a", { href: `#/${id}` }, icon(id), el("span", {}, label));
  links[id] = a;
  list.append(el("li", {}, a));
}
const mark = el("span", { html: '<svg class="mark" viewBox="0 0 16 16" aria-hidden="true"><rect x="6" y="3" width="4" height="2" fill="currentColor"/><rect x="4" y="6" width="8" height="2" fill="currentColor"/><rect x="3" y="9" width="10" height="2" fill="currentColor"/><rect x="2" y="12" width="12" height="1" class="line"/></svg>' }).firstChild;
nav.append(el("div", { class: "brand" }, mark, el("span", { class: "wordmark" }, "Horizon"), el("span", { class: "sub" }, "Web")), list, el("p", { class: "nav-foot" }, "26.3 · Web Horizon"));
root.append(nav, page);
const head = (title, line) => el("header", { class: "page-head" }, el("h1", {}, title), line ? el("p", { class: "lede" }, line) : null);
const btn = (label, href, primary) => el("a", { class: "button" + (primary ? " primary" : ""), href, ...(href.startsWith("http") ? { target: "_blank", rel: "noopener noreferrer" } : {}) }, label);
const size = (n) => (n >= 1024 ? `${Math.round(n / 1024)} KB` : `${n} B`);

function home() {
  return [
    el("header", { class: "page-head" }, el("h1", { class: "hero-title" }, "Horizon"), el("p", { class: "lede" }, "Minecraft: Java Edition 26.3 in your browser. Written in Rust, drawn with WebGPU, with 50 and more mods built in.")),
    el("section", { class: "panel" },
      el("h2", {}, "Play it"),
      el("p", {}, "Open the client page, pick your own resource package once, and play. Nothing from Mojang is in the page or on this site: the package is made from your own copy of the game and stays in your browser."),
      el("div", { class: "actions-row" }, btn("Get the client", "#/get", true), btn("Browse the mods", "#/mods"), btn("Read the docs", "#/docs"))),
    el("section", { class: "panel" },
      el("h2", {}, "What is in it"),
      ["WebGPU, with WebGL as the fallback", "Singleplayer on its own server thread", "Join servers on 26.3 and on older releases", "Touch controls for phones and tablets", "Plugins and 50+ native mods built in", "Your settings and mods kept in your browser"].map((t) => el("span", { class: "tag" }, t))),
    el("section", { class: "panel" },
      el("h2", {}, "Open to build on"),
      el("p", {}, "The source is released on application, and every client built on it is reviewed: no cheats, no malicious code, no server-list locking. Read how it works and what the project will not accept."),
      el("div", { class: "actions-row" }, btn("Legal and policy", "#/legal"), btn("Source access", "#/doc/docs/source-access"))),
    el("p", { class: "foot" }, "Horizon is unofficial and is not approved by or associated with Mojang or Microsoft."),
  ];
}
function get() {
  return [
    head("Get it", "Two pages: the plain client and the client with every mod built in."),
    el("section", { class: "panel" },
      el("h2", {}, "1. The client page"),
      el("p", {}, "Download web-client-modded.html (every mod built in) or web-client.html (plain) from the newest release, and open it in a browser with WebGPU (recent Chrome or Edge). It runs from a file and needs no install."),
      el("div", { class: "actions-row" }, btn("Open the releases", DATA.releases, true))),
    el("section", { class: "panel" },
      el("h2", {}, "2. Your resource package"),
      el("p", {}, "The page asks for a .hwp once. It is made from your own copy of Minecraft 26.3 with horizon-prepare, kept in your browser, and never uploaded. Do not share it: it holds Mojang's assets."),
      el("div", { class: "actions-row" }, btn("How the package is made", "#/doc/docs/browser-building"), btn("Why it stays private", "#/doc/docs/legal-web"))),
    el("section", { class: "panel" },
      el("h2", {}, "3. Play"),
      el("p", {}, "Press Play. Options > Mods lists every mod with its own settings and keys; Options > Mods > HUD boxes moves or hides the HUD's boxes.")),
  ];
}
function mods(q = "") {
  const all = DATA.mods;
  const shown = all.filter((m) => (m.name + " " + m.description).toLowerCase().includes(q.toLowerCase()));
  const search = el("input", { class: "search", type: "search", placeholder: "Search mods", value: q, "aria-label": "Search mods", onchange: (e) => draw(mods(e.target.value)) });
  const cards = el("div", { class: "cards" }, shown.map((m) => el("article", { class: "panel" }, el("h3", {}, m.name), el("p", {}, m.description || ""), el("span", { class: "meta" }, [m.version, size(m.size)].filter(Boolean).join(" · ")))));
  return [head("Mods", all.length ? `${all.length} mods built into the game. Each has its own page in Options > Mods.` : "The mod list is added when the site is built from a catalogue."), all.length ? search : null, all.length ? cards : null, el("p", { class: "foot" }, "Mods are re-implementations written for Horizon; none copies the original project's code. Some servers ban some mods: check a server's rules.")];
}
function docs(q = "") {
  const query = q.toLowerCase();
  const groups = {};
  for (const [id, p] of Object.entries(DATA.docs)) {
    if (query && !(p.title + " " + id).toLowerCase().includes(query)) continue;
    (groups[p.group] ||= []).push([id, p]);
  }
  const search = el("input", { class: "search", type: "search", placeholder: "Search the docs", value: q, "aria-label": "Search the docs", onchange: (e) => draw(docs(e.target.value)) });
  const out = [head("Docs", `${Object.keys(DATA.docs).length} pages from the repository.`), search];
  for (const name of DATA.groups) {
    if (!groups[name]) continue;
    out.push(el("section", { class: "section" }, el("h2", {}, name), el("ul", { class: "doclist" }, groups[name].map(([id, p]) => el("li", {}, el("a", { href: `#/doc/${id}` }, p.title), el("small", {}, p.path))))));
  }
  return out;
}
function legal() {
  const rows = DATA.legal.filter((id) => DATA.docs[id]);
  return [
    head("Legal", "What Horizon is, what it may carry and what it will not accept."),
    el("section", { class: "panel" }, el("h2", {}, "In short"), el("ul", {}, [
      "Horizon is unofficial. It is not approved by or associated with Mojang or Microsoft.",
      "No Minecraft code or assets are in the repository, the client page or this site. Players make their own resource package from their own copy of the game, and it stays private.",
      "Cheats, hacked clients, malware and account theft are not accepted. Every client built on the source is reviewed.",
      "A takedown notice is looked at within a few days.",
    ].map((t) => el("li", {}, t)))),
    el("section", { class: "section" }, el("h2", {}, "Read the full pages"), el("ul", { class: "doclist" }, rows.map((id) => el("li", {}, el("a", { href: `#/doc/${id}` }, DATA.docs[id].title), el("small", {}, DATA.docs[id].path))))),
    el("p", { class: "foot" }, "These pages are guidance, not legal advice."),
  ];
}
function doc(id) {
  const p = DATA.docs[id];
  if (!p) return [head("Not found", "There is no such page."), btn("Back to the docs", "#/docs")];
  return [
    el("p", { class: "crumbs" }, el("a", { href: "#/docs" }, "Docs"), " / ", p.path),
    el("article", { class: "panel doc", html: p.html }),
  ];
}
function draw(nodes) { page.replaceChildren(...nodes.filter(Boolean)); }
let cur = location.hash.replace(/^#/, "").startsWith("/") ? location.hash.slice(1) : "/home";
function route() {
  const [, kind, ...rest] = cur.split("/");
  const key = kind || "home";
  const active = key === "doc" ? "docs" : key;
  for (const [id, a] of Object.entries(links)) id === active ? a.setAttribute("aria-current", "page") : a.removeAttribute("aria-current");
  const view = { home, get, mods, docs, legal }[key];
  draw(key === "doc" ? doc(rest.join("/")) : (view || home)());
  page.scrollTop = 0;
  document.title = key === "doc" && DATA.docs[rest.join("/")] ? `${DATA.docs[rest.join("/")].title} · Web Horizon` : "Web Horizon";
}
// Links inside the page move by state; the address bar follows where the viewer lets it.
function go(path) {
  cur = path;
  route();
  try { if (location.hash.slice(1) !== path) location.hash = "#" + path; } catch {}
}
addEventListener("click", (e) => {
  const a = e.target.closest && e.target.closest('a[href^="#/"]');
  if (!a) return;
  e.preventDefault();
  go(a.getAttribute("href").slice(1));
});
addEventListener("hashchange", () => {
  const h = location.hash.slice(1);
  if (h.startsWith("/") && h !== cur) { cur = h; route(); }
});
route();
</script>
</body>
</html>
"""


def build_data(catalogue: str | None) -> dict:
    ids = collect()
    docs = {}
    for page_id, path in ids.items():
        title, body = render(path, ids)
        docs[page_id] = {"title": title, "path": path, "group": group_of(page_id), "html": body}
    mods = []
    if catalogue:
        with open(catalogue, encoding="utf-8") as f:
            for m in json.load(f).get("mods", []):
                mods.append({k: m.get(k, "") for k in ("id", "name", "description", "version", "size")})
    names = [g[0] for g in GROUPS] + ["Game systems", "Reference"]
    return {"docs": docs, "mods": mods, "groups": names, "legal": LEGAL, "releases": RELEASES}


def site_css() -> str:
    """The launcher's tokens and stylesheet (fonts inlined) and the site's own rules, as one stylesheet."""
    with open(os.path.join(ROOT, "crates", "horizon-theme", "tokens.css"), encoding="utf-8") as f:
        tokens = f.read()
    with open(os.path.join(ROOT, "web", "style.css"), encoding="utf-8") as f:
        style = fonts_css(f.read())
    return tokens + "\n" + style + "\n" + EXTRA_CSS


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--out", help="the whole site as one HTML file")
    ap.add_argument("--pages", help="a folder for site.json and site.css, which web/get.html, mods.html, docs.html, legal.html and doc.html read")
    ap.add_argument("--artifact", help="also write the one-file site as an Artifact body (no <html>, <head> or <body>) here")
    ap.add_argument("--catalogue", help="the catalogue.json of the mod build (the Mods page)")
    args = ap.parse_args()
    if not (args.out or args.pages):
        args.out = os.path.join(ROOT, "dist", "site", "index.html")

    data = build_data(args.catalogue)
    payload = json.dumps(data, ensure_ascii=False).replace("</", "<\\/").replace("<!--", "<\\u0021--")
    css = site_css()
    if args.pages:
        os.makedirs(args.pages, exist_ok=True)
        with open(os.path.join(args.pages, "site.json"), "w", encoding="utf-8") as f:
            json.dump(data, f, ensure_ascii=False)
        with open(os.path.join(args.pages, "site.css"), "w", encoding="utf-8") as f:
            f.write(css)
        print(f"Wrote site.json and site.css in {args.pages}: {len(data['docs'])} doc pages, {len(data['mods'])} mods")
    if args.out:
        page = TEMPLATE
        for marker, text in [("/*TOKENS*/", ""), ("/*STYLE*/", css), ("/*EXTRA*/", ""), ("/*DATA*/", payload)]:
            page = page.replace(marker, text, 1)
        os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
        with open(args.out, "w", encoding="utf-8") as f:
            f.write(page)
        if args.artifact:
            body = re.sub(r"<!doctype html>\s*|<html[^>]*>\s*|</html>\s*|<head>\s*|</head>\s*|<body>\s*|</body>\s*|<meta charset[^>]*>\s*|<meta name=\"viewport\"[^>]*>\s*", "", page)
            with open(args.artifact, "w", encoding="utf-8") as f:
                f.write(body)
        print(f"Wrote {args.out} ({os.path.getsize(args.out) / 1e6:.1f} MB): {len(data['docs'])} doc pages, {len(data['mods'])} mods")
    return 0


if __name__ == "__main__":
    sys.exit(main())
