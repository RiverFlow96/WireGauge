"""Bounded protocol to the unprivileged Rust collector; never falls back silently."""
from pathlib import Path
import os,select,subprocess,time

FIELDS=("rx","tx","rx_packets","tx_packets","errors","dropped")
LIMIT=512*1024

def collector_binary():
    base=Path(__file__).resolve().parent.parent
    return next((p for p in (base/"wiregauge-collector",base/"native/target/release/wiregauge-collector",
                base/"native/target/debug/wiregauge-collector") if p.is_file() and os.access(p,os.X_OK)),None)

def decode_sample(raw):
    lines=raw.decode("ascii").splitlines()
    if len(lines)<2 or lines[-1]!="END":raise ValueError("Respuesta incompleta del colector")
    prefix,ns=lines[0].split("\t")
    elapsed=int(ns)/1e9
    if prefix!="WG1" or not 0<=elapsed<86400*365:raise ValueError("Versión o tiempo del colector inválidos")
    current={}; records=[]
    for line in lines[1:-1]:
        parts=line.split("\t")
        if len(parts)!=9:raise ValueError("Registro inválido")
        name=bytes.fromhex(parts[0]).decode("utf-8")
        if not 0<len(name.encode())<=64 or "/" in name or name in current:raise ValueError("Interfaz inválida")
        counts=list(map(int,parts[1:7]))
        if any(not 0<=v<2**64 for v in counts):raise ValueError("Contador inválido")
        current[name]=dict(zip(FIELDS,counts))
        if parts[7:]==["-","-"]:continue
        rx,tx=map(int,parts[7:])
        if elapsed<=0 or not 0<=rx<=counts[0] or not 0<=tx<=counts[1]:raise ValueError("Delta inválido")
        # SQLite INTEGER is signed; reject rather than wrap corrupt/oversized input.
        if max(rx,tx)>=2**63:raise ValueError("Delta fuera de rango")
        records.append((name,rx,tx))
    return current,records,elapsed

class NativeCollector:
    def __init__(self,binary):
        self.binary=Path(binary);self.process=None
    def sample(self):
        try:
            if self.process is None or self.process.poll() is not None:
                self.close()
                self.process=subprocess.Popen([str(self.binary)],stdin=subprocess.PIPE,stdout=subprocess.PIPE,bufsize=0)
            self.process.stdin.write(b"sample\n")
            deadline=time.monotonic()+2
            chunks=bytearray()
            fd=self.process.stdout.fileno()
            while not chunks.endswith(b"END\n"):
                remaining=deadline-time.monotonic()
                if remaining<=0 or not select.select([fd],[],[],remaining)[0]:raise OSError("Colector Rust sin respuesta")
                block=os.read(fd,16384)
                if not block:raise OSError("Colector Rust detenido")
                chunks.extend(block)
                if len(chunks)>LIMIT:raise ValueError("Respuesta del colector demasiado grande")
            return decode_sample(chunks)
        except (OSError,ValueError,OverflowError):
            self.close()
            raise
    def close(self):
        p=self.process;self.process=None
        if p is None:return
        if p.stdin:p.stdin.close()
        try:p.wait(timeout=.2)
        except subprocess.TimeoutExpired:
            p.terminate()
            try:p.wait(timeout=.5)
            except subprocess.TimeoutExpired:p.kill();p.wait()
        if p.stdout:p.stdout.close()
