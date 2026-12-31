"""Offline validation of Natural Earth geometry and marker anchors."""
import json,sys,unittest
from pathlib import Path
root=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(root/"tools"))
from map_anchors import inside

class AtlasDataTests(unittest.TestCase):
    def test_offline_anchors(self):
        rows=json.loads((root/"wiregauge/static/world.json").read_text())
        self.assertEqual(len(rows),176)
        self.assertEqual(len({r["code"] for r in rows}),176)
        for row in rows:
            x,y=row["anchor"];self.assertTrue(0<=x<=900 and 0<=y<=375,row["code"])
            if row.get("path"):self.assertTrue(inside(row["path"],row["anchor"]),row["code"])
