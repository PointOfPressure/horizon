"""The one-file page (web/build-single.py) bundles the launcher's modules by an explicit list: a module the
launcher imports and the list lacks is a ReferenceError in that page ("builtinRead is not defined")."""
import ast
import re
import unittest
from pathlib import Path

WEB = Path(__file__).resolve().parent.parent / "web"


def bundled():
    tree = ast.parse((WEB / "build-single.py").read_text())
    for node in tree.body:
        if isinstance(node, ast.Assign) and any(getattr(t, "id", "") == "MODULES" for t in node.targets):
            return list(ast.literal_eval(node.value))
    raise AssertionError("MODULES not found in build-single.py")


class SingleFileModules(unittest.TestCase):
    def test_every_import_of_a_bundled_module_is_bundled(self):
        names = bundled()
        missing = {}
        for name in names:
            source = (WEB / name).read_text()
            for target in re.findall(r'from\s+"\./([\w.-]+\.js)"', source):
                # audio.js is added to the page's glue, not the module list.
                if target not in names and target != "audio.js":
                    missing.setdefault(target, []).append(name)
        self.assertEqual(missing, {}, "imported by a bundled module but not in MODULES")


if __name__ == "__main__":
    unittest.main()
