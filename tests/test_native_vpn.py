import io,json,os,subprocess,tempfile,threading,time,unittest
from pathlib import Path
from unittest.mock import patch,Mock
from wiregauge.native import decode_sample,NativeCollector,collector_binary
from wiregauge.capture import attribution_interface,CaptureManager
from wiregauge.vpn import Proton
from wiregauge.monitor import Monitor
from wiregauge.store import Store

def counter(rx=100,tx=200):return dict(rx=rx,tx=tx,rx_packets=1,tx_packets=2,errors=0,dropped=0)

class NativeTests(unittest.TestCase):
    def test_protocol(self):
        data=b"WG1\t2000000000\n65746830\t100\t200\t1\t2\t0\t0\t20\t40\nEND\n"
        c,r,e=decode_sample(data)
        self.assertEqual(c,{"eth0":counter()});self.assertEqual(r,[("eth0",20,40)]);self.assertEqual(e,2)
    def test_invalid_protocol(self):
        for data in [b"WG2\t0\nEND\n",b"WG1\t0\n65746830\t1\t1\t1\t1\t0\t0\t1\t1\nEND\n",b"WG1\t1\n"]:
            with self.assertRaises(ValueError):decode_sample(data)
    def test_live_binary_restart_baseline(self):
        binary=collector_binary()
        if not binary:self.skipTest("Build native collector first")
        native=NativeCollector(binary)
        try:
            first,records,elapsed=native.sample()
            self.assertIn("lo",first);self.assertEqual(records,[]);self.assertEqual(elapsed,0)
            second,records,elapsed=native.sample();self.assertGreater(elapsed,0)
            self.assertTrue(set(r[0] for r in records)<=set(second))
            native.close();_,new,elapsed=native.sample();self.assertEqual(new,[]);self.assertEqual(elapsed,0)
        finally:native.close()
    def test_native_monitor_db(self):
        with tempfile.TemporaryDirectory() as tmp:
            store=Store(Path(tmp)/"traffic.sqlite3")
            native=Mock();native.sample.side_effect=[({"eth0":counter()},[],0),({"eth0":counter(120,240)},[("eth0",20,40)],2)]
            m=Monitor(store,native=native,info=lambda c:dict(interfaces=[dict(name="eth0",kind="ethernet")],recommended="eth0",tunnels=[],dns=[]))
            m.sample(now=100);m.sample(now=102);s=m.state()
            self.assertEqual(s["collector"],"rust");self.assertEqual(s["live"]["rx"],10)
            self.assertEqual(s["totals"]["today"]["tx"],40);store.db.close()

class VPNTests(unittest.TestCase):
    def test_separate_vpn(self):
        self.assertEqual(attribution_interface("wlan0",{"tunnels":["tun0"],"route_device":"tun0"}),"tun0")
        self.assertEqual(attribution_interface("wlan0",{"tunnels":["wg0","tun0"],"route_device":"wg0"}),"wg0")
        self.assertEqual(attribution_interface("wlan0",{"tunnels":["pvpnkillintrf","tun0"]}),"tun0")
        self.assertIsNone(attribution_interface("wlan0",{"tunnels":["wg0","tun0"]}))
        self.assertEqual(attribution_interface("wlan0",{"tunnels":[]}),"wlan0")
    def test_history_separate(self):
        with tempfile.TemporaryDirectory() as tmp:
            s=Store(Path(tmp)/"traffic.sqlite3")
            raw={"wlan0":counter(),"tun0":counter()}
            m=Monitor(s,counters=lambda:raw,info=lambda c:dict(interfaces=[dict(name=i,kind="ethernet" if i=="wlan0" else "tunnel") for i in c],recommended="wlan0",tunnels=["tun0"],route_device="tun0",dns=[]))
            m.sample(now=100)
            s.add_apps("wlan0",[dict(app="mm-proton-service",rx=500,tx=200)])
            s.add_apps("tun0",[dict(app="firefox",rx=200,tx=100)])
            data=m.state();self.assertEqual(data["selected"],"wlan0");self.assertEqual(data["app_interface"],"tun0")
            self.assertEqual([r["app"] for r in data["apps"]],["firefox"]);s.db.close()
    def test_official_cli_exact_arguments(self):
        p=Proton()
        with patch.object(p,"binary",return_value="/usr/bin/protonvpn"),patch("wiregauge.vpn.subprocess.run",return_value=Mock(returncode=0)) as run:
            self.assertTrue(p.connect({"mode":"country","country":"US","paid":True})["ok"])
            self.assertEqual(run.call_args.args[0],["/usr/bin/protonvpn","connect","--country","US"])
            self.assertTrue(p.connect({"mode":"fastest"})["ok"]);self.assertEqual(run.call_args.args[0],["/usr/bin/protonvpn","connect"])
            for d in [{"mode":"country","country":"US","paid":False},{"mode":"country","country":"--bad","paid":True},{"mode":"disconnect"},{"mode":"fastest","password":"x"}]:
                with self.assertRaises(ValueError):p.connect(d)
            self.assertEqual(run.call_count,2)
    def test_rejected_cli(self):
        p=Proton()
        with patch.object(p,"binary",return_value="/usr/bin/protonvpn"),patch("wiregauge.vpn.subprocess.run",return_value=Mock(returncode=1)):
            self.assertIn("error",p.connect({"mode":"fastest"}))
    def test_map_offline(self):
        data=json.loads((Path(__file__).parents[1]/"wiregauge/static/world.json").read_text())
        codes={x["code"] for x in data};self.assertGreater(len(codes),150)
        self.assertTrue({"CU","US","DE","NL","SG","JP"}<=codes)
        from tools.map_anchors import inside
        self.assertEqual(len(codes),len(data))
        for x in data:
            self.assertTrue(x.get("path") or x.get("point"))
            a,b=x["anchor"]
            self.assertTrue(0<=a<=900 and 0<=b<=375,x["code"])
            if x.get("path"):self.assertTrue(inside(x["path"],x["anchor"]),x["code"])
            else:self.assertEqual(x["anchor"],x["point"])

class CaptureTests(unittest.TestCase):
    def test_desktop_capture_without_terminal(self):
        # Real unprivileged stand-in emits the NetHogs protocol, exits on pipe EOF.
        import sys
        with tempfile.TemporaryDirectory() as tmp:
            m=Mock();m.app_interface.return_value="tun0";m.lock=threading.RLock();m.capture={}
            c=CaptureManager(m,tmp)
            fake=subprocess.Popen([sys.executable,"-u","-c","import sys,time;print('Refreshing:');print('/usr/bin/firefox/12/1000\\t10\\t20');print('Refreshing:');sys.stdin.read()"],stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True)
            with patch("wiregauge.capture.helper_available",return_value=True),patch("wiregauge.capture.subprocess.Popen",return_value=fake) as popen:
                self.assertIn(c.start()["phase"],("starting","active"))
                self.assertEqual(popen.call_args.args[0],["/usr/bin/pkexec","--disable-internal-agent","/usr/local/libexec/wiregauge-capture","tun0"])
                limit=time.monotonic()+3
                while not m.ingest.called and time.monotonic()<limit:time.sleep(.02)
                self.assertTrue(m.ingest.called)
                self.assertEqual(m.ingest.call_args.args[0]["rows"][0]["app"],"firefox")
                c.reconcile("wg0")
                limit=time.monotonic()+3
                while c.process is not None and time.monotonic()<limit:time.sleep(.02)
                self.assertIsNone(c.process);self.assertEqual(fake.poll(),0);self.assertEqual(c.phase,"idle")
