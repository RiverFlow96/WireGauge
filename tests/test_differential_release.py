"""Validate actual release producer with ephemeral Ed25519 keys and binary fixtures."""
from pathlib import Path
import hashlib
import importlib.util
import json
import os
import shutil
import subprocess
import tempfile
import unittest

ROOT=Path(__file__).resolve().parents[1]
spec=importlib.util.spec_from_file_location("delta",ROOT/"tools/build_differential_release.py")
delta=importlib.util.module_from_spec(spec);spec.loader.exec_module(delta)

@unittest.skipUnless(os.name=="posix" and Path("/usr/bin/openssl").is_file(),"Linux OpenSSL tooling")
class DifferentialProducer(unittest.TestCase):
    def test_source_and_appimage_assets_are_exact_and_signed(self):
        with tempfile.TemporaryDirectory() as t:
            d=Path(t);stage=d/"stage";stage.mkdir();out=d/"out";out.mkdir()
            key=d/"key.pem";pub=d/"pub.pem"
            subprocess.run(["/usr/bin/openssl","genpkey","-algorithm","ED25519","-out",str(key)],check=True,capture_output=True)
            key.chmod(0o600)
            subprocess.run(["/usr/bin/openssl","pkey","-in",str(key),"-pubout","-out",str(pub)],check=True,capture_output=True)
            prefix="wiregauge-linux-x86_64-99.0.0"
            files={}
            for name in delta.FILES:
                f=d/name;f.write_bytes((b"" if name=="icon.svg" else b"\x7fELF")+name.encode())
                files[name]=f
            delta.build_source(files,"99.0.0","x86_64",key,stage)
            img=d/"WireGauge-v99.0.0-linux-x86_64.AppImage";block=bytearray(b"A"*delta.BLOCK)
            block[:4]=b"\x7fELF";block[8:11]=b"AI\x02"
            img.write_bytes(bytes(block)+b"Z"*delta.BLOCK*2)
            expected=delta.sha(img);sums=d/"SHA256SUMS";sums.write_text(expected+"  "+img.name+"\n")
            self.assertEqual(delta.checksum_expected(img,sums),expected)
            delta.build_appimage(img,expected,"99.0.0","x86_64",key,stage)
            def check(meta,sig):
                subprocess.run(["/usr/bin/openssl","pkeyutl","-verify","-pubin","-inkey",str(pub),"-rawin","-in",str(meta),"-sigfile",str(sig)],check=True,capture_output=True)
                return json.loads(meta.read_text())
            source=check(stage/(prefix+".files.json"),stage/(prefix+".files.sig"))
            self.assertEqual({f["name"] for f in source["files"]},delta.FILES)
            for f in source["files"]:
                payload=stage/(prefix+".file."+f["name"])
                self.assertEqual(payload.read_bytes(),files[f["name"]].read_bytes())
                self.assertEqual(delta.sha(payload),f["sha256"])
            image=check(stage/(prefix+".appimage.blocks.json"),stage/(prefix+".appimage.blocks.sig"))
            self.assertEqual(len(list(stage.glob("*.chunk.*"))),2,"duplicate blocks should share one asset")
            reconstructed=b"".join((stage/(prefix+".chunk."+b["sha256"])).read_bytes() for b in image["blocks"])
            self.assertEqual(reconstructed,img.read_bytes())
            self.assertEqual(hashlib.sha256(reconstructed).hexdigest(),image["sha256"])
            delta.publish_locally(stage,out)
            with self.assertRaises(ValueError):delta.publish_locally(stage,out)
            self.assertEqual({f.name for f in stage.iterdir()},{f.name for f in out.iterdir()})
            with self.assertRaises(ValueError):delta.checksum_expected(img,Path(d/"missing-sums"))

if __name__=="__main__":unittest.main()
