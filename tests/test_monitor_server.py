import json,tempfile,threading,unittest
from pathlib import Path
from urllib import request,error
from wiregauge.monitor import Monitor
from wiregauge.server import make_server
from wiregauge.store import Store

def raw(rx,tx):
    return dict(rx=rx,tx=tx,rx_packets=1,tx_packets=1,errors=0,dropped=0)
def info(c):
    return dict(interfaces=[{"name":k,"kind":"ethernet","state":"up",**v} for k,v in c.items()],recommended="eth0",tunnels=[],dns=[])

class ServerTests(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory()
        self.store=Store(Path(self.tmp.name)/"traffic.sqlite3")
        self.raw={"eth0":raw(100,200),"tun0":raw(300,400)}
        self.monitor=Monitor(self.store,counters=lambda:self.raw,info=info)
        self.monitor.sample(now=100)
        self.server,self.m,self.token=make_server(self.store,monitor=self.monitor)
        self.t=threading.Thread(target=self.server.serve_forever,daemon=True);self.t.start()
        self.url=f"http://127.0.0.1:{self.server.server_address[1]}/{self.token}/"
    def tearDown(self):
        self.server.shutdown();self.server.server_close();self.t.join();self.store.db.close();self.tmp.cleanup()
    def get(self,path,headers=None):
        with request.urlopen(request.Request(self.url+path,headers=headers or {}),timeout=3) as res:return res.read(),res.headers
    def post(self,path,data,headers=None):
        h={"Content-Type":"application/json"}|(headers or {})
        with request.urlopen(request.Request(self.url+path,data=json.dumps(data).encode(),headers=h),timeout=3) as res:return json.load(res)
    def assert_http(self,code,func):
        with self.assertRaises(error.HTTPError) as context:func()
        self.assertEqual(context.exception.code,code)
    def test_health(self):self.assertEqual(json.loads(self.get("api/health")[0]),{"ok":True,"version":"0.4.0"})
    def test_state_real_delta(self):
        self.raw={"eth0":raw(120,240),"tun0":raw(600,800)};self.monitor.sample(now=102)
        data=json.loads(self.get("api/state")[0])
        self.assertEqual(data["live"]["rx"],10)
        self.assertEqual(data["totals"]["today"],{"rx":20,"tx":40})
        self.assertEqual(data["selected"],"eth0")
    def test_reset_counter(self):
        self.raw={"eth0":raw(1,2)};self.monitor.sample(now=102)
        self.assertEqual(json.loads(self.get("api/state")[0])["totals"]["today"]["rx"],0)
    def test_interface_lost(self):
        self.raw={};self.monitor.sample(now=102)
        self.assertEqual(self.m.current,{})
    def test_configuration(self):
        self.post("api/config",{"budget_gb":50,"interface":"tun0","theme":"light"})
        self.assertEqual(self.monitor.selected(),"tun0")
        self.assertEqual(self.store.config()["theme"],"light")
    def test_reject_bad_config(self):
        for data in [{"budget_gb":-2},{"theme":"invalid"},{"interface":"missing"},{"bad":1},{"warning":True}]:
            self.assert_http(400,lambda:self.post("api/config",data))
    def test_token_required(self):
        host=self.url.split("/"+self.token)[0]
        self.assert_http(404,lambda:request.urlopen(host+"/api/state",timeout=3))
    def test_host_rejection(self):self.assert_http(403,lambda:self.get("api/state",{"Host":"untrusted.example"}))
    def test_origin_rejection(self):self.assert_http(403,lambda:self.post("api/config",{"theme":"light"},{"Origin":"http://evil.example"}))
    def test_cross_site_rejection(self):self.assert_http(403,lambda:self.get("api/state",{"Sec-Fetch-Site":"cross-site"}))
    def test_ingest_token(self):
        data={"interface":"eth0","rows":[{"app":"firefox","rx":50,"tx":20,"rx_rate":25.0,"tx_rate":10.0,"pids":[12]}]}
        self.assert_http(403,lambda:self.post("api/ingest",data))
        self.assertEqual(self.post("api/ingest",data,{"X-WireGauge-Capture":self.server.capture_token}),{"ok":True})
        self.assertEqual(json.loads(self.get("api/apps?period=today")[0])[0]["rx"],50)
        self.assertTrue(json.loads(self.get("api/state")[0])["capture"]["active"])
    def test_ingest_validation(self):
        self.assert_http(400,lambda:self.post("api/ingest",{"interface":"eth0","rows":[{"app":"a","rx":-1,"tx":0,"rx_rate":0,"tx_rate":0}]},{"X-WireGauge-Capture":self.server.capture_token}))
    def test_static_and_csp(self):
        html,h=self.get("")
        self.assertIn("WireGauge".encode(),html);self.assertIn("frame-ancestors 'none'",h["Content-Security-Policy"])
        self.get("app.js");self.get("style.css")
    def test_csv(self):
        content,h=self.get("api/export");self.assertIn(b"rx_bytes",content);self.assertIn("wiregauge-historial.csv",h["Content-Disposition"])
    def test_app_csv_formula_escape(self):
        self.store.add_apps("eth0",[{"app":"=1+1","rx":120,"tx":20}])
        body,h=self.get("api/export-apps?period=today")
        self.assertIn(b"'=1+1",body)
        self.assertIn("wiregauge-aplicaciones.csv",h["Content-Disposition"])
    def test_gateway_not_detected(self):
        self.assertIn("error",self.post("api/diagnostics",{}))
    def test_ip_not_looked_up_on_poll(self):
        self.assertEqual(json.loads(self.get("api/state")[0])["geo"],{})
    def test_update_status_local_and_confirmation(self):
        data=json.loads(self.get("api/update")[0])
        self.assertEqual(data["current"],"0.4.0");self.assertEqual(data["status"],"idle")
        self.assert_http(400,lambda:self.post("api/update/stage",{"version":"1.0.0","confirm":False}))
        self.assert_http(403,lambda:self.post("api/update/check",{},{"Origin":"https://evil.test"}))
    def test_personalization_persists_and_bootstraps(self):
        cfg=self.post("api/config",{"theme":"light","startup_animation":False,"motion":"reduce","accent":"iris","density":"compact","live_range":30})
        self.assertEqual(cfg["live_range"],30)
        html,_=self.get("")
        for attr in (b'data-motion="reduce"',b'data-startup="off"',b'data-accent="iris"',b'data-density="compact"',b'data-theme="light"'):
            self.assertIn(attr,html)
        reopened=Store(self.store.path)
        try:
            for k in ("startup_animation","motion","accent","density","live_range"):
                self.assertEqual(reopened.config()[k],cfg[k])
        finally:reopened.db.close()
    def test_personalization_rejects_invalid(self):
        for data in ({"startup_animation":1},{"motion":"always"},{"accent":"injected"},{"density":"wide"},{"live_range":True},{"live_range":90}):
            self.assert_http(400,lambda:self.post("api/config",data))
    def test_initial_config_from_legacy_db(self):
        cfg=self.store.config()
        self.assertEqual(cfg["accent"],"radar");self.assertEqual(cfg["density"],"comfortable")
        self.assertTrue(cfg["startup_animation"]);self.assertEqual(cfg["motion"],"system");self.assertEqual(cfg["live_range"],120)
