# Native mods, modpacks and bundles

Horizon ships **no mods**. This is how you bring your own, one at a time, as a modpack, or many at once.

| File | What it is |
|---|---|
| `.hnmod` | One native mod, as `cargo horizon-mod` builds it ([native-mods.md](native-mods.md)). |
| `.hnmodpack` | A **modpack**: a zip of `.hnmod` files and a manifest naming the pack. |
| `.hnmod.zip` | A plain zip of `.hnmod` and `.hnmodpack` files, to **import many mods and modpacks in one go**. |

(`.hpack` is the registry's pack: it names mods by id and hash and downloads them: [mods.md](mods.md).)

## A modpack, `.hnmodpack`

A zip holding `mods/<id>.hnmod` (or `<id>.hnmod` at the top; `id` is `[a-z0-9_]{1,64}`) and `horizon-native-pack.toml`:

```toml
format = 1
id = "starter"
name = "Starter pack"
version = "1.0.0"
description = "A zoom and a coordinates HUD."
authors = ["someone"]
game = "26.3"

[[mods]]
file = "mods/zoom.hnmod"
sha256 = "<64 hex digits>"
```

The list and the zip must agree and each hash must match. Without the manifest the file is read as a plain pack named after
the file.

## Several modpacks at once

Packs stack. The game folder's `horizon-native-mods/` holds the union of every installed pack's mods, and **a mod two packs
share is written once**: the second pack finds the file there and only records that it wants it. Which pack owns which mod is
kept in `horizon-native-packs.txt` (one line per pack, `-` for mods installed on their own). Removing a pack deletes only the
mods no other pack, and no loose install, still wants. If two packs carry *different* files for the same mod id, the first one
stays and the install reports the conflict.

## Importing: `horizon_mods::native_pack`

| Function | What it does |
|---|---|
| `NativePack::read(pack)` | Lists a `.hnmodpack` without installing it (for a preview). |
| `install_pack(pack, home)` | Installs a modpack on top of the others. |
| `install_mod(mod, home)` | Installs one `.hnmod` on its own. |
| `install_bundle(zip, home)` | Imports a `.hnmod.zip`: each pack as a pack, each mod on its own, shared mods once. |
| `remove_pack(id, home)` | Switches a pack off. |
| `installed(home)` | Which packs and mods are installed. |

Each returns a `Report` (written, shared, conflicts) so a screen can say what happened. Importing never runs anything; the
launcher builds the mods afterwards, behind its trust notice. It refuses:

- names that are not `<id>.hnmod` (no `..`, no folders, no other file types),
- an entry that is not a zip, over 64 MiB (counted on the bytes really inflated), or a pack over 512 MiB,
- two files for one mod id inside a pack,
- a wrong hash, and then **nothing is written**: everything in the pack or bundle is checked before the first copy.

## Making one

Zip the built `.hnmod` files, add the manifest with their `sha256sum`s, name it `<name>.hnmodpack`. To port a mod to start from,
see [porting-mods-with-ai.md](porting-mods-with-ai.md).
