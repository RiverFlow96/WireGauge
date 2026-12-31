"""Linux counter readers and NetHogs trace accounting. No privileged code."""
from __future__ import annotations
import hashlib
import ipaddress
import json
import os
import re
import shutil
import subprocess
import time
from pathlib import Path

def run_json(args):
    try:
        p = subprocess.run(args, capture_output=True, text=True, timeout=3, check=True)
        return json.loads(p.stdout)
    except (OSError, ValueError, subprocess.SubprocessError):
        return []

def read_counters(path=Path("/proc/net/dev")):
    result = {}
    for line in path.read_text().splitlines()[2:]:
        if ":" not in line:
            continue
        name, raw = line.split(":", 1)
        parts = raw.split()
        if len(parts) < 16:
            continue
        try:
            nums = list(map(int, parts))
        except ValueError:
            continue
        if any(i < 0 for i in nums):
            continue
        result[name.strip()] = dict(rx=nums[0], tx=nums[8], rx_packets=nums[1],
                                   tx_packets=nums[9], errors=nums[2]+nums[10],
                                   dropped=nums[3]+nums[11])
    return result

def counter_delta(old, new):
    # Interface reset or disappearance is a new baseline, not a huge transfer.
    return new-old if new >= old else 0

def get_text(path, default=""):
    try:
        return path.read_text().strip()
    except (OSError, ValueError):
        return default

def interface_kind(name, sysdir, link_kind=None):
    if name == "lo": return "loopback"
    if link_kind=="dummy" or any(x in name.lower() for x in ("killintrf","leakintrf","killswitch")):return "virtual"
    if link_kind in ("tun","wireguard","ovpn","tap","ipip","sit","gre","gretap"):return "tunnel"
    if (sysdir/"wireless").exists() or name.startswith(("wl","wlan")): return "wifi"
    if name.startswith(("tun","tap","wg","proton","pvpn","ppp","tailscale","zt","vpn")): return "tunnel"
    if (sysdir/"device").exists(): return "ethernet"
    return "virtual"

def network_info(counters):
    addrs = run_json(["ip","-j","address","show"])
    links = {i.get("ifname"):i.get("linkinfo",{}).get("info_kind") for i in run_json(["ip","-j","-d","link","show"])}
    lookup = run_json(["ip","-j","route","get","1.1.1.1"]) # local route lookup only, no packets
    routes = run_json(["ip","-j","route","show","default"])
    routes6 = run_json(["ip","-j","-6","route","show","default"])
    default = next((i.get("dev") for i in sorted(routes+routes6,key=lambda x:x.get("metric",0)) if i.get("dev") in counters),None)
    by_name = {i["ifname"]:i for i in addrs if "ifname" in i}
    all_if = []
    for name, counts in counters.items():
        sysdir = Path("/sys/class/net")/name
        item = by_name.get(name,{})
        kind = interface_kind(name,sysdir,links.get(name))
        speed = get_text(sysdir/"speed")
        all_if.append(dict(name=name,kind=kind,state=get_text(sysdir/"operstate","unknown"),
            mac=get_text(sysdir/"address"),mtu=item.get("mtu"),link_mbps=int(speed) if speed.isdecimal() else None,
            addresses=[{"ip":a.get("local"),"family":a.get("family"),"prefix":a.get("prefixlen"),"scope":a.get("scope")}
                        for a in item.get("addr_info",[])],
            gateway=next((r.get("gateway") for r in routes+routes6 if r.get("dev")==name),None),
            default=name==default,**counts))
    # Avoid double counting bridges, VPN tunnels and physical interfaces.
    physical = next((i["name"] for i in all_if if i["name"]==default and i["kind"] in ("wifi","ethernet")),None)
    physical = physical or next((i["name"] for i in all_if if i["kind"] in ("wifi","ethernet") and i["state"]=="up"),None)
    default = physical or default or next((i["name"] for i in all_if if i["name"]!="lo" and i["state"] in ("up","unknown")),None)
    return {"interfaces":all_if,"recommended":default,
            "tunnels":[i["name"] for i in all_if if i["kind"]=="tunnel" and i["state"] in ("up","unknown")],
            "route_device":lookup[0].get("dev") if lookup else None,
            "dns": [l.split()[1] for l in get_text(Path("/etc/resolv.conf")).splitlines() if l.startswith("nameserver ") and len(l.split())>1]}

def application_label(value):
    """Keep executable name, never command arguments (which may contain secrets)."""
    if not isinstance(value,str) or not value.strip():return "Sin atribuir"
    if value=="Sin atribuir" or value.startswith("unknown"):return "Sin atribuir"
    words=value.replace("\0"," ").split(maxsplit=1)
    if not words:return "Sin atribuir"
    first=words[0]
    return (Path(first).name or "Sin atribuir")[:128]

def parse_trace(line):
    """NetHogs trace -v 2: executable/PID/UID tab sent bytes tab received bytes."""
    parts=line.strip().split("\t")
    if len(parts)!=3: return None
    name,pid,uid=parts[0].rsplit("/",2) if parts[0].count("/")>=2 else (parts[0],"0","0")
    # Nethogs reports unknown socket labels and PID/UID 0.
    if not pid.isdigit() or not uid.isdigit():
        name,pid,uid=parts[0],"0","0"
    try:
        tx,rx=(int(float(x)) for x in parts[1:])
        if min(rx,tx)<0: return None
    except (ValueError,OverflowError):
        return None
    app=application_label(name)
    if name.startswith("unknown") or pid=="0": app="Sin atribuir"
    return {"key":hashlib.blake2s(parts[0].encode()).hexdigest(),"app":app[:128],"pid":int(pid),"uid":int(uid),"rx":rx,"tx":tx}

class TraceAccounting:
    def __init__(self):
        self.previous={}
        self.timestamp=None

    def update(self,rows,now=None):
        now=time.monotonic() if now is None else now
        elapsed=max(0.05,now-self.timestamp) if self.timestamp is not None else 2.0
        self.timestamp=now
        grouped={}
        for row in rows:
            key=row["key"]
            old=self.previous.get(key)
            rx=(row["rx"]-old[0] if old and row["rx"]>=old[0] else row["rx"])
            tx=(row["tx"]-old[1] if old and row["tx"]>=old[1] else row["tx"])
            self.previous[key]=(row["rx"],row["tx"],now)
            g=grouped.setdefault(row["app"],dict(app=row["app"],rx=0,tx=0,pids=[]))
            g["rx"]+=rx; g["tx"]+=tx
            if row["pid"] and row["pid"] not in g["pids"]: g["pids"].append(row["pid"])
        # Keep counters for temporarily idle processes; expire very old identities.
        self.previous={k:v for k,v in self.previous.items() if now-v[2]<3600}
        return [dict(g,rx_rate=g["rx"]/elapsed,tx_rate=g["tx"]/elapsed) for g in grouped.values()]

def nethogs_command(interface):
    if not re.fullmatch(r"[A-Za-z0-9_.:@-]{1,64}",interface) or interface.startswith("-"):
        raise ValueError("Invalid interface")
    if interface not in read_counters():
        raise ValueError("Interface not present")
    executable=shutil.which("nethogs",path="/usr/sbin:/usr/bin:/sbin:/bin")
    if not executable: raise RuntimeError("Instala nethogs: sudo pacman -S nethogs")
    command=[executable,"-t","-v","2","-C","-d","2",interface]
    if os.geteuid()!=0:
        sudo=shutil.which("sudo",path="/usr/bin:/bin")
        if not sudo: raise RuntimeError("sudo no está disponible; ejecuta NetHogs con permisos apropiados")
        command=[sudo,"--"]+command
    return command

def local_connections(limit=300):
    """ss shows local sockets (including non-TCP) without payload or DNS lookups."""
    try:
        p=subprocess.run(["ss","-H","-n","-t","-u","-a","-p"],capture_output=True,text=True,timeout=3,check=True)
        rows=[]
        for line in p.stdout.splitlines()[:limit]:
            cols=line.split(None,6)
            if len(cols)<6: continue
            protocol,state,recv,send,local,peer=cols[:6]
            proc=cols[6] if len(cols)>6 else ""
            rows.append(dict(protocol=protocol,state=state,local=local,peer=peer,
                             process=", ".join(dict.fromkeys(re.findall(r'\("([^"]+)"',proc)))[:200] or "—"))
        return rows,None
    except (OSError,subprocess.SubprocessError) as e:
        return [],str(e)[:200]


def ping_gateway(gateway,iface):
    """Manual, bounded ICMP diagnostic, to the selected interface's gateway only."""
    try:
        addr=ipaddress.ip_address(gateway)
        if addr.is_unspecified or addr.is_multicast: raise ValueError("Gateway inválido")
        if not re.fullmatch(r"[A-Za-z0-9_.:@-]{1,64}",iface) or iface.startswith("-"):
            raise ValueError("Interfaz inválida")
        command=["ping","-n","-c","3","-W","1","-I",iface,str(addr)]
        proc=subprocess.run(command,capture_output=True,text=True,timeout=7,env=os.environ|{"LC_ALL":"C"})
        result=proc.stdout
        loss=re.search(r"(\d+(?:\.\d+)?)% packet loss",result)
        latency=re.search(r"= [\d.]+/([\d.]+)/[\d.]+/[\d.]+ ms",result)
        if not loss: return {"error":"No se pudo medir; comprueba que ping tenga permisos."}
        return {"gateway":str(addr),"loss_percent":float(loss.group(1)),"latency_ms":float(latency.group(1)) if latency else None,"checked":time.time()}
    except (OSError,ValueError,subprocess.SubprocessError) as e:
        return {"error":"Diagnóstico no disponible: "+str(e)[:140]}
