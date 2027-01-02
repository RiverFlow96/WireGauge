#!/usr/bin/env python3
"""Verify WireGauge's exact release asset set without trusting manifest paths."""
from __future__ import annotations

import argparse
import hashlib
import json
import re
from pathlib import Path

MANIFEST = "SHA256SUMS"


def expected_files(version: str) -> tuple[str, str, str]:
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError("invalid release version")
    prefix = f"WireGauge-v{version}-"
    return prefix + "linux-x86_64.AppImage", prefix + "windows-x86_64-setup.exe", MANIFEST


def read_release(path: Path, version: str) -> dict:
    data = json.loads(path.read_text(encoding="utf-8"))
    if data.get("tagName") != f"v{version}":
        raise ValueError("release tag mismatch")
    if type(data.get("isDraft")) is not bool or data.get("isPrerelease") is not False:
        raise ValueError("release state is invalid for a stable version")
    return data


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def verify_assets(directory: Path, version: str, metadata: dict | None = None,
                  state: str | None = None) -> None:
    names = expected_files(version)
    binaries = set(names[:-1])
    if {p.name for p in directory.iterdir()} != set(names):
        raise ValueError("expected exactly the two native packages and SHA256SUMS")
    paths = {name: directory / name for name in names}
    if any(p.is_symlink() or not p.is_file() or p.stat().st_size <= 0 for p in paths.values()):
        raise ValueError("all three assets must be non-empty regular files")
    # The manifest can only describe the two known filenames, never arbitrary paths.
    if paths[MANIFEST].stat().st_size > 4096:
        raise ValueError("oversized checksum manifest")
    entries = {}
    for line in paths[MANIFEST].read_text(encoding="ascii").splitlines():
        match = re.fullmatch(r"([a-f0-9]{64})  (.+)", line)
        if not match:
            raise ValueError("malformed checksum entry")
        sha, name = match.groups()
        if name not in binaries or name in entries:
            raise ValueError(f"unexpected or duplicate checksum entry: {name}")
        entries[name] = sha
    if entries.keys() != binaries:
        raise ValueError("checksum manifest must list both native packages")
    hashes = {name: digest(path) for name, path in paths.items()}
    for name, sha in entries.items():
        if hashes[name] != sha:
            raise ValueError(f"checksum mismatch: {name}")
    if metadata is None:
        return
    if metadata.get("tagName") != f"v{version}" or metadata.get("isPrerelease") is not False:
        raise ValueError("release metadata does not describe the expected stable tag")
    if state not in {"draft", "public"} or metadata.get("isDraft") is not (state == "draft"):
        raise ValueError("unexpected release visibility")
    assets = metadata.get("assets")
    if not isinstance(assets, list) or any(not isinstance(asset, dict) for asset in assets):
        raise ValueError("missing release asset metadata")
    by_name = {asset.get("name"): asset for asset in assets}
    if len(assets) != len(names) or set(by_name) != set(names):
        raise ValueError("release must have exactly the three expected assets")
    for name, asset in by_name.items():
        if asset.get("state") != "uploaded" or asset.get("size") != paths[name].stat().st_size:
            raise ValueError(f"release asset state or size mismatch: {name}")
        # Older gh versions may omit digest; actual downloaded bytes and the
        # release's own manifest are still independently checked above.
        if asset.get("digest") and asset["digest"] != "sha256:" + hashes[name]:
            raise ValueError(f"GitHub asset digest mismatch: {name}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version")
    parser.add_argument("--directory", type=Path)
    parser.add_argument("--release-json", type=Path)
    parser.add_argument("--state", choices=("draft", "public"))
    parser.add_argument("--visibility", action="store_true")
    args = parser.parse_args()
    expected_files(args.version)
    metadata = read_release(args.release_json, args.version) if args.release_json else None
    if args.visibility:
        if metadata is None or args.directory or args.state:
            parser.error("--visibility needs only --release-json")
        print("draft" if metadata["isDraft"] else "public")
        return
    if args.directory is None or (metadata is None) != (args.state is None):
        parser.error("provide --directory and pair --release-json with --state")
    verify_assets(args.directory, args.version, metadata, args.state)
    print(f"Verified both packages and {MANIFEST} for v{args.version}.")


if __name__ == "__main__":
    main()
