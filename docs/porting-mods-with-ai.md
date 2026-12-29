# Porting a mod to Horizon with an AI agent

Fabric and NeoForge jars cannot run in Horizon (they patch Java classes it does not have), so a mod is **ported**: its
behaviour is rebuilt as a native mod ([native-mods.md](native-mods.md)). This is the checklist to give an agent. It is the
method used for the mods in the library; the point is that the port is checked against the original, not guessed.

## 0. The licence gate

| Original's licence | You may |
|---|---|
| MIT, Apache-2.0, BSD, Unlicense, CC0 | Reuse its code and assets, with a credit and the licence line in the port. |
| GPL, LGPL, MPL, AGPL, "all rights reserved", none or unknown | **Observe and redraw only**: read what it does, write your own code, draw your own art. Copy nothing. |

Never copy another client's images, textures, logos or code. Never port cheat modules (x-ray, kill aura, fly, freecam against
a server's rules...). A server-side or engine mod (performance, worldgen) is usually "not applicable": Horizon is its own engine.

## 1. Read the original

1. Download the jar from the mod's page (Modrinth or CurseForge). Keep it out of the repository.
2. Unzip. Read `fabric.mod.json` (or `neoforge.mods.toml`), the language file (`en_us.json`: every setting's name and tooltip),
   the mixin config (where it hooks the game) and `assets/`.
3. For a permissive mod disassemble the classes (`javap -p -c -constants`) and read the logic and every constant (colours,
   offsets, thresholds, defaults, key codes). Do the arithmetic from the bytecode instead of trusting a memory of "how it looks".

## 2. Write the spec before the code

A table, one row per original feature, with where the port does it: every setting and its default, every key, command, HUD
element, tooltip, message. Anything you cannot build goes in a "Not in this version" list with the real reason. Do not mark a
mod done with a gap in that list.

## 3. Pick the hook points

Read the hook list in [native-mods.md](native-mods.md) (each `API N` paragraph is one hook, with when it runs and what it may
change). Use existing hooks first. If the mod needs something that is not hookable:

- Add a **generic** hook (what the game does there, not what one mod wants) in `crates/horizon-client/src/game/native_hooks.rs`
  as `pub(super) fn native_<what>(...)`, no macros or `cfg` inside it (the test `hook_points_stay_hookable` checks).
- Raise `NATIVE_HOOKS_API` by one, and document the hook as the next `API N` paragraph.
- Keep gameplay logic in the mod; keep the hook thin.

## 4. Build the mod

- A mixin bundle: `horizon-mixin.toml` plus helpers. Put the logic in a pure `runtime.rs` (no game types) so it is unit-tested;
  the hook helpers only read the game and call it.
- At least four tests, using expected values taken from the original (its constants), not from your own code.
- Credit line: the original's name, author and licence, in the mod's README and description.
- Settings: one button per original setting, same name and default.

## 5. Check it

```sh
cargo test -p <the mod or horizon-client-render>     # the logic
cargo check -p horizon-client                         # the hooks compile
```

Then run the game with scratch folders (`HORIZON_HOME`, `HORIZON_LAUNCHER_HOME`... see CLAUDE.md) and look. If you could not
run it, say so; "tested" and "seen working" are different claims.

## 6. Report honestly

Status is **ported** or **not applicable, with the reason**. "Partly" is not a status: list what is missing instead. Never fake
a screenshot or a test.

## A prompt to start an agent

> Port the Fabric mod `<name>` (`<link>`) to a Horizon native mod. Follow `docs/porting-mods-with-ai.md`: check its licence, read
> its jar and language file, write the spec table with every setting, default, key and command, use or add generic hook points,
> build it as a mixin bundle with at least four tests, credit the author, and tell me what is still missing and what you could
> not run.
