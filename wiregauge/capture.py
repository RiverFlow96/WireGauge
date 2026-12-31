"""User-session controller. Polkit elevates only a fixed, root-owned capture helper."""
import fcntl,os,shutil,stat,subprocess,threading
from pathlib import Path
from .core import parse_trace,TraceAccounting
HELPER=Path("/usr/local/libexec/wiregauge-capture")

def helper_available():
    try:
        st=HELPER.stat()
        return bool(shutil.which("pkexec",path="/usr/bin:/bin") and HELPER.is_file() and st.st_uid==0
                    and not st.st_mode & (stat.S_IWGRP|stat.S_IWOTH) and os.access(HELPER,os.X_OK))
    except OSError:return False

def attribution_interface(selected,net):
    active=[x for x in net.get("tunnels",[]) if not any(y in x.lower() for y in ("killintrf","leakintrf","killswitch"))]
    if selected in active:return selected
    route=net.get("route_device")
    if route in active:return route
    if len(active)==1:return active[0]
    if len(active)>1:return None
    return selected

class CaptureManager:
    def __init__(self,monitor,directory):
        self.monitor=monitor;self.directory=Path(directory);self.lock=threading.RLock()
        self.process=None;self.interface=None;self.phase="idle";self.message=""
    def state(self):
        with self.lock:return {"available":helper_available(),"phase":self.phase,"interface":self.interface,"message":self.message}
    def start(self):
        iface=self.monitor.app_interface()
        if not iface:raise ValueError("Selecciona un túnel de forma explícita; hay varios activos o no hay interfaz.")
        if not helper_available():raise ValueError("Instala el componente de captura con ./install.sh --capture-support y un agente Polkit.")
        with self.lock:
            if self.process is not None:raise ValueError("Ya existe una captura de escritorio.")
            lock=open(self.directory/("capture-"+iface.replace("/","_")+".lock"),"a")
            try:
                fcntl.flock(lock,fcntl.LOCK_EX|fcntl.LOCK_NB)
                # pkexec standalone graphical auth; do not fall back to password input.
                p=subprocess.Popen(["/usr/bin/pkexec","--disable-internal-agent",str(HELPER),iface],
                    stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True,bufsize=1)
            except (OSError,BlockingIOError):
                lock.close();raise ValueError("No se pudo iniciar: comprueba Polkit o cierra la captura existente.")
            self.process=p;self.interface=iface;self.phase="starting";self.message="Autoriza la captura en el diálogo del sistema."
            threading.Thread(target=self._read,args=(p,iface,lock),daemon=True).start()
            return self.state()
    def _read(self,p,iface,lock):
        accounting=TraceAccounting();rows=[];seen=False
        try:
            for line in p.stdout:
                if line.strip().startswith("Refreshing"):
                    with self.lock:
                        if self.phase=="stopping":break
                        self.phase="active";self.message=""
                    if seen:self.monitor.ingest({"interface":iface,"rows":accounting.update(rows)})
                    seen=True;rows=[]
                elif seen:
                    r=parse_trace(line)
                    if r:rows.append(r)
            if rows and self.phase!="stopping":self.monitor.ingest({"interface":iface,"rows":accounting.update(rows)})
        except (OSError,ValueError):pass
        finally:
            try:
                if not p.stdin.closed:p.stdin.close()
                p.wait(timeout=4)
            except (OSError,subprocess.TimeoutExpired):pass
            p.stdout.close();lock.close()
            with self.monitor.lock:self.monitor.capture.pop(iface,None)
            with self.lock:
                if self.phase=="stopping":self.phase="idle"
                else:self.phase="error";self.message="Captura finalizada o autorización denegada. Comprueba NetHogs y el agente Polkit."
                self.process=None;self.interface=None
    def stop(self,reason="Captura detenida."):
        with self.lock:
            if self.process:
                self.phase="stopping";self.message=reason
                try:self.process.stdin.close()
                except OSError:pass
            return self.state()
    def reconcile(self,target):
        with self.lock:
            if self.process and self.interface!=target and self.phase!="stopping":
                self.stop("La ruta cambió. Inicia la captura de nuevo en la interfaz correcta.")
