"""WireGauge CLI, Tauri native launcher and optional GTK-native window."""
from __future__ import annotations
import argparse
import fcntl
import json
import os
import signal
import subprocess
import sys
import threading
import time
import urllib.request
from pathlib import Path
from urllib.parse import urlsplit
from . import __version__
from .core import parse_trace,TraceAccounting,nethogs_command,read_counters
from .store import Store
from .server import make_server
from .monitor import Monitor
from .native import NativeCollector, collector_binary
from .capture import CaptureManager

def directory():
    base=Path(os.environ.get("XDG_DATA_HOME",Path.home()/".local/share"))
    # Reuse the previous data directory to preserve existing recordings.
    p=next((base/name for name in ("wiregauge","vigia","flownet") if (base/name).exists()),base/"wiregauge")
    p.mkdir(mode=0o700,parents=True,exist_ok=True);p.chmod(0o700)
    return p

def session():
    try:
        data=json.loads((directory()/"session.json").read_text())
        parsed=urlsplit(data["url"])
        if parsed.scheme!="http" or parsed.hostname!="127.0.0.1" or not parsed.port or parsed.username or parsed.password or parsed.query or parsed.fragment:
            return None
        with urllib.request.urlopen(data["url"]+"api/health",timeout=.7) as r:
            if (health:=json.load(r)).get("ok") and health.get("version")==__version__:return data
    except (OSError,ValueError,KeyError,TypeError,AttributeError):pass
    return None

def serve(args):
    root=directory()
    lock=open(root/"service.lock","a")
    try:fcntl.flock(lock,fcntl.LOCK_EX|fcntl.LOCK_NB)
    except BlockingIOError:raise SystemExit("WireGauge ya está ejecutándose.")
    store=Store(root/"traffic.sqlite3")
    binary=collector_binary() if args.collector=="rust" else None
    if args.collector=="rust" and binary is None: raise SystemExit("No se encontró el colector Rust. Ejecuta ./install.sh o usa serve --collector python para diagnóstico.")
    native=NativeCollector(binary) if binary else None
    server,monitor,token=make_server(store,args.port,monitor=Monitor(store,native=native))
    monitor.capture_manager=CaptureManager(monitor,root)
    url=f"http://127.0.0.1:{server.server_address[1]}/{token}/"
    metadata={"url":url,"pid":os.getpid(),"capture_token":server.capture_token}
    tmp=root/"session.tmp";tmp.write_text(json.dumps(metadata));tmp.chmod(0o600);tmp.replace(root/"session.json")
    print("WireGauge servicio listo en loopback",flush=True)
    collector=threading.Thread(target=monitor.loop,daemon=True);collector.start()
    def stop(*_):
        monitor.stop.set()
        threading.Thread(target=server.shutdown,daemon=True).start()
    signal.signal(signal.SIGTERM,stop);signal.signal(signal.SIGINT,stop)
    try:server.serve_forever(poll_interval=.25)
    finally:
        monitor.stop.set();monitor.capture_manager.stop();collector.join(timeout=5);server.server_close()
        if native: native.close()
        (root/"session.json").unlink(missing_ok=True)
        lock.close()

def ensure_service():
    data=session()
    if data:return data
    root=directory()
    log=open(root/"service.log","ab")
    subprocess.Popen([sys.executable,"-m","wiregauge","serve"],stdout=log,stderr=log,start_new_session=True)
    log.close()
    for _ in range(50):
        time.sleep(.1)
        data=session()
        if data:return data
    raise SystemExit("No se pudo iniciar WireGauge; consulta "+str(root/"service.log"))

def gtk_native(url):
    try:
        import gi
        gi.require_version("Gtk","4.0");gi.require_version("WebKit","6.0")
        from gi.repository import Gtk,WebKit
    except (ImportError,ValueError):
        return False
    app=Gtk.Application(application_id="org.flowtech.wiregauge")
    def activate(application):
        window=Gtk.ApplicationWindow(application=application,title="WireGauge")
        window.set_default_size(1280,820)
        view=WebKit.WebView()
        view.load_uri(url)
        window.set_child(view);window.present()
    app.connect("activate",activate)
    app.run([])
    return True

def desktop_binary():
    # The installer places the compiled binary next to the Python package.
    base=Path(__file__).resolve().parent.parent
    paths=[base/"wiregauge-desktop",base/"desktop/target/release/wiregauge-desktop",
           base/"desktop/target/debug/wiregauge-desktop"]
    return next((p for p in paths if p.is_file() and os.access(p,os.X_OK)),None)

def open_app(args):
    if args.gtk:
        data=ensure_service()
        if gtk_native(data["url"]): return
        raise SystemExit("GTK/WebKit nativo no disponible. Instala WireGauge con Tauri.")
    binary=desktop_binary()
    if binary is None:
        raise SystemExit("No se encontró la aplicación Tauri. Ejecuta ./install.sh para compilarla. No se abrirá ningún navegador.")
    data=ensure_service()
    env=os.environ|{"WIREGAUGE_DASHBOARD_URL":data["url"]}
    os.execve(binary,[str(binary)],env)


def post(data,route,payload):
    req=urllib.request.Request(data["url"]+route,data=json.dumps(payload).encode(),headers={"Content-Type":"application/json","X-WireGauge-Capture":data["capture_token"]})
    with urllib.request.urlopen(req,timeout=5) as r:return json.load(r)

def capture(args):
    # The app and database stay unprivileged. Elevate only the standard capture tool.
    if os.geteuid()==0: raise SystemExit("No ejecutes WireGauge con sudo; el programa solicita sudo únicamente para NetHogs.")
    data=ensure_service()
    with urllib.request.urlopen(data["url"]+"api/state",timeout=5) as r: current=json.load(r)
    interface=args.interface or current.get("app_interface")
    if not interface:raise SystemExit("Selecciona primero una interfaz")
    lock=open(directory()/("capture-"+interface.replace("/","_")+".lock"),"a") if interface in read_counters() else None
    if lock is None:raise SystemExit("Interfaz no válida")
    try:fcntl.flock(lock,fcntl.LOCK_EX|fcntl.LOCK_NB)
    except BlockingIOError:raise SystemExit("Ya hay una captura activa en esta interfaz.")
    try:cmd=nethogs_command(interface)
    except (RuntimeError,ValueError) as e:raise SystemExit(str(e))
    print("Capturando "+interface+". Ctrl+C para detener. Solo NetHogs solicita permisos.",flush=True)
    proc=subprocess.Popen(cmd,stdout=subprocess.PIPE,text=True,bufsize=1)
    accounting=TraceAccounting();rows=[];seen_refresh=False
    try:
        for line in proc.stdout:
            if line.strip().startswith("Refreshing"):
                if seen_refresh:
                    post(data,"api/ingest",{"interface":interface,"rows":accounting.update(rows)})
                rows=[];seen_refresh=True
            elif seen_refresh:
                record=parse_trace(line)
                if record:rows.append(record)
        if rows:post(data,"api/ingest",{"interface":interface,"rows":accounting.update(rows)})
    except KeyboardInterrupt:pass
    except OSError as e: print("Captura detenida: "+str(e),file=sys.stderr)
    finally:
        if proc.poll() is None:
            proc.terminate()
            try:proc.wait(timeout=4)
            except subprocess.TimeoutExpired:proc.kill();proc.wait()
        lock.close()

def main():
    p=argparse.ArgumentParser(prog="wiregauge",description="Monitor local de red para Linux")
    p.add_argument("--version",action="version",version=__version__)
    sub=p.add_subparsers(dest="action")
    s=sub.add_parser("serve",help="Colector local persistente");s.add_argument("--port",type=int,default=0);s.add_argument("--collector",choices=("rust","python"),default="rust")
    o=sub.add_parser("open",help="Abrir el panel");o.add_argument("--gtk",action="store_true",help="Ventana alternativa GTK4 (explícita, sin navegador)")
    c=sub.add_parser("capture",help="Activar captura por proceso");c.add_argument("--interface")
    sub.add_parser("status",help="Ver estado del servicio")
    u=sub.add_parser("update-apply",help="Aplicar paquete verificado con el servicio detenido");u.add_argument("version");u.add_argument("--confirm",action="store_true")
    r=sub.add_parser("update-rollback",help="Restaurar instalación anterior con el servicio detenido");r.add_argument("--confirm",action="store_true")
    args=p.parse_args()
    if os.geteuid()==0:p.error("Ejecuta WireGauge como usuario normal, no root.")
    if args.action in ("update-apply","update-rollback"):
        from .updates import apply_or_rollback,UpdateError
        if not args.confirm:p.error("Debes confirmar la operación explícitamente con --confirm.")
        try: apply_or_rollback(getattr(args,"version",None),rollback=args.action=="update-rollback")
        except (UpdateError,OSError) as e: p.error(str(e))
        print("Intercambio completado. Reinicia WireGauge; el historial no se modificó.")
    elif args.action=="serve":serve(args)
    elif args.action=="capture":capture(args)
    elif args.action=="status":
        d=session()
        if d:print("WireGauge activo. Servicio local listo.")
        else:print("WireGauge detenido.");return 1
    else:
        if not hasattr(args,"gtk"):args.gtk=False
        open_app(args)
    return 0

if __name__=="__main__":
    sys.exit(main())
