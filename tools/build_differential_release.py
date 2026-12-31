"""Create signed per-file and AppImage block assets from verified native builds.

Developer tooling only. The Rust installed runtime has no Python dependency.
Keep the signing key independently provisioned; this tool never creates or
uploads a key, publishes a release, or signs unverified AppImage input.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]
BLOCK = 1024 * 1024
MAX = 200 * 1024 * 1024
FILES = {"wiregauge-backend", "wiregauge-desktop", "icon.svg"}


def sha(path: Path) -> str:
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def owned_key(path: Path) -> Path:
    if path.is_symlink() or not path.is_file():
        raise ValueError("Signing key must be a regular private file")
    st = path.stat()
    path = path.resolve()
    if ROOT == path or ROOT in path.parents or st.st_uid != os.getuid() or st.st_nlink != 1 or st.st_mode & 0o077:
        raise ValueError("Signing key must be stored independently outside the repository (0600)")
    return path


def regular(path: Path) -> int:
    if path.is_symlink() or not path.is_file() or not 0 < path.stat().st_size <= MAX:
        raise ValueError("Input must be a nonempty bounded regular file")
    return path.stat().st_size


def elf(path: Path, appimage=False) -> bool:
    with path.open("rb") as f:
        magic = f.read(12)
    return magic.startswith(b"\x7fELF") and (not appimage or magic[8:11] == b"AI\x02")


def stem(version: str, machine: str) -> str:
    if not re.fullmatch(r"(?:0|[1-9][0-9]{0,5})\.(?:0|[1-9][0-9]{0,5})\.(?:0|[1-9][0-9]{0,5})",version):
        raise ValueError("Stable version required")
    if machine not in ("x86_64", "aarch64"):
        raise ValueError("Linux x86_64/aarch64 only")
    return f"wiregauge-linux-{machine}-{version}"


def sign(raw: dict, meta: Path, signature: Path, key: Path) -> None:
    with meta.open("xb") as file:
        file.write(json.dumps(raw,sort_keys=True,separators=(",",":")).encode("utf-8"))
    # Destination is a fresh private staging directory. Do not print key or its contents.
    subprocess.run(["/usr/bin/openssl","pkeyutl","-sign","-inkey",str(key),"-rawin","-in",str(meta),"-out",str(signature)],check=True)
    if signature.stat().st_size != 64:
        raise ValueError("Expected an Ed25519 raw 64-byte signature")


def build_source(files: dict[str,Path], version: str, machine: str, key: Path, output: Path) -> None:
    if set(files) != FILES:
        raise ValueError("Only the three managed source components are permitted")
    prefix = stem(version,machine)
    total = 0
    specs = []
    for name,path in sorted(files.items()):
        size = regular(path)
        if name != "icon.svg" and not elf(path):
            raise ValueError("Backend/desktop must be native ELF files")
        total += size
        if total > MAX:
            raise ValueError("Source update too large")
        target = output/(prefix+".file."+name)
        with path.open("rb") as src,target.open("xb") as dst:
            shutil.copyfileobj(src,dst,length=BLOCK)
        if regular(target) != size or sha(target) != sha(path):
            raise ValueError("Source build changed while copying")
        specs.append({"name":name,"size":size,"sha256":sha(target)})
    sign({"schema":2,"kind":"source","version":version,"platform":"linux-"+machine,"files":specs,"remove":[]},
         output/(prefix+".files.json"),output/(prefix+".files.sig"),key)


def checksum_expected(path: Path, sums: Path) -> str:
    # Only this exact AppImage basename is matched. Never treat any listed
    # filename as a path or read unrelated files.
    regular(sums)
    if sums.stat().st_size > 64 * 1024:
        raise ValueError("Checksum file too large")
    matches=[]
    for line in sums.read_text().splitlines():
        m=re.fullmatch(r"([a-f0-9]{64}) [ *](.+)",line)
        if m and m.group(2)==path.name:
            matches.append(m.group(1))
    if len(matches)!=1:
        raise ValueError("Exactly one matching verified SHA256SUMS entry required")
    return matches[0]


def build_appimage(path: Path, expected: str, version: str, machine: str, key: Path, output: Path) -> None:
    size=regular(path)
    if not elf(path,appimage=True):
        raise ValueError("Expected AppImage Type 2")
    prefix=stem(version,machine)
    blocks=[]
    complete=hashlib.sha256()
    with path.open("rb") as source:
        while chunk:=source.read(BLOCK):
            complete.update(chunk)
            h=hashlib.sha256(chunk).hexdigest()
            target=output/(prefix+".chunk."+h)
            if not target.exists():
                with target.open("xb") as f:f.write(chunk)
            elif target.read_bytes()!=chunk:
                raise ValueError("Conflicting block digest")
            blocks.append({"size":len(chunk),"sha256":h})
    if sum(b["size"] for b in blocks)!=size or complete.hexdigest()!=expected or sha(path)!=expected:
        raise ValueError("AppImage does not match the verified package checksum")
    sign({"schema":2,"kind":"appimage","version":version,"platform":"linux-"+machine,"size":size,
          "sha256":expected,"block_size":BLOCK,"blocks":blocks},
          output/(prefix+".appimage.blocks.json"),output/(prefix+".appimage.blocks.sig"),key)


def publish_locally(stage: Path, output: Path) -> None:
    files=sorted(stage.iterdir())
    if not files or any((output/f.name).exists() or (output/f.name).is_symlink() for f in files):
        raise ValueError("Refusing to overwrite existing release assets")
    installed=[]
    try:
        for f in files:
            # Hard link inside the same verified private staging parent; unlike
            # replace(), link fails if an output appears concurrently.
            target=output/f.name
            os.link(f,target)
            installed.append((f,target))
    except Exception:
        for f,target in installed:
            try:
                if target.samefile(f):target.unlink()
            except OSError:pass
        raise


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--backend",type=Path)
    p.add_argument("--desktop",type=Path)
    p.add_argument("--appimage",type=Path)
    p.add_argument("--sha256sums",type=Path)
    p.add_argument("--key",type=Path,required=True)
    p.add_argument("--output",type=Path,required=True)
    args=p.parse_args()
    if platform.system()!="Linux":p.error("Linux release tooling only")
    if bool(args.backend)!=bool(args.desktop) or not (args.backend or args.appimage):p.error("Choose --backend + --desktop, --appimage, or both")
    if args.appimage and not args.sha256sums:p.error("A verified release SHA256SUMS is required for AppImage")
    version=tomllib.loads((ROOT/"native/Cargo.toml").read_text())["package"]["version"]
    machine=platform.machine().lower()
    key=owned_key(args.key)
    args.output.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".wiregauge-delta-",dir=args.output) as scratch:
        stage=Path(scratch)
        if args.backend:
            if not elf(args.backend) or not elf(args.desktop):p.error("Expected verified native ELF binaries")
            if subprocess.check_output([str(args.backend.resolve()),"--version"],text=True,timeout=5).strip()!=version:p.error("Backend version mismatch")
            build_source({"wiregauge-backend":args.backend,"wiregauge-desktop":args.desktop,"icon.svg":ROOT/"wiregauge/static/icon.svg"},version,machine,key,stage)
        if args.appimage:
            build_appimage(args.appimage,checksum_expected(args.appimage,args.sha256sums),version,machine,key,stage)
        count=len(list(stage.iterdir()))
        publish_locally(stage,args.output)
    print(f"Prepared {count} independently signed differential release assets for {version}; no upload performed.")


if __name__=="__main__":
    main()
