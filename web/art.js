// The launcher's pixel art, drawn in code (docs/design-system.md, "Blocks"): the stone
// behind the pages in close shades of the page colour (never Minecraft's stone), the
// landscape behind Play (a banded sky, a sun cut in slices like the mark, hills and
// square trees: a sunset in dark, a dawn in light), and the mark. Nothing here is a
// Mojang picture. Every canvas is drawn at its texel size and shown pixelated.

// A small seeded random, so the stone and the trees are the same on every visit.
function artRandom(seed) {
  let s = seed >>> 0 || 1;
  return () => {
    s ^= s << 13;
    s ^= s >>> 17;
    s ^= s << 5;
    return (s >>> 0) / 4294967296;
  };
}

function artRgb(css) {
  const probe = document.createElement("canvas").getContext("2d");
  probe.fillStyle = css;
  const hex = probe.fillStyle;
  if (hex.startsWith("#")) return [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
  const m = hex.match(/\d+(\.\d+)?/g) ?? ["0", "0", "0"];
  return m.slice(0, 3).map(Number);
}

const artShade = ([r, g, b], k) => `rgb(${Math.round(r * k)} ${Math.round(g * k)} ${Math.round(b * k)})`;
const artMix = (a, b, t) => a.map((v, i) => Math.round(v + (b[i] - v) * t));

// The stone tile as a data URL: 32x32 texels of the page colour in five close shades,
// in 2x2 and 3x2 blocks, as cobbles are. Shown at 4 device pixels a texel.
export function artStone() {
  const page = artRgb(getComputedStyle(document.documentElement).getPropertyValue("--page").trim() || "#0f0d17");
  const dark = (page[0] + page[1] + page[2]) / 3 < 128;
  const shades = dark ? [1.0, 1.18, 1.32, 0.86, 1.08] : [1.0, 0.985, 0.97, 1.012, 0.955];
  const canvas = document.createElement("canvas");
  canvas.width = 32;
  canvas.height = 32;
  const g = canvas.getContext("2d");
  const random = artRandom(0x51a7e);
  for (let y = 0; y < 32; y += 2) {
    for (let x = 0; x < 32; ) {
      const w = random() < 0.35 ? 3 : 2;
      g.fillStyle = artShade(page, shades[Math.floor(random() * shades.length)]);
      g.fillRect(x, y, Math.min(w, 32 - x), 2);
      x += w;
    }
  }
  // A few darker cracks.
  g.fillStyle = artShade(page, dark ? 0.7 : 0.93);
  for (let i = 0; i < 18; i += 1) g.fillRect(Math.floor(random() * 32), Math.floor(random() * 32), 1, 1);
  return canvas.toDataURL("image/png");
}

// Puts the stone behind the launcher (and again when the theme changes).
export function artApplyStone() {
  document.documentElement.style.setProperty("--stone", `url("${artStone()}")`);
}

// The landscape: 192x72 texels. `dark` picks the sunset, else the dawn.
export function artLandscape(canvas, dark) {
  const W = 192;
  const H = 72;
  canvas.width = W;
  canvas.height = H;
  const g = canvas.getContext("2d");
  const sky = dark
    ? [[26, 16, 52], [52, 26, 88], [96, 40, 118], [156, 62, 112], [214, 102, 92], [242, 158, 88]]
    : [[118, 160, 236], [146, 182, 242], [178, 200, 246], [214, 210, 240], [246, 212, 206], [252, 226, 182]];
  // Banded sky: each band a flat colour, as the mark's slices are.
  const bands = sky.length;
  const skyHeight = 50;
  for (let i = 0; i < bands; i += 1) {
    const y0 = Math.round((i / bands) * skyHeight);
    const y1 = Math.round(((i + 1) / bands) * skyHeight);
    g.fillStyle = `rgb(${sky[i].join(" ")})`;
    g.fillRect(0, y0, W, y1 - y0);
  }
  // Stars in the dusk, a few clouds in the dawn.
  const random = artRandom(dark ? 0xd05c : 0xda7);
  if (dark) {
    g.fillStyle = "rgb(255 240 220)";
    for (let i = 0; i < 36; i += 1) g.fillRect(Math.floor(random() * W), Math.floor(random() * 18), 1, 1);
  } else {
    g.fillStyle = "rgb(255 255 255 / 0.85)";
    for (let i = 0; i < 5; i += 1) {
      const x = Math.floor(random() * (W - 30));
      const y = 4 + Math.floor(random() * 14);
      const w = 14 + Math.floor(random() * 16);
      g.fillRect(x, y, w, 3);
      g.fillRect(x + 4, y - 2, w - 9, 2);
    }
  }
  // The sun, half set behind the far hills, cut in slices like the mark.
  const sunX = 132;
  const sunY = 44;
  const sun = dark ? [255, 214, 140] : [255, 236, 186];
  g.fillStyle = `rgb(${sun.join(" ")})`;
  for (const [w, y, h] of [[10, 22, 3], [18, 26, 3], [22, 30, 3], [24, 34, 3], [26, 38, 4]]) {
    g.fillRect(sunX - w / 2, y + (sunY - 44), w, h);
  }
  // Hills, far to near, each a ridge of steps.
  const hills = dark
    ? [[70, 34, 92], [48, 26, 72], [30, 20, 50]]
    : [[150, 176, 214], [104, 150, 120], [70, 122, 74]];
  const ridge = (base, amp, period, phase, step) => {
    const out = [];
    for (let x = 0; x < W; x += step) {
      const t = (x / W) * Math.PI * 2 * period + phase;
      const y = base - Math.round((Math.sin(t) * 0.6 + Math.sin(t * 2.3 + 1) * 0.4) * amp);
      for (let k = 0; k < step; k += 1) out.push(y);
    }
    return out;
  };
  const layers = [ridge(44, 6, 1.3, 0.4, 6), ridge(52, 5, 1.8, 2.1, 4), ridge(60, 4, 2.4, 4.0, 3)];
  layers.forEach((ys, i) => {
    g.fillStyle = `rgb(${hills[i].join(" ")})`;
    for (let x = 0; x < W; x += 1) g.fillRect(x, ys[x], 1, H - ys[x]);
  });
  // Square trees on the nearest hill: a trunk and a block of leaves.
  const near = layers[2];
  const leaves = dark ? [22, 44, 40] : [44, 96, 50];
  const trunk = dark ? [40, 24, 30] : [96, 66, 44];
  for (let i = 0; i < 9; i += 1) {
    const x = 6 + Math.floor(random() * (W - 12));
    const y = near[x];
    const size = 5 + Math.floor(random() * 3);
    g.fillStyle = `rgb(${trunk.join(" ")})`;
    g.fillRect(x, y - 4, 1, 4);
    g.fillStyle = `rgb(${leaves.join(" ")})`;
    g.fillRect(x - Math.floor(size / 2), y - 4 - size, size, size);
    g.fillStyle = `rgb(${artMix(leaves, [255, 255, 255], dark ? 0.08 : 0.15).join(" ")})`;
    g.fillRect(x - Math.floor(size / 2), y - 4 - size, size, 1);
  }
  // The grass edge and the ground under it.
  const grass = dark ? [36, 58, 46] : [96, 156, 72];
  const dirt = dark ? [22, 16, 26] : [118, 84, 58];
  g.fillStyle = `rgb(${grass.join(" ")})`;
  g.fillRect(0, H - 6, W, 2);
  g.fillStyle = `rgb(${dirt.join(" ")})`;
  g.fillRect(0, H - 4, W, 4);
  g.fillStyle = `rgb(${artMix(dirt, [0, 0, 0], 0.25).join(" ")})`;
  for (let i = 0; i < 40; i += 1) g.fillRect(Math.floor(random() * W), H - 1 - Math.floor(random() * 3), 1, 1);
  return canvas;
}

// The mark: a sun half set below a horizon, three bars of 4, 8 and 10 units over a
// 12 unit line, on a 16 unit grid (docs/design-system.md, "The mark").
export function artMark() {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("focusable", "false");
  svg.setAttribute("class", "mark");
  svg.innerHTML =
    '<rect x="6" y="3" width="4" height="2" fill="currentColor"/>' +
    '<rect x="4" y="6" width="8" height="2" fill="currentColor"/>' +
    '<rect x="3" y="9" width="10" height="2" fill="currentColor"/>' +
    '<rect x="2" y="12" width="12" height="1" class="line"/>';
  return svg;
}
