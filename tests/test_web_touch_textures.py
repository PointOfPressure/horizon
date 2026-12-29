"""The pure parts of tools/web_touch_textures.py (no network)."""
import hashlib
import json
import tempfile
import unittest
from pathlib import Path

from tools import web_touch_textures as tool


class TouchTextures(unittest.TestCase):
    def test_blob_hash_is_gits(self):
        # `git hash-object` of "hello\n"
        self.assertEqual(tool.git_blob_sha1(b"hello\n"), "ce013625030ba8dba906f756967f9e9ca394464a")

    def test_files_are_unique_pngs_under_ui(self):
        self.assertEqual(len(tool.FILES), len(set(tool.FILES)))
        self.assertTrue(all(f.startswith(("ui/", "gui/")) and f.endswith(".png") for f in tool.FILES))
        names = [tool.out_name(f) for f in tool.FILES]
        self.assertEqual(len(names), len(set(names)))

    def test_output_is_under_local(self):
        out = tool.output_dir(Path("/repo"))
        self.assertEqual(out, Path("/repo/.local/private-web/touch"))

    def test_revision_is_a_full_commit(self):
        self.assertRegex(tool.REVISION, r"^[0-9a-f]{40}$")

    def test_write_dev_json_skips_when_no_web_dev(self):
        """write_dev_json does nothing when .local/web-dev does not exist."""
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            tool.write_dev_json(root, {"joystick_frame": "data:image/png;base64,abc"})
            self.assertFalse((root / ".local/web-dev/touch-textures.json").exists())

    def test_write_dev_json_writes_when_web_dev_exists(self):
        """write_dev_json writes touch-textures.json when .local/web-dev exists."""
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            dev_dir = root / ".local/web-dev"
            dev_dir.mkdir(parents=True)
            texture_map = {"joystick_frame": "data:image/png;base64,abc"}
            tool.write_dev_json(root, texture_map)
            dest = dev_dir / "touch-textures.json"
            self.assertTrue(dest.exists())
            self.assertEqual(json.loads(dest.read_text()), texture_map)


if __name__ == "__main__":
    unittest.main()
