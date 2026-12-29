// The relay panel. It polls /api/state once a second and draws it. Everything that
// came from the network (addresses, origins, server names) is put in with
// textContent, never as markup.
"use strict";

const $ = (id) => document.getElementById(id);
const PAGES = ["overview", "connections", "servers", "activity", "settings"];

let state = null;
let previous = null;
let formLoaded = false;
let busy = false;

function el(tag, props, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(props || {})) {
    if (key === "class") node.className = value;
    else if (key.startsWith("on")) node.addEventListener(key.slice(2), value);
    else node.setAttribute(key, value);
  }
  node.append(...children);
  return node;
}

function bytes(n) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = n;
  let i = 0;
  while (value >= 1024 && i < units.length - 1) {
    value /= 1024;
    i++;
  }
  return `${i === 0 ? value : value.toFixed(value >= 100 ? 0 : 1)} ${units[i]}`;
}

function span(seconds) {
  const s = Math.max(0, Math.floor(seconds));
  if (s < 60) return `${s}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m ${s % 60}s`;
  if (s < 86400) return `${Math.floor(s / 3600)}h ${Math.floor((s % 3600) / 60)}m`;
  return `${Math.floor(s / 86400)}d ${Math.floor((s % 86400) / 3600)}h`;
}

function ago(then) {
  if (!then) return "never";
  const s = state.now - then;
  return s < 5 ? "just now" : `${span(s)} ago`;
}

function plural(n, one, many) {
  return `${n} ${n === 1 ? one : many}`;
}

function showError(message) {
  const box = $("error");
  box.textContent = message || "";
  box.hidden = !message;
}

async function call(path, form) {
  const body = new URLSearchParams(form || {}).toString();
  const reply = await fetch(path, {
    method: "POST",
    headers: { "Content-Type": "application/x-www-form-urlencoded" },
    body,
    cache: "no-store",
  });
  if (!reply.ok) throw new Error(`The relay answered ${reply.status}`);
  return reply.json();
}

async function act(path, form) {
  if (busy) return null;
  busy = true;
  try {
    const next = await call(path, form);
    accept(next);
    return next;
  } catch (e) {
    showError(`Cannot reach the relay program: ${e.message}`);
    return null;
  } finally {
    busy = false;
  }
}

function accept(next) {
  next.at = performance.now() / 1000;
  previous = state;
  state = next;
  showError(next.error);
  draw();
}

async function poll() {
  try {
    const reply = await fetch("/api/state", { cache: "no-store" });
    if (!reply.ok) throw new Error(`The relay answered ${reply.status}`);
    accept(await reply.json());
  } catch (e) {
    showError(`Cannot reach the relay program: ${e.message}`);
    $("nav-foot").textContent = "Disconnected";
  }
}

function row(index, main, detail, figures, controls, tone) {
  return el(
    "li",
    { class: "row" },
    el("span", { class: `index ${tone || ""}` }, index),
    el("div", { class: "main" }, el("b", {}, main), el("span", { class: "detail" }, detail)),
    controls || figures || el("span"),
  );
}

function figures(...parts) {
  return el("div", { class: "figures" }, ...parts.map((p) => el("span", {}, p)));
}

function fill(list, rows, empty) {
  list.replaceChildren(...(rows.length ? rows : [el("li", { class: "empty" }, empty)]));
}

function rate(now, before, seconds) {
  if (!before || seconds < 0.3 || now < before) return "";
  return `${bytes((now - before) / seconds)}/s`;
}

function draw() {
  const s = state;
  // The server's clock counts whole seconds, so rates use the time between replies here.
  const elapsed = previous ? s.at - previous.at : 1;

  $("lamp").className = `lamp ${s.running ? "on" : ""}`;
  $("state-text").textContent = s.running ? "Running" : "Stopped";
  $("state-detail").textContent = s.running
    ? `ws://${s.settings.address}:${s.settings.port}/connect · up ${span(s.now - s.since)}`
    : `Will listen on ${s.settings.address}:${s.settings.port}`;
  const toggle = $("toggle");
  toggle.textContent = s.running ? "Stop" : "Start";
  toggle.classList.toggle("danger", s.running);
  toggle.classList.toggle("primary", !s.running);
  $("nav-foot").textContent = s.running ? `Listening on port ${s.settings.port}` : "Stopped";
  $("summary").textContent = s.running
    ? `${plural(s.active, "browser", "browsers")} connected through ${s.settings.address}:${s.settings.port}.`
    : "The relay is not accepting browsers.";

  $("c-active").textContent = String(s.active);
  $("c-users").textContent = `${plural(s.usersActive, "user", "users")} now · ${s.usersTotal} seen`;
  $("c-down").textContent = bytes(s.down);
  $("c-up").textContent = bytes(s.up);
  $("c-down-rate").textContent = rate(s.down, previous && previous.down, elapsed) || "to browsers";
  $("c-up-rate").textContent = rate(s.up, previous && previous.up, elapsed) || "to servers";
  $("c-relayed").textContent = String(s.relayed);
  $("c-bad").textContent = `${s.refused} turned away · ${s.failed} failed`;

  fill(
    $("top-servers"),
    s.targets.slice(0, 5).map((t, i) =>
      row(
        String(i + 1).padStart(2, "0"),
        t.target,
        `${plural(t.connections, "session", "sessions")}, last ${ago(t.last)}`,
        figures(`${t.active} now`, `↓ ${bytes(t.down)}`, `↑ ${bytes(t.up)}`),
      ),
    ),
    "No server has been reached yet.",
  );

  fill(
    $("sessions"),
    s.sessions.map((c, i) =>
      row(
        String(i + 1).padStart(2, "0"),
        c.target,
        `${c.peer} · page ${c.origin || "unknown"} · ${span(c.seconds)}`,
        null,
        el(
          "div",
          { class: "controls" },
          figures(`↓ ${bytes(c.down)}`, `↑ ${bytes(c.up)}`),
          el(
            "button",
            {
              type: "button",
              class: "button danger small",
              "aria-label": `Disconnect ${c.peer} from ${c.target}`,
              onclick: () => act("/api/disconnect", { id: String(c.id) }),
            },
            "Disconnect",
          ),
        ),
      ),
    ),
    "Nobody is connected.",
  );

  fill(
    $("servers"),
    s.targets.map((t, i) =>
      row(
        String(i + 1).padStart(2, "0"),
        t.target,
        `${plural(t.connections, "session", "sessions")}, last ${ago(t.last)}`,
        figures(`${t.active} now`, `↓ ${bytes(t.down)}`, `↑ ${bytes(t.up)}`),
      ),
    ),
    "No server has been reached yet.",
  );

  fill(
    $("recent"),
    s.recent.map((r) => {
      const tone = r.outcome === "relayed" ? "ok" : "bad";
      const mark = r.outcome === "relayed" ? "ok" : r.outcome === "refused" ? "no" : "!!";
      const detail =
        r.outcome === "relayed"
          ? `${r.peer} · ${span(r.seconds)} · ${ago(r.time)}`
          : `${r.peer} · ${r.detail} · ${ago(r.time)}`;
      return row(
        mark,
        r.target,
        detail,
        r.outcome === "relayed" ? figures(`↓ ${bytes(r.down)}`, `↑ ${bytes(r.up)}`) : figures(r.outcome),
        null,
        tone,
      );
    }),
    "Nothing has happened yet.",
  );

  if (!formLoaded) loadForm();
}

function loadForm() {
  const s = state.settings;
  $("s-address").value = s.address;
  $("s-port").value = String(s.port);
  $("s-max").value = String(s.max);
  $("s-origins").value = s.origins.join(", ");
  $("s-targets").value = s.targets.join(", ");
  formLoaded = true;
}

function route() {
  const page = PAGES.includes(location.hash.slice(1)) ? location.hash.slice(1) : "overview";
  for (const section of document.querySelectorAll("#page > section")) {
    section.hidden = section.dataset.page !== page;
  }
  for (const link of document.querySelectorAll(".nav-list a")) {
    if (link.dataset.page === page) link.setAttribute("aria-current", "page");
    else link.removeAttribute("aria-current");
  }
  document.title = `${page[0].toUpperCase()}${page.slice(1)} · Horizon Relay`;
}

$("toggle").addEventListener("click", () => act(state && state.running ? "/api/stop" : "/api/start"));
$("reset").addEventListener("click", () => act("/api/reset"));
$("revert").addEventListener("click", () => {
  if (state) loadForm();
  showError("");
});
$("settings").addEventListener("submit", async (event) => {
  event.preventDefault();
  const form = Object.fromEntries(new FormData(event.target).entries());
  const next = await act("/api/settings", form);
  if (next && !next.error) formLoaded = false;
});

window.addEventListener("hashchange", route);
route();
poll();
setInterval(poll, 1000);
