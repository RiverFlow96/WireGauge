"""Durable interface and process accounting; SQLite lives only on this machine."""
from __future__ import annotations
import csv
import datetime as dt
import io
import json
import sqlite3
import threading
import time
from pathlib import Path
from .core import application_label

class Store:
    def __init__(self,path):
        self.lock=threading.RLock()
        self.path=Path(path); self.path.parent.mkdir(parents=True,exist_ok=True,mode=0o700)
        self.db=sqlite3.connect(self.path,check_same_thread=False)
        self.path.chmod(0o600)
        self.db.create_function("application_label",1,application_label,deterministic=True)
        self.db.execute("PRAGMA journal_mode=WAL")
        self.db.execute("PRAGMA busy_timeout=3000")
        self.db.executescript("""
        CREATE TABLE IF NOT EXISTS traffic (day TEXT, iface TEXT, rx INTEGER NOT NULL, tx INTEGER NOT NULL, PRIMARY KEY(day,iface));
        CREATE TABLE IF NOT EXISTS minute (ts INTEGER, iface TEXT, rx INTEGER NOT NULL, tx INTEGER NOT NULL, PRIMARY KEY(ts,iface));
        CREATE TABLE IF NOT EXISTS apps (day TEXT, iface TEXT, app TEXT, rx INTEGER NOT NULL, tx INTEGER NOT NULL, PRIMARY KEY(day,iface,app));
        CREATE TABLE IF NOT EXISTS config (key TEXT PRIMARY KEY, value TEXT NOT NULL);
        """)
        self.db.commit()

    @staticmethod
    def day(now=None):
        return dt.datetime.fromtimestamp(time.time() if now is None else now).date().isoformat()

    def add_traffic(self, records,now=None):
        now=time.time() if now is None else now
        day=self.day(now); minute=int(now//60)*60
        with self.lock,self.db:
            for iface,rx,tx in records:
                self.db.execute("INSERT INTO traffic VALUES(?,?,?,?) ON CONFLICT(day,iface) DO UPDATE SET rx=rx+excluded.rx, tx=tx+excluded.tx",(day,iface,rx,tx))
                self.db.execute("INSERT INTO minute VALUES(?,?,?,?) ON CONFLICT(ts,iface) DO UPDATE SET rx=rx+excluded.rx, tx=tx+excluded.tx",(minute,iface,rx,tx))

    def add_apps(self,iface,rows,now=None):
        with self.lock,self.db:
            self.db.executemany("INSERT INTO apps VALUES(?,?,?,?,?) ON CONFLICT(day,iface,app) DO UPDATE SET rx=rx+excluded.rx, tx=tx+excluded.tx",
                [(self.day(now),iface,application_label(r["app"]),r["rx"],r["tx"]) for r in rows])

    def prune(self,now=None):
        now=time.time() if now is None else now
        with self.lock,self.db:
            self.db.execute("DELETE FROM minute WHERE ts<?",(int(now-30*86400),))
            self.db.execute("DELETE FROM traffic WHERE day<?",(self.day(now-366*86400),))
            self.db.execute("DELETE FROM apps WHERE day<?",(self.day(now-366*86400),))

    def history(self,iface,days=30,now=None):
        now=time.time() if now is None else now
        days=max(1,min(int(days),366))
        first=dt.date.fromisoformat(self.day(now))-dt.timedelta(days=days-1)
        with self.lock:
            data={row[0]:row[1:] for row in self.db.execute("SELECT day,rx,tx FROM traffic WHERE iface=? AND day>=? ORDER BY day",(iface,first.isoformat()))}
        result=[]
        for i in range(days):
            date=(first+dt.timedelta(days=i)).isoformat()
            rx,tx=data.get(date,(0,0))
            result.append(dict(day=date,rx=rx,tx=tx,observed=date in data))
        return result

    def minutes(self,iface,hours=1,now=None):
        now=time.time() if now is None else now
        end=int(now//60)*60
        start=end-max(1,min(hours,24))*3600+60
        with self.lock:
            data={r[0]:r[1:] for r in self.db.execute("SELECT ts,rx,tx FROM minute WHERE iface=? AND ts>=? AND ts<=?",(iface,start,end))}
        return [dict(ts=t,rx=data.get(t,(0,0))[0],tx=data.get(t,(0,0))[1],observed=t in data) for t in range(start,end+1,60)]

    def totals(self,iface,now=None):
        day=self.day(now)
        with self.lock:
            today=self.db.execute("SELECT COALESCE(SUM(rx),0),COALESCE(SUM(tx),0) FROM traffic WHERE iface=? AND day=?",(iface,day)).fetchone()
            month=self.db.execute("SELECT COALESCE(SUM(rx),0),COALESCE(SUM(tx),0) FROM traffic WHERE iface=? AND day LIKE ?",(iface,day[:7]+"%")).fetchone()
            total=self.db.execute("SELECT COALESCE(SUM(rx),0),COALESCE(SUM(tx),0) FROM traffic WHERE iface=?",(iface,)).fetchone()
        return dict(today=dict(rx=today[0],tx=today[1]),month=dict(rx=month[0],tx=month[1]),total=dict(rx=total[0],tx=total[1]))

    def apps(self,iface,period="today",now=None):
        day=self.day(now)
        condition={"today":"day=?","month":"day LIKE ?","all":"day<=?"}[period]
        param=day[:7]+"%" if period=="month" else day
        with self.lock:
            return [dict(app=r[0],rx=r[1],tx=r[2]) for r in self.db.execute(
                f"SELECT application_label(app) AS label,SUM(rx),SUM(tx) FROM apps WHERE iface=? AND {condition} GROUP BY label ORDER BY SUM(rx)+SUM(tx) DESC LIMIT 500",(iface,param))]

    def config(self):
        defaults={"interface":"auto","budget_gb":0,"warning":80,"theme":"dark","units":"bits","startup_animation":True,"motion":"system","accent":"radar","density":"comfortable","live_range":120}
        with self.lock:
            for k,v in self.db.execute("SELECT key,value FROM config"):
                if k in defaults:
                    try: defaults[k]=json.loads(v)
                    except ValueError: pass
        return defaults

    def save_config(self,config):
        with self.lock,self.db:
            self.db.executemany("INSERT INTO config VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[(k,json.dumps(v)) for k,v in config.items()])

    def apps_csv(self,iface,period="today"):
        out=io.StringIO(); w=csv.writer(out)
        w.writerow(["application","interface","rx_bytes","tx_bytes","period"])
        for r in self.apps(iface,period):
            name=r["app"]
            if name.startswith(("=","+","-","@","\t","\r")): name="'"+name
            w.writerow([name,iface,r["rx"],r["tx"],period])
        return out.getvalue()

    def csv(self,iface,days=30):
        out=io.StringIO(); w=csv.writer(out)
        w.writerow(["date","interface","rx_bytes","tx_bytes","observed"])
        for r in self.history(iface,days): w.writerow([r["day"],iface,r["rx"],r["tx"],r["observed"]])
        return out.getvalue()
