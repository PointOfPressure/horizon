// The Java releases the Add server dialog offers in its Version box, and how much Horizon can do with each.
//
// A server entry's `version` is a release name from RELEASES ("" is Auto: Horizon reads the server's own
// version when it connects). What Horizon can join:
//   native      26.4.1, the game's own protocol (crates/horizon-core/src/version.rs)
//   translated  releases the protocol adapter reads (crates/horizon-protocol/src/adapter/v*.rs), still behind
//               HORIZON_OLDER_SERVERS=1 in the game
//   planned     older releases nobody has written a translation for yet (roadmap `older-servers`)
// tests/versions-check.mjs compares the native and translated protocol numbers with those Rust files.

// Newest first: [release name, protocol number]. Releases that share a protocol share a number.
export const VERSION_RELEASES = [
  ["26.4.1", 779],
  ["26.4", 778],
  ["26.3", 777],
  ["26.2", 776],
  ["26.1.2", 775],
  ["26.1.1", 775],
  ["26.1", 775],
  ["1.21.11", 774],
  ["1.21.10", 773],
  ["1.21.9", 773],
  ["1.21.8", 772],
  ["1.21.7", 772],
  ["1.21.6", 771],
  ["1.21.5", 770],
  ["1.21.4", 769],
  ["1.21.3", 768],
  ["1.21.2", 768],
  ["1.21.1", 767],
  ["1.21", 767],
  ["1.20.6", 766],
  ["1.20.5", 766],
  ["1.20.4", 765],
  ["1.20.3", 765],
  ["1.20.2", 764],
  ["1.20.1", 763],
  ["1.20", 763],
  ["1.19.4", 762],
  ["1.19.3", 761],
  ["1.19.2", 760],
  ["1.19.1", 760],
  ["1.19", 759],
  ["1.18.2", 758],
  ["1.18.1", 757],
  ["1.18", 757],
  ["1.17.1", 756],
  ["1.17", 755],
  ["1.16.5", 754],
  ["1.16.4", 754],
  ["1.16.3", 753],
  ["1.16.2", 751],
  ["1.16.1", 736],
  ["1.16", 735],
  ["1.15.2", 578],
  ["1.14.4", 498],
  ["1.13.2", 404],
  ["1.12.2", 340],
  ["1.11.2", 316],
  ["1.10.2", 210],
  ["1.9.4", 110],
  ["1.8.9", 47],
  ["1.8", 47],
];
// The release the game is, for the pages that do not load it (the launcher asks the game itself).
export const VERSION_GAME = VERSION_RELEASES[0][0];
export const VERSION_NATIVE = 779;
export const VERSION_TRANSLATED = [778, 777, 776, 775, 774, 773, 772, 771, 770, 769, 768, 767, 766, 765, 764];

// "native", "translated" or "planned" for a protocol number.
export function versionSupport(protocol) {
  if (protocol === VERSION_NATIVE) return "native";
  return VERSION_TRANSLATED.includes(protocol) ? "translated" : "planned";
}
const BADGE = { native: "Supported", translated: "Translated", planned: "Not yet" };

function entry(name, protocol) {
  return { name, protocol, support: versionSupport(protocol), badge: BADGE[versionSupport(protocol)] };
}
function normal(text) {
  return String(text ?? "")
    .trim()
    .toLowerCase()
    .replace(/^v(?=\d)/, "");
}

// The release a typed name is exactly, or null (an empty box and "auto" are Auto, and are not in the list).
export function versionFind(text) {
  const wanted = normal(text);
  const hit = VERSION_RELEASES.find(([name]) => name === wanted);
  return hit ? entry(hit[0], hit[1]) : null;
}
export function versionIsAuto(text) {
  const wanted = normal(text);
  return wanted === "" || wanted === "auto";
}
// The release a server's status names by protocol number (its newest release), or null for an unknown number.
export function versionByProtocol(protocol) {
  const hit = VERSION_RELEASES.find(([, p]) => p === protocol);
  return hit ? entry(hit[0], hit[1]) : null;
}

// What to offer for what has been typed, like the command suggestions in chat: names that start with the text
// first ("1.2" gives 1.21.x, then 1.20.x), then, for text with no dot, names that have it after a dot ("21" gives the 1.21 releases).
// An empty box offers the newest releases.
export function versionSuggest(text, limit = 8) {
  const wanted = normal(text);
  if (wanted === "auto") return [];
  const all = VERSION_RELEASES.map(([name, protocol]) => entry(name, protocol));
  if (!wanted) return all.slice(0, limit);
  const starts = all.filter((v) => v.name.startsWith(wanted));
  // Only for text with no dot, and only after a dot: "21" finds 1.21.x, but "1.8" does not find 1.21.8 and
  // "1.2" does not find 26.1.2.
  const has = wanted.includes(".") ? [] : all.filter((v) => !v.name.startsWith(wanted) && v.name.includes(`.${wanted}`));
  return [...starts, ...has].slice(0, limit);
}

// One line saying what Horizon will do for a typed or chosen version.
export function versionNote(text) {
  if (versionIsAuto(text)) return "Auto: Horizon reads the server's version when it connects.";
  const found = versionFind(text);
  if (!found) return "Pick a version from the list, or clear the box for Auto.";
  if (found.support === "native") return `${found.name} is the version Horizon plays.`;
  if (found.support === "translated") {
    return `${found.name}: Horizon translates this version's packets. Experimental: turn on Join older servers in Settings.`;
  }
  return `${found.name}: Horizon cannot join this version yet. Older versions are being added a release at a time.`;
}

let comboCount = 0;
// The Version box: a text box with a list under it. `h` is the launcher's element builder. Up and Down move
// through the list, Enter or Tab take the marked one, Escape closes the list, a click takes one. Returns the
// element to put in the form and the input (its value is "" for Auto, or what was typed).
export function versionCombo(h, { value = "", onchange = () => {} } = {}) {
  const id = `version-combo-${++comboCount}`;
  const input = h("input", {
    id: `${id}-input`,
    type: "text",
    value,
    placeholder: "Auto",
    autocomplete: "off",
    autocapitalize: "off",
    spellcheck: false,
    role: "combobox",
    "aria-autocomplete": "list",
    "aria-expanded": "false",
    "aria-controls": `${id}-list`,
  });
  const list = h("ul", { id: `${id}-list`, class: "suggest", role: "listbox", hidden: true, "aria-label": "Versions" });
  const note = h("p", { class: "hint", role: "status", "aria-live": "polite" }, versionNote(value));
  let shown = [];
  let marked = -1;

  function close() {
    list.hidden = true;
    marked = -1;
    input.setAttribute("aria-expanded", "false");
    input.removeAttribute("aria-activedescendant");
  }
  function mark(index) {
    marked = shown.length ? (index + shown.length) % shown.length : -1;
    [...list.children].forEach((li, i) => li.setAttribute("aria-selected", String(i === marked)));
    if (marked >= 0) {
      input.setAttribute("aria-activedescendant", `${id}-${marked}`);
      list.children[marked].scrollIntoView?.({ block: "nearest" });
    } else {
      input.removeAttribute("aria-activedescendant");
    }
  }
  function take(index) {
    if (!shown[index]) return;
    input.value = shown[index].name;
    close();
    changed();
  }
  function open() {
    shown = versionSuggest(input.value);
    // Nothing to offer, or the box already holds exactly one of them: no list.
    if (!shown.length || (shown.length === 1 && shown[0].name === normal(input.value))) {
      close();
      return;
    }
    list.replaceChildren(
      ...shown.map((v, i) =>
        h(
          "li",
          {
            id: `${id}-${i}`,
            role: "option",
            "aria-selected": "false",
            // Mouse down, not click, so the box keeps focus and its blur does not close the list first.
            onmousedown: (e) => {
              e.preventDefault();
              take(i);
            },
          },
          h("span", { class: "name" }, v.name),
          h("span", { class: `badge ${v.support}` }, v.badge),
        ),
      ),
    );
    list.hidden = false;
    input.setAttribute("aria-expanded", "true");
    mark(-1);
  }
  function changed() {
    note.textContent = versionNote(input.value);
    onchange(input.value);
  }
  input.addEventListener("input", () => {
    open();
    changed();
  });
  input.addEventListener("focus", open);
  input.addEventListener("blur", close);
  input.addEventListener("keydown", (e) => {
    const isOpen = !list.hidden;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (!isOpen) open();
      mark(e.key === "ArrowDown" ? marked + 1 : marked < 0 ? shown.length - 1 : marked - 1);
    } else if ((e.key === "Enter" || e.key === "Tab") && isOpen && marked >= 0) {
      e.preventDefault();
      take(marked);
    } else if (e.key === "Escape" && isOpen) {
      // Closes the list, not the dialog around it. A browser closes a <dialog> on Escape through a `cancel`
      // event that keydown's preventDefault does not always stop, so the next one is stopped here too.
      e.preventDefault();
      e.stopPropagation();
      const keep = (event) => event.preventDefault();
      document.addEventListener("cancel", keep, true);
      setTimeout(() => document.removeEventListener("cancel", keep, true), 0);
      close();
    }
  });
  return { element: h("div", { class: "combo" }, input, list, note), input };
}
