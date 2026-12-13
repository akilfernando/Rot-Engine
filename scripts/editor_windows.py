"""Build and inspect the Windows editor package's three release programs."""

from __future__ import annotations

from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import tempfile

import package_app


GNU = "x86_64-pc-windows-gnu"
MSVC = "x86_64-pc-windows-msvc"
TARGETS = (GNU, MSVC)
SYSTEM_DLLS = set("""
    advapi32.dll api-ms-win-core-path-l1-1-0.dll api-ms-win-core-synch-l1-2-0.dll
    api-ms-win-core-winrt-error-l1-1-0.dll api-ms-win-core-winrt-l1-1-0.dll
    api-ms-win-core-winrt-string-l1-1-0.dll bcrypt.dll bcryptprimitives.dll
    cfgmgr32.dll combase.dll comctl32.dll comdlg32.dll crypt32.dll dwmapi.dll
    dwrite.dll dxgi.dll gdi32.dll hid.dll imm32.dll iphlpapi.dll kernel32.dll
    mmdevapi.dll mswsock.dll ntdll.dll ole32.dll oleaut32.dll pdh.dll powrprof.dll
    propsys.dll psapi.dll rpcrt4.dll secur32.dll setupapi.dll shell32.dll
    shlwapi.dll uiautomationcore.dll user32.dll userenv.dll uxtheme.dll
    version.dll winmm.dll ws2_32.dll
""".split())
# The GNU UCRT toolchain imports Windows' inbox API sets. Redistributable
# MinGW/MSVC runtime DLLs are never part of either kit.
GNU_UCRT_DLLS = set("""
    api-ms-win-crt-conio-l1-1-0.dll api-ms-win-crt-convert-l1-1-0.dll
    api-ms-win-crt-environment-l1-1-0.dll api-ms-win-crt-filesystem-l1-1-0.dll
    api-ms-win-crt-heap-l1-1-0.dll api-ms-win-crt-locale-l1-1-0.dll
    api-ms-win-crt-math-l1-1-0.dll api-ms-win-crt-multibyte-l1-1-0.dll
    api-ms-win-crt-private-l1-1-0.dll api-ms-win-crt-process-l1-1-0.dll
    api-ms-win-crt-runtime-l1-1-0.dll api-ms-win-crt-stdio-l1-1-0.dll
    api-ms-win-crt-string-l1-1-0.dll api-ms-win-crt-time-l1-1-0.dll
    api-ms-win-crt-utility-l1-1-0.dll ucrtbase.dll
""".split())
RELEASE_PROFILE = {
    "opt_level": "3", "debuginfo": 0, "debug_assertions": False,
    "overflow_checks": False, "test": False,
}


def pe_tool(path: str | None = None) -> str:
    tool = shutil.which(path or "llvm-readobj")
    if not tool:
        raise ValueError("llvm-readobj is required to inspect Windows executable imports")
    return str(Path(tool).absolute())


def pe_requirements(binary: Path, target: str, tool: str) -> dict:
    result = subprocess.run([tool, "--file-headers", "--coff-imports", str(binary)],
                            check=True, capture_output=True, encoding="utf-8", errors="replace")
    header = result.stdout
    required = {
        "Format: COFF-x86-64", "Arch: x86_64", "AddressSize: 64bit",
        "Machine: IMAGE_FILE_MACHINE_AMD64 (0x8664)", "Magic: 0x20B", "Magic: MZ",
        "IMAGE_FILE_EXECUTABLE_IMAGE (0x2)",
    }
    fields = {line.strip() for line in header.splitlines()}
    if result.stderr or not required <= fields or "IMAGE_FILE_DLL (0x2000)" in fields:
        raise ValueError("expected an executable PE32+ AMD64 image from llvm-readobj")
    if not re.search(r"^  Subsystem: IMAGE_SUBSYSTEM_WINDOWS_(?:GUI|CUI) ", header, re.MULTILINE):
        raise ValueError("expected a Windows application subsystem")
    if not re.search(r"^  AddressOfEntryPoint: 0x[0-9A-Fa-f]*[1-9A-Fa-f]", header, re.MULTILINE):
        raise ValueError("Windows executable is missing its entry point")
    if not {"DelayImportDescriptorRVA: 0x0", "DelayImportDescriptorSize: 0x0"} <= fields or re.search(
        r"^DelayImport\s*\{", header, re.MULTILINE
    ):
        raise ValueError("delay-loaded DLLs need explicit distribution review")
    imports = re.findall(r"^Import \{\n  Name: ([^\n]+)", header, re.MULTILINE)
    needed = {name.casefold() for name in imports}
    if len(imports) != len(re.findall(r"^Import \{", header, re.MULTILINE)) or "kernel32.dll" not in needed:
        raise ValueError("missing or unreadable Windows imports")
    allowed = SYSTEM_DLLS | (GNU_UCRT_DLLS if target == GNU else set())
    if unexpected := needed - allowed:
        raise ValueError("unexpected Windows DLL or dynamic CRT import: " + ", ".join(sorted(unexpected)))
    return {"machine": "AMD64", "format": "PE32+", "imports": sorted(needed)}


def source_identity(root: Path, expected_revision: str | None) -> dict:
    def git(*args: str) -> bytes:
        return subprocess.check_output(["git", "-c", "core.fsmonitor=false", *args], cwd=root)

    if Path(os.fsdecode(git("rev-parse", "--show-toplevel").rstrip(b"\r\n"))) != root:
        raise ValueError("Windows editor packaging requires the root of a Git checkout")
    revision = git("rev-parse", "--verify", "HEAD").decode("ascii").strip()
    if not re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", revision):
        raise ValueError("invalid Git source revision")
    if expected_revision is not None and revision != expected_revision:
        raise ValueError(f"expected source revision {expected_revision}, found {revision}")
    # Git status can hide edits behind skip-worktree (S) or assume-unchanged
    # (lowercase tags). NUL delimiters preserve whitespace in tracked names.
    for entry in git("ls-files", "-v", "-z").split(b"\0"):
        tag = entry[:1]
        if tag == b"S" or tag.islower():
            path = os.fsdecode(entry[2:])
            raise ValueError(f"clear Git assume-unchanged or skip-worktree flags before packaging: {path!r}")
    if git("status", "--porcelain=v1", "--untracked-files=all", "--ignore-submodules=none"):
        raise ValueError("Windows editor packaging requires a clean source checkout")
    lock_path = f"{revision}:Cargo.lock"
    lock = package_app.read_regular(root, "Cargo.lock")
    if lock != git("cat-file", "--filters", lock_path):
        raise ValueError("Cargo.lock bytes do not match the source revision")
    return {"source_revision": revision, "cargo_lock_sha256": hashlib.sha256(lock).hexdigest()}


@contextmanager
def private_build_cache(target_dir: Path):
    # Build all three programs and their dependencies into one empty directory.
    # No previous binary can be stamped with this checkout's revision, and we
    # never need to run Cargo clean on a directory provided by the caller.
    package_app.reject_link_ancestors(target_dir)
    target_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="rot-zip-", dir=target_dir) as temporary:
        cache = Path(temporary)
        package_app.reject_link_ancestors(cache)
        yield cache


def private_paths(root: Path, cache: Path) -> dict[Path, str]:
    home = Path.home()
    locations = {
        home: "/rot/home",
        Path(os.environ.get("CARGO_HOME") or home / ".cargo"): "/rot/cargo",
        Path(os.environ.get("RUSTUP_HOME") or home / ".rustup"): "/rot/toolchain",
        cache: "/rot/build",
        root: "/rot/source",
    }
    paths = {}
    for path, label in locations.items():
        absolute = path if path.is_absolute() else root / path
        for spelling in (absolute, absolute.resolve()):
            if spelling != Path(spelling.anchor):
                paths[spelling] = label
    return dict(sorted(paths.items(), key=lambda location: len(str(location[0]))))


def contains_private_path(data: bytes, paths: dict[Path, str]) -> bool:
    for path in paths:
        for spelling in {str(path), path.as_posix()}:
            for encoding in ("utf-8", "utf-16-le"):
                prefix = re.escape(spelling.encode(encoding))
                if path.anchor == "/" and len(path.parts) == 2:
                    # A shallow source root, such as /source, also fits inside /rot/source.
                    preceding = (rb"[A-Za-z0-9_./\\]" if encoding == "utf-8"
                                 else rb"[A-Za-z0-9_./\\]\x00")
                    prefix = rb"(?<!" + preceding + rb")" + prefix
                if re.search(prefix, data, re.IGNORECASE if path.drive else 0):
                    return True
    return False


def build_environment(target: str, cache: Path, paths: dict[Path, str]) -> dict[str, str]:
    env = os.environ.copy()
    # Cargo describes its profile even when user-supplied rustc flags override
    # optimization, debug assertions or feature selection. Use only our flags.
    rustflags = [f"--remap-path-prefix={path}={label}" for path, label in paths.items()]
    if target == MSVC:
        rustflags.append("-Ctarget-feature=+crt-static")
    env.update(CARGO_ENCODED_RUSTFLAGS="\x1f".join(rustflags), CARGO_BUILD_BUILD_DIR=str(cache),
               CARGO_PROFILE_RELEASE_DEBUG="0", CARGO_PROFILE_RELEASE_STRIP="debuginfo")

    # cc-rs takes these remaps for native sources such as the vendored Lua runtime.
    switch = "/pathmap:" if target == MSVC else "-ffile-prefix-map="
    cflags = [f"{switch}{path}={label}" for path, label in paths.items()]
    if env.get("CC_SHELL_ESCAPED_FLAGS", "0").lower() in ("0", "false", "no", ""):
        for key, value in tuple(env.items()):
            if re.match(r"^(?:(?:HOST|TARGET)_)?C(?:XX)?FLAGS(?:_|$)", key):
                env[key] = shlex.join(value.split())
    env["CC_SHELL_ESCAPED_FLAGS"] = "1"
    for key in ("CFLAGS", "CXXFLAGS"):
        env[key] = (shlex.join(cflags) + " " + env.get(key, "")).strip()
    return env


def default_features(package: dict) -> list[str]:
    definitions = package["features"]
    pending = ["default"] if "default" in definitions else []
    enabled = set()
    while pending:
        name = pending.pop()
        if name not in enabled:
            enabled.add(name)
            pending.extend(feature for feature in definitions[name] if feature in definitions)
    return sorted(enabled)


def cargo_artifacts(root: Path, cache: Path, target: str, packages: dict, messages: str) -> dict:
    receipts = {}
    finished = []
    ids = {package["id"]: name for name, package in packages.items()}
    release = cache / target / "release"
    package_app.reject_link_ancestors(release)
    for line in messages.splitlines():
        message = json.loads(line)
        reason = message.get("reason")
        if reason == "build-finished":
            finished.append(message.get("success"))
        if reason != "compiler-artifact":
            continue
        features = message["features"]
        if "inspection" in features:
            raise ValueError("Cargo enabled the inspection feature in a release package")
        if (executable := message.get("executable")) is None:
            continue
        name = ids.get(message.get("package_id"))
        if name is None or name in receipts:
            raise ValueError("unexpected or duplicate Cargo executable artifact")
        package = packages[name]
        manifest = root / "crates" / name / "Cargo.toml"
        exe = release / (name + ".exe")
        bin_target, = [t for t in package["targets"] if t["name"] == name and t["kind"] == ["bin"]]
        if (Path(package["manifest_path"]) != manifest
                or Path(message["manifest_path"]) != manifest
                or any(message["target"][field] != bin_target[field]
                       for field in ("name", "kind", "crate_types", "src_path"))
                or bin_target["crate_types"] != ["bin"]
                or Path(executable) != exe
                or executable not in message["filenames"]):
            raise ValueError(f"{name}: unexpected Cargo package, target or executable path")
        if message.get("fresh") is not False or message["profile"] != RELEASE_PROFILE:
            raise ValueError(f"{name}: expected a newly built Cargo release artifact")
        if sorted(features) != default_features(package):
            raise ValueError(f"{name}: unexpected enabled Cargo features")
        data = package_app.read_regular(release, exe.name)
        _, _, package_selector = message["package_id"].partition("#")
        if not package_selector:
            raise ValueError(f"{name}: invalid Cargo package ID")
        receipts[name] = {
            "package_id": f"path:crates/{name}#{package_selector}",
            "source": Path(bin_target["src_path"]).relative_to(root).as_posix(),
            "executable": exe.relative_to(cache).as_posix(),
            "features": sorted(features), "profile": message["profile"],
            "bytes": len(data), "sha256": hashlib.sha256(data).hexdigest(),
        }
    if finished != [True] or receipts.keys() != packages.keys():
        raise ValueError("Cargo did not report all three Windows release executables")
    return receipts


def build(root: Path, cache: Path, target: str, packages: dict, paths: dict[Path, str]) -> dict:
    cargo = package_app.cargo()
    selection = [arg for name in packages for arg in ("-p", name)]
    options = ["--locked", "--release", "--target", target, "--target-dir", str(cache), *selection]
    env = build_environment(target, cache, paths)
    messages = subprocess.check_output([cargo, "build", *options, "--bins", "--message-format=json-render-diagnostics"],
                                       cwd=root, env=env, encoding="utf-8")
    return cargo_artifacts(root, cache, target, packages, messages)
