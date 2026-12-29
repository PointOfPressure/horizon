"""The mod catalogue (tools/web_catalogue.py): what the launcher reads to browse mods and find their build."""
import hashlib
import importlib.util
import json
import tempfile
import unittest
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent / "tools"
spec = importlib.util.spec_from_file_location("web_catalogue", HERE / "web_catalogue.py")
catalogue = importlib.util.module_from_spec(spec)
spec.loader.exec_module(catalogue)


def hnmod(path: Path, mod_id: str, name: str, description: str, version: str = "1.0.0") -> bytes:
    with zipfile.ZipFile(path, "w") as zf:
        zf.writestr("horizon-native.json", json.dumps({"id": mod_id, "version": version}))
        zf.writestr(
            f"mixins/{mod_id}/horizon-mixin.toml",
            f'[mod]\nid = "{mod_id}"\nname = "{name}"\ndescription = "{description}"\n',
        )
    return path.read_bytes()


class Catalogue(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.mods = self.tmp / "mods"
        self.mods.mkdir()

    def test_a_mod_is_listed_with_what_a_player_browses_by(self):
        data = hnmod(self.mods / "hello.hnmod", "hello", "Hello", "Says hello", "2.1.0")
        result = catalogue.make(self.mods, None, self.tmp / "out")
        (mod,) = result["mods"]
        self.assertEqual(
            (mod["id"], mod["name"], mod["description"], mod["version"]), ("hello", "Hello", "Says hello", "2.1.0")
        )
        self.assertEqual(mod["sha256"], hashlib.sha256(data).hexdigest())
        self.assertEqual(mod["size"], len(data))
        self.assertEqual((self.tmp / "out" / mod["file"]).read_bytes(), data, "the file is published beside the list")

    def test_a_build_lists_its_mods_by_id_and_is_copied_with_its_game(self):
        data = hnmod(self.mods / "a.hnmod", "a", "A", "")
        hnmod(self.mods / "b.hnmod", "b", "B", "")
        digest = hashlib.sha256(data).hexdigest()
        build = self.tmp / "build"
        (build / "k1" / "pkg").mkdir(parents=True)
        (build / "k1" / "pkg" / "game.wasm").write_bytes(b"wasm")
        (build / "builds.json").write_text(
            json.dumps({"builds": [{"key": "k1", "pkg": "k1/pkg/", "mods": [{"id": "a", "sha256": digest}]}]})
        )
        result = catalogue.make(self.mods, build, self.tmp / "out")
        self.assertEqual(result["builds"], [{"key": "k1", "mods": ["a"]}])
        self.assertEqual((self.tmp / "out" / "k1" / "pkg" / "game.wasm").read_bytes(), b"wasm")
        self.assertTrue((self.tmp / "out" / "builds.json").exists())

    def test_the_build_key_does_not_depend_on_the_order_of_the_files(self):
        # Worked out by hand: sha256("a\nb")[:16]; the launcher computes the same from the files it holds.
        self.assertEqual(catalogue.build_key(["b", "a"]), hashlib.sha256(b"a\nb").hexdigest()[:16])
        self.assertEqual(catalogue.build_key(["b", "a"]), catalogue.build_key(["a", "b"]))

    def test_names_and_descriptions_come_from_the_mods_repository_when_it_is_given(self):
        hnmod(self.mods / "apple_skin.hnmod", "apple_skin", "apple_skin", "")
        hnmod(self.mods / "other.hnmod", "other", "other", "")
        lib = self.tmp / "lib"
        project = lib / "mods" / "apple-skin"
        (project / "mixins" / "apple_skin").mkdir(parents=True)
        (project / "Cargo.toml").write_text('[package]\nname = "x"\ndescription = "Hunger as numbers."\n')
        (project / "README.md").write_text("# Apple Skin (Horizon native mod)\n\ntext\n")
        result = catalogue.make(self.mods, None, self.tmp / "out", lib)
        by_id = {m["id"]: m for m in result["mods"]}
        self.assertEqual((by_id["apple_skin"]["name"], by_id["apple_skin"]["description"]), ("Apple Skin", "Hunger as numbers."))
        self.assertEqual(by_id["other"]["name"], "other", "a mod the repository does not know keeps what its file says")

    def test_two_mods_with_one_id_are_refused(self):
        hnmod(self.mods / "x1.hnmod", "same", "One", "")
        hnmod(self.mods / "x2.hnmod", "same", "Two", "")
        with self.assertRaises(SystemExit):
            catalogue.make(self.mods, None, self.tmp / "out")


if __name__ == "__main__":
    unittest.main()
