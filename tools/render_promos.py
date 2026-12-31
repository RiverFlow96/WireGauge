"""Render the real WireGauge dashboard with deterministic synthetic telemetry.

Requirements: Python, Playwright and locally installed Chromium. This script never
opens a real VPN, requests geolocation, runs privileged capture or reads the user's
database. The two promotional PNGs are composed from local browser screenshots.
"""
from __future__ import annotations
import base64, math, os, random, tempfile, threading, time
from collections import deque
from pathlib import Path
from playwright.sync_api import sync_playwright, expect
from wiregauge.monitor import Monitor
from wiregauge.server import make_server
from wiregauge.store import Store

ROOT=Path(__file__).resolve().parents[1]
OUT=ROOT/"docs/media"

def data_url(data,kind="png"):
    return f"data:image/{kind};base64,"+base64.b64encode(data).decode()

def prepare(store):
    def raw(rx,tx):return dict(rx=rx,tx=tx,rx_packets=100,tx_packets=90,errors=0,dropped=0)
    devices={"wlan0":raw(5_200_000_000,1_100_000_000),"tun0":raw(4_400_000_000,860_000_000)}
    info={"interfaces":[{"name":"wlan0","kind":"wifi","state":"up","mac":"02:00:00:00:00:01","addresses":[{"ip":"192.0.2.10","family":"inet","prefix":24}],"gateway":"192.0.2.1","link_mbps":866,**devices["wlan0"]},{"name":"tun0","kind":"tunnel","state":"up","mac":None,"addresses":[{"ip":"198.51.100.10","family":"inet","prefix":24}],"gateway":None,"link_mbps":0,**devices["tun0"]}],"recommended":"wlan0","tunnels":["tun0"],"route_device":"tun0","dns":["192.0.2.1"]}
    mon=Monitor(store,counters=lambda:devices,info=lambda _:info)
    now=time.time()
    mon.sample()
    rng=random.Random(904)
    for j in range(29,0,-1):
        rx=int((.22+.19*math.sin(j*.72)**2+rng.random()*.35)*1e9)
        tx=int(rx*(.09+rng.random()*.16))
        store.add_traffic([("wlan0",rx,tx)],now-j*86400)
    store.add_traffic([("wlan0",882_000_000,169_000_000)],now)
    rows=[("firefox",350_000_000,45_000_000,1_400_000,110_000),("FreeHand",165_000_000,23_000_000,500_000,54_000),("steam",134_000_000,7_000_000,240_000,20_000),("git",61_000_000,12_000_000,21_000,12_000),("spotify",39_000_000,2_000_000,96_000,6_000),("electron",15_000_000,1_000_000,12_000,1_500)]
    capture=[dict(app=app,rx=rx,tx=tx,rx_rate=rxr,tx_rate=txr,pids=[100+i]) for i,(app,rx,tx,rxr,txr) in enumerate(rows)]
    mon.ingest({"interface":"tun0","rows":capture})
    # Smooth, varied synthetic series with bursts. Not measured.
    samples=[]
    for i in range(120):
        burst=sum(math.exp(-((i-center)/width)**2)*amp for center,width,amp in [(28,9,1.9e6),(69,11,2.4e6),(105,6,1.2e6)])
        rx=max(45000,560000+260000*math.sin(i*.23)+burst+rng.uniform(-170000,170000))
        tx=max(18000,180000+70000*math.sin(i*.27)+burst*.14+rng.uniform(-50000,50000))
        samples.append({"ts":now-119+i,"rx":rx,"tx":tx})
    mon.series["wlan0"]=deque(samples,maxlen=120)
    store.save_config({"budget_gb":25,"density":"compact","startup_animation":False})
    mon.geo={"ip":"203.0.113.42","country":"Alemania","code":"DE","city":"","isp":"Proveedor de prueba","checked":now}
    return mon

CSS="""
*{box-sizing:border-box}
html,body{margin:0;width:1920px;height:1080px;background:#101713;color:#f0f5ed;overflow:hidden}
body{font-family:'Noto Sans',sans-serif;letter-spacing:-.2px}
.canvas{width:1920px;height:1080px;position:relative;overflow:hidden;padding:72px;
background:radial-gradient(ellipse at 84% 47%,#26382a 0,transparent 59%),linear-gradient(125deg,#111915,#0e1512)}
.canvas:before{content:'';position:absolute;inset:0;pointer-events:none;opacity:.17;background-image:linear-gradient(#9aff8a12 1px,transparent 1px),linear-gradient(90deg,#9aff8a12 1px,transparent 1px);background-size:48px 48px}
.kicker{font:700 18px 'DejaVu Sans Mono',monospace;letter-spacing:3px;color:#adf169;text-transform:uppercase}
.logo{display:flex;align-items:center;gap:18px;font-size:42px;letter-spacing:-1.5px;font-weight:800}.logo img{width:82px;height:82px}
.hero-copy{position:absolute;top:154px;left:72px;width:610px}
.hero-copy h1{font-size:83px;line-height:1.02;letter-spacing:-5.4px;margin:58px 0 29px;font-weight:800}
.hero-copy h1 em{font-style:normal;color:#adf169}
.hero-copy p{max-width:535px;font-size:30px;line-height:1.5;color:#bbcabd;margin:0}
.hero-pills{display:flex;flex-wrap:wrap;gap:12px;margin-top:38px}
.pill{border:1px solid #51664e;background:#24342a;border-radius:7px;padding:11px 17px;font:700 17px 'DejaVu Sans Mono',monospace;color:#dbe8d9}
.hero-screen{position:absolute;right:70px;top:64px;width:1120px;border:1px solid #6a8166;border-radius:16px;overflow:hidden;background:#101713;box-shadow:0 34px 75px #0007}
.screen-rule{height:44px;display:flex;align-items:center;justify-content:space-between;padding:0 18px;border-bottom:1px solid #3e5140;background:#1e2b23;font:14px 'DejaVu Sans Mono',monospace;color:#b2c8b1}
.screen-rule b{color:#adf169;font-weight:600}.hero-screen img{display:block;width:100%;height:890px;object-fit:contain;object-position:center;background:#111614}
.hero-foot{position:absolute;bottom:65px;left:72px;font:700 17px 'DejaVu Sans Mono',monospace;color:#a5b8a2;letter-spacing:1.5px}
.label{color:#adf169;font:700 17px 'DejaVu Sans Mono',monospace;letter-spacing:2px}
.feature-head{position:relative;display:flex;justify-content:space-between;align-items:flex-start;margin-bottom:28px}
.feature-head h1{font-size:66px;margin:12px 0 0;font-weight:800;letter-spacing:-3.8px}.feature-head h1 span{color:#adf169}.feature-head p{font-size:24px;color:#baCbbd;margin:12px 0 0}
.small-logo{display:flex;align-items:center;gap:12px;font-size:32px;font-weight:800}.small-logo img{width:55px;height:55px}
.features{position:relative;display:grid;grid-template-columns:1.32fr 1fr;gap:26px;height:710px}
.feature-map,.feature-process,.feature-history,.feature-bottom{background:#1b2620;border:1px solid #3d5140;border-radius:16px;overflow:hidden;padding:22px}
.feature-map h2,.feature-process h2,.feature-history h2{font-size:29px;letter-spacing:-1px;margin:7px 0 6px}
.feature-map p,.feature-process p,.feature-history p{font-size:18px;color:#bccabf;margin:0 0 16px;line-height:1.35}
.feature-map img,.feature-process img,.feature-history img{display:block;width:100%;border-radius:10px;border:1px solid #3c4a3d}
.feature-map img{height:478px;object-fit:contain;object-position:center;background:#1a211d}.feature-map .tag-list{display:flex;flex-wrap:wrap;gap:10px;margin-top:12px}.tag{font:700 16px 'DejaVu Sans Mono',monospace;padding:8px 12px;background:#27382a;border:1px solid #415544;border-radius:6px;color:#d0e3cb}
.stack{display:grid;grid-template-rows:1fr 1fr;gap:26px;min-height:0}
.feature-process,.feature-history{min-height:0;display:flex;flex-direction:column}.feature-process img,.feature-history img{object-fit:contain;object-position:top center;max-height:190px;min-height:0}
.feature-foot{position:absolute;bottom:26px;left:72px;right:72px;display:flex;justify-content:space-between;align-items:center;border-top:1px solid #34473a;padding-top:15px;font:15px 'DejaVu Sans Mono',monospace;color:#a5baaa}
"""

def main():
    OUT.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        store=Store(Path(tmp)/"synthetic.sqlite3");mon=prepare(store)
        server,_,token=make_server(store,monitor=mon)
        thread=threading.Thread(target=server.serve_forever,daemon=True);thread.start()
        url=f"http://127.0.0.1:{server.server_address[1]}/{token}/"
        try:
            with sync_playwright() as p:
                browser=p.chromium.launch(executable_path=os.environ.get("WIREGAUGE_TEST_CHROMIUM") or None,args=["--no-sandbox","--disable-dev-shm-usage","--disable-gpu"])
                page=browser.new_page(viewport={"width":1440,"height":1070},device_scale_factor=1)
                errors=[]
                page.on("pageerror",lambda e:errors.append(str(e)))
                page.goto(url);expect(page.locator("#dl")).to_contain_text("Mbps")
                expect(page.locator("#top-apps")).to_contain_text("firefox")
                page.locator("#startup-radar").wait_for(state="detached")
                dashboard=page.screenshot(full_page=True)
                page.get_by_role("button",name="Aplicaciones",exact=True).click()
                expect(page.locator("#apps-body")).to_contain_text("firefox")
                apps=page.locator("#applications article.card").screenshot()
                page.get_by_role("button",name="VPN",exact=True).click()
                expect(page.locator("#world-map [data-code]")).to_have_count(176)
                page.locator("#vpn-country").select_option("US")
                expect(page.locator("#map-current-country")).to_have_text("Alemania")
                atlas=page.locator("#vpn-page .map-card").screenshot()
                page.get_by_role("button",name="Historial",exact=True).click()
                expect(page.locator("#history-body tr")).to_have_count(30)
                history=page.locator("#history-chart").screenshot()
                assert not errors,errors
                logo=data_url((ROOT/"wiregauge/static/icon.svg").read_bytes(),"svg+xml")
                shot=browser.new_page(viewport={"width":1920,"height":1080},device_scale_factor=1)
                def render(name,body):
                    shot.set_content(f"<html><head><meta charset='utf-8'><style>{CSS}</style></head><body><div class='canvas'>{body}</div></body></html>")
                    shot.locator("img").evaluate_all("(images)=>Promise.all(images.map(i=>i.decode()))")
                    shot.screenshot(path=str(OUT/name))
                render("wiregauge-overview.png",f"""
                    <div class="hero-copy"><div class="logo"><img src="{logo}"><span>WireGauge</span></div>
                    <h1>See your<br>network<br><em>clearly.</em></h1>
                    <p>Native Linux network monitoring. Live traffic, application usage, VPN insights and local history.</p>
                    <div class="hero-pills"><span class="pill">LINUX</span><span class="pill">LOCAL-FIRST</span><span class="pill">MIT</span></div></div>
                    <div class="hero-screen"><div class="screen-rule"><b>WIREGAUGE / OVERVIEW</b><span>Actual UI · synthetic data</span></div><img src="{data_url(dashboard)}"></div>
                    <div class="hero-foot">V0.4.0 &nbsp; / &nbsp; NO ACCOUNT REQUIRED</div>""")
                render("wiregauge-features.png",f"""
                    <div class="feature-head"><div><div class="label">THE NETWORK INSTRUMENT PANEL</div><h1>Know what <span>uses your connection.</span></h1><p>Visibility across interfaces, processes, VPN destinations and stored usage.</p></div><div class="small-logo"><img src="{logo}">WireGauge</div></div>
                    <div class="features"><article class="feature-map"><div class="label">01 / VPN ATLAS</div><h2>Explore offline. Verify on demand.</h2><p>176 countries, last verified IP country and a separate target marker.</p><img src="{data_url(atlas)}"><div class="tag-list"><span class="tag">Natural Earth</span><span class="tag">Proton CLI</span><span class="tag">No map CDN</span></div></article>
                    <div class="stack"><article class="feature-process"><div class="label">02 / PROCESS TRAFFIC</div><h2>See which apps use bandwidth.</h2><p>Search TCP/UDP usage by application with capture enabled.</p><img src="{data_url(apps)}"></article>
                    <article class="feature-history"><div class="label">03 / DATA HISTORY</div><h2>Track what you consume.</h2><p>Local records, monthly budgets, interface totals and CSV exports.</p><img src="{data_url(history)}"></article></div></div>
                    <div class="feature-foot"><span>ACTUAL UI COMPONENTS · SYNTHETIC TELEMETRY · NO LIVE VPN ACTION</span><span>WireGauge 0.4.0</span></div>""")
                browser.close()
                print("Two promotional PNGs rendered from the actual local interface; zero page errors.")
        finally:
            server.shutdown();server.server_close();thread.join();store.db.close()
if __name__=="__main__":main()
