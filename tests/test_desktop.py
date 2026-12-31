import io, json, os, tempfile, unittest
from html.parser import HTMLParser
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch
from wiregauge.__main__ import open_app, directory

ROOT=Path(__file__).resolve().parents[1]
class IDs(HTMLParser):
    def __init__(self):super().__init__();self.ids=[]
    def handle_starttag(self,tag,attrs):
        self.ids.extend(value for key,value in attrs if key=="id")

class DesktopTests(unittest.TestCase):
    def test_no_browser_fallback(self):
        with patch("wiregauge.__main__.desktop_binary",return_value=None),patch("wiregauge.__main__.ensure_service") as svc:
            with self.assertRaisesRegex(SystemExit,"No se abrirá ningún navegador"):open_app(SimpleNamespace(gtk=False))
            svc.assert_not_called()
    def test_native_exec_environment(self):
        with patch("wiregauge.__main__.desktop_binary",return_value=Path("/test/wiregauge-desktop")),patch("wiregauge.__main__.ensure_service",return_value={"url":"http://127.0.0.1:1234/test/"}),patch("wiregauge.__main__.os.execve") as execute:
            open_app(SimpleNamespace(gtk=False))
            args=execute.call_args.args
            self.assertEqual(args[1],["/test/wiregauge-desktop"])
            self.assertEqual(args[2]["WIREGAUGE_DASHBOARD_URL"],"http://127.0.0.1:1234/test/")
    def test_legacy_history_reused(self):
        with tempfile.TemporaryDirectory() as d, patch.dict(os.environ,{"XDG_DATA_HOME":d}):
            prior=Path(d)/"flownet";prior.mkdir()
            data=prior/"traffic.sqlite3";data.write_bytes(b"unchanged")
            self.assertEqual(directory(),prior);self.assertEqual(data.read_bytes(),b"unchanged")
    def test_new_data_dir(self):
        with tempfile.TemporaryDirectory() as d, patch.dict(os.environ,{"XDG_DATA_HOME":d}):
            self.assertEqual(directory(),Path(d)/"wiregauge")
    def test_desktop_declares_no_ipc_capability(self):
        cfg=json.loads((ROOT/"desktop/tauri.conf.json").read_text())
        self.assertEqual(cfg["app"]["windows"],[])
        self.assertFalse(cfg["app"]["withGlobalTauri"])
        self.assertEqual(cfg["app"]["security"]["capabilities"],[])
    def test_unique_dom_ids_and_js_references(self):
        import re
        parser=IDs();parser.feed((ROOT/"wiregauge/static/index.html").read_text())
        self.assertEqual(len(parser.ids),len(set(parser.ids)))
        js=(ROOT/"wiregauge/static/app.js").read_text()
        ids=set(re.findall(r'\$\("([^"]+)"\)',js))
        self.assertFalse(ids-set(parser.ids),f"Missing IDs: {ids-set(parser.ids)}")
    def test_tables_bounded(self):
        css=(ROOT/"wiregauge/static/style.css").read_text()
        self.assertIn(".table-scroll table{table-layout:fixed;width:100%",css)
        self.assertIn("text-overflow:ellipsis",css)
        self.assertIn("#applications th:first-child{width:30%}",css)
    def test_vigia_history_reused(self):
        with tempfile.TemporaryDirectory() as d, patch.dict(os.environ,{"XDG_DATA_HOME":d}):
            prior=Path(d)/"vigia";prior.mkdir()
            data=prior/"traffic.sqlite3";data.write_bytes(b"preserved")
            self.assertEqual(directory(),prior);self.assertEqual(data.read_bytes(),b"preserved")
    def test_css_contrast(self):
        def lum(hexcode):
            vals=[int(hexcode[i:i+2],16)/255 for i in (1,3,5)]
            linear=[v/12.92 if v<=.04045 else ((v+.055)/1.055)**2.4 for v in vals]
            return sum(a*b for a,b in zip(linear,(.2126,.7152,.0722)))
        themes=[("#1a211d","#edf2eb","#b0bcb1","#a0afa3","#adf169","#82cbdc"),("#ffffff","#1e2b21","#44594a","#526d57","#326b21","#126878")]
        for bg,*fgs in themes:
            for fg in fgs:
                a,b=sorted([lum(bg),lum(fg)])
                self.assertGreaterEqual((b+.05)/(a+.05),4.5,(bg,fg))
