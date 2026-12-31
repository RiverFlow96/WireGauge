"""Convert local Natural Earth 110m country GeoJSON into compact offline SVG path data."""
import json, re, sys
from pathlib import Path
from map_anchors import anchor_for_path
src=json.loads(Path(sys.argv[1]).read_text())
out=[]
for f in src["features"]:
    props=f["properties"];code=props.get("ISO_A2_EH") or props.get("ISO_A2")
    if not isinstance(code,str) or not re.fullmatch("[A-Z]{2}",code) or code=="AQ":continue
    g=f["geometry"]
    rings=g["coordinates"] if g["type"]=="MultiPolygon" else [g["coordinates"]]
    def p(xy):return f"{(xy[0]+180)*2.5:.1f},{(85-xy[1])*2.5:.1f}"
    d=" ".join("M"+" L".join(p(x) for x in r)+" Z" for poly in rings for r in poly)
    out.append({"code":code,"name":props.get("NAME_LONG") or props["NAME"],"path":d,"anchor":anchor_for_path(d)})
for code,name,lon,lat in [("SG","Singapore",103.82,1.35),("MT","Malta",14.38,35.94),("LU","Luxembourg",6.13,49.82)]:
    if not any(x["code"]==code for x in out):
        point=[round((lon+180)*2.5,1),round((85-lat)*2.5,1)]
        out.append({"code":code,"name":name,"point":point,"anchor":point})
Path("wiregauge/static/world.json").write_text(json.dumps(sorted(out,key=lambda x:x["code"]),ensure_ascii=False,separators=(",",":"))+"\n")
