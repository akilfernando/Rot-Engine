#!/usr/bin/env python3
"""Write menu.scene.json, strings.csv and the project file of this sample.

The fonts are Noto Sans Arabic and Noto Sans Hebrew under the SIL Open Font
License (Assets/Fonts/OFL-Noto.txt). Run it again after a change here.
"""
import csv
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent

# Short, common words. No reader of Arabic or Hebrew has checked them.
STRINGS = [
    ("menu.title", "Main Menu", "القائمة الرئيسية", "תפריט ראשי"),
    ("menu.play", "Play", "العب", "שחק"),
    ("menu.settings", "Settings", "الإعدادات", "הגדרות"),
    ("menu.quit", "Quit", "خروج", "יציאה"),
    ("menu.volume", "Volume", "الصوت", "עוצמה"),
    ("menu.name", "Your name", "اسمك", "השם שלך"),
    ("menu.welcome", "Welcome, {name}", "مرحبا {name}", "שלום {name}"),
    ("menu.coins", "Coins: {count, number}", "عملات: {count, number}", "מטבעות: {count, number}"),
]

WHITE = [1.0, 1.0, 1.0, 1.0]
INK = [0.1, 0.1, 0.12, 1.0]
BUTTON = [0.86, 0.88, 0.92, 1.0]
TINTS = {
    "normal": WHITE,
    "highlighted": [0.9607843, 0.9607843, 0.9607843, 1.0],
    "pressed": [0.78431374, 0.78431374, 0.78431374, 1.0],
    "disabled": [0.78431374, 0.78431374, 0.78431374, 0.5019608],
}


def node(name, label, parent, *components):
    return {
        "id": name,
        "name": label,
        "enabled": True,
        "parent": parent,
        "transform": {
            "translation": [0.0, 0.0, 0.0],
            "rotation": [0.0, 0.0, 0.0],
            "scale": [1.0, 1.0, 1.0],
        },
        "components": [
            {"id": f"{name}-{part['type'].removeprefix('ui_')}", "enabled": True, **part}
            for part in components
        ],
    }


def rect(anchor_min, anchor_max, offset_min, offset_max):
    return {
        "type": "ui_rect",
        "anchor_min": anchor_min,
        "anchor_max": anchor_max,
        "offset_min": offset_min,
        "offset_max": offset_max,
    }


def row(height):
    """A child of the panel's Layout Group, which sets its place and width."""
    return rect([0.5, 0.5], [0.5, 0.5], [-200.0, -height / 2], [200.0, height / 2])


def text(value, key, size, color=WHITE, align_x="start", wrap=False):
    return {
        "type": "ui_text",
        "text": value,
        "key": key,
        "font_size": size,
        "color": color,
        "align_x": align_x,
        "align_y": "center",
        "wrap": wrap,
    }


def image(color, texture=None):
    part = {"type": "ui_image", "color": color, "fill": 1.0, "fill_direction": "right"}
    if texture:
        part["texture"] = texture
    return part


def script(owner, source):
    return {
        "type": "script",
        "binding": {"object_id": owner, "source_id": source, "enabled": True, "properties": {}},
        "source_kind": "asset",
    }


def button(name, label, key):
    english = next(strings[1] for strings in STRINGS if strings[0] == key)
    inside = rect([0.0, 0.0], [1.0, 1.0], [18.0, 0.0], [-18.0, 0.0])
    return [
        node(name, label, "panel", row(56.0), image(BUTTON), {"type": "ui_button", "interactable": True, **TINTS}),
        node(f"{name}-label", f"{label} Label", name, inside, text(english, key, 28.0, INK)),
    ]


def objects():
    script_id = json.loads((HERE / "Assets/menu.lua.rotmeta").read_text())["id"]
    camera = {
        "type": "camera",
        "view": {"type": "transform_perspective", "vertical_fov_degrees": 40.0},
    }
    canvas = {
        "type": "ui_canvas",
        "sort_order": 0,
        "reference_height": 720.0,
        "mirror_right_to_left": True,
    }
    group = {
        "type": "ui_layout",
        "direction": "vertical",
        "spacing": 14.0,
        "padding": [28.0, 24.0, 28.0, 24.0],
        "child_align": "stretch",
    }
    # Languages are named in their own words, so a player finds theirs.
    languages = {
        "type": "ui_dropdown",
        "interactable": True,
        "options": [{"text": name, "key": ""} for name in ("English", "العربية", "עברית")],
        "value": 0,
        "font_size": 24.0,
        "text_color": INK,
        **TINTS,
    }
    slider = {
        "type": "ui_slider",
        "interactable": True,
        "min_value": 0.0,
        "max_value": 1.0,
        "value": 0.7,
        "whole_numbers": False,
        "direction": "right",
        "fill_color": [0.25, 0.55, 0.95, 1.0],
        "handle_color": WHITE,
        **TINTS,
    }
    field = {
        "type": "ui_input_field",
        "interactable": True,
        "text": "Ali",
        "placeholder": "...",
        "max_length": 24,
        "font_size": 24.0,
        "text_color": INK,
        "placeholder_color": [0.1, 0.1, 0.12, 0.5],
        **TINTS,
    }
    return [
        node("camera", "Main Camera", None, camera),
        node("menu", "Menu", None, canvas),
        node(
            "panel", "Panel", "menu",
            rect([0.0, 0.0], [0.0, 1.0], [40.0, 40.0], [460.0, -40.0]),
            image([0.16, 0.18, 0.24, 1.0]), group,
        ),
        node("title", "Title", "panel", row(56.0), text("Main Menu", "menu.title", 40.0)),
        *button("play", "Play", "menu.play"),
        *button("settings", "Settings", "menu.settings"),
        *button("quit", "Quit", "menu.quit"),
        node("volume-label", "Volume Label", "panel", row(30.0), text("Volume", "menu.volume", 22.0)),
        node("volume", "Volume", "panel", row(24.0), image([0.08, 0.09, 0.12, 1.0]), slider),
        node("name-label", "Name Label", "panel", row(30.0), text("Your name", "menu.name", 22.0)),
        node("name", "Name", "panel", row(48.0), image(WHITE), field, script("name", script_id)),
        node("language", "Language", "panel", row(48.0), image(WHITE), languages, script("language", script_id)),
        node(
            "welcome", "Welcome", "menu",
            rect([0.0, 1.0], [1.0, 1.0], [500.0, -110.0], [-60.0, -50.0]),
            text("Welcome", "menu.welcome", 34.0),
        ),
        node(
            "coins", "Coins", "menu",
            rect([1.0, 0.0], [1.0, 0.0], [-360.0, 50.0], [-60.0, 100.0]),
            image([0.16, 0.18, 0.24, 1.0]), text("Coins", "menu.coins", 26.0, align_x="center"),
        ),
    ]


def write_json(name, value):
    (HERE / name).write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def main():
    write_json("menu.scene.json", {
        "format": "rot-scene",
        "format_version": 23,
        "scene": {
            "id": "right-to-left",
            "objects": objects(),
            "background": [0.06, 0.08, 0.1],
            "ambient": {"color": [1.0, 1.0, 1.0], "intensity": 0.08},
            "gameplay_camera": "camera-camera",
        },
    })
    write_json(".rot-project.json", {
        "game_identity": {"id": "330964f4347f473f6e78f931ab2860fd"},
        "startup_scene": {"file": "menu.scene.json", "scene_id": "right-to-left"},
        "scenes_in_build": [{"file": "menu.scene.json", "scene_id": "right-to-left"}],
        "player": {
            "title": "Right to Left",
            "product_version": "1.0.0",
            "localization": {
                "fallback_language": "en",
                "fonts": [
                    "Assets/Fonts/NotoSansHebrew-Regular.ttf",
                    "Assets/Fonts/NotoSansArabic-Regular.ttf",
                ],
            },
        },
    })
    with open(HERE / "strings.csv", "w", encoding="utf-8", newline="") as file:
        table = csv.writer(file, lineterminator="\n")
        table.writerow(["key", "en", "ar", "he"])
        table.writerows(STRINGS)


if __name__ == "__main__":
    main()
