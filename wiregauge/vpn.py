"""Official Proton VPN CLI adapter. No login, password handling, raw profiles or auto switching."""
import re, shutil, subprocess, threading
class Proton:
    def __init__(self): self.lock=threading.Lock()
    @staticmethod
    def binary():return shutil.which("protonvpn",path="/usr/bin:/bin")
    def status(self):return {"available":bool(self.binary()),"busy":self.lock.locked()}
    def connect(self,data):
        if set(data)-{"mode","country","paid"}:raise ValueError("Solicitud VPN inválida")
        mode=data.get("mode")
        if mode not in ("fastest","country"):raise ValueError("Modo inválido")
        binary=self.binary()
        if not binary:return {"error":"Instala proton-vpn-cli e inicia sesión con la CLI oficial."}
        cmd=[binary,"connect"]
        if mode=="country":
            country=data.get("country")
            if data.get("paid") is not True or not isinstance(country,str) or not re.fullmatch("[A-Z]{2}",country):
                raise ValueError("La selección de país exige un plan compatible y un código válido.")
            cmd+=["--country",country]
        elif data.get("country") is not None:raise ValueError("Modo automático no admite país")
        if not self.lock.acquire(blocking=False):return {"error":"Ya hay una operación Proton en curso."}
        try:
            p=subprocess.run(cmd,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE,
                timeout=60,check=False,text=True)
            if p.returncode:return {"error":"Proton rechazó o no completó la conexión. Comprueba la sesión, el plan y su aplicación oficial."}
            return {"ok":True,"message":"Proton completó el comando. Consulta la IP para verificar el país de salida."}
        except (OSError,subprocess.TimeoutExpired):return {"error":"Proton no respondió a tiempo o no está disponible."}
        finally:self.lock.release()
