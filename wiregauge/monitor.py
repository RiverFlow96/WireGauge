from __future__ import annotations
import copy
import ipaddress
import json
import math
import sqlite3
import threading
import time
import urllib.error
import urllib.request
from collections import deque
from .capture import attribution_interface
from .core import application_label,read_counters,counter_delta,network_info,local_connections,ping_gateway

class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self,*args,**kwargs):
        return None

class Monitor:
    def __init__(self,store,counters=read_counters,info=network_info,native=None):
        self.store=store; self.counters=counters; self.info=info; self.native=native; self.capture_manager=None
        self.lock=threading.RLock(); self.stop=threading.Event()
        self.previous={}; self.prev_time=None; self.net={}; self.last_info=0
        self.current={}; self.series={}; self.capture={}; self.geo={}
        self.last_prune=0; self.started=time.time(); self.last_sample=None; self.error=None

    def sample(self,wall=None,now=None):
        wall=time.time() if wall is None else wall
        now=time.monotonic() if now is None else now
        if self.native:
            current,records,elapsed=self.native.sample()
        else:
            current=self.counters()
            elapsed=now-self.prev_time if self.prev_time is not None else None
            records=[]
            if elapsed is not None and elapsed>0:
                for name,raw in current.items():
                    old=self.previous.get(name)
                    if old is not None:
                        records.append((name,counter_delta(old["rx"],raw["rx"]),counter_delta(old["tx"],raw["tx"])))
        with self.lock:
            self.store.add_traffic(records,wall)
            if elapsed and elapsed>0:
                for name,rx,tx in records:
                    rates={"ts":wall,"rx":rx/elapsed,"tx":tx/elapsed}
                    self.series.setdefault(name,deque(maxlen=120)).append(rates)
            # Removed interfaces and first samples must not display stale rates.
            if self.native:
                for name in set(self.series)-{r[0] for r in records}:
                    self.series.pop(name,None)
            else:
                for name in set(self.series)-set(current):
                    self.series.pop(name,None)
            self.previous=current; self.prev_time=now; self.current=current
            if now-self.last_info>10 or not self.net or set(current)!=set(i["name"] for i in self.net["interfaces"]):
                self.net=self.info(current); self.last_info=now
            if wall-self.last_prune>86400: self.store.prune(wall); self.last_prune=wall
            self.last_sample=wall; self.error=None
            if self.capture_manager:self.capture_manager.reconcile(self.app_interface())

    def loop(self):
        while not self.stop.is_set():
            try:self.sample()
            except (OSError,ValueError,sqlite3.Error) as e:
                with self.lock: self.error=str(e)[:300]
            self.stop.wait(1)

    def selected(self):
        c=self.store.config()["interface"]
        return c if c!="auto" else self.net.get("recommended")

    def app_interface(self):
        return attribution_interface(self.selected(),self.net)

    def state(self):
        with self.lock:
            cfg=self.store.config(); iface=self.selected(); rates=list(self.series.get(iface,[]))
            totals=self.store.totals(iface or "")
            app_iface=self.app_interface()
            capture=self.capture.get(app_iface,{})
            active=bool(capture and time.monotonic()-capture["at"]<8)
            apps=self.store.apps(app_iface or "")
            budget=cfg["budget_gb"]*1_000_000_000
            for row in self.net.get("interfaces",[]):
                if row["name"] in self.current: row.update(self.current[row["name"]])
            return dict(version="0.4.0",collector="rust" if self.native else "python",started=self.started,now=time.time(),error=self.error or ("Colector sin muestras recientes" if self.last_sample is not None and time.time()-self.last_sample>8 else None),config=cfg,selected=iface,
                **copy.deepcopy(self.net),live=rates[-1] if rates else {"rx":0,"tx":0,"ts":None},series=rates,
                totals=totals,history=self.store.history(iface or "",30),minutes=self.store.minutes(iface or "",1),
                apps=apps,app_interface=app_iface,capture_control=self.capture_manager.state() if self.capture_manager else {"available":False,"phase":"idle"},capture={"active":active,"interface":app_iface,"last":capture.get("wall"),
                "live":capture.get("rows",[]) if active else []},geo=copy.deepcopy(self.geo),
                budget_percent=(totals["month"]["rx"]+totals["month"]["tx"])/budget*100 if budget else None)

    def ingest(self,data):
        iface=data.get("interface")
        if iface not in self.current: raise ValueError("Interfaz no disponible")
        rows=data.get("rows")
        if not isinstance(rows,list) or len(rows)>2000: raise ValueError("Lista inválida")
        clean=[]
        for r in rows:
            if not isinstance(r,dict) or not isinstance(r.get("app"),str): raise ValueError("Proceso inválido")
            app=application_label(r["app"])
            vals=[r.get(k) for k in ("rx","tx","rx_rate","tx_rate")]
            if any(not isinstance(v,(int,float)) or isinstance(v,bool) or not math.isfinite(v) or not 0<=v<=10**15 for v in vals): raise ValueError("Contador inválido")
            clean.append(dict(app=app,rx=int(vals[0]),tx=int(vals[1]),rx_rate=vals[2],tx_rate=vals[3],
                              pids=[p for p in r.get("pids",[])[:50] if type(p)==int and p>0]))
        with self.lock:
            self.store.add_apps(iface,clean)
            self.capture[iface]={"rows":clean,"at":time.monotonic(),"wall":time.time()}

    def configure(self,config):
        old=self.store.config(); allowed=set(old)
        if not isinstance(config,dict) or set(config)-allowed: raise ValueError("Configuración inválida")
        merged=old|config
        if merged["interface"]!="auto" and merged["interface"] not in self.current: raise ValueError("Interfaz no disponible")
        for k,lo,hi in (("budget_gb",0,1000000),("warning",1,100)):
            v=merged[k]
            if type(v) not in (float,int) or not math.isfinite(v) or not lo<=v<=hi: raise ValueError("Límite inválido")
        if merged["theme"] not in ("dark","light") or merged["units"] not in ("bits","bytes"): raise ValueError("Preferencia inválida")
        if type(merged["startup_animation"]) is not bool or merged["motion"] not in ("system","reduce"): raise ValueError("Preferencia de movimiento inválida")
        if merged["accent"] not in ("radar","ocean","iris","ember") or merged["density"] not in ("comfortable","compact") or type(merged["live_range"]) is not int or merged["live_range"] not in (30,60,120): raise ValueError("Preferencia visual inválida")
        self.store.save_config(merged)
        return merged

    def diagnostics(self):
        with self.lock:
            iface=self.selected()
            row=next((i for i in self.net.get("interfaces",[]) if i["name"]==iface),{})
            gateway=row.get("gateway")
        if not gateway: return {"error":"La interfaz seleccionada no tiene gateway detectado."}
        return ping_gateway(gateway,iface)

    def lookup(self):
        # External lookup is manual, fixed host, no local metadata included.
        with self.lock:
            if self.geo.get("checked") and time.time()-self.geo["checked"]<60: return self.geo
        try:
            req=urllib.request.Request("https://ipwho.is/?fields=success,ip,country,country_code,city,connection",headers={"User-Agent":"WireGauge/0.3"})
            with urllib.request.build_opener(NoRedirect).open(req,timeout=7) as response:
                if response.geturl().split("/")[2]!="ipwho.is": raise ValueError("Redirección inesperada")
                data=json.loads(response.read(65536))
            if not data.get("success"): raise ValueError("Proveedor no disponible")
            ip=ipaddress.ip_address(data["ip"])
            if not ip.is_global: raise ValueError("Dirección pública no válida")
            result=dict(ip=str(ip),country=str(data.get("country",""))[:80],code=str(data.get("country_code",""))[:2],
                        city=str(data.get("city",""))[:80],isp=str(data.get("connection",{}).get("isp",""))[:180],checked=time.time())
        except (OSError,ValueError,KeyError,AttributeError) as e:
            result={"error":"Consulta no disponible: "+str(e)[:160],"checked":time.time()}
        with self.lock: self.geo=result
        return result
