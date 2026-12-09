"""Policy regressions; fixtures use Git but never compile Rust."""

import contextlib
import importlib.util
import io
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

SPEC = importlib.util.spec_from_file_location("rot_check", Path(__file__).resolve().parents[1] / "check.py")
check = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = check
SPEC.loader.exec_module(check)


class RunnerTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name).resolve()
        self.git("init", "-q")
        self.git("config", "user.email", "runner@example.invalid")
        self.git("config", "user.name", "Runner Test")
        self.write("README.md", "# Fixture\n")
        self.write("crates/rot-core/src/lib.rs", "// Core\n")
        self.write("crates/rot-cli/src/main.rs", "// CLI\n")
        self.commit()
        self.workspace = {
            "workspace_members": ["core", "cli"],
            "packages": [
                {"id": "core", "name": "rot-core", "manifest_path": str(self.root / "crates/rot-core/Cargo.toml"), "dependencies": []},
                {"id": "cli", "name": "rot-cli", "manifest_path": str(self.root / "crates/rot-cli/Cargo.toml"), "dependencies": [
                    {"name": "renamed-core", "path": str(self.root / "crates/rot-core")},
                ]},
            ],
        }

    def git(self, *args):
        return check.git(self.root, *args)

    def write(self, path, content):
        destination = self.root / path
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_text(content)

    def commit(self):
        self.git("add", ".")
        self.git("commit", "-qm", "fixture")

    def plan(self, base=None):
        paths, reason = check.changed_files(self.root, base)
        return check.choose_plan(self.root, paths, reason, self.workspace)

    def test_docs_only_never_needs_cargo(self):
        self.write("README.md", "# Updated\n")
        paths, reason = check.changed_files(self.root)
        with patch.object(check, "metadata", side_effect=AssertionError("Cargo was invoked")):
            plan = check.choose_plan(self.root, paths, reason)
        self.assertEqual(plan.scope, "docs")
        self.assertEqual(check.commands(plan), [])

    def test_ci_setup_is_conservative_and_does_not_need_cargo(self):
        self.write("docs/guide.md", "# Guide\n")

        def scope(args):
            output = io.StringIO()
            with contextlib.redirect_stdout(output), patch.object(
                check, "__file__", str(self.root / "scripts/check.py")
            ), patch.object(check, "metadata", side_effect=AssertionError("Cargo was invoked")):
                self.assertEqual(check.main(["--ci-setup", *args]), 0)
            return output.getvalue().strip()

        self.assertEqual(scope([]), "docs")
        self.assertEqual(scope(["--full"]), "rust")
        self.write("third_party/dependency/LICENSE.md", "License\n")
        self.assertEqual(scope([]), "rust")
        self.commit()
        self.write("docs/guide.md", "# Revised guide\n")
        self.write("crates/rot-core/src/lib.rs", "// Revised code\n")
        self.assertEqual(scope([]), "rust")

    def test_cli_only_selects_cli(self):
        self.write("crates/rot-cli/src/main.rs", "// Updated\n")
        self.assertEqual(self.plan().packages, ("rot-cli",))

    def test_core_selects_dependents_with_alias(self):
        self.write("crates/rot-core/src/lib.rs", "// Updated\n")
        self.assertEqual(self.plan().packages, ("rot-cli", "rot-core"))

    def test_unknown_build_and_runner_inputs_are_full(self):
        for path in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "crates/rot-cli/build.rs", "scripts/check.py", "assets/example.bin"):
            with self.subTest(path=path):
                self.assertEqual(check.choose_plan(self.root, {path}, workspace=self.workspace).scope, "full")

    def test_unborn_is_full_but_explicit_invalid_base_fails(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            check.git(root, "init", "-q")
            paths, reason = check.changed_files(root)
            self.assertEqual(check.choose_plan(root, paths, reason).scope, "full")
            for base in ("HEAD", "missing-ref"):
                with self.subTest(base=base), self.assertRaises(subprocess.CalledProcessError):
                    check.changed_files(root, base)
            # A broken branch object must not be mistaken for a valid unborn repo.
            branch = check.git(root, "symbolic-ref", "HEAD").decode().strip()
            ref = root / ".git" / branch
            ref.parent.mkdir(parents=True, exist_ok=True)
            ref.write_text("1" * 40 + "\n")
            with self.assertRaises(subprocess.CalledProcessError):
                check.changed_files(root)
            (root / ".git/HEAD").write_text("ref: refs/tags/not-a-branch\n")
            with self.assertRaises(subprocess.CalledProcessError):
                check.changed_files(root)

    def test_source_archive_checks_its_docs_without_parent_git_history(self):
        with tempfile.TemporaryDirectory() as directory:
            archive = Path(directory) / "source"

            def write(relative, content):
                path = archive / relative
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content)

            write("README.md", "# Source archive\n")
            write(".github/CONTRIBUTING.md", "[Home](../README.md)\n")
            write("docs/target/guide.md", "# Genuine source docs\n")
            write("target/generated.md", "[Broken artifact](missing.md)\n")
            write("third_party/dependency/.git/generated.md", "[Git metadata](missing.md)\n")
            expected = {"README.md", ".github/CONTRIBUTING.md", "docs/target/guide.md"}
            self.assertEqual(check.markdown_files(archive), expected)
            paths, reason = check.changed_files(archive)
            self.assertEqual(check.choose_plan(archive, paths, reason).scope, "full")
            self.assertIn("source archive", reason)
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()), patch.object(check, "__file__", str(archive / "scripts/check.py")), patch.object(check, "commands", return_value=[]), patch.object(check, "metadata", side_effect=AssertionError("Cargo was invoked")):
                self.assertEqual(check.main(["--full"]), 0)
                write("docs/broken.md", "[Missing source](missing.md)\n")
                self.assertEqual(check.main(["--full"]), 1)
            # Moving the same archive inside an unrelated checkout must not change
            # its inventory or borrow that checkout's otherwise valid HEAD/base.
            nested = self.root / "extracted"
            shutil.move(str(archive), nested)
            archive = nested
            self.assertEqual(check.markdown_files(archive), expected | {"docs/broken.md"})
            paths, reason = check.changed_files(archive)
            self.assertEqual(check.choose_plan(archive, paths, reason).scope, "full")
            with self.assertRaisesRegex(RuntimeError, "--base"):
                check.changed_files(archive, "HEAD")
            # A real worktree's own .git file is valid metadata, unlike the
            # enclosing repository alone; keep its normal clean-tree behavior.
            worktree = self.root / "linked"
            self.git("worktree", "add", "--detach", "-q", str(worktree), "HEAD")
            self.assertEqual(check.changed_files(worktree), (set(), None))
            self.assertEqual(check.markdown_files(worktree), {"README.md"})

    def test_invalid_base_fails(self):
        with self.assertRaises(subprocess.CalledProcessError):
            self.plan("missing-ref")

    def test_union_of_committed_staged_unstaged_untracked(self):
        base = self.git("rev-parse", "HEAD").decode().strip()
        self.write("docs/committed.md", "# Committed\n")
        self.commit()
        self.write("docs/staged.md", "# Staged\n")
        self.git("add", "docs/staged.md")
        self.write("README.md", "# Unstaged\n")
        self.write("docs/untracked.md", "# Untracked\n")
        paths, reason = check.changed_files(self.root, base)
        self.assertIsNone(reason)
        self.assertEqual(paths, {"docs/committed.md", "docs/staged.md", "README.md", "docs/untracked.md"})

    def test_staged_change_canceled_by_worktree_is_still_checked(self):
        self.write("crates/rot-cli/src/main.rs", "// Staged\n")
        self.git("add", "crates/rot-cli/src/main.rs")
        self.write("crates/rot-cli/src/main.rs", "// CLI\n")
        self.assertEqual(self.plan().packages, ("rot-cli",))

    def test_markdown_inventory_ignores_build_output_and_catches_deleted_target(self):
        self.write(".gitignore", "target/\n")
        self.write("docs/target.md", "# Target\n")
        self.write("docs/source.md", "[Target](target.md)\n")
        self.commit()
        self.write("target/generated.md", "[broken](missing.md)\n")
        (self.root / "docs/target.md").unlink()
        paths = check.markdown_files(self.root)
        self.assertNotIn("target/generated.md", paths)
        self.assertIn("docs/source.md", paths)
        self.assertEqual(self.plan().scope, "docs")
        with self.assertRaisesRegex(RuntimeError, "target.md"):
            check.validate_markdown(self.root, paths)

    def test_deleted_rust_and_cross_package_rename_keep_both_owners(self):
        self.git("mv", "crates/rot-core/src/lib.rs", "crates/rot-cli/src/moved.rs")
        paths, _ = check.changed_files(self.root)
        self.assertIn("crates/rot-core/src/lib.rs", paths)
        self.assertIn("crates/rot-cli/src/moved.rs", paths)
        self.assertEqual(self.plan().packages, ("rot-cli", "rot-core"))

    def test_clean_tree_is_noop(self):
        self.assertEqual(self.plan().scope, "none")

    def test_markdown_links_and_whitespace(self):
        self.write("docs/valid.md", "[home](../README.md#fixture)\n[web](https://example.invalid)\n[reference]: ../README.md\n")
        check.validate_markdown(self.root, {"docs/valid.md", "deleted.md"})
        for text in ("[broken](missing.md)\n", "trailing \n", "no newline", "[ref]: missing.md\n"):
            with self.subTest(text=text):
                self.write("docs/broken.md", text)
                with self.assertRaises(RuntimeError):
                    check.validate_markdown(self.root, {"docs/broken.md"})

    def test_markdown_page_byte_limits(self):
        limits = dict(check.DOC_BYTE_LIMITS)
        limits["docs/briefs/X-01.md"] = check.BRIEF_BYTE_LIMIT
        for rel, limit in limits.items():
            with self.subTest(path=rel):
                self.write(rel, "x" * (limit - 1) + "\n")
                check.validate_markdown(self.root, {rel})
                # One long line must not slip under a line count.
                self.write(rel, "x" * limit + "\n")
                with self.assertRaisesRegex(RuntimeError, f"exceeds limit of {limit}"):
                    check.validate_markdown(self.root, {rel})
        self.write("docs/other.md", "x" * 50_000 + "\n")
        check.validate_markdown(self.root, {"docs/other.md"})

    def test_follow_ups_are_one_valid_row_each(self):
        header = "area,kind,item,from,size,status\n"
        self.write("docs/PARITY-PLAN.md", "| Area | Level |\n| --- | --- |\n| Audio | 2 | text |\n| Terrain, foliage, water | 1 | text |\n")
        self.assertEqual(check.validate_follow_ups(self.root), {})
        self.write(
            check.FOLLOW_UPS,
            header
            + "Audio,left out,A mixer panel,,package,open\n"
            + '"Terrain, foliage, water",flaw,Looks quilted,P5B-80,small,planned\n'
            + "Audio,not verified,Nobody listened,,user,done\n",
        )
        self.assertEqual(check.validate_follow_ups(self.root), {"Audio": 1, "Terrain, foliage, water": 1})
        bad = (
            "Sound,left out,x,,small,open\n",
            "Audio,idea,x,,small,open\n",
            "Audio,flaw,x,,huge,open\n",
            "Audio,flaw,x,,small,later\n",
            "Audio,flaw,,,small,open\n",
            "Audio,flaw," + "x" * (check.FOLLOW_UP_ITEM_LIMIT + 1) + ",,small,open\n",
            "Audio,flaw,x,small,open\n",
        )
        for row in bad:
            with self.subTest(row=row[:30]):
                self.write(check.FOLLOW_UPS, header + row)
                with self.assertRaises(RuntimeError):
                    check.validate_follow_ups(self.root)
        self.assertEqual(check.choose_plan(self.root, [check.FOLLOW_UPS, "docs/a.md"]).scope, "docs")
        self.write(check.FOLLOW_UPS, "area,item\n")
        with self.assertRaisesRegex(RuntimeError, "first row"):
            check.validate_follow_ups(self.root)


    def test_parity_rows_are_valid_and_the_plan_count_matches(self):
        header = "area,job,unity,unreal,tier,state,note\n"
        plan = "| Area | Level | Common jobs |\n| --- | --- | --- |\n| Audio | 2 | {} | gaps |\n| Input | 2 | not listed yet | gaps |\n"
        self.write("docs/PARITY-PLAN.md", plan.format("1 of 2 done, 1 partial"))
        self.assertEqual(check.validate_parity(self.root), {})
        good = (
            header
            + "Audio,Play a sound,AudioSource,Audio Component,common,done,\n"
            + "Audio,Mix buses,Audio Mixer,Sound Mix,common,partial,No panel\n"
            + "Audio,Convolution reverb,,Convolution Reverb,advanced,none,\n"
        )
        self.write(check.PARITY, good)
        self.assertEqual(check.validate_parity(self.root), {"Audio": (1, 1, 2)})
        self.assertEqual(check.choose_plan(self.root, [check.PARITY]).scope, "docs")
        self.write("docs/PARITY-PLAN.md", plan.format("2 of 2 done, 0 partial"))
        with self.assertRaisesRegex(RuntimeError, "Audio should read '1 of 2 done, 1 partial'"):
            check.validate_parity(self.root)
        self.write("docs/PARITY-PLAN.md", plan.format("1 of 2 done, 1 partial").replace("not listed yet", "3 of 3 done, 0 partial"))
        with self.assertRaisesRegex(RuntimeError, "Input should read 'not listed yet'"):
            check.validate_parity(self.root)
        self.write("docs/PARITY-PLAN.md", plan.format("1 of 2 done, 1 partial"))
        bad = (
            "Sound,Play a sound,,,common,done,\n",
            "Audio,Play a sound,,,usual,done,\n",
            "Audio,Play a sound,,,common,maybe,\n",
            "Audio,,,,common,done,\n",
            "Audio," + "x" * (check.PARITY_JOB_LIMIT + 1) + ",,,common,done,\n",
            "Audio,Play a sound," + "x" * (check.PARITY_NAME_LIMIT + 1) + ",,common,done,\n",
            "Audio,Play a sound,,common,done,\n",
            "Audio,Mix buses,,,advanced,none,\n",
        )
        for row in bad:
            with self.subTest(row=row[:30]):
                self.write(check.PARITY, good + row)
                with self.assertRaises(RuntimeError):
                    check.validate_parity(self.root)
        self.write(check.PARITY, "area,job\n")
        with self.assertRaisesRegex(RuntimeError, "first row"):
            check.validate_parity(self.root)

    def test_budget_rows_are_valid(self):
        header = "what,budget,status,measured\n"
        self.assertEqual(check.validate_budgets(self.root), {})
        self.write(check.BUDGETS, header + "Cold start,1.5 s,within,306 ms\nIdle,No frames,over,3 frames\n")
        self.assertEqual(check.validate_budgets(self.root), {"within": 1, "over": 1})
        self.assertEqual(check.choose_plan(self.root, [check.BUDGETS]).scope, "docs")
        for row in ("Cold start,1.5 s,fine,306 ms\n", "Cold start,,within,306 ms\n", "Cold start,1.5 s,within\n"):
            with self.subTest(row=row[:30]):
                self.write(check.BUDGETS, header + row)
                with self.assertRaises(RuntimeError):
                    check.validate_budgets(self.root)

    def test_code_commits_need_a_message_body(self):
        base = self.git("rev-parse", "HEAD").decode().strip()
        self.write("docs/note.md", "# Note\n")
        self.commit()
        self.assertEqual(check.commits_without_body(self.root, base), [])
        self.write("crates/rot-core/src/lib.rs", "// Core changed\n")
        self.git("add", ".")
        self.git("commit", "-qm", "X-01: explained", "-m", "Verified: cargo test -p rot-core")
        self.assertEqual(check.commits_without_body(self.root, base), [])
        self.write("crates/rot-core/src/lib.rs", "// Core changed again\n")
        self.commit()
        missing = check.commits_without_body(self.root, base)
        self.assertEqual(len(missing), 1)
        self.assertTrue(missing[0].endswith(" fixture"))

    def test_gpu_mode_runs_only_the_probes(self):
        command = check.gpu_command()
        self.assertEqual(command[:4], ["cargo", "test", "-p", "rot-render"])
        self.assertIn("--ignored", command)
        self.assertIn("gpu_probe", command)
        with contextlib.redirect_stdout(io.StringIO()), patch.object(check, "cargo_binary", return_value="cargo"), patch.object(check.subprocess, "run") as run:
            self.assertEqual(check.main(["--gpu"]), 0)
        self.assertEqual(run.call_count, 1)
        self.assertEqual(run.call_args.args[0][1:4], ["test", "-p", "rot-render"])

    def test_gpu_timing_mode_selects_only_the_release_frame_budget(self):
        name = "phase3b_exit_probe::phase3b_interior_frame_budget"
        with contextlib.redirect_stdout(io.StringIO()), patch.object(check, "cargo_binary", return_value="cargo"), patch.object(check.subprocess, "run") as run:
            self.assertEqual(check.main(["--gpu-timing"]), 0)
        command = run.call_args.args[0]
        self.assertEqual(command[:7], ["cargo", "test", "--release", "-p", "rot-render", "--lib", "--locked"])
        self.assertEqual(command[7:], ["--", name, "--exact", "--ignored", "--nocapture", "--test-threads=1"])
        self.assertNotIn(name.split("::")[-1], check.gpu_command())

    def test_commands_include_doc_tests_and_fail_fast(self):
        plan = check.Plan("packages", "fixture", ("rot-cli",))
        commands = check.commands(plan)
        self.assertEqual([command[1] for command in commands], ["fmt", "clippy", "test"])
        self.assertEqual(commands[0], ["cargo", "fmt", "-p", "rot-cli", "--", "--check"])
        self.assertIn("--locked", commands[-1])
        self.assertNotIn("--all-targets", commands[-1])
        self.assertNotIn("--no-default-features", commands[-1])
        full = check.commands(check.Plan("full", "fixture"))
        self.assertEqual(full[0][1:4], ["-m", "unittest", "discover"])
        self.assertEqual(full[1], ["cargo", "fmt", "--", "--check"])
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()), patch.object(check, "__file__", str(self.root / "scripts/check.py")), patch.object(check, "changed_files", return_value=({"unknown"}, None)), patch.object(check, "validate_markdown"), patch.object(check, "markdown_files", return_value=set()), patch.object(check, "cargo_binary", return_value="cargo"), patch.object(check.subprocess, "run", side_effect=subprocess.CalledProcessError(1, "cargo")) as run:
            self.assertEqual(check.main([]), 1)
        self.assertEqual(run.call_count, 1)
        self.assertEqual(run.call_args.args[0][1:4], ["-m", "unittest", "discover"])


if __name__ == "__main__":
    unittest.main()
