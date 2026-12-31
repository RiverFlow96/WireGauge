"""Developer-only tool: build a source-install update with an independently held Ed25519 key.
The installed application contains no Python. Never place the private key in this repository.
"""
import argparse, hashlib, json, os, platform, subprocess, tomllib
from pathlib import Path
from zipfile import ZipFile, ZIP_DEFLATED
root=Path(__file__).resolve().parents[1]
version=tomllib.loads((root/"native/Cargo.toml").read_text())["package"]["version"]
machine=platform.machine().lower()
p=argparse.ArgumentParser(description=__doc__)
p.add_argument("--backend",type=Path,required=True)
p.add_argument("--desktop",type=Path,required=True)
p.add_argument("--key",type=Path,required=True)
p.add_argument("--output",type=Path,required=True)
args=p.parse_args()
if platform.system()!="Linux" or machine not in ("x86_64","aarch64"):p.error("Linux source package architectures only.")
key=args.key.resolve()
if key==root or root in key.parents:p.error("Keep the private signing key outside the repository.")
if not key.is_file() or key.stat().st_uid!=os.getuid() or key.stat().st_mode&0o077:p.error("Signing key must be an independently held private regular file owned by your user (0600).")
files={"wiregauge-backend":args.backend,"wiregauge-desktop":args.desktop,"icon.svg":root/"wiregauge/static/icon.svg"}
for name,path in files.items():
    if path.is_symlink() or not path.is_file() or not path.stat().st_size:p.error(f"Invalid {name}")
    if name!="icon.svg":
        with path.open("rb") as f:
            if f.read(4)!=b"\x7fELF":p.error(f"{name} is not a Linux ELF executable")
if subprocess.check_output([str(args.backend.resolve()),"--version"],text=True,timeout=5).strip()!=version:p.error("Backend version does not match native Cargo.toml.")
args.output.mkdir(parents=True,exist_ok=True)
stem=f"wiregauge-linux-{machine}-{version}"
archive=args.output/(stem+".zip");meta=args.output/(stem+".json");signature=args.output/(stem+".sig")
if any(x.exists() for x in (archive,meta,signature)):p.error("Refusing to overwrite a prepared release.")
with ZipFile(archive,"x",compression=ZIP_DEFLATED) as z:
    for name,path in files.items():z.write(path,name)
if archive.stat().st_size>100*1024*1024:p.error("Update exceeds bounded download limit.")
with archive.open("rb") as f:digest=hashlib.file_digest(f,"sha256").hexdigest()
meta.write_text(json.dumps({"schema":1,"platform":"linux-"+machine,"version":version,"size":archive.stat().st_size,"sha256":digest},sort_keys=True))
subprocess.run(["/usr/bin/openssl","pkeyutl","-sign","-inkey",str(key),"-rawin","-in",str(meta),"-out",str(signature)],check=True)
if signature.stat().st_size!=64:p.error("Expected a raw 64-byte Ed25519 signature.")
print("Signed source-install assets prepared:",archive,meta,signature)
