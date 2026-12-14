"""Regression tests for the notice file embedded in every game."""
import hashlib
import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import dependency_notices
import game_notices
import package_app


class GameNoticesTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.package = dict(name="controls", version="1.2.3", license="MIT",
                            manifest_path=str(self.root / "Cargo.toml"))

    def test_select_only_player_subtrees_and_keep_unified_features(self):
        tree = """0>rot-editor v0.1.0 (/work/editor)
1>editor-only v0.1.0

0>rot-player v0.1.0 (/work/player)
1>rot-scene v0.1.0 (/work/scene)
2>controls v1.2.3 (proc-macro)
3>shared v0.1.0
1>controls v1.2.3 (proc-macro)
0>rot-mcp v0.1.0 (/work/mcp)
1>adapter-only v1.0.0
"""
        selected = game_notices.player_tree(tree)
        self.assertEqual(selected, {("rot-player", "0.1.0"), ("rot-scene", "0.1.0"),
                                    ("controls", "1.2.3"), ("shared", "0.1.0")})
        for broken in ("", "0>rot-editor v0.1.0", "0>rot-player v0.1.0\nunexpected"):
            with self.assertRaises(ValueError):
                game_notices.player_tree(broken)

    def test_unknown_or_ambiguous_source_stops_generation(self):
        dep = {**self.package, "id": "one", "source": "registry+example"}
        meta = {"workspace_members": [], "packages": [dep]}
        active = {("controls", "1.2.3")}
        self.assertEqual(game_notices.selected_sources(meta, active), [dep])
        with self.assertRaises(ValueError):
            game_notices.selected_sources(meta, {("controls", "1.2.4")})
        meta["packages"].append({**dep, "id": "two", "source": "registry+other"})
        with self.assertRaises(ValueError):
            game_notices.selected_sources(meta, active)

    def test_supplements_are_pinned_by_name_version_and_bytes(self):
        self.package["manifest_path"] = str(self.root / "crate" / "Cargo.toml")
        data = b"Copyright Example\r\nA complete notice.\r\n"
        item = {"source": "https://example.invalid/source", "path": "licenses/example.txt",
                "packages": [{"name": "controls", "version": "1.2.3"}],
                "sha256": hashlib.sha256(data).hexdigest(),
                "notes": "Published sources omitted the readable license.",
                "note": "The repository license provides the original text."}
        package_app.put(self.root, "packaging/license-sources.json",
                        json.dumps({"texts": [item]}).encode())
        package_app.put(self.root, "packaging/" + item["path"], data)
        supplements = list(package_app.supplemental_texts(self.root))
        rendered = game_notices.render([self.package], supplements)
        self.assertIn(data, rendered)
        self.assertIn(item["sha256"].encode(), rendered)
        for key in ("notes", "note"):
            with self.subTest(qualification=key):
                self.assertIn(item[key].encode(), rendered)
        self.assertNotIn(str(self.root).encode(), rendered)
        for key, change in (("name", "other"), ("version", "1.2.4")):
            with self.assertRaisesRegex(ValueError, "readable"):
                game_notices.render([{**self.package, key: change}], supplements)
        package_app.put(self.root, "packaging/" + item["path"], data.replace(b"\r\n", b"\n"))
        with self.assertRaisesRegex(ValueError, "checksum"):
            list(package_app.supplemental_texts(self.root))

    def test_deduplicate_bytes_without_losing_file_or_package_names(self):
        data = b"Identical text from two sources\r\n"
        (self.root / "LICENSE").write_bytes(data)
        (self.root / "ATTRIBUTION.md").write_bytes(data)
        result = game_notices.render([self.package, {**self.package, "name": "input"}], [])
        self.assertEqual(result.count(data), 1)
        for package in ("controls", "input"):
            for filename in ("LICENSE", "ATTRIBUTION.md"):
                self.assertIn(f"{package} 1.2.3: {filename}".encode(), result)

    def test_extra_font_and_protocol_credits_survive_collection(self):
        for relative in ("fonts/Hack-Regular.txt", "fonts/emoji-icon-font-mit-license.txt",
                         "fonts/OFL.txt", "fonts/UFL.txt", "fonts/egui-icons.txt"):
            package_app.put(self.root, relative, b"Credit")
        package_app.put(self.root, "fonts/Other.txt", b"Unrelated")
        texts, _ = dependency_notices.package_texts({**self.package, "name": "epaint_default_fonts"})
        self.assertEqual(len(texts), 5)
        self.assertEqual({t[1] for t in texts}, {b"Credit"})
        xml = b"<protocol><copyright><![CDATA[Example & Copy]]></copyright><body/></protocol>"
        package_app.put(self.root, "protocol/blur.xml", xml)
        texts, _ = dependency_notices.package_texts({**self.package, "name": "wayland-protocols-plasma"})
        self.assertIn(b"Example & Copy", b"".join(t[1] for t in texts))
        self.assertNotIn(b"<body/>", b"".join(t[1] for t in texts))

    def test_protocol_credits_do_not_replace_a_missing_package_license(self):
        name = "wayland-protocols-plasma"
        package = {**self.package, "name": name}
        package_app.put(self.root, "protocol/blur.xml", b"<copyright>Credit</copyright>")
        fragment = {"path": "extra", "source": "example", "sha256": "digest",
                    "component": "Protocol credits", "packages": [{"name": name, "version": "1.2.3"}]}
        with self.assertRaisesRegex(ValueError, "readable"):
            game_notices.render([package], [(fragment, b"More credits")])

    def test_asset_licenses_do_not_satisfy_the_parent_library(self):
        for name, file in (("gilrs", "SDL_GameControllerDB/LICENSE"),
                           ("epaint_default_fonts", "fonts/OFL.txt"),
                           ("epaint_default_fonts", "fonts/UFL.txt")):
            with self.subTest(file=file):
                package_app.put(self.root, file, b"Bundled asset license")
                package = {**self.package, "name": name}
                files, _ = dependency_notices.package_texts(package)
                self.assertIn((file, b"Bundled asset license"), files)
                with self.assertRaisesRegex(ValueError, "readable"):
                    game_notices.render([package], [])
                package["license_file"] = file
                self.assertIn(b"Bundled asset license", game_notices.render([package], []))

    def test_copying_module_is_not_a_license(self):
        package_app.put(self.root, "src/copying.rs", b"fn copy() {}")
        files, missing = dependency_notices.package_texts(self.package)
        self.assertEqual(files, [])
        self.assertTrue(missing)

    def test_windows_supplements_stay_out_of_linux_manifest(self):
        def paths(windows):
            return {item["path"] for item, _ in package_app.supplemental_texts(
                game_notices.ROOT, windows=windows)}
        linux = paths(False)
        both = paths(True)
        self.assertLess(linux, both)
        self.assertIn("licenses/windows-permissions-MIT-template.txt", both - linux)
        self.assertIn("licenses/unicode-CLDR-49-LICENSE.txt", linux)

    def test_embedded_text_covers_player_extras_and_both_platforms(self):
        output = game_notices.OUTPUT.read_bytes()
        for phrase in ("egui_inspection 0.37.0", "rmp 0.8.15", "rmp-serde 1.3.1",
                       "serde_bytes 0.11.19", "Alexei Sibidanov", "lua55-5.5.1-LICENSE", "khronos-tone-mapping-NOTICE",
                       "khronos-tone-mapping-LICENSE-APACHE", "CLDR 49",
                       "unicode-UCD-16.0.0.txt", "unicode-UCD-17.0.0.txt", "unicode-LICENSE-V3.txt",
                       "fonts/Hack-Regular.txt", "fonts/emoji-icon-font-mit-license.txt",
                       "epaint_default_fonts 0.37.0: fonts/OFL.txt",
                       "epaint_default_fonts 0.37.0: fonts/UFL.txt",
                       "glam 0.34.3: ATTRIBUTION.md", "futures-channel 0.3.34: src/mpsc/queue.rs",
                       "wayland-protocols-plasma", "2015 Martin Gräßlin", "W3C SHORT NOTICE",
                       "accesskit_windows 0.35.2", "clipboard-win 5.4.3", "SPDX MIT template",
                       "winapi-x86_64-pc-windows-gnu", "windows-permissions 0.2.4"):
            self.assertTrue(phrase.encode() in output, phrase)
        for excluded in (b"/home/", b"OFL-Inter", b"OFL-JetBrains", b"egui_tiles "):
            self.assertTrue(excluded not in output, excluded)
