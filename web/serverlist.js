// The server list: the featured servers, the card every server is shown on (an icon, a
// name, a description and a Join button), and the status ping behind the icon and the
// "players online" line. A server's own icon (its favicon) is used when it answers; until
// then, and for servers that have none, the icon is a small pixel picture made from the
// name, so the same server always looks the same.

// Servers Horizon points players to. Shown on the Play page's featured button and at the
// top of the Servers page.
export const FEATURED = [
  {
    id: "horizon",
    name: "Horizon",
    // Horizon's official server (horizon-addresses' OFFICIAL_SERVER upstream).
    address: "play.playhorizon.dev",
    version: "",
    // No `logo`: the server's own icon is shown once it answers. `background` can name a banner
    // picture; with none, a pixel banner is drawn from the name and `hue`.
    hue: 268,
  },
];

function hashOf(text) {
  let hash = 2166136261;
  for (let i = 0; i < text.length; i += 1) {
    hash ^= text.charCodeAt(i);
    hash = Math.imul(hash, 16777619);
  }
  return hash >>> 0;
}

// A 64 by 64 pixel picture for a server with no icon: a mirrored 5 by 5 pattern in
// colours taken from the name, on a dark tile.
export function serverIconCanvas(name) {
  const canvas = document.createElement("canvas");
  canvas.width = 10;
  canvas.height = 10;
  canvas.className = "server-icon";
  canvas.setAttribute("aria-hidden", "true");
  const g = canvas.getContext("2d");
  let seed = hashOf(String(name).toLowerCase());
  const next = () => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed / 4294967296;
  };
  const hue = Math.floor(next() * 360);
  g.fillStyle = `hsl(${hue} 38% 18%)`;
  g.fillRect(0, 0, 10, 10);
  g.fillStyle = `hsl(${hue} 70% 62%)`;
  for (let y = 0; y < 8; y += 1) {
    for (let x = 0; x < 4; x += 1) {
      if (next() > 0.5) {
        g.fillRect(1 + x, 1 + y, 1, 1);
        g.fillRect(8 - x, 1 + y, 1, 1);
      }
    }
  }
  g.fillStyle = `hsl(${(hue + 40) % 360} 80% 78%)`;
  g.fillRect(1, 1, 1, 1);
  g.fillRect(8, 1, 1, 1);
  return canvas;
}

// The icon element for a server: its favicon when it has sent one, else the pixel picture.
export function serverIcon(name, favicon) {
  if (typeof favicon === "string" && favicon.startsWith("data:image/png;base64,")) {
    const img = document.createElement("img");
    img.className = "server-icon";
    img.alt = "";
    img.src = favicon;
    return img;
  }
  return serverIconCanvas(name);
}

// A wide pixel banner for a server with no background picture: a banded sky in the
// server's colour, stars, and two ridges of hills, drawn small and shown pixelated.
export function serverBannerCanvas(name, hue) {
  const W = 96;
  const H = 32;
  const canvas = document.createElement("canvas");
  canvas.width = W;
  canvas.height = H;
  canvas.className = "server-bg";
  canvas.setAttribute("aria-hidden", "true");
  const g = canvas.getContext("2d");
  const base = Number.isFinite(hue) ? hue : hashOf(String(name).toLowerCase()) % 360;
  let seed = hashOf(`${name}banner`);
  const next = () => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed / 4294967296;
  };
  for (let band = 0; band < 6; band += 1) {
    g.fillStyle = `hsl(${(base + band * 6) % 360} ${40 + band * 4}% ${10 + band * 5}%)`;
    g.fillRect(0, Math.round((band / 6) * 22), W, Math.ceil(22 / 6) + 1);
  }
  g.fillStyle = "rgb(255 255 255 / 0.8)";
  for (let i = 0; i < 18; i += 1) g.fillRect(Math.floor(next() * W), Math.floor(next() * 12), 1, 1);
  for (const [lightness, amp, period, phase, top] of [[16, 5, 1.4, 0.6, 18], [9, 4, 2.2, 2.4, 23]]) {
    g.fillStyle = `hsl(${base} 30% ${lightness}%)`;
    for (let x = 0; x < W; x += 1) {
      const y = top - Math.round(Math.sin((x / W) * Math.PI * 2 * period + phase) * amp * 0.6 + Math.sin(x * 0.4) * 0.8);
      g.fillRect(x, y, 1, H - y);
    }
  }
  return canvas;
}

// The background of a server's card: its picture when it has one, else the drawn banner.
export function serverBackground(server) {
  if (typeof server.background === "string" && server.background) {
    const img = document.createElement("img");
    img.className = "server-bg";
    img.alt = "";
    img.src = server.background;
    return img;
  }
  return serverBannerCanvas(server.name, server.hue);
}

// A server's logo: its own when it has one, else the icon it sent, else the pixel picture.
export function serverLogo(server, favicon) {
  if (typeof server.logo === "string" && server.logo) {
    const img = document.createElement("img");
    img.className = "server-icon";
    img.alt = "";
    img.src = server.logo;
    return img;
  }
  return serverIcon(server.name, favicon);
}

const MOTD_COLORS = {
  black: "#000000", dark_blue: "#0000aa", dark_green: "#00aa00", dark_aqua: "#00aaaa",
  dark_red: "#aa0000", dark_purple: "#aa00aa", gold: "#ffaa00", gray: "#aaaaaa",
  dark_gray: "#555555", blue: "#5555ff", green: "#55ff55", aqua: "#55ffff",
  red: "#ff5555", light_purple: "#ff55ff", yellow: "#ffff55", white: "#ffffff",
};
// The § codes: colours 0-9 a-f, and k (obfuscated) l (bold) m (strikethrough) n (underline)
// o (italic) r (reset).
const MOTD_CODES = {
  0: "black", 1: "dark_blue", 2: "dark_green", 3: "dark_aqua", 4: "dark_red", 5: "dark_purple",
  6: "gold", 7: "gray", 8: "dark_gray", 9: "blue", a: "green", b: "aqua", c: "red",
  d: "light_purple", e: "yellow", f: "white",
};

// A server message (a string with § codes, or a chat component with colours, bold, italic,
// underline, strikethrough and `extra` parts) as runs of text with their style, in order.
function motdRuns(value, inherited = {}, out = []) {
  if (value === null || value === undefined) return out;
  if (Array.isArray(value)) {
    for (const part of value) motdRuns(part, inherited, out);
    return out;
  }
  if (typeof value === "string") value = { text: value };
  if (typeof value !== "object") return out;
  const style = { ...inherited };
  for (const key of ["bold", "italic", "underlined", "strikethrough", "obfuscated"]) {
    if (typeof value[key] === "boolean") style[key] = value[key];
  }
  if (typeof value.color === "string") {
    const color = value.color.toLowerCase();
    if (MOTD_COLORS[color]) style.color = MOTD_COLORS[color];
    else if (/^#[0-9a-f]{6}$/.test(color)) style.color = color;
  }
  const text = typeof value.text === "string" ? value.text : "";
  // § codes inside the text change the style as they appear.
  let run = { ...style };
  let buffer = "";
  const flush = () => {
    if (buffer) out.push({ text: buffer, style: run });
    buffer = "";
  };
  for (let i = 0; i < text.length; i += 1) {
    if (text[i] === "§" && i + 1 < text.length) {
      const code = text[i + 1].toLowerCase();
      i += 1;
      flush();
      if (MOTD_CODES[code]) run = { color: MOTD_COLORS[MOTD_CODES[code]] };
      else if (code === "l") run = { ...run, bold: true };
      else if (code === "o") run = { ...run, italic: true };
      else if (code === "n") run = { ...run, underlined: true };
      else if (code === "m") run = { ...run, strikethrough: true };
      else if (code === "k") run = { ...run, obfuscated: true };
      else if (code === "r") run = {};
    } else {
      buffer += text[i];
    }
  }
  flush();
  if (Array.isArray(value.extra)) for (const part of value.extra) motdRuns(part, run, out);
  return out;
}

// The message as an element: one span per run, styled with classes and a colour, newlines
// kept. Nothing from the server is ever parsed as HTML.
export function motdElement(value) {
  const box = document.createElement("span");
  box.className = "motd";
  for (const { text, style } of motdRuns(value)) {
    const span = document.createElement("span");
    span.textContent = text;
    if (style.color) span.style.color = style.color;
    if (style.bold) span.classList.add("motd-b");
    if (style.italic) span.classList.add("motd-i");
    if (style.underlined) span.classList.add("motd-u");
    if (style.strikethrough) span.classList.add("motd-s");
    if (style.obfuscated) span.classList.add("motd-k");
    box.append(span);
  }
  return box;
}

// Status pings go one at a time (the game's connection takes one relay at a time) and are
// kept for a minute, so moving between pages does not ask the servers again.
const pings = new Map();
let pingChain = Promise.resolve();
const PING_KEEP_MS = 60_000;

// Resolves to { ms, online, max, motd, favicon, version } or { error }.
export function serverStatus(service, server, relayUrl) {
  const key = `${relayUrl}|${server.address}`;
  const known = pings.get(key);
  if (known && Date.now() - known.at < PING_KEEP_MS) return known.result;
  const result = pingChain.then(async () => {
    try {
      service.set_proxy(relayUrl);
      const reply = JSON.parse(await service.ping_server(server.address));
      const status = reply.status ?? {};
      return {
        ms: Math.round(reply.ms),
        online: status.players?.online ?? null,
        max: status.players?.max ?? null,
        motd: status.description ?? null,
        favicon: status.favicon ?? "",
        version: status.version?.name ?? "",
      };
    } catch (error) {
      return { error: String(error?.message ?? error) };
    }
  });
  pingChain = result.then(() => {}, () => {});
  pings.set(key, { at: Date.now(), result });
  return result;
}

// A server card: a background picture of the server behind its logo, name, description and
// status, and a Join button. `server`: { name, address, description?, logo?, background?, hue? }.
// `options`:
//   h: the launcher's element builder; join: () => void; blocked: text or ""; busy: bool;
//   service + relay: when given, the server is pinged and its player count and message fill in.
export function serverCard(server, options) {
  const { h, join, blocked, busy, service, relay } = options;
  const icon = h("span", { class: "server-icon-wrap" }, serverLogo(server));
  const desc = h("p", { class: "server-desc" }, server.description || (service ? "Checking the server's message…" : server.address));
  const meta = h("span", { class: "server-meta", "aria-live": "polite" }, service ? "Checking…" : server.address);
  const card = h(
    "li",
    { class: "server-card" },
    serverBackground(server),
    h("span", { class: "server-scrim", "aria-hidden": "true" }),
    icon,
    h("div", { class: "server-body" }, h("b", {}, server.name), desc, meta),
    h(
      "div",
      { class: "server-actions" },
      h(
        "button",
        {
          type: "button",
          class: "button primary",
          disabled: Boolean(busy) || Boolean(blocked),
          title: blocked || undefined,
          onclick: join,
        },
        "Join",
      ),
    ),
  );
  if (service) {
    serverStatus(service, server, relay).then((status) => {
      if (status.error) {
        meta.textContent = `${server.address} · no answer`;
        meta.dataset.state = "down";
        if (!server.description) desc.textContent = "The server did not answer. Join to try anyway.";
        return;
      }
      if (!server.logo) icon.replaceChildren(serverLogo(server, status.favicon));
      if (!server.description) {
        const text = motdElement(status.motd);
        if (text.textContent.trim()) desc.replaceChildren(text);
        else desc.textContent = server.address;
      }
      const players = status.online !== null ? `${status.online}/${status.max} online` : "";
      meta.textContent = [server.address, `${status.ms} ms`, players].filter(Boolean).join(" · ");
      meta.dataset.state = "up";
    });
  }
  return card;
}
