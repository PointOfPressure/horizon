// Browser input the game's window library (winit) leaves to the page: raw mouse motion,
// the clipboard, input methods and full screen. Loaded before the game's glue.
(() => {
  // Raw motion (no pointer acceleration), as the desktop game reads the mouse, where the
  // browser has it. A refused lock is not an error here: the next click asks again.
  const lock = globalThis.Element?.prototype.requestPointerLock;
  if (lock) {
    Element.prototype.requestPointerLock = function () {
      const plain = () => lock.call(this)?.catch?.(() => {});
      try {
        return lock.call(this, { unadjustedMovement: true })?.catch?.((error) => (error?.name === "NotSupportedError" ? plain() : undefined));
      } catch {
        return plain();
      }
    };
  }
  if (typeof document === "undefined") return;

  // F11: the whole page goes full screen (the launcher's way), so the page's overlays stay on top.
  globalThis.horizonToggleFullscreen = () => {
    const page = document.documentElement;
    if (document.fullscreenElement) {
      document.exitFullscreen?.()?.catch?.(() => {});
      return false;
    }
    (page.requestFullscreen ?? page.webkitRequestFullscreen)?.call(page)?.catch?.(() => {});
    return true;
  };

  // The clipboard as the game last saw it: what it copied, or what the player last pasted.
  // A page may only read the system clipboard from a paste.
  let board = null;
  globalThis.horizonClipboardRead = () => board;
  globalThis.horizonClipboardWrite = (text) => {
    board = text;
    navigator.clipboard?.writeText(text).catch(() => {});
  };

  // Whether a text box of the game has the focus, and the hidden field that takes the
  // keys meanwhile: only an editable element gets an input method (and dead keys).
  let wanted = false;
  let field = null;
  const canvas = () => document.getElementById("horizon");
  const send = (type, init) => canvas()?.dispatchEvent(new KeyboardEvent(type, { bubbles: true, cancelable: true, ...init }));
  const press = (init) => {
    send("keydown", init);
    send("keyup", init);
  };
  // Characters without a key: the game types them into the focused box.
  const type = (text) => {
    for (const char of text) press({ key: char, code: "" });
  };
  const copyOf = (event) => ({
    key: event.key,
    code: event.code,
    location: event.location,
    repeat: event.repeat,
    ctrlKey: event.ctrlKey,
    shiftKey: event.shiftKey,
    altKey: event.altKey,
    metaKey: event.metaKey,
  });
  const composing = (event) => event.isComposing || event.keyCode === 229 || event.key === "Dead" || event.key === "Process";

  function makeField() {
    const element = document.createElement("textarea");
    element.id = "game-text";
    element.setAttribute("aria-label", "Game text input");
    for (const [name, value] of [["autocomplete", "off"], ["autocapitalize", "off"], ["spellcheck", "false"]]) element.setAttribute(name, value);
    // Out of sight until an input method composes in it.
    element.style.cssText = "position:fixed;left:8px;bottom:8px;width:40%;height:2em;z-index:20;opacity:0;pointer-events:none;resize:none";
    element.addEventListener("keydown", (event) => {
      if (composing(event)) return;
      event.preventDefault();
      send("keydown", copyOf(event));
    });
    element.addEventListener("keyup", (event) => {
      if (!composing(event)) send("keyup", copyOf(event));
    });
    element.addEventListener("compositionstart", () => {
      element.style.opacity = "1";
    });
    element.addEventListener("compositionend", (event) => {
      element.style.opacity = "0";
      element.value = "";
      type(event.data ?? "");
    });
    // Text that came with no key: the system's emoji picker, a phrase suggestion.
    element.addEventListener("beforeinput", (event) => {
      if (event.inputType !== "insertText" || event.isComposing || !event.data) return;
      event.preventDefault();
      type(event.data);
    });
    // Leaving the page from here is the game's window losing focus.
    element.addEventListener("blur", (event) => {
      if (event.relatedTarget !== canvas() && !document.hasFocus()) canvas()?.dispatchEvent(new FocusEvent("blur"));
    });
    element.addEventListener("focus", () => canvas()?.dispatchEvent(new FocusEvent("focus")));
    document.body.append(element);
    return element;
  }

  globalThis.horizonTextInput = (want) => {
    wanted = want;
    // The touch overlay has a field of its own (touch.js).
    if (document.getElementById("touch-text")) return;
    if (want) {
      field ??= makeField();
      field.focus({ preventScroll: true });
    } else if (field) {
      const had = document.activeElement === field;
      field.value = "";
      if (had) canvas()?.focus({ preventScroll: true });
    }
  };
  // The game ended: nothing of it stays on the page.
  globalThis.horizonTextInputEnd = () => {
    wanted = false;
    field?.remove();
    field = null;
  };

  // Focus moving from the canvas to the text field is not the game losing focus.
  addEventListener(
    "blur",
    (event) => {
      if (field && event.target === canvas() && event.relatedTarget === field) event.stopImmediatePropagation();
    },
    true,
  );
  // A click on the game while a box has the focus takes the focus to the canvas: take it back.
  addEventListener("pointerup", (event) => {
    if (wanted && field && event.pointerType === "mouse" && event.target === canvas()) field.focus({ preventScroll: true });
  });

  const mac = /Mac|iPhone|iPad/.test(globalThis.navigator?.platform ?? "");
  let paste = 0;
  addEventListener(
    "keydown",
    (event) => {
      if (!wanted || !event.isTrusted || (event.target !== canvas() && event.target !== field)) return;
      const edit = (mac ? event.metaKey : event.ctrlKey) && !event.altKey && !event.shiftKey;
      if (!edit) return;
      const letter = event.key.toLowerCase();
      // The game runs as the Linux build: its shortcuts are Ctrl on a Mac too.
      const init = { ...copyOf(event), ctrlKey: true, metaKey: false };
      if (letter === "v") {
        // Neither winit nor the field's handler may cancel the key, or no paste follows.
        event.stopImmediatePropagation();
        clearTimeout(paste);
        paste = setTimeout(() => press(init), 100);
      } else if (mac && (letter === "a" || letter === "c" || letter === "x")) {
        event.stopImmediatePropagation();
        event.preventDefault();
        press(init);
      }
    },
    true,
  );
  addEventListener(
    "paste",
    (event) => {
      if (!wanted || ![canvas(), field, document.body].includes(event.target)) return;
      event.preventDefault();
      clearTimeout(paste);
      board = event.clipboardData?.getData("text/plain") ?? "";
      press({ key: "v", code: "KeyV", ctrlKey: true });
    },
    true,
  );
})();
