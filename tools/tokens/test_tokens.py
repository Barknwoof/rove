"""Run with: python3 -m unittest discover -s tools/tokens"""

import copy
import json
import tempfile
import unittest
from pathlib import Path

import render
import tokens as tool

SOURCE = json.loads((tool.ROOT / tool.SOURCE).read_text(encoding="utf-8"))


class Contrast(unittest.TestCase):
    def test_known_ratios(self):
        self.assertAlmostEqual(tool.contrast("#000000", "#FFFFFF"), 21.0, places=2)
        self.assertAlmostEqual(tool.contrast("#777777", "#FFFFFF"), 4.48, places=2)
        self.assertEqual(tool.contrast("#123456", "#123456"), 1.0)

    def test_the_real_tokens_pass(self):
        self.assertEqual(tool.structure_errors(SOURCE), [])
        self.assertEqual(tool.contrast_errors(SOURCE), [])

    def test_a_weak_accent_fails_on_every_surface_it_is_weak_on(self):
        changed = copy.deepcopy(SOURCE)
        changed["accent"]["values"]["moss"]["light"]["accent"] = "#7FBF7A"
        errors = tool.contrast_errors(changed)
        self.assertTrue(any("light, moss: accent on surface-base" in error for error in errors))
        self.assertTrue(any("light, moss: on-accent on accent " in error for error in errors))
        self.assertFalse(any("dark" in error or "iris" in error for error in errors))

    def test_a_new_surface_is_checked_without_changing_the_tool(self):
        changed = copy.deepcopy(SOURCE)
        changed["colour"]["dark"]["surface-new"] = "#777777"
        self.assertTrue(any("on surface-new" in error for error in tool.contrast_errors(changed)))


class Structure(unittest.TestCase):
    def errors_after(self, change):
        changed = copy.deepcopy(SOURCE)
        change(changed)
        return tool.structure_errors(changed)

    def test_mistakes_are_reported(self):
        for change in (
            lambda t: t["colour"]["dark"].pop("text-error"),
            lambda t: t["colour"]["dark"].update({"text-error": "red"}),
            lambda t: t["accent"].update({"default": "missing"}),
            lambda t: t["accent"]["values"]["tide"]["dark"].pop("on-accent"),
            lambda t: t["spacing"].update({"Big Gap": 9}),
            lambda t: t["radius"].update({"control": 1.5}),
        ):
            self.assertTrue(self.errors_after(change))


class Generation(unittest.TestCase):
    def test_every_role_and_accent_reaches_every_client(self):
        outputs = {
            render.slint: lambda name: name,
            render.compose: render.camel,
            render.swift: render.camel,
        }
        for renderer, spelling in outputs.items():
            text = renderer(SOURCE)
            for role in (*SOURCE["colour"]["light"], *tool.ACCENT_ROLES):
                self.assertIn(spelling(role), text, renderer.__name__)
            for theme in tool.THEMES:
                for value in SOURCE["colour"][theme].values():
                    self.assertIn(value[1:], text, renderer.__name__)
                for accent in SOURCE["accent"]["values"].values():
                    for value in accent[theme].values():
                        self.assertIn(value[1:], text, renderer.__name__)

    def test_check_finds_missing_and_edited_files(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            self.assertEqual(tool.out_of_date(root, SOURCE), list(tool.OUTPUTS))
            for path, renderer in tool.OUTPUTS.items():
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(renderer(SOURCE), encoding="utf-8", newline="\n")
            self.assertEqual(tool.out_of_date(root, SOURCE), [])
            edited = next(iter(tool.OUTPUTS))
            (root / edited).write_text("changed by hand", encoding="utf-8")
            self.assertEqual(tool.out_of_date(root, SOURCE), [edited])

    def test_the_committed_files_are_current(self):
        self.assertEqual(tool.main(["--check"]), 0)


if __name__ == "__main__":
    unittest.main()
