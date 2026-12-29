#!/usr/bin/env python3
"""Generates the design tokens of every client from design/tokens.json.

    python3 tools/tokens/tokens.py            write the generated files
    python3 tools/tokens/tokens.py --check    fail if a generated file is out of date

Both modes first validate the source, including the contrast of every text and accent colour.
Only the Python standard library is used.
"""

import argparse
import json
import re
import sys
from pathlib import Path

import render

ROOT = Path(__file__).resolve().parents[2]
SOURCE = "design/tokens.json"
OUTPUTS = {
    "apps/desktop/ui/tokens.slint": render.slint,
    "apps/android/app/src/main/kotlin/app/rove/ui/theme/Tokens.kt": render.compose,
    "apps/ios/Rove/Components/Tokens.swift": render.swift,
}

TEXT_CONTRAST = 4.5  # WCAG 2.2 AA, normal text
SHAPE_CONTRAST = 3.0  # WCAG 2.2 AA, control outlines and focus rings
THEMES = ("light", "dark")
FILLS = ("accent", "accent-hover", "accent-pressed")
ACCENT_ROLES = {*FILLS, "on-accent", "accent-surface"}
NUMBER_GROUPS = ("spacing", "radius", "icon", "size", "motion")
NAME = re.compile(r"[a-z]+(-[a-z]+)*")
COLOUR = re.compile(r"#[0-9A-F]{6}")


def luminance(colour):
    """Relative luminance as defined by WCAG 2.2."""
    red, green, blue = (int(colour[i : i + 2], 16) / 255 for i in (1, 3, 5))
    linear = [c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in (red, green, blue)]
    return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]


def contrast(first, second):
    dark, light = sorted((luminance(first), luminance(second)))
    return (light + 0.05) / (dark + 0.05)


def structure_errors(tokens):
    """Names, colour notation, and the same roles in both themes and in every accent."""
    errors = []
    colour, accent = tokens["colour"], tokens["accent"]

    def check_colours(where, roles):
        for role, value in roles.items():
            if not NAME.fullmatch(role):
                errors.append(f"{where}: {role!r} is not a kebab-case name")
            if not (isinstance(value, str) and COLOUR.fullmatch(value)):
                errors.append(f"{where}.{role}: {value!r} is not written as #RRGGBB in capitals")

    if set(colour) != set(THEMES) or set(colour["light"]) != set(colour["dark"]):
        errors.append("colour: light and dark must define the same roles")
    for theme in THEMES:
        check_colours(f"colour.{theme}", colour[theme])
    if accent["default"] not in accent["values"]:
        errors.append(f"accent: the default {accent['default']!r} is not defined")
    for name, themes in accent["values"].items():
        if not NAME.fullmatch(name):
            errors.append(f"accent: {name!r} is not a kebab-case name")
        for theme in THEMES:
            if set(themes[theme]) != ACCENT_ROLES:
                errors.append(f"accent.{name}.{theme}: the roles must be {sorted(ACCENT_ROLES)}")
            check_colours(f"accent.{name}.{theme}", themes[theme])
    for group in (*NUMBER_GROUPS, "type"):
        for name, value in tokens[group].items():
            if not NAME.fullmatch(name):
                errors.append(f"{group}: {name!r} is not a kebab-case name")
            if group != "type" and not (type(value) is int and value >= 0):
                errors.append(f"{group}.{name}: {value!r} is not a whole number")
    return errors


def contrast_errors(tokens):
    """Every text role and accent on every surface. New `text-*` and `surface-*` roles are covered automatically."""
    errors = []

    def require(minimum, front, back, colours, where):
        ratio = contrast(colours[front], colours[back])
        if ratio < minimum:
            errors.append(f"{where}: {front} on {back} is {ratio:.2f}, below {minimum}")

    for theme in THEMES:
        for name, themes in tokens["accent"]["values"].items():
            colours = {**tokens["colour"][theme], **themes[theme]}
            where = f"{theme}, {name}"
            surfaces = [role for role in colours if role.startswith("surface-")] + ["accent-surface"]
            texts = [role for role in colours if role.startswith("text-")] + ["accent"]
            for surface in surfaces:
                for text in texts:
                    require(TEXT_CONTRAST, text, surface, colours, where)
                require(SHAPE_CONTRAST, "outline-strong", surface, colours, where)
            for fill in FILLS:
                require(TEXT_CONTRAST, "on-accent", fill, colours, where)
    return errors


def out_of_date(root, tokens):
    """The outputs whose file differs from what the generator would write."""
    stale = []
    for path, renderer in OUTPUTS.items():
        file = root / path
        if not file.is_file() or file.read_text(encoding="utf-8") != renderer(tokens):
            stale.append(path)
    return stale


def main(arguments=None):
    parser = argparse.ArgumentParser(description="Generate the design tokens of every client.")
    parser.add_argument("--check", action="store_true", help="write nothing, fail if a file is out of date")
    options = parser.parse_args(arguments)

    tokens = json.loads((ROOT / SOURCE).read_text(encoding="utf-8"))
    errors = structure_errors(tokens) or contrast_errors(tokens)
    if errors:
        print(f"{SOURCE} is not valid:", *errors, sep="\n  ", file=sys.stderr)
        return 1

    stale = out_of_date(ROOT, tokens)
    if options.check:
        if stale:
            print("Out of date, run python3 tools/tokens/tokens.py:", *stale, sep="\n  ", file=sys.stderr)
        return 1 if stale else 0
    for path in stale:
        file = ROOT / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(OUTPUTS[path](tokens), encoding="utf-8", newline="\n")
        print(f"wrote {path}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
