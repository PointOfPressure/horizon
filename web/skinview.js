// A Minecraft player in 3D, from a skin texture, built of CSS 3D boxes: every body
// part is a box whose six faces show its piece of the skin (the vanilla 64x64 layout,
// or the older 64x32 one whose left limbs mirror the right ones), the outer layer is a
// box half a texel larger on each side, and a cape hangs from the shoulders. No WebGL
// and no library: it draws the same wherever the page runs. Drag to turn the player;
// it breathes, swings its arms and turns slowly when left alone, and holds still when
// the system asks for reduced motion.
//
//   const viewer = skinViewer({ texel: 8, label: "Your player" });
//   viewer.set({ url, slim, legacy, cape: capeUrl, capeSize: [64, 32] });
//   mount.append(viewer.el);

const SV_BOXES = {
  // name: [w, h, d, base u, base v, outer u, outer v] (outer null: none)
  head: [8, 8, 8, 0, 0, 32, 0],
  body: [8, 12, 4, 16, 16, 16, 32],
  rightArm: [4, 12, 4, 40, 16, 40, 32],
  leftArm: [4, 12, 4, 32, 48, 48, 48],
  rightLeg: [4, 12, 4, 0, 16, 0, 32],
  leftLeg: [4, 12, 4, 16, 48, 0, 48],
};

function svEl(className, style) {
  const node = document.createElement("div");
  node.className = className;
  if (style) node.style.cssText = style;
  return node;
}

// One face: `w`x`h` texels showing the texture at (`u`, `v`), turned by `turn`.
function svFace(t, u, v, w, h, turn) {
  const face = svEl("sv-face");
  const { texel: s, width, height } = t;
  face.style.width = `${w * s}px`;
  face.style.height = `${h * s}px`;
  face.style.marginLeft = `${(-w * s) / 2}px`;
  face.style.marginTop = `${(-h * s) / 2}px`;
  face.style.backgroundSize = `${width * s}px ${height * s}px`;
  face.style.backgroundPosition = `${-u * s}px ${-v * s}px`;
  face.style.transform = turn;
  return face;
}

// A box of `w`x`h`x`d` texels mapped from (`u`, `v`) in the vanilla layout.
function svBox(t, w, h, d, u, v, className = "sv-box") {
  const s = t.texel;
  const box = svEl(className);
  box.append(
    svFace(t, u + d, v + d, w, h, `translateZ(${(d * s) / 2}px)`),
    svFace(t, u + 2 * d + w, v + d, w, h, `rotateY(180deg) translateZ(${(d * s) / 2}px)`),
    svFace(t, u, v + d, d, h, `rotateY(-90deg) translateZ(${(w * s) / 2}px)`),
    svFace(t, u + d + w, v + d, d, h, `rotateY(90deg) translateZ(${(w * s) / 2}px)`),
    svFace(t, u + d, v, w, d, `rotateX(90deg) translateZ(${(h * s) / 2}px)`),
    svFace(t, u + d + w, v, w, d, `rotateX(-90deg) translateZ(${(h * s) / 2}px)`),
  );
  return box;
}

export function skinViewer({ texel = 8, label = "Player preview", interactive = true, motion = "idle", spin = true } = {}) {
  const stage = svEl("sv-stage");
  stage.setAttribute("role", "img");
  stage.setAttribute("aria-label", label);
  stage.style.setProperty("--texel", `${texel}px`);
  const model = svEl("sv-model");
  stage.append(model);
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");
  const state = { yaw: -24, pitch: -6, dragging: false, lastInput: -Infinity, parts: {}, frame: 0, motion };
  let pointer = null;

  function build(skin) {
    model.replaceChildren();
    state.parts = {};
    stage.classList.toggle("sv-empty", !skin?.url);
    if (!skin?.url) return;
    const legacy = Boolean(skin.legacy);
    const t = { texel, width: 64, height: legacy ? 32 : 64 };
    model.style.setProperty("--skin", `url("${skin.url}")`);
    const arm = skin.slim ? 3 : 4;
    const s = texel;
    // Pivots in texels from the model's centre (y down): the neck, the shoulders, the hips.
    const pivots = {
      head: [0, -8, [0, -4, 0]],
      body: [0, -8, [0, 6, 0]],
      rightArm: [-(4 + arm / 2), -6, [0, 4, 0]],
      leftArm: [4 + arm / 2, -6, [0, 4, 0]],
      rightLeg: [-2, 4, [0, 6, 0]],
      leftLeg: [2, 4, [0, 6, 0]],
    };
    for (const [name, [w0, h, d, bu, bv, ou, ov]] of Object.entries(SV_BOXES)) {
      const w = name.endsWith("Arm") ? arm : w0;
      const [px, py, [ox, oy, oz]] = pivots[name];
      const part = svEl("sv-part");
      part.style.transform = `translate3d(${px * s}px, ${py * s}px, 0)`;
      const inner = svEl("sv-joint");
      const offset = `translate3d(${ox * s}px, ${oy * s}px, ${oz * s}px)`;
      // The 64x32 layout has no left limbs: they are the right ones, mirrored.
      const mirrored = legacy && (name === "leftArm" || name === "leftLeg");
      const source = mirrored ? (name === "leftArm" ? SV_BOXES.rightArm : SV_BOXES.rightLeg) : [w0, h, d, bu, bv, ou, ov];
      const base = svBox(t, w, h, d, source[3], source[4]);
      base.style.transform = `${offset}${mirrored ? " scaleX(-1)" : ""}`;
      inner.append(base);
      // Outer layer: the hat always; the rest only in the 64x64 layout. Vanilla grows
      // the hat by half a texel on each side and the jacket, sleeves and trousers by
      // a quarter (PlayerModel's CubeDeformations).
      if (name === "head" || !legacy) {
        const grow = name === "head" ? 1 : 0.5;
        const outer = svBox(t, w, h, d, source[5], source[6], "sv-box sv-outer");
        outer.style.transform = `${offset} scale3d(${(w + grow) / w}, ${(h + grow) / h}, ${(d + grow) / d})${mirrored ? " scaleX(-1)" : ""}`;
        inner.append(outer);
      }
      part.append(inner);
      model.append(part);
      state.parts[name] = inner;
    }
    if (skin.cape) {
      const [cw, ch] = skin.capeSize ?? [64, 32];
      const ct = { texel, width: cw, height: ch };
      const cape = svEl("sv-part sv-cape-part");
      cape.style.transform = `translate3d(0, ${-8 * s}px, ${-2 * s}px)`;
      const joint = svEl("sv-joint");
      const box = svBox(ct, 10, 16, 1, 0, 0, "sv-box sv-cape");
      // The cape's outside (its texture's front) faces away from the player.
      box.style.transform = `translate3d(0, ${8 * s}px, ${-0.5 * s}px) rotateY(180deg)`;
      box.style.setProperty("--skin", `url("${skin.cape}")`);
      joint.append(box);
      cape.append(joint);
      model.append(cape);
      state.parts.cape = joint;
    }
    pose(0);
  }

  // The pose at time `t` seconds: a breath, a slow arm swing, a walk when asked.
  function pose(t) {
    const p = state.parts;
    if (!p.head) return;
    const still = reduced.matches;
    const walk = state.motion === "walk" && !still;
    const swing = walk ? Math.sin(t * 6) * 32 : still ? 0 : Math.sin(t * 1.6) * 4;
    const breath = still ? 0 : Math.sin(t * 2) * 1.5;
    p.rightArm.style.transform = `rotateX(${swing}deg) rotateZ(${3 + breath}deg)`;
    p.leftArm.style.transform = `rotateX(${-swing}deg) rotateZ(${-3 - breath}deg)`;
    p.rightLeg.style.transform = `rotateX(${walk ? -swing : 0}deg)`;
    p.leftLeg.style.transform = `rotateX(${walk ? swing : 0}deg)`;
    p.head.style.transform = still ? "" : `rotateY(${Math.sin(t * 0.7) * 10}deg) rotateX(${Math.sin(t * 0.9) * 3}deg)`;
    // The cape swings out behind the player: a negative rotateX lifts its lower edge
    // backwards (a positive one pushed it through the body).
    if (p.cape) p.cape.style.transform = `rotateX(${-(6 + (walk ? Math.abs(swing) * 0.6 : 2 + breath * 2))}deg)`;
  }

  function place() {
    model.style.transform = `rotateX(${state.pitch}deg) rotateY(${state.yaw}deg)`;
  }

  let last = 0;
  function tick(now) {
    if (!stage.isConnected) {
      state.frame = 0;
      return;
    }
    const t = now / 1000;
    const dt = last ? Math.min(0.05, t - last) : 0;
    last = t;
    // Left alone for a while, the player turns slowly (not on the main menu: spin is off there).
    if (spin && !reduced.matches && !state.dragging && now - state.lastInput > 2500) state.yaw += dt * 18;
    place();
    pose(t);
    state.frame = requestAnimationFrame(tick);
  }
  function start() {
    if (!state.frame) state.frame = requestAnimationFrame(tick);
  }

  if (interactive) {
    stage.tabIndex = 0;
    stage.classList.add("sv-interactive");
    stage.addEventListener("pointerdown", (e) => {
      pointer = { id: e.pointerId, x: e.clientX, y: e.clientY };
      state.dragging = true;
      stage.setPointerCapture?.(e.pointerId);
      stage.classList.add("sv-grabbing");
    });
    stage.addEventListener("pointermove", (e) => {
      if (!pointer || e.pointerId !== pointer.id) return;
      state.yaw += (e.clientX - pointer.x) * 0.6;
      state.pitch = Math.max(-35, Math.min(35, state.pitch - (e.clientY - pointer.y) * 0.4));
      pointer.x = e.clientX;
      pointer.y = e.clientY;
      state.lastInput = performance.now();
      place();
    });
    const release = () => {
      pointer = null;
      state.dragging = false;
      state.lastInput = performance.now();
      stage.classList.remove("sv-grabbing");
    };
    stage.addEventListener("pointerup", release);
    stage.addEventListener("pointercancel", release);
    // The keyboard turns it too: arrows, as the drag does.
    stage.addEventListener("keydown", (e) => {
      const step = { ArrowLeft: -15, ArrowRight: 15 }[e.key];
      const tilt = { ArrowUp: 8, ArrowDown: -8 }[e.key];
      if (step === undefined && tilt === undefined) return;
      e.preventDefault();
      if (step) state.yaw += step;
      if (tilt) state.pitch = Math.max(-35, Math.min(35, state.pitch + tilt));
      state.lastInput = performance.now();
      place();
    });
  }

  place();
  return {
    el: stage,
    // `skin`: { url, slim, legacy, cape, capeSize } or null (an empty stand).
    set(skin) {
      build(skin);
      start();
    },
    setMotion(next) {
      state.motion = next;
    },
    turnTo(yaw) {
      state.yaw = yaw;
      state.lastInput = performance.now();
      place();
    },
  };
}
