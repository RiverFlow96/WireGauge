import datetime as dt
import tempfile, unittest
from pathlib import Path
from wiregauge.store import Store

class StoreTests(unittest.TestCase):
    def setUp(self):
        self.temp=tempfile.TemporaryDirectory();self.p=Path(self.temp.name)/"database"
        self.store=Store(self.p);self.now=dt.datetime(2026,12,31,14).timestamp()
    def tearDown(self):self.store.db.close();self.temp.cleanup()
    def test_old_command_labels_hidden_without_losing_totals(self):
        self.store.db.execute("INSERT INTO apps VALUES(?,?,?,?,?)",(self.store.day(self.now),"eth0","/usr/bin/chromium --token=private",10,20))
        self.store.db.commit()
        self.store.add_apps("eth0",[{"app":"chromium --flag=new","rx":5,"tx":8}],self.now)
        self.assertEqual(self.store.apps("eth0",now=self.now),[{"app":"chromium","rx":15,"tx":28}])
        raw=self.store.db.execute("SELECT app FROM apps").fetchall()
        self.assertIn(("chromium",),raw);self.assertNotIn(("chromium --flag=new",),raw)
    def test_totals_interface_isolation(self):
        self.store.add_traffic([("eth0",100,50),("tun0",100,50)],self.now)
        self.store.add_traffic([("eth0",200,10)],self.now+1)
        self.assertEqual(self.store.totals("eth0",self.now)["today"],{"rx":300,"tx":60})
        self.assertEqual(self.store.totals("tun0",self.now)["today"],{"rx":100,"tx":50})
    def test_history_gaps(self):
        self.store.add_traffic([("eth0",10,20)],self.now)
        days=self.store.history("eth0",3,self.now)
        self.assertEqual(len(days),3);self.assertFalse(days[0]["observed"]);self.assertTrue(days[-1]["observed"])
    def test_month_rollover(self):
        self.store.add_traffic([("eth0",100,10)],self.now)
        next_month=dt.datetime(2027,1,1,14).timestamp()
        self.assertEqual(self.store.totals("eth0",next_month)["month"]["rx"],0)
        self.assertEqual(self.store.totals("eth0",next_month)["total"]["rx"],100)
    def test_minutes(self):
        self.store.add_traffic([("eth0",20,30)],self.now)
        self.store.add_traffic([("eth0",10,20)],self.now+1)
        rows=self.store.minutes("eth0",1,self.now+1)
        self.assertEqual(len(rows),60);self.assertEqual(rows[-1]["rx"],30)
    def test_apps_period(self):
        self.store.add_apps("eth0",[dict(app="firefox",rx=3,tx=4)],self.now)
        self.store.add_apps("eth0",[dict(app="firefox",rx=5,tx=6)],self.now-86400)
        self.assertEqual(self.store.apps("eth0","today",self.now)[0]["rx"],3)
        self.assertEqual(self.store.apps("eth0","month",self.now)[0]["rx"],8)
        self.assertEqual(self.store.apps("tun0","month",self.now),[])
    def test_config_persists(self):
        self.store.save_config({"budget_gb":50,"theme":"light"})
        reopened=Store(self.p)
        try:self.assertEqual(reopened.config()["budget_gb"],50);self.assertEqual(reopened.config()["theme"],"light")
        finally:reopened.db.close()
    def test_csv(self):
        self.store.add_traffic([("eth0",1,2)],self.now)
        self.assertIn("2026-12-31,eth0,1,2,True",self.store.csv("eth0",1) if self.store.day()==self.store.day(self.now) else self.store.csv("eth0",366))
    def test_private_permissions(self):self.assertEqual(self.p.stat().st_mode & 0o777,0o600)
