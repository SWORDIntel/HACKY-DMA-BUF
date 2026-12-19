#!/usr/bin/env python3
"""Stage a pinned Ghostty archive and renderer patch from a local Git object store."""

import argparse
import ctypes
import errno
import hashlib
import io
import json
import os
import shutil
import subprocess
import tarfile
import tempfile
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parents[1]
PATCH = ROOT / "patches/0001-arxant-renderer.patch"
MANIFEST = ROOT / "patches/PATCHSET.json"
LOCK = ROOT / "upstream.lock.json"


DISALLOWED_CHANGED_PATH_TOKENS = (
    "macos/",
    "darwin/",
    "apple/",
    "Metal.zig",
    "rio-backend",
    "teletypewriter",
    "crosswords",
)
DISALLOWED_CHANGED_SUFFIXES = (".m", ".mm")
ARXANT_HYGIENE_PREFIXES = (
    "src/renderer/Arxant.zig",
    "src/renderer/arxant/",
    "src/apprt/gtk/",
)
DISALLOWED_ARXANT_SOURCE_TOKENS = (
    "AppKit",
    "CoreFoundation",
    "CoreGraphics",
    "CoreText",
    "IOSurface",
    "CAMetalLayer",
    "MTLDevice",
    "NSView",
    "Metal.zig",
    "objc",
    "rio-backend",
    "teletypewriter",
    "crosswords",
    "rio_backend",
)


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def verify_linux_source_hygiene(stage_dir, changed_sources):
    """Verify staged ARXANT sources do not pull Apple/Metal/Obj-C or Rio-VT sources."""
    stage_dir = Path(stage_dir)
    for entry in changed_sources:
        rel = entry["path"]
        if any(token in rel for token in DISALLOWED_CHANGED_PATH_TOKENS) or rel.endswith(
            DISALLOWED_CHANGED_SUFFIXES
        ):
            raise ValueError(f"disallowed non-Linux/Rio-VT staged path: {rel}")
        if rel in ARXANT_HYGIENE_PREFIXES or rel.startswith(ARXANT_HYGIENE_PREFIXES):
            target = stage_dir / rel
            if not target.exists():
                continue
            text = target.read_text(encoding="utf-8", errors="replace")
            for token in DISALLOWED_ARXANT_SOURCE_TOKENS:
                if token in text:
                    raise ValueError(f"disallowed Apple/Metal/Obj-C/Rio-VT reference '{token}' in {rel}")


def publish(source, output):
    # renameat2 makes no-overwrite atomic even if another process creates output meanwhile.
    libc = ctypes.CDLL(None, use_errno=True)
    renameat2 = libc.renameat2
    renameat2.argtypes = (ctypes.c_int, ctypes.c_char_p, ctypes.c_int,
                          ctypes.c_char_p, ctypes.c_uint)
    renameat2.restype = ctypes.c_int
    if renameat2(-100, os.fsencode(source), -100, os.fsencode(output), 1) != 0:
        error = ctypes.get_errno()
        if error == errno.EEXIST:
            raise FileExistsError(error, os.strerror(error), output)
        raise OSError(error, os.strerror(error), output)


def replay(destination, *, objects, patch=PATCH, manifest=MANIFEST, lock=LOCK, commit=None):
    """Verify the archive and patch into an empty private staging directory."""
    record = json.loads(Path(manifest).read_text())
    locked = json.loads(Path(lock).read_text())
    base = record["base_commit"]
    if record["schema_version"] != 1 or base != locked["sources"]["ghostty"]["commit"]:
        raise ValueError("patch manifest does not match pinned Ghostty base")
    source = record["changed_sources"]
    patches = record.get("patches")
    if not patches:
        patches = [{"path": PATCH.name, "sha256": record["patch_sha256"]}]
    if (not isinstance(patches, list) or not patches or
            any(not isinstance(entry, dict) or
                PurePosixPath(entry.get("path", "")).name != entry.get("path") or
                not entry.get("path", "").endswith(".patch") for entry in patches)):
        raise ValueError("invalid patch sequence")
    paths = [entry["path"] for entry in source]
    if paths != sorted(set(paths), key=lambda path: PurePosixPath(path).parts) or not paths:
        raise ValueError("changed source paths are not sorted and unique")
    for path in paths:
        parts = PurePosixPath(path).parts
        if not parts or parts[0] != "src" or ".." in parts or not path.endswith(".zig"):
            raise ValueError("unsafe or unexpected source path")
    patch_paths = [Path(patch) if index == 0 and patch != PATCH else PATCH.parent / entry["path"]
                   for index, entry in enumerate(patches)]
    allowed = set(paths)
    for entry, patch_path in zip(patches, patch_paths):
        data = patch_path.read_bytes()
        if sha256(data) != entry["sha256"]:
            raise ValueError("patch digest mismatch")
        lines = data.splitlines()
        headers = [line.removeprefix(b"diff --git a/").split(b" b/", 1)
                   for line in lines if line.startswith(b"diff --git a/")]
        if not headers:
            headers = [[line.removeprefix(b"--- a/"), lines[index + 1].removeprefix(b"+++ b/")]
                       for index, line in enumerate(lines[:-1]) if line.startswith(b"--- a/")]
        patch_sources = [pair[0].decode("utf-8") for pair in headers
                         if len(pair) == 2 and pair[0] == pair[1]]
        if (len(patch_sources) != len(headers) or not patch_sources or
                len(patch_sources) != len(set(patch_sources)) or
                not set(patch_sources).issubset(allowed)):
            raise ValueError("patch paths differ from source allowlist")
    commit = commit or base
    git_env = os.environ.copy()
    for key in ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"):
        git_env.pop(key, None)
    obj = subprocess.run(["git", "-C", str(objects), "cat-file", "-t", commit],
                         capture_output=True, text=True, env=git_env)
    if obj.returncode or obj.stdout.strip() != "commit":
        raise ValueError("missing pinned Ghostty base object")
    if commit != base:
        raise ValueError("unexpected Ghostty base object")
    archive = subprocess.run(["git", "-C", str(objects), "archive", "--format=tar", base],
                             capture_output=True, check=True, env=git_env)
    if locked["snapshot_hash_algorithm"] != "sha256-path-mode-content-v1":
        raise ValueError("unsupported pinned snapshot hash algorithm")
    records = []
    with tarfile.open(fileobj=io.BytesIO(archive.stdout)) as tar:
        for member in tar:
            parts = PurePosixPath(member.name).parts
            if (not parts or member.name.startswith("/") or
                    any(part in (".", "..", "") for part in member.name.rstrip("/").split("/"))):
                raise ValueError("unsafe path in pinned archive")
            target = destination.joinpath(*parts)
            if member.isdir():
                target.mkdir(parents=True, exist_ok=True)
            elif member.isfile():
                target.parent.mkdir(parents=True, exist_ok=True)
                blob = hashlib.sha256()
                with tar.extractfile(member) as contents, target.open("wb") as output:
                    while chunk := contents.read(1024 * 1024):
                        blob.update(chunk)
                        output.write(chunk)
                target.chmod(member.mode & 0o777)
                rel = member.name.encode("utf-8")
                mode = b"x" if member.mode & 0o111 else b"-"
                records.append((rel, b"file\0" + rel + b"\0" + mode + b"\0" +
                                blob.hexdigest().encode() + b"\n"))
            else:
                raise ValueError("unexpected entry in pinned archive")
    fingerprint = hashlib.sha256()
    for _, entry in sorted(records):
        fingerprint.update(entry)
    if fingerprint.hexdigest() != locked["sources"]["ghostty"]["snapshot_sha256"]:
        raise ValueError("pinned Ghostty archive fingerprint mismatch")
    for entry in source:
        target = destination / entry["path"]
        baseline = sha256(target.read_bytes()) if target.exists() else None
        if baseline != entry["base_sha256"]:
            raise ValueError("pinned archive source hash mismatch: " + entry["path"])
    git_env["GIT_CEILING_DIRECTORIES"] = str(destination.parent)
    for patch_path in patch_paths:
        for args in (["--check", str(patch_path)], [str(patch_path)]):
            subprocess.run(["git", "-C", str(destination), "apply", *args], check=True,
                           capture_output=True, env=git_env)
    for entry in source:
        target = destination / entry["path"]
        if sha256(target.read_bytes()) != entry["sha256"]:
            raise ValueError("replayed source hash mismatch: " + entry["path"])
    verify_linux_source_hygiene(destination, source)
    return source


def stage(*, objects, build_dir, output, patch=PATCH, manifest=MANIFEST, lock=LOCK,
          commit=None):
    build_dir = Path(build_dir).absolute()
    output = Path(output).absolute()
    if output == build_dir or not output.is_relative_to(build_dir):
        raise ValueError("output must be beneath BUILD_DIR")
    if not output.resolve().is_relative_to(build_dir.resolve()):
        raise ValueError("output resolves outside BUILD_DIR")
    for source in (ROOT.parent / "vendor", ROOT / "changed-zig-sources"):
        if output.resolve().is_relative_to(source.resolve()):
            raise ValueError(f"output must not be inside {source.name}")
    if output.exists() or output.is_symlink():
        raise FileExistsError(errno.EEXIST, os.strerror(errno.EEXIST), output)
    output.parent.mkdir(parents=True, exist_ok=True)
    temporary = Path(tempfile.mkdtemp(prefix=".ghostty-stage-", dir=output.parent))
    try:
        source = replay(temporary, objects=objects, patch=patch, manifest=manifest,
                        lock=lock, commit=commit)
        publish(temporary, output)
        return source
    finally:
        if temporary.exists():
            shutil.rmtree(temporary)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--objects", type=Path, required=True, help="local Ghostty Git object store")
    parser.add_argument("--build-dir", type=Path, required=True, help="explicit BUILD_DIR")
    parser.add_argument("--output", type=Path, required=True, help="new path beneath BUILD_DIR")
    parser.add_argument("--lock", type=Path, default=LOCK, help="snapshot lock (default: tracked lock)")
    parser.add_argument("--manifest", type=Path, default=MANIFEST,
                        help="patch manifest (default: tracked manifest)")
    parser.add_argument("--patch", type=Path, default=PATCH, help="patch (default: tracked patch)")
    args = parser.parse_args()
    try:
        stage(objects=args.objects, build_dir=args.build_dir, output=args.output,
              lock=args.lock, manifest=args.manifest, patch=args.patch)
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError, tarfile.TarError) as error:
        parser.exit(1, f"Ghostty staging failed: {error}\n")
    print(args.output)


if __name__ == "__main__":
    main()
