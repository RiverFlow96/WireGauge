"""User-controlled, signed release staging. No network access until explicitly requested."""
from __future__ import annotations
import hashlib, json, os, platform, re, stat, subprocess, tempfile, threading, time
from pathlib import Path, PurePosixPath
from urllib.error import HTTPError, URLError
from urllib.parse import urlsplit
from urllib.request import Request, HTTPRedirectHandler, build_opener, ProxyHandler
from zipfile import ZipFile, BadZipFile
from . import __version__

REPO = "https://github.com/RiverFlow96/WireGauge"
LATEST = "https://api.github.com/repos/RiverFlow96/WireGauge/releases/latest"
MAX_BUNDLE = 100 * 1024 * 1024
MAX_EXPANDED = 200 * 1024 * 1024
MAX_META = 64 * 1024
REQUIRED = {"wiregauge-desktop", "wiregauge-collector", "icon.svg",
            "wiregauge/__init__.py", "wiregauge/__main__.py", "wiregauge/server.py",
            "wiregauge/static/index.html", "wiregauge/static/app.js", "wiregauge/static/style.css"}
ALLOWED = re.compile(r"(?:wiregauge/[a-z_][a-z0-9_]*\.py|wiregauge/static/[A-Za-z0-9_.-]+\.(?:css|js|html|svg|json|png|woff2)|wiregauge-desktop|wiregauge-collector|icon\.svg)\Z")

class UpdateError(Exception): pass

def version(value):
    if not isinstance(value, str) or not re.fullmatch(r"(?:0|[1-9][0-9]{0,5})\.(?:0|[1-9][0-9]{0,5})\.(?:0|[1-9][0-9]{0,5})", value):
        raise UpdateError("Versión estable inválida.")
    return tuple(map(int, value.split(".")))

def arch():
    machine = platform.machine().lower()
    if machine not in ("x86_64", "aarch64"):
        raise UpdateError("Arquitectura no compatible con el canal.")
    return machine

def config():
    return Path(os.environ.get("XDG_CONFIG_HOME", Path.home()/".config"))/"wiregauge"

def storage():
    return Path(os.environ.get("XDG_DATA_HOME", Path.home()/".local/share"))/"wiregauge-updates"

def trusted_key(path):
    try:
        info = path.lstat()
        return stat.S_ISREG(info.st_mode) and info.st_uid == os.getuid() and not info.st_mode & 0o022 and 0 < info.st_size < 8192
    except OSError:
        return False

def allowed_url(url, *, redirect=False):
    try:
        parsed = urlsplit(url)
        if parsed.scheme != "https" or parsed.port not in (None,443) or parsed.username or parsed.password or parsed.fragment:
            return False
        if parsed.hostname == "api.github.com":
            return not redirect and url == LATEST
        if parsed.hostname == "github.com":
            return parsed.path.startswith("/RiverFlow96/WireGauge/releases/download/") and not parsed.query
        return redirect and parsed.hostname in {"release-assets.githubusercontent.com", "objects.githubusercontent.com"}
    except ValueError:
        return False

class SafeRedirect(HTTPRedirectHandler):
    max_redirections = 3
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if not allowed_url(newurl, redirect=True):
            raise UpdateError("Redirección fuera del canal autorizado.")
        return super().redirect_request(req, fp, code, msg, headers, newurl)

def fetch(url, limit, dest=None):
    if not allowed_url(url):
        raise UpdateError("URL fuera del canal autorizado.")
    opener = build_opener(ProxyHandler({}), SafeRedirect())
    req = Request(url, headers={"Accept":"application/vnd.github+json" if url == LATEST else "application/octet-stream", "User-Agent":"WireGauge-Updater"})
    deadline = time.monotonic()+90
    try:
        with opener.open(req, timeout=10) as r:
            length = r.headers.get("Content-Length")
            if length is not None and (not length.isdigit() or int(length)>limit):
                raise UpdateError("Descarga demasiado grande.")
            result = bytearray()
            out = dest.open("xb") if dest else None
            try:
                count=0
                while True:
                    if time.monotonic() > deadline: raise UpdateError("Tiempo de descarga agotado.")
                    chunk=r.read(min(65536, limit-count+1))
                    if not chunk: break
                    count+=len(chunk)
                    if count>limit: raise UpdateError("Descarga demasiado grande.")
                    if out: out.write(chunk)
                    else: result.extend(chunk)
            finally:
                if out: out.close()
        return bytes(result) if dest is None else None
    except HTTPError as e:
        if e.code == 404: raise UpdateError("No hay publicación disponible en el canal de GitHub.") from None
        raise UpdateError(f"GitHub respondió HTTP {e.code}.") from None
    except (URLError, OSError, TimeoutError):
        raise UpdateError("No se pudo consultar el canal HTTPS.") from None

def urls(ver, machine):
    version(ver)
    name=f"wiregauge-linux-{machine}-{ver}"
    return [f"{REPO}/releases/download/v{ver}/{name}{suffix}" for suffix in (".json",".sig",".zip")]

def manifest(raw, ver, machine):
    try:
        m=json.loads(raw)
        if set(m)!={"schema","version","platform","sha256","size"} or type(m["schema"]) is not int or m["schema"]!=1:
            raise ValueError
        if m["version"]!=ver or m["platform"]!="linux-"+machine or not re.fullmatch(r"[a-f0-9]{64}",m["sha256"]):
            raise ValueError
        if type(m["size"]) is not int or not 0<m["size"]<=MAX_BUNDLE:
            raise ValueError
        return m
    except (TypeError,ValueError,KeyError):
        raise UpdateError("Manifiesto de actualización inválido.") from None

def verify_signature(raw_path, sig_path, key):
    if not trusted_key(key):
        raise UpdateError("Falta una clave pública de confianza instalada por separado.")
    try:
        p=subprocess.run(["/usr/bin/openssl","pkeyutl","-verify","-pubin","-inkey",str(key),"-rawin","-in",str(raw_path),"-sigfile",str(sig_path)],capture_output=True,timeout=8,check=False)
        if p.returncode != 0: raise UpdateError("Firma digital rechazada.")
    except (OSError,subprocess.TimeoutExpired): raise UpdateError("OpenSSL no disponible para verificar.") from None

def unpack(archive, dest, m):
    digest=hashlib.sha256()
    with archive.open("rb") as f:
        for block in iter(lambda:f.read(65536),b""): digest.update(block)
    if archive.stat().st_size!=m["size"] or digest.hexdigest()!=m["sha256"]:
        raise UpdateError("Tamaño o SHA-256 incorrectos.")
    try:
        with ZipFile(archive) as z:
            seen=set();expanded=0
            for info in z.infolist():
                name=info.filename
                kind=stat.S_IFMT(info.external_attr>>16)
                if not ALLOWED.fullmatch(name) or name!=str(PurePosixPath(name)) or name in seen or kind not in (0,stat.S_IFREG) or info.flag_bits&1:
                    raise UpdateError("El paquete contiene una ruta, archivo o tipo no autorizado.")
                seen.add(name);expanded+=info.file_size
                if len(seen)>128 or expanded>MAX_EXPANDED:
                    raise UpdateError("Paquete descomprimido demasiado grande.")
            if not REQUIRED<=seen: raise UpdateError("Faltan componentes de la aplicación completa.")
            dest.mkdir(mode=0o700)
            for info in z.infolist():
                path=dest/info.filename
                path.parent.mkdir(mode=0o700,parents=True,exist_ok=True)
                with z.open(info) as src,path.open("xb") as out:
                    count=0
                    for block in iter(lambda:src.read(65536),b""):
                        count+=len(block)
                        if count>info.file_size: raise UpdateError("Tamaño expandido inválido.")
                        out.write(block)
                path.chmod(0o755 if info.filename in {"wiregauge-desktop","wiregauge-collector"} else 0o644)
    except (BadZipFile,RuntimeError,OSError):
        raise UpdateError("Archivo de actualización ilegible.") from None

class Updates:
    def __init__(self, root=None, key=None, downloader=fetch):
        self.root=root if root is not None else storage()
        self.key=key if key is not None else config()/"update-public.pem"
        self.download=downloader
        self.lock=threading.Lock()
        self.result={"status":"idle","message":"Consulta manual del canal estable.","available":None}
    def status(self):
        return {**self.result,"current":__version__,"channel":REPO,"trusted_key":trusted_key(self.key)}
    def check(self):
        with self.lock:
            try:
                release=json.loads(self.download(LATEST,MAX_META))
                if release.get("draft") is not False or release.get("prerelease") is not False:
                    raise UpdateError("No es una publicación estable.")
                tag=release.get("tag_name","")
                if not isinstance(tag,str) or not tag.startswith("v"): raise UpdateError("Etiqueta de publicación inválida.")
                target=tag[1:];new=version(target)>version(__version__)
                expected=urls(target,arch())
                assets={a.get("browser_download_url") for a in release.get("assets",[]) if isinstance(a,dict) and a.get("state")=="uploaded"}
                if not new: self.result={"status":"current","message":"No hay una versión estable más reciente.","available":None}
                elif not set(expected)<=assets: self.result={"status":"unavailable","message":"La publicación no incluye un paquete completo firmado para este equipo.","available":None}
                elif not trusted_key(self.key): self.result={"status":"untrusted","message":"Hay una versión más reciente, pero falta la clave pública de confianza. Descarga bloqueada.","available":target}
                else: self.result={"status":"available","message":"Hay una actualización disponible. Se descargará solo con tu confirmación.","available":target}
            except (UpdateError,ValueError,AttributeError,TypeError) as e:
                self.result={"status":"unavailable","message":str(e) if isinstance(e,UpdateError) else "Respuesta del canal inválida.","available":None}
            return self.status()
    def stage(self,target,confirm):
        with self.lock:
            if confirm is not True or self.result.get("status")!="available" or target!=self.result.get("available"):
                raise UpdateError("Consulta la versión y confirma la descarga primero.")
            if version(target)<=version(__version__): raise UpdateError("No se permiten versiones anteriores.")
            machine=arch();meta,sig,zip_url=urls(target,machine)
            self.root.mkdir(mode=0o700,parents=True,exist_ok=True)
            info=self.root.lstat()
            if not stat.S_ISDIR(info.st_mode) or info.st_uid!=os.getuid() or info.st_mode&0o077:
                raise UpdateError("Directorio de staging no privado.")
            with tempfile.TemporaryDirectory(prefix=".staging-",dir=self.root) as tmp:
                tmp=Path(tmp);raw=tmp/"manifest.json";signature=tmp/"signature.sig";archive=tmp/"bundle.zip"
                raw.write_bytes(self.download(meta,MAX_META));signature.write_bytes(self.download(sig,4096))
                verify_signature(raw,signature,self.key)
                m=manifest(raw.read_bytes(),target,machine)
                self.download(zip_url,m["size"],archive)
                unpack(archive,tmp/"app",m)
                ready=self.root/f"v{target}"
                if ready.exists(): raise UpdateError("Ya existe un paquete preparado para esa versión.")
                release=tmp/"verified";release.mkdir(mode=0o700)
                # Preserve the signed inputs for independent re-verification before installation.
                for file in (raw,signature,archive): file.rename(release/file.name)
                (tmp/"app").rename(release/"app")
                release.rename(ready)
            self.result={"status":"staged","available":target,"message":"Paquete verificado y preparado. Todavía no se ha instalado.","stage":str(ready)}
            return self.status()

def local_status():
    """Report staged path without claiming an installed release."""
    return Updates().status()

def exchange(a,b):
    """Linux atomic directory exchange; never fall back to a non-atomic sequence."""
    import ctypes
    libc=ctypes.CDLL(None,use_errno=True)
    func=getattr(libc,"renameat2",None)
    if func is None: raise UpdateError("El sistema no dispone de intercambio atómico.")
    func.argtypes=[ctypes.c_int,ctypes.c_char_p,ctypes.c_int,ctypes.c_char_p,ctypes.c_uint]
    if func(-100,os.fsencode(a),-100,os.fsencode(b),2)!=0:
        raise UpdateError("No se pudo intercambiar la instalación de forma atómica.")

def swap_verified(target, *, root, key, dest):
    """Reverify the original signed archive and exchange only the app directory.
    Caller must hold every existing data/service lock. The old app is retained."""
    if version(target)<=version(__version__): raise UpdateError("No se permiten versiones anteriores.")
    ready=root/f"v{target}"
    if not dest.is_dir() or dest.is_symlink() or dest.stat().st_uid!=os.getuid():
        raise UpdateError("Instalación local no válida.")
    if not (dest/"wiregauge/__init__.py").is_file() or not (dest/"wiregauge-desktop").is_file():
        raise UpdateError("No es una instalación completa de WireGauge.")
    raw=ready/"manifest.json";sig=ready/"signature.sig";archive=ready/"bundle.zip"
    for file,limit in ((raw,MAX_META),(sig,4096),(archive,MAX_BUNDLE)):
        info=file.lstat()
        if not stat.S_ISREG(info.st_mode) or info.st_uid!=os.getuid() or info.st_size>limit:
            raise UpdateError("Paquete preparado inválido.")
    backup=dest.with_name(dest.name+".rollback")
    if backup.exists() or backup.is_symlink(): raise UpdateError("Ya existe una copia de rollback; consérvala fuera de esa ruta antes de actualizar otra vez.")
    # Create a private sibling on the same filesystem. Re-extract signed inputs; never trust the staged tree.
    work=Path(tempfile.mkdtemp(prefix=".wiregauge-update-",dir=dest.parent))
    try:
        for source in (raw,sig,archive):
            import shutil
            shutil.copyfile(source,work/source.name)
        verify_signature(work/raw.name,work/sig.name,key)
        m=manifest((work/raw.name).read_bytes(),target,arch())
        unpack(work/archive.name,work/"app",m)
        # Move new app to rollback location first, then exchange in a single atomic syscall.
        (work/"app").rename(backup)
        try: exchange(dest,backup)
        except BaseException:
            backup.rename(work/"app")
            raise
        return backup
    finally:
        import shutil
        shutil.rmtree(work)

def apply_or_rollback(target=None, rollback=False):
    """Run separately from GUI/service. Never stop another process or elevate privileges."""
    import fcntl
    base=Path(os.environ.get("XDG_DATA_HOME",Path.home()/".local/share"))
    dest=base/"wiregauge-app";backup=base/"wiregauge-app.rollback"
    held=[]
    # Existing legacy directories share the same history. Refuse if any service is active.
    try:
        for name in ("wiregauge","vigia","flownet"):
            data=base/name
            if not data.exists(): continue
            if data.is_symlink() or not data.is_dir() or data.stat().st_uid!=os.getuid():
                raise UpdateError("Directorio de datos no válido.")
            fd=os.open(data/"service.lock",os.O_NOFOLLOW|os.O_NONBLOCK|os.O_CREAT|os.O_RDWR,0o600)
            held.append(fd)
            info=os.fstat(fd)
            if not stat.S_ISREG(info.st_mode) or info.st_uid!=os.getuid(): raise UpdateError("Bloqueo no válido.")
            try: fcntl.flock(fd,fcntl.LOCK_EX|fcntl.LOCK_NB)
            except BlockingIOError: raise UpdateError("Cierra WireGauge y detén el servicio antes de aplicar.") from None
        if rollback:
            if not backup.is_dir() or backup.is_symlink() or backup.stat().st_uid!=os.getuid():
                raise UpdateError("No hay una instalación anterior válida.")
            exchange(dest,backup)
            return backup
        return swap_verified(target,root=storage(),key=config()/"update-public.pem",dest=dest)
    finally:
        for fd in held: os.close(fd)
