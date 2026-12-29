# Legal notes for the browser build

What the browser build ships, what it must never ship, and how to keep it that way. This page is practical guidance
for contributors and maintainers, **not legal advice**; it lowers the risk of a takedown and does not remove it.

Horizon is MIT for its own original work ([LICENSE](../LICENSE)). Minecraft is a trademark of Mojang Synergies AB, and
its code and assets belong to Mojang and Microsoft under the [Minecraft EULA](https://www.minecraft.net/en-us/eula)
and [Usage Guidelines](https://www.minecraft.net/en-us/usage-guidelines). Horizon is unofficial and is not approved by
or associated with Mojang or Microsoft.

## What is in what

| Thing | Holds Mojang's files? | May be public? |
|---|---|---|
| The repository (source, docs, tests) | No. `tools/check_public_tree.py` rejects jars, class files and `.hwp` files, in the tree and in history | Yes |
| The client page from CI (`web-client-*` releases, built with `web/build-single.py`) | No: the code and the WebAssembly only; each player's browser downloads the game's files from Mojang (`web/harness.js`) | Yes |
| The modded game (`web-native-*` releases) and the `.hnmod` files | No: Horizon's own code and the mods' code (see [Mods](#mods)) | Yes |
| The mod catalogue (`catalogue.json`, `builds.json`, the build folders) | No: names, hashes and the same builds and `.hnmod` files | Yes |
| **A resource package (`.hwp`)** made by `horizon-prepare web-pack` | **Yes: Minecraft's textures, models, language files and data, and Horizon's exports of Mojang's classes** | **No. Never.** |
| **A page with a full package inside** (`web/build-single.py` refuses one; any hand-made one counts) | **Yes** | **No. Never.** |
| **Prepared resources** (`.local/horizon-client/<version>/`) | **Yes** | **No. Never.** |
| The game data package (`horizon-<version>-data.hwp`, `tools/web_data_pack.py`) and a page built with it | No Mojang file: only the exporters' tables. See [The game data package](#the-game-data-package) | A decision, not a given: read that section first |

The two rules that matter: **every one of Mojang's files comes from Mojang to the player's own browser**, and
**anything with a full package inside stays private**.

## The game data package

Decided on 2026-11-10, to make the browser client playable before every exporter is ported to Rust. Get a legal
opinion before a public launch; this section is the project's reasoning, not legal advice.

- What it holds is fixed by `DATA` in `tools/web_data_pack.py`, and both that tool and `web/build-single.py` refuse a
  package with anything else in it: block facts and shapes (hardness, light, friction, sounds, collision and
  outline boxes), item defaults, registry and network ids, the command tree, the creative tabs, mob spawn and
  movement facts, the world generator's block tables and biome climate ranges. These are the output of running
  Mojang's code (`horizon-prepare`'s Java exporters and vanilla's data generator): game mechanics and the numbers
  needed to talk to vanilla servers, not artwork. Comparable data has long been public (for example PrismarineJS's
  minecraft-data), which shows it is tolerated, not that it is licensed. It is still a mechanical copy of what
  Mojang's code computes, which is weaker footing than rules written as Horizon's own code.
- What it never holds: any file of the client jar or the asset index (textures, models, block states, sounds,
  languages, `data/`, structure templates), the jar's files regrouped (tag and worldgen bundles; the page makes
  those from the player's download, `harnessDerived` in `web/harness.js`), and the mob models
  (`entity-models.json`), which are Mojang's designs.
- The mob models are read on the player's device from the jar they downloaded from Mojang:
  `crates/horizon-entity-models` runs that jar's own model code (`LayerDefinitions.createRoots()` and each layer's
  `bakeRoot()`) in Horizon's small bytecode interpreter, the way the game itself runs on their machine, and keeps
  the result in their browser. Horizon ships the interpreter, not the models.
- Each table the browser can make with Horizon's own code leaves the package: `facts.json` and
  `worldgen/block_flags.json` already have (`crates/horizon-block-facts`).
- Every player signs in with Microsoft and owns the game; the package does not make Minecraft playable without it.
- It is a build output: never commit it (Git ignores `*.hwp` and the check rejects it).

## The resource package

- `horizon-prepare` reads a Minecraft install the player has, runs Horizon's exporters on it, and writes the result. `web-pack` packs that into one `.hwp`. The package is
  derived from Mojang's files, so it is covered by the EULA like those files.
- The page keeps the package in the player's own browser storage and reads it from there. It is never uploaded.
- Do not put a `.hwp`, a full page or prepared resources in a release, an artifact, a package registry, a file host, a
  chat, a website or another repository, public or shared outside the people who own the game.
- Do not commit one, even for a moment: a public repository's history is public. Git ignores `*.hwp` and the check
  above rejects it; `git config core.hooksPath .githooks` runs the check on every commit.

## Building the package in CI

A workflow that makes the package (for people who would rather not build it on their own computer) must:

1. **Run only in a private repository**, whose collaborators own Minecraft: Java Edition. Check
   `github.event.repository.private` and skip the Mojang download and the build otherwise; do not rely on a
   comment or on remembering.
2. **Download from Mojang's own servers** (`piston-meta.mojang.com`, `piston-data.mojang.com`,
   `libraries.minecraft.net`, `resources.download.minecraft.net`), and check each file against the hash Mojang lists. Do
   not mirror Mojang's files.
3. **Publish only to the private repository** (a private release), never as a public artifact: an artifact of a
   public repository can be downloaded by anyone signed in to GitHub, and its logs are public.
4. Never print Mojang's file contents into the log.

## Mods

The mods are written for Horizon and are MIT (horizon-mods-lib). A mod that is a port of another project re-implements
what that project does; horizon-mods-lib states that none of the original's code or text is copied. The catalogue lists names, descriptions, versions, sizes
and hashes; it carries no icons or artwork. The rules in
[CONTRIBUTING.md: Only original code](../CONTRIBUTING.md#only-original-code-or-code-whose-license-allows-it) apply to
every mod and to the plugin API. If a mod needs another project's source, its license must be one of the permitted
ones, and the pull request says so.

The plugin API ([web-plugin-api.md](web-plugin-api.md)) borrows the *idea* of Paper's plugin model only: no Paper
code was read or copied.

## When a notice arrives

1. Take the named material down first: delete the release or artifact it points to, or make the repository private.
   Do not argue before it is down.
2. Check what it names. If it is a package or a page with the package inside, it should never have been public:
   remove every copy you control, and tell the people who downloaded it to delete theirs.
3. If it names something that is not Mojang's (a mod, a texture, a name), answer through GitHub's counter-notice process
   only when you are sure of your ground; otherwise take it down and fix the cause.
4. Add the lesson to this page.

## Checklist for a pull request that touches releases, CI or the page build

- [ ] No Minecraft jar, class file, asset, prepared resource or `.hwp` is added, even in a test fixture
- [ ] A new workflow that downloads Minecraft runs only in a private repository (`github.event.repository.private`)
- [ ] A page for the public is built with `web/build-single.py` (it never embeds game files) and is checked for them (`tools/check_public_tree.py`)
- [ ] Nothing derived from Mojang's files is published as a public release, artifact or file
- [ ] Any other project's code is permitted by its license, named in the pull request, and noted in
      [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md) when copied
