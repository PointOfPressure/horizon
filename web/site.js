// The website pages beside the launcher (get.html, mods.html, docs.html, legal.html, doc.html): the same side bar,
// panels and buttons as the launcher (site.css is its stylesheet, tokens and fonts, made by tools/build_site.py), with
// the repository's Markdown, the mod catalogue and the legal pages from site.json (same tool). Plain DOM; the only HTML
// parsed is the pages' own, built from the repository's Markdown by that tool, never anything a visitor typed.
import { VERSION_GAME } from "./versions.js";

const NAV = [
  ["play", "Play", "index.html"],
  ["get", "Get it", "get.html"],
  ["mods", "Mods", "mods.html"],
  ["docs", "Docs", "docs.html"],
  ["legal", "Legal", "legal.html"],
];
// Five-by-five pixel icons.
const ICONS = {
  play: ["#....", "###..", "#####", "###..", "#...."],
  get: ["..#..", "..#..", "#####", ".###.", "..#.."],
  mods: ["##.##", "##.##", ".....", "##.##", "##.##"],
  docs: ["####.", "#..##", "#...#", "#...#", "#####"],
  legal: ["#####", ".###.", ".###.", "..#..", ".###."],
};
const RELEASES = "https://github.com/pxdns/Web-Horizon-Private/releases/latest";

export function h(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(props ?? {})) {
    if (value === undefined || value === null || value === false) continue;
    if (key === "html") node.innerHTML = value;
    else if (key.startsWith("on")) node.addEventListener(key.slice(2), value);
    else node.setAttribute(key, value === true ? "" : value);
  }
  node.append(...children.flat().filter((c) => c !== null && c !== undefined && c !== false));
  return node;
}

function icon(id) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 5 5");
  svg.setAttribute("aria-hidden", "true");
  svg.innerHTML = ICONS[id]
    .map((row, y) => [...row].map((c, x) => (c === "#" ? `<rect x="${x}" y="${y}" width="1" height="1"/>` : "")).join(""))
    .join("");
  return svg;
}

const head = (title, line) => h("header", { class: "page-head" }, h("h1", {}, title), line ? h("p", { class: "lede" }, line) : null);
const button = (label, href, primary) =>
  h("a", { class: primary ? "button primary" : "button", href, ...(href.startsWith("http") ? { target: "_blank", rel: "noopener noreferrer" } : {}) }, label);
const sizeText = (n) => (n >= 1024 ? `${Math.round(n / 1024)} KB` : `${n} B`);
// A link between pages of the repository's Markdown, as this site spells it.
const docHref = (id) => `doc.html#${id}`;
const withSiteLinks = (html) => html.replace(/href="#\/doc\//g, 'href="doc.html#');

export async function siteLoad(fetcher = fetch, url = "site.json") {
  const response = await fetcher(url, { cache: "no-cache" });
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  const data = await response.json();
  if (!data || typeof data.docs !== "object") throw new Error("not a site file");
  return data;
}

// The docs of `data` that a query matches, as [group, [[id, page], ...]] in the order of `data.groups`.
export function siteGroups(data, query = "") {
  const q = query.trim().toLowerCase();
  const groups = new Map();
  for (const [id, page] of Object.entries(data.docs)) {
    if (q && !`${page.title} ${id}`.toLowerCase().includes(q)) continue;
    if (!groups.has(page.group)) groups.set(page.group, []);
    groups.get(page.group).push([id, page]);
  }
  return data.groups.filter((g) => groups.has(g)).map((g) => [g, groups.get(g)]);
}

function views(data) {
  return {
    get: () => [
      head("Get it", "Two pages: the plain client and the client with every mod built in."),
      h("section", { class: "panel" },
        h("h2", {}, "1. The client page"),
        h("p", {}, "Download web-client-modded.html (every mod built in) or web-client.html (plain) from the newest release, and open it in a browser with WebGPU (recent Chrome or Edge). It runs from a file and needs no install."),
        h("div", { class: "actions-row" }, button("Open the releases", data.releases || RELEASES, true))),
      h("section", { class: "panel" },
        h("h2", {}, "2. Your resource package"),
        h("p", {}, `The page asks for a .hwp once. It is made from your own copy of Minecraft ${VERSION_GAME} with horizon-prepare, kept in your browser, and never uploaded. Do not share it: it holds Mojang's assets.`),
        h("div", { class: "actions-row" }, button("How the package is made", docHref("docs/browser-building")), button("Why it stays private", docHref("docs/legal-web")))),
      h("section", { class: "panel" },
        h("h2", {}, "3. Play"),
        h("p", {}, "Press Play. Options > Mods lists every mod with its own settings and keys; Options > Mods > HUD boxes moves or hides the HUD's boxes.")),
    ],
    mods: () => {
      const all = data.mods ?? [];
      const list = h("div", { class: "cards" });
      const fill = (q) =>
        list.replaceChildren(
          ...all
            .filter((m) => `${m.name} ${m.description}`.toLowerCase().includes(q.toLowerCase()))
            .map((m) => h("article", { class: "panel" }, h("h3", {}, m.name), h("p", {}, m.description || ""), h("span", { class: "meta" }, [m.version, sizeText(m.size)].filter(Boolean).join(" · ")))),
        );
      fill("");
      return [
        head("Mods", all.length ? `${all.length} mods built into the game. Each has its own page in Options > Mods.` : "The mod list is added when the site is built from a catalogue."),
        all.length ? h("input", { class: "search", type: "search", placeholder: "Search mods", "aria-label": "Search mods", oninput: (e) => fill(e.target.value) }) : null,
        all.length ? list : null,
        h("p", { class: "foot" }, "Mods are re-implementations written for Horizon; none copies the original project's code. Some servers ban some mods: check a server's rules."),
      ];
    },
    docs: () => {
      const total = Object.keys(data.docs).length;
      const out = h("div", {});
      const fill = (q) =>
        out.replaceChildren(
          ...siteGroups(data, q).map(([name, rows]) =>
            h("section", { class: "section" }, h("h2", {}, name), h("ul", { class: "doclist" }, rows.map(([id, p]) => h("li", {}, h("a", { href: docHref(id) }, p.title), h("small", {}, p.path)))))),
        );
      fill("");
      return [head("Docs", `${total} pages from the repository.`), h("input", { class: "search", type: "search", placeholder: "Search the docs", "aria-label": "Search the docs", oninput: (e) => fill(e.target.value) }), out];
    },
    legal: () => [
      head("Legal", "What Horizon is, what it may carry and what it will not accept."),
      h("section", { class: "panel" }, h("h2", {}, "In short"), h("ul", {}, [
        "Horizon is unofficial. It is not approved by or associated with Mojang or Microsoft.",
        "No Minecraft code or assets are in the repository, the client page or this site. Players make their own resource package from their own copy of the game, and it stays private.",
        "Cheats, hacked clients, malware and account theft are not accepted. Every client built on the source is reviewed.",
        "A takedown notice is looked at within a few days.",
      ].map((t) => h("li", {}, t)))),
      h("section", { class: "section" }, h("h2", {}, "Read the full pages"), h("ul", { class: "doclist" }, (data.legal ?? []).filter((id) => data.docs[id]).map((id) => h("li", {}, h("a", { href: docHref(id) }, data.docs[id].title), h("small", {}, data.docs[id].path))))),
      h("p", { class: "foot" }, "These pages are guidance, not legal advice."),
    ],
    doc: () => {
      const id = decodeURIComponent(location.hash.slice(1));
      const p = data.docs[id];
      if (!p) return [head("Not found", "There is no such page."), button("Back to the docs", "docs.html")];
      document.title = `${p.title} · Web Horizon`;
      return [h("p", { class: "crumbs" }, h("a", { href: "docs.html" }, "Docs"), ` / ${p.path}`), h("article", { class: "panel doc", html: withSiteLinks(p.html) })];
    },
  };
}

// Builds the shell into #launcher and shows `which` ("get", "mods", "docs", "legal" or "doc").
export async function siteStart(which) {
  const root = document.getElementById("launcher");
  const nav = h("nav", { id: "nav", "aria-label": "Main" });
  const page = h("main", { id: "page", tabindex: "-1" });
  const active = which === "doc" ? "docs" : which;
  const list = h("ul", { class: "nav-list" });
  for (const [id, label, href] of NAV) {
    const link = h("a", { href, "data-page": id }, icon(id), h("span", {}, label));
    if (id === active) link.setAttribute("aria-current", "page");
    list.append(h("li", {}, link));
  }
  const mark = h("span", { html: '<svg class="mark" viewBox="0 0 16 16" aria-hidden="true"><rect x="6" y="3" width="4" height="2" fill="currentColor"/><rect x="4" y="6" width="8" height="2" fill="currentColor"/><rect x="3" y="9" width="10" height="2" fill="currentColor"/><rect x="2" y="12" width="12" height="1" class="line"/></svg>' }).firstChild;
  nav.append(h("div", { class: "brand" }, mark, h("span", { class: "wordmark" }, "Horizon"), h("span", { class: "sub" }, "Web")), list, h("p", { class: "nav-foot" }, `${VERSION_GAME} · Web Horizon`));
  root.replaceChildren(nav, page);
  page.dataset.page = which;
  const show = (nodes) => page.replaceChildren(...nodes.filter(Boolean));
  show([head("Loading…")]);
  let data;
  try {
    data = await siteLoad();
  } catch (error) {
    show([head("Not available", "This page needs site.json beside it, made by tools/build_site.py."), h("p", { class: "hint" }, String(error?.message ?? error)), button("Play", "index.html", true)]);
    return;
  }
  const view = views(data)[which];
  show(view());
  if (which === "doc") addEventListener("hashchange", () => (show(view()), (page.scrollTop = 0)));
}
