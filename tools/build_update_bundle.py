"""Build a signed full-app update from locally compiled Linux executables.
Keep the private Ed25519 signing key outside the repository.
"""
import argparse
import hashlib
import json
import subprocess
import sys
from pathlib import Path
from zipfile import ZipFile, ZIP_DEFLATED
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from wiregauge import __version__
from wiregauge.updates import REQUIRED,MAX_BUNDLE,ALLOWED,arch

p=argparse.ArgumentParser(description=__doc__)
p.add_argument("--desktop",type=Path,required=True)
p.add_argument("--collector",type=Path,required=True)
p.add_argument("--key",type=Path,required=True)
p.add_argument("--output",type=Path,required=True)
args=p.parse_args()
root=Path(__file__).resolve().parents[1]
args.output.mkdir(parents=True,exist_ok=True)
name=f"wiregauge-linux-{arch()}-{__version__}"
archive=args.output/(name+".zip")
meta=args.output/(name+".json")
signature=args.output/(name+".sig")
files={"wiregauge-desktop":args.desktop,"wiregauge-collector":args.collector,"icon.svg":root/"wiregauge/static/icon.svg"}
for f in (root/"wiregauge").rglob("*"):
    if f.is_file() and ALLOWED.fullmatch(str(f.relative_to(root))):
        files[str(f.relative_to(root))]=f
if not REQUIRED<=files.keys():p.error("Incompleto")
if any(f.is_symlink() or not f.is_file() for f in files.values()):p.error("Archivos inválidos")
with ZipFile(archive,"x",compression=ZIP_DEFLATED) as z:
    for key,file in sorted(files.items()):z.write(file,key)
if archive.stat().st_size>MAX_BUNDLE:p.error("Paquete demasiado grande")
with archive.open("rb") as f:sha=hashlib.file_digest(f,"sha256").hexdigest()
with meta.open("x") as f:json.dump({"schema":1,"platform":"linux-"+arch(),"version":__version__,"size":archive.stat().st_size,"sha256":sha},f,sort_keys=True)
subprocess.run(["openssl","pkeyutl","-sign","-inkey",str(args.key),"-rawin","-in",str(meta),"-out",str(signature)],check=True)
print("Assets listos; confirma compilación y firma antes de publicar:",archive,meta,signature)
