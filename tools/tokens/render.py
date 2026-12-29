"""Turns the parsed tokens into Slint, Kotlin and Swift source."""

NOTICE = "Generated from design/tokens.json by tools/tokens/tokens.py. Do not edit."


def camel(name):
    first, *rest = name.split("-")
    return first + "".join(part.capitalize() for part in rest)


def pascal(name):
    return "".join(part.capitalize() for part in name.split("-"))


def slint(tokens):
    accents = tokens["accent"]
    names = list(accents["values"])
    light, dark = tokens["colour"]["light"], tokens["colour"]["dark"]
    out = [
        f"// {NOTICE}",
        "",
        'import { Palette } from "std-widgets.slint";',
        "",
        f"export enum Accent {{ {', '.join(names)} }}",
        "",
        "export struct TypeStyle { size: length, line-height: length, weight: int, tracking: length }",
        "",
        "export global Tokens {",
        "    // Read from the standard palette, so that Rove and the standard widgets always agree. Setting",
        "    // `Palette.color-scheme` changes both, and `ColorScheme.unknown` follows the system.",
        "    private property <color> backdrop: Palette.background;",
        "    out property <bool> dark: root.backdrop.to-hsv().value < 0.5;",
        f"    out property <[Accent]> accents: [{', '.join(f'Accent.{name}' for name in names)}];",
        f"    in-out property <int> accent-index: {names.index(accents['default'])};",
        "    out property <Accent> accent-choice: root.accents[root.accent-index];",
        "",
    ]
    for role in light:
        out.append(f"    out property <color> {role}: root.dark ? {dark[role]} : {light[role]};")
    out.append("")
    for role in next(iter(accents["values"].values()))["light"]:
        out.append(f"    public pure function {role}-of(choice: Accent) -> color {{")
        for name in names[:-1]:
            value = accents["values"][name]
            out.append(f"        if (choice == Accent.{name}) {{ return root.dark ? {value['dark'][role]} : {value['light'][role]}; }}")
        value = accents["values"][names[-1]]
        out.append(f"        return root.dark ? {value['dark'][role]} : {value['light'][role]};")
        out.append("    }")
        out.append(f"    out property <color> {role}: root.{role}-of(root.accent-choice);")
    out.append("")
    for name, style in tokens["type"].items():
        size, line = style["desktop"]
        out.append(
            f"    out property <TypeStyle> type-{name}: "
            f"{{ size: {size}px, line-height: {line}px, weight: {style['weight']}, tracking: {round(size * style['tracking'], 3)}px }};"
        )
    for group, unit in (("spacing", "px"), ("radius", "px"), ("icon", "px"), ("size", "px"), ("motion", "ms")):
        kind = "duration" if unit == "ms" else "length"
        out.append("")
        out += [f"    out property <{kind}> {group}-{name}: {value}{unit};" for name, value in tokens[group].items()]
    out.append("}")
    return "\n".join(out) + "\n"


def compose(tokens):
    accents = tokens["accent"]
    colours = tokens["colour"]
    accent_roles = list(next(iter(accents["values"].values()))["light"])

    def colour(value):
        return f"Color(0xFF{value[1:]})"

    def fields(kind, roles):
        return [f"    val {camel(role)}: {kind}," for role in roles]

    out = [
        f"// {NOTICE}",
        "package app.rove.ui.theme",
        "",
        "import androidx.compose.runtime.Immutable",
        "import androidx.compose.ui.graphics.Color",
        "import androidx.compose.ui.text.TextStyle",
        "import androidx.compose.ui.text.font.FontWeight",
        "import androidx.compose.ui.unit.dp",
        "import androidx.compose.ui.unit.em",
        "import androidx.compose.ui.unit.sp",
        "",
        "@Immutable",
        "data class RoveColours(",
        *fields("Color", colours["light"]),
        ")",
        "",
        "@Immutable",
        "data class RoveAccentColours(",
        *fields("Color", accent_roles),
        ")",
        "",
    ]
    for theme in ("light", "dark"):
        out.append(f"val {pascal(theme)}Colours = RoveColours(")
        out += [f"    {camel(role)} = {colour(value)}," for role, value in colours[theme].items()]
        out += [")", ""]
    out.append("enum class RoveAccent(val light: RoveAccentColours, val dark: RoveAccentColours) {")
    for name, themes in accents["values"].items():
        out.append(f"    {pascal(name)}(")
        for theme in ("light", "dark"):
            out.append(f"        {theme} = RoveAccentColours(")
            out += [f"            {camel(role)} = {colour(value)}," for role, value in themes[theme].items()]
            out.append("        ),")
        out.append("    ),")
    out += [
        "    ;",
        "",
        "    companion object {",
        f"        val Default = {pascal(accents['default'])}",
        "    }",
        "}",
        "",
        "object RoveType {",
    ]
    for name, style in tokens["type"].items():
        size, line = style["touch"]
        out += [
            f"    val {pascal(name)} = TextStyle(",
            f"        fontSize = {size}.sp,",
            f"        lineHeight = {line}.sp,",
            f"        fontWeight = FontWeight({style['weight']}),",
            f"        letterSpacing = ({style['tracking']}).em,",
            "    )",
        ]
    out.append("}")
    for group in ("spacing", "radius", "icon", "size"):
        out += ["", f"object Rove{pascal(group)} {{"]
        out += [f"    val {pascal(name)} = {value}.dp" for name, value in tokens[group].items()]
        out.append("}")
    out += ["", "/** Durations in milliseconds. */", "object RoveMotion {"]
    out += [f"    const val {pascal(name)} = {value}" for name, value in tokens["motion"].items()]
    out.append("}")
    return "\n".join(out) + "\n"


def swift(tokens):
    accents = tokens["accent"]
    colours = tokens["colour"]

    def pair(light, dark):
        return f"RoveColour(light: 0x{light[1:]}, dark: 0x{dark[1:]})"

    out = [
        f"// {NOTICE}",
        "import CoreGraphics",
        "",
        "/// One colour role as sRGB values for the light and the dark appearance.",
        "struct RoveColour: Equatable, Sendable {",
        "    let light: UInt32",
        "    let dark: UInt32",
        "}",
        "",
        "enum RoveColours {",
    ]
    for role, value in colours["light"].items():
        out.append(f"    static let {camel(role)} = {pair(value, colours['dark'][role])}")
    out += ["}", "", "enum RoveAccent: String, CaseIterable, Sendable {"]
    out += [f"    case {camel(name)}" for name in accents["values"]]
    out += ["", f"    static let standard = RoveAccent.{camel(accents['default'])}"]
    for role in next(iter(accents["values"].values()))["light"]:
        out += ["", f"    var {camel(role)}: RoveColour {{", "        switch self {"]
        for name, themes in accents["values"].items():
            out.append(f"        case .{camel(name)}: {pair(themes['light'][role], themes['dark'][role])}")
        out += ["        }", "    }"]
    out += [
        "}",
        "",
        "/// Sizes at the default text size. Scale them with Dynamic Type, for example with `@ScaledMetric`.",
        "struct RoveTypeStyle: Equatable, Sendable {",
        "    let size: CGFloat",
        "    let lineHeight: CGFloat",
        "    /// 100 to 900, as in CSS.",
        "    let weight: Int",
        "    let tracking: CGFloat",
        "}",
        "",
        "enum RoveType {",
    ]
    for name, style in tokens["type"].items():
        size, line = style["touch"]
        out.append(
            f"    static let {camel(name)} = RoveTypeStyle("
            f"size: {size}, lineHeight: {line}, weight: {style['weight']}, tracking: {round(size * style['tracking'], 3)})"
        )
    out.append("}")
    for group in ("spacing", "radius", "icon", "size"):
        out += ["", f"enum Rove{pascal(group)} {{"]
        out += [f"    static let {camel(name)}: CGFloat = {value}" for name, value in tokens[group].items()]
        out.append("}")
    out += ["", "/// Durations in seconds.", "enum RoveMotion {"]
    out += [f"    static let {camel(name)} = {value / 1000}" for name, value in tokens["motion"].items()]
    out.append("}")
    return "\n".join(out) + "\n"
