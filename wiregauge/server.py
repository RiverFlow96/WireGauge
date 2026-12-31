"""Local-only dashboard. Unpredictable URL, restricted Host and Origin, no CORS."""
from __future__ import annotations
import json
import secrets
import threading
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit,parse_qs
from .core import local_connections
from .monitor import Monitor
from .vpn import Proton
from .updates import Updates, UpdateError

STATIC=Path(__file__).parent/"static"
MAX_BODY=1_048_576

def handler_for(monitor,token):
    base="/"+token+"/"
    proton=Proton()
    updates=Updates()
    class Handler(BaseHTTPRequestHandler):
        server_version="WireGauge/0.3"
        def log_message(self,*args): pass

        def allowed(self,post=False):
            expected=f"127.0.0.1:{self.server.server_address[1]}"
            if self.headers.get("Host")!=expected:
                self.send_error(403); return False
            if not self.path.startswith(base):
                self.send_error(404);return False
            if self.headers.get("Sec-Fetch-Site") in ("cross-site","same-site"):
                self.send_error(403);return False
            if post:
                if self.headers.get("Origin") not in (None,f"http://{expected}") or self.headers.get("Content-Type","").split(";")[0]!="application/json":
                    self.send_error(403);return False
            return True

        def send(self,payload,content_type="application/json; charset=utf-8",status=200,filename=None):
            if isinstance(payload,(dict,list)): payload=json.dumps(payload,ensure_ascii=False,allow_nan=False).encode()
            if isinstance(payload,str):payload=payload.encode()
            self.send_response(status)
            self.send_header("Content-Type",content_type)
            self.send_header("Content-Length",str(len(payload)))
            self.send_header("Cache-Control","no-store")
            self.send_header("X-Content-Type-Options","nosniff")
            self.send_header("Referrer-Policy","no-referrer")
            self.send_header("X-Frame-Options","DENY")
            self.send_header("Content-Security-Policy","default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; font-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'")
            if filename: self.send_header("Content-Disposition",f'attachment; filename="{filename}"')
            self.end_headers()
            try:self.wfile.write(payload)
            except (BrokenPipeError,ConnectionResetError):pass

        def do_GET(self):
            if not self.allowed(): return
            parts=urlsplit(self.path); route=parts.path[len(base):]; q=parse_qs(parts.query)
            try:
                if route=="api/state": self.send(monitor.state())
                elif route=="api/update":self.send(updates.status())
                elif route=="api/vpn": self.send(proton.status())
                elif route=="api/health": self.send({"ok":True,"version":"0.3.2"})
                elif route=="api/connections":
                    rows,error=local_connections(); self.send({"rows":rows,"error":error})
                elif route=="api/apps":
                    period=q.get("period",["today"])[0]
                    if period not in ("today","month","all"): raise ValueError("Periodo inválido")
                    self.send(monitor.store.apps(monitor.app_interface() or "",period))
                elif route=="api/history":
                    days=min(366,max(1,int(q.get("days",["30"])[0])))
                    self.send(monitor.store.history(monitor.selected() or "",days))
                elif route=="api/export-apps":
                    period=q.get("period",["today"])[0]
                    if period not in ("today","month","all"): raise ValueError("Periodo inválido")
                    self.send(monitor.store.apps_csv(monitor.app_interface() or "",period),"text/csv; charset=utf-8",filename="wiregauge-aplicaciones.csv")
                elif route=="api/export":
                    self.send(monitor.store.csv(monitor.selected() or "",366),"text/csv; charset=utf-8",filename="wiregauge-historial.csv")
                elif route in ("","index.html","app.js","style.css","icon.svg","world.json"):
                    name=route or "index.html"
                    kind={"index.html":"text/html; charset=utf-8","app.js":"text/javascript; charset=utf-8","style.css":"text/css; charset=utf-8","icon.svg":"image/svg+xml","world.json":"application/json; charset=utf-8"}[name]
                    content=(STATIC/name).read_bytes()
                    if name=="index.html":
                        cfg=monitor.store.config()
                        # Only canonical values, never interpolate raw user-supplied text.
                        content=content.replace(b'data-startup="on"', b'data-startup="off"' if cfg["startup_animation"] is False else b'data-startup="on"')
                        content=content.replace(b'data-motion="system"',b'data-motion="reduce"' if cfg["motion"]=="reduce" else b'data-motion="system"')
                        for attr,default,allowed in (("theme","dark",("dark","light")),("accent","radar",("radar","ocean","iris","ember")),("density","comfortable",("comfortable","compact"))):
                            value=cfg[attr] if cfg[attr] in allowed else default
                            content=content.replace(f'data-{attr}="{default}"'.encode(),f'data-{attr}="{value}"'.encode())
                    self.send(content,kind)
                else:self.send_error(404)
            except (ValueError,TypeError) as e:self.send({"error":str(e)},status=400)

        def do_POST(self):
            if not self.allowed(True):return
            try:
                length=int(self.headers.get("Content-Length","0"))
                if not 0<length<=MAX_BODY: self.send({"error":"Payload inválido"},status=413);return
                self.connection.settimeout(5)
                data=json.loads(self.rfile.read(length))
                if not isinstance(data,dict):raise ValueError("Objeto requerido")
                route=urlsplit(self.path).path[len(base):]
                if route=="api/config":self.send(monitor.configure(data))
                elif route=="api/update/check":self.send(updates.check())
                elif route=="api/update/stage":self.send(updates.stage(data.get("version"),data.get("confirm")))
                elif route=="api/geo":self.send(monitor.lookup())
                elif route=="api/diagnostics":self.send(monitor.diagnostics())
                elif route=="api/vpn/connect":
                    result=proton.connect(data)
                    if result.get("ok"):
                        with monitor.lock:monitor.geo={}
                    self.send(result)
                elif route=="api/capture/start":
                    self.send(monitor.capture_manager.start() if monitor.capture_manager else {"error":"Captura de escritorio no disponible"})
                elif route=="api/capture/stop":
                    self.send(monitor.capture_manager.stop() if monitor.capture_manager else {"error":"Captura de escritorio no disponible"})
                elif route=="api/ingest":
                    # Ingest is CLI-only; a distinct secret is never exposed to the UI.
                    if self.headers.get("X-WireGauge-Capture")!=self.server.capture_token:
                        self.send_error(403);return
                    monitor.ingest(data);self.send({"ok":True})
                else:self.send_error(404)
            except (ValueError,TypeError,KeyError,AttributeError,OverflowError,UpdateError,OSError) as e:
                self.send({"error":str(e)[:300]},status=400)
    return Handler

def make_server(store,port=0,monitor=None,token=None,capture_token=None):
    token=token or secrets.token_urlsafe(32)
    monitor=monitor or Monitor(store)
    server=ThreadingHTTPServer(("127.0.0.1",port),handler_for(monitor,token))
    server.daemon_threads=True
    server.capture_token=capture_token or secrets.token_urlsafe(32)
    return server,monitor,token
