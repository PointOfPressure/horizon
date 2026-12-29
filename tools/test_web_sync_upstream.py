#!/usr/bin/env python3
"""The rewrites tools/web_sync_upstream.py applies to the lines a merge brings in."""

import unittest

from web_sync_upstream import manifest_deps, rewrite_text

DEPS = {"web-time", "horizon-files", "horizon-threads"}


class Rewrites(unittest.TestCase):
    def test_only_new_lines_outside_tests_are_rewritten(self):
        text = "\n".join([
            "use std::{sync::Arc, time::{Duration, Instant}};",
            "let old = std::time::UNIX_EPOCH;",
            "std::fs::write(&path, data)?; std::thread::sleep(wait);",
            "#[cfg(test)]",
            "mod tests {",
            "    use std::time::Instant;",
        ])
        new, _ = rewrite_text(text, {1, 3, 6}, DEPS)
        self.assertEqual(new.split("\n"), [
            "use std::{sync::Arc, time::Duration};",
            "use web_time::Instant;",
            "let old = std::time::UNIX_EPOCH;",
            "horizon_files::write(&path, data)?; horizon_threads::sleep(wait);",
            "#[cfg(test)]",
            "mod tests {",
            "    use std::time::Instant;",
        ])

    def test_a_crate_without_the_dependency_is_left_alone(self):
        text = "use std::time::Instant;"
        self.assertEqual(rewrite_text(text, {1}, set())[0], text)

    def test_wasm_dependencies_are_those_the_page_links(self):
        linked, plain = manifest_deps(
            '[dependencies]\nweb-time = "1"\n'
            "[target.'cfg(not(target_arch = \"wasm32\"))'.dependencies]\nnative = { path = \"../n\" }\n"
            "[target.'cfg(all(target_arch = \"wasm32\", target_os = \"unknown\"))'.dependencies]\n"
            'page = { path = "../p" }\n')
        self.assertEqual(linked, {"web-time": None, "page": "../p"})
        self.assertEqual(plain, {"web-time"})


if __name__ == "__main__":
    unittest.main()
