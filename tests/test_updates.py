import hashlib,json,os,stat,subprocess,tempfile,unittest
from pathlib import Path
from unittest.mock import patch
from zipfile import ZipFile,ZipInfo
from wiregauge.updates import *
from wiregauge import __version__

class UpdateTests(unittest.TestCase):
 def setUp(self):
    self.tmp=tempfile.TemporaryDirectory();self.root=Path(self.tmp.name);self.key=self.root/"public.pem";self.private=self.root/"private.pem"
    subprocess.run(["openssl","genpkey","-algorithm","ED25519","-out",str(self.private)],check=True,capture_output=True)
    subprocess.run(["openssl","pkey","-in",str(self.private),"-pubout","-out",str(self.key)],check=True,capture_output=True)
    self.version=".".join(map(str,(*version(__version__)[:2],version(__version__)[2]+1)));self.names=urls(self.version,arch())
    self.archive=self.root/"bundle.zip"
    with ZipFile(self.archive,"w") as z:
        for f in REQUIRED:z.writestr(f,"new")
    self.m={"schema":1,"version":self.version,"platform":"linux-"+arch(),"size":self.archive.stat().st_size,"sha256":hashlib.sha256(self.archive.read_bytes()).hexdigest()}
    self.raw=self.root/"manifest.json";self.raw.write_text(json.dumps(self.m))
    self.signature=self.root/"signature.sig"
    subprocess.run(["openssl","pkeyutl","-sign","-inkey",str(self.private),"-rawin","-in",str(self.raw),"-out",str(self.signature)],check=True)
    self.calls=[]
 def tearDown(self): self.tmp.cleanup()
 def download(self,url,limit,dest=None):
    self.calls.append(url)
    if url==LATEST:return json.dumps({"tag_name":"v"+self.version,"draft":False,"prerelease":False,"assets":[{"state":"uploaded","browser_download_url":u} for u in self.names]}).encode()
    path=dict(zip(self.names,[self.raw,self.signature,self.archive]))[url]
    if dest:dest.write_bytes(path.read_bytes())
    else:return path.read_bytes()
 def updater(self,key=None):return Updates(self.root/"stage",key or self.key,self.download)
 def test_untrusted_no_download(self):
    u=self.updater(self.root/"missing");self.assertEqual(u.check()["status"],"untrusted")
    with self.assertRaises(UpdateError):u.stage(self.version,True)
    self.assertEqual(self.calls,[LATEST])
 def test_confirmation_stage_swap_rollback_preserves_data(self):
    u=self.updater();self.assertEqual(u.check()["status"],"available")
    with self.assertRaises(UpdateError):u.stage(self.version,False)
    self.assertEqual(u.stage(self.version,True)["status"],"staged")
    old=self.root/"wiregauge-app";(old/"wiregauge").mkdir(parents=True);(old/"wiregauge/__init__.py").write_text("old");(old/"wiregauge-desktop").write_text("old")
    history=self.root/"traffic.sqlite3";history.write_text("history")
    backup=swap_verified(self.version,root=u.root,key=self.key,dest=old)
    self.assertEqual((old/"wiregauge/__init__.py").read_text(),"new");self.assertEqual((backup/"wiregauge/__init__.py").read_text(),"old")
    exchange(old,backup);self.assertEqual((old/"wiregauge/__init__.py").read_text(),"old")
    self.assertEqual(history.read_text(),"history")
 def test_bad_signature_blocks_bundle(self):
    u=self.updater();u.check();self.raw.write_text("{}")
    with self.assertRaisesRegex(UpdateError,"Firma"):u.stage(self.version,True)
    self.assertNotIn(self.names[2],self.calls)
 def test_hash_rejection(self):
    self.archive.write_bytes(b"tamper")
    with self.assertRaisesRegex(UpdateError,"SHA"):unpack(self.archive,self.root/"app",self.m)
 def test_zip_rejects_traversal_symlink_duplicate(self):
    for index,item in enumerate(["../outside","wiregauge/static/evil.svg","wiregauge/__init__.py"]):
        with ZipFile(self.archive,"w") as z:
            for f in REQUIRED:z.writestr(f,"new")
            info=ZipInfo(item)
            if index==1: info.create_system=3;info.external_attr=(stat.S_IFLNK|0o777)<<16
            z.writestr(info,"bad")
        m={**self.m,"sha256":hashlib.sha256(self.archive.read_bytes()).hexdigest(),"size":self.archive.stat().st_size}
        with self.assertRaises(UpdateError):unpack(self.archive,self.root/"app",m)
 def test_url_and_version(self):
    for url in ("http://github.com/RiverFlow96/WireGauge/releases/download/v1/a.zip","https://evil.test/x","https://github.com.evil.test/x","https://github.com/else/repo/releases/download/v1/x"):
        self.assertFalse(allowed_url(url))
    for v in ("01.0.0","v1.2.3","1.2.3-dev","1.2","1.2.3/../../"):
        with self.assertRaises(UpdateError):version(v)
 def test_manifest_wrong_arch_and_excess_size(self):
    for m in ({**self.m,"platform":"bad"},{**self.m,"size":MAX_BUNDLE+1}):
        with self.assertRaises(UpdateError):manifest(json.dumps(m).encode(),self.version,arch())
 def test_missing_release(self):
    def fail(*a,**kw):raise UpdateError("No hay publicación disponible")
    u=Updates(self.root/"stage",self.key,fail);self.assertEqual(u.check()["status"],"unavailable")
 def test_apply_refuses_active_legacy_lock(self):
    import fcntl
    data=self.root/"flownet";data.mkdir()
    with (data/"service.lock").open("w") as lock:
        fcntl.flock(lock,fcntl.LOCK_EX|fcntl.LOCK_NB)
        with patch.dict(os.environ,{"XDG_DATA_HOME":str(self.root)}):
            with self.assertRaisesRegex(UpdateError,"servicio"):apply_or_rollback(self.version)
 def test_exchange_failure_keeps_original(self):
    u=self.updater();u.check();u.stage(self.version,True)
    old=self.root/"wiregauge-app";(old/"wiregauge").mkdir(parents=True);(old/"wiregauge/__init__.py").write_text("old");(old/"wiregauge-desktop").write_text("old")
    with patch("wiregauge.updates.exchange",side_effect=UpdateError("fixture")):
        with self.assertRaises(UpdateError):swap_verified(self.version,root=u.root,key=self.key,dest=old)
    self.assertEqual((old/"wiregauge/__init__.py").read_text(),"old")
    self.assertFalse(old.with_name(old.name+".rollback").exists())
