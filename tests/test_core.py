import tempfile, unittest
from pathlib import Path
from wiregauge.core import read_counters,counter_delta,parse_trace,TraceAccounting,nethogs_command

class CoreTests(unittest.TestCase):
    def test_proc_reader(self):
        with tempfile.TemporaryDirectory() as d:
            p=Path(d)/"dev"
            p.write_text("header\nheader\n wlan0: 123 10 2 3 0 0 0 0 456 20 4 5 0 0 0 0\n malformed: nope\n")
            self.assertEqual(read_counters(p),{"wlan0":{"rx":123,"tx":456,"rx_packets":10,"tx_packets":20,"errors":6,"dropped":8}})
    def test_negative_counter_delta(self):self.assertEqual(counter_delta(9999,1),0)
    def test_positive_counter_delta(self):self.assertEqual(counter_delta(11,20),9)
    def test_parser(self):self.assertEqual(parse_trace("/usr/bin/firefox/12/1000\t100\t200")["rx"],200)
    def test_command_arguments_not_recorded(self):
        r=parse_trace("/usr/bin/chromium --flag=secret /dev/dri/renderD128/15/1000\t10\t20")
        self.assertEqual(r["app"],"chromium")
    def test_parser_unknown(self):self.assertEqual(parse_trace("unknown TCP/0/0\t10\t20")["app"],"Sin atribuir")
    def test_invalid_row(self):
        for line in ["Refreshing:","abc\tNaN\t1","abc\t-1\t1","abc\tinf\t1","abc"]:
            self.assertIsNone(parse_trace(line))
    def test_accounting(self):
        t=TraceAccounting()
        row=parse_trace("/usr/bin/firefox/12/1000\t100\t200")
        self.assertEqual(t.update([row],now=1)[0]["rx"],200)
        row=parse_trace("/usr/bin/firefox/12/1000\t150\t240")
        d=t.update([row],now=3)[0]
        self.assertEqual((d["rx"],d["tx"],d["rx_rate"]),(40,50,20))
        self.assertEqual(t.update([],now=5),[])
        d=t.update([row],now=7)[0]
        self.assertEqual(d["rx"],0)
    def test_group_multiple_pids(self):
        t=TraceAccounting()
        rows=[parse_trace("/usr/bin/firefox/12/1000\t100\t200"),parse_trace("/usr/bin/firefox/13/1000\t50\t90")]
        d=t.update(rows,now=1)[0]
        self.assertEqual((d["rx"],d["pids"]),(290,[12,13]))
    def test_reset(self):
        t=TraceAccounting();t.update([parse_trace("firefox/12/1000\t100\t200")],now=1)
        r=t.update([parse_trace("firefox/12/1000\t2\t3")],now=3)[0]
        self.assertEqual(r["rx"],3)
    def test_interface_argument_injection(self):
        with self.assertRaises(ValueError):nethogs_command("--help")
        with self.assertRaises(ValueError):nethogs_command("bad;pwd")
