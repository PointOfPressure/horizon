// The Play page's idle animation: a layer drawn over the still landscape (art.js) at the
// same pixel size, so it lines up. At dusk the stars twinkle, a shooting star crosses
// now and then, thin clouds drift, the half-set sun breathes and fireflies wander over
// the grass. At dawn the clouds drift, the sun shimmers and pollen floats up. It stops
// when its canvas leaves the page or the tab is hidden, and draws one still frame for
// people who asked for less motion.
const HERO_W = 192;
const HERO_H = 72;

function heroRandom(seed) {
  let s = seed >>> 0;
  return () => {
    s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
    return s / 4294967296;
  };
}

export function heroAnimate(canvas, dark) {
  canvas.width = HERO_W;
  canvas.height = HERO_H;
  const g = canvas.getContext("2d");
  const rnd = heroRandom(dark ? 0x51a7 : 0x70e1);
  const stars = Array.from({ length: 30 }, () => ({
    x: Math.floor(rnd() * HERO_W),
    y: Math.floor(rnd() * 20),
    speed: 0.8 + rnd() * 2.2,
    phase: rnd() * 6.28,
    big: rnd() > 0.82,
  }));
  const clouds = Array.from({ length: 4 }, (_, i) => ({
    x: rnd() * HERO_W,
    y: 6 + i * 5 + Math.floor(rnd() * 3),
    w: 16 + Math.floor(rnd() * 18),
    speed: 1.2 + rnd() * 2,
  }));
  const bugs = Array.from({ length: dark ? 9 : 14 }, () => ({
    x: rnd() * HERO_W,
    y: 46 + rnd() * 18,
    phase: rnd() * 6.28,
    speed: 0.3 + rnd() * 0.7,
    reach: 3 + rnd() * 6,
  }));
  let shot = null;
  let nextShot = 4;
  const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;

  const draw = (t) => {
    g.clearRect(0, 0, HERO_W, HERO_H);
    // The sun breathes: rings of light around the slices, in steps so they stay pixels.
    const pulse = 0.5 + 0.5 * Math.sin(t * 0.9);
    const sunRgb = dark ? "255 214 140" : "255 244 210";
    for (let ring = 3; ring >= 1; ring -= 1) {
      g.fillStyle = `rgb(${sunRgb} / ${(0.05 + 0.05 * pulse) * (4 - ring) * 0.8})`;
      g.fillRect(132 - 13 - ring * 3, 22 - ring * 2, 26 + ring * 6, 28 + ring * 3);
    }
    // Clouds: flat bars with a bump, drifting right and wrapping.
    g.fillStyle = dark ? "rgb(150 90 150 / 0.28)" : "rgb(255 255 255 / 0.7)";
    for (const c of clouds) {
      const x = Math.floor(((c.x + t * c.speed) % (HERO_W + c.w * 2)) - c.w);
      g.fillRect(x, c.y, c.w, 2);
      g.fillRect(x + 3, c.y - 1, c.w - 8, 1);
    }
    if (dark) {
      // Stars twinkle between dim and bright.
      for (const s of stars) {
        const a = 0.25 + 0.75 * (0.5 + 0.5 * Math.sin(t * s.speed + s.phase));
        g.fillStyle = `rgb(255 244 224 / ${a.toFixed(2)})`;
        g.fillRect(s.x, s.y, 1, 1);
        if (s.big && a > 0.8) {
          g.fillRect(s.x - 1, s.y, 3, 1);
          g.fillRect(s.x, s.y - 1, 1, 3);
        }
      }
      // A shooting star every so often.
      if (!shot && t > nextShot) shot = { x: 20 + rnd() * 100, y: 2 + rnd() * 6, at: t };
      if (shot) {
        const k = (t - shot.at) / 0.9;
        if (k >= 1) {
          shot = null;
          nextShot = t + 6 + rnd() * 8;
        } else {
          const hx = shot.x + k * 44;
          const hy = shot.y + k * 22;
          for (let i = 0; i < 9; i += 1) {
            g.fillStyle = `rgb(255 240 220 / ${((1 - i / 9) * (1 - k)).toFixed(2)})`;
            g.fillRect(Math.floor(hx - i * 2), Math.floor(hy - i), 1, 1);
          }
        }
      }
    }
    // Fireflies at dusk, pollen in the morning.
    for (const b of bugs) {
      const x = b.x + Math.sin(t * b.speed + b.phase) * b.reach;
      const y = dark ? b.y + Math.cos(t * b.speed * 0.8 + b.phase) * 3 : ((b.y - t * 2.5 * b.speed) % 30) + 40;
      const blink = dark ? 0.2 + 0.8 * Math.max(0, Math.sin(t * 1.6 * b.speed + b.phase * 3)) : 0.7;
      g.fillStyle = dark ? `rgb(220 255 140 / ${blink.toFixed(2)})` : `rgb(255 255 240 / ${blink})`;
      g.fillRect(Math.floor(x), Math.floor(y), 1, 1);
      if (dark && blink > 0.8) {
        g.fillStyle = "rgb(220 255 140 / 0.18)";
        g.fillRect(Math.floor(x) - 1, Math.floor(y), 3, 1);
        g.fillRect(Math.floor(x), Math.floor(y) - 1, 1, 3);
      }
    }
  };

  if (reduced) {
    draw(2);
    return () => {};
  }
  let raf = 0;
  let last = 0;
  const start = performance.now();
  // Only while the canvas is on screen: the launcher is hidden (not removed) while a game plays, and the canvas
  // stays in the page, so without this the animation kept drawing, and asking for a frame, under the game.
  let observer = null;
  const tick = (now) => {
    if (!canvas.isConnected) {
      raf = 0;
      observer?.disconnect();
      return;
    }
    raf = requestAnimationFrame(tick);
    // About 24 frames a second: the art is pixel-sized and does not need more.
    if (document.hidden || now - last < 41) return;
    last = now;
    draw((now - start) / 1000);
  };
  raf = requestAnimationFrame(tick);
  if (typeof IntersectionObserver === "function") {
    observer = new IntersectionObserver((entries) => {
      const on = entries[entries.length - 1].isIntersecting;
      if (on && !raf) raf = requestAnimationFrame(tick);
      else if (!on && raf) {
        cancelAnimationFrame(raf);
        raf = 0;
      }
    });
    observer.observe(canvas);
  }
  return () => {
    cancelAnimationFrame(raf);
    raf = 0;
    observer?.disconnect();
  };
}
