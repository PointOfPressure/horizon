# Horizon mods

The mod docs live in the modding book: [introduction](modding/src/introduction.md), [installing and using mods](modding/src/start/installing.md), [making a content mod](modding/src/how-to/content-mods.md) and [publishing](modding/src/how-to/publish.md).

Keybinds, screens and drawing for mods: [native-mod-ui.md](native-mod-ui.md). Native mods ship together as a `.hnmodpack` (several packs can be on at once), or many at once as a `.hnmod.zip` ([native-modpacks.md](native-modpacks.md)), and
[porting-mods-with-ai.md](porting-mods-with-ai.md) says how to port a mod.

Running Java mods unchanged needs a Java bridge, which is only ever a separate, optional download, never installed or enabled by default. The player decides whether to enable it. Promotion out of beta requires MSPT and memory benchmarks against the Java client with the same mods ([horizon-rust/horizon#13914](https://github.com/horizon-rust/horizon/issues/13914)).
