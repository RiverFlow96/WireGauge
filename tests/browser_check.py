"""Optional browser regression smoke test with deterministic, labelled fixture data."""
import os,tempfile,threading,time
from pathlib import Path
from playwright.sync_api import sync_playwright
from wiregauge.store import Store
from wiregauge.monitor import Monitor
from wiregauge.server import make_server
from collections import deque

def main():
    with tempfile.TemporaryDirectory() as temp:
        store=Store(Path(temp)/"test.sqlite")
        raw={"rx":4_200_000_000,"tx":600_000_000,"rx_packets":100,"tx_packets":70,"errors":0,"dropped":0}
        net={"interfaces":[dict(name="wlan0",kind="wifi",state="up",mac="02:00:00:00:00:01",link_mbps=866,addresses=[dict(ip="192.0.2.42",family="inet",prefix=24)],gateway="192.0.2.1",**raw)],"recommended":"wlan0","tunnels":[],"dns":["192.0.2.1"]}
        mon=Monitor(store,counters=lambda:{"wlan0":raw},info=lambda _:net)
        mon.sample()
        for j in range(30):store.add_traffic([("wlan0",32_000_000*(j%5+1),9_000_000)],time.time()-j*86400)
        store.add_traffic([("wlan0",730_000_000,125_000_000)])
        rows=[dict(app="firefox",rx=180000000,tx=32000000,rx_rate=2400000,tx_rate=500000,pids=[123]),dict(app="FreeHand",rx=80000000,tx=10000000,rx_rate=500000,tx_rate=200000,pids=[124])]
        rows.append(dict(app="x"*128,rx=1200000,tx=5000,rx_rate=1000,tx_rate=5,pids=[125]))
        mon.ingest({"interface":"wlan0","rows":rows})
        mon.series["wlan0"]=deque([{"ts":time.time()-119+i,"rx":100_000+((i*76483)%2200000),"tx":40000+((i*9382)%400000)} for i in range(120)],maxlen=120)
        store.save_config({"budget_gb":10})
        mon.geo={"ip":"192.0.2.42","country":"Alemania","code":"DE","city":"","isp":"Proveedor de prueba","checked":time.time()}
        server,_,token=make_server(store,monitor=mon)
        t=threading.Thread(target=server.serve_forever,daemon=True);t.start()
        url=f"http://127.0.0.1:{server.server_address[1]}/{token}/"
        try:
            with sync_playwright() as p:
                browser=p.chromium.launch(executable_path=os.environ.get("WIREGAUGE_TEST_CHROMIUM") or None,args=["--no-sandbox"])
                page=browser.new_page(viewport={"width":1400,"height":900})
                errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
                page.goto(url);page.wait_for_function("document.querySelector('#dl').textContent.includes('bps')")
                Path("test-artifacts").mkdir(exist_ok=True)
                page.screenshot(path="test-artifacts/dashboard-fixture.png",full_page=True)
                assert "wlan0" in page.locator("#active-iface").inner_text()
                page.get_by_role("button",name="Aplicaciones",exact=True).click();page.wait_for_function("document.querySelector('#apps-body').textContent.includes('firefox')")
                assert page.evaluate("document.querySelector('#applications .table-scroll').scrollWidth <= document.querySelector('#applications .table-scroll').clientWidth+1")
                page.locator("#app-search").fill("FreeHand");assert page.locator("#apps-body tr").count()==1
                page.get_by_role("button",name="Interfaces",exact=True).click();assert page.locator("#interface-grid").inner_text().find("wlan0")>=0
                page.get_by_role("button",name="Conexiones",exact=True).click();page.wait_for_function("!document.querySelector('#socket-count').textContent.includes('Cargando')")
                page.get_by_role("button",name="VPN",exact=True).click();page.wait_for_function("document.querySelectorAll('#world-map [data-code]').length>150")
                page.locator("#vpn-country").select_option("US");assert page.locator('#world-map [data-code="US"]').evaluate("e=>e.classList.contains('target')")
                assert page.locator('#world-map [data-code="DE"]').evaluate("e=>e.classList.contains('verified')")
                assert page.locator("#map-selected-country").inner_text().strip()
                assert page.locator("#map-current-country").inner_text()=="Alemania"
                assert page.locator("#map-markers .atlas-marker").count()==2
                assert page.locator("#vpn-connect").is_disabled()
                page.screenshot(path="test-artifacts/vpn-fixture.png",full_page=True)
                page.set_viewport_size({"width":390,"height":844})
                assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth")
                page.screenshot(path="test-artifacts/vpn-mobile-fixture.png",full_page=True)
                page.set_viewport_size({"width":1400,"height":900})
                page.get_by_role("button",name="Historial",exact=True).click();page.wait_for_function("document.querySelectorAll('#history-body tr').length===30")
                page.locator("#history-days").select_option("7");page.wait_for_function("document.querySelectorAll('#history-body tr').length===7")
                page.get_by_role("button",name="Ajustes",exact=True).click();page.wait_for_function("document.querySelector('#update-current').textContent==='0.4.0'");assert page.locator("#update-stage").is_disabled();page.screenshot(path="test-artifacts/settings-updates-fixture.png",full_page=True);page.locator("#theme").select_option("light");page.locator("#accent").select_option("iris");page.locator("#density").select_option("compact");page.locator("#live-range").select_option("30");page.locator("#startup-animation").uncheck();page.locator("#motion").select_option("reduce");page.locator("#budget").fill("25");page.get_by_role("button",name="Guardar ajustes").click();page.wait_for_function("document.documentElement.dataset.theme==='light'")
                assert store.config()["budget_gb"]==25
                assert store.config()["accent"]=="iris" and store.config()["live_range"]==30
                page.reload();page.wait_for_function("document.documentElement.dataset.motion==='reduce'");page.locator("#startup-radar").wait_for(state="detached");page.wait_for_function("document.querySelector('[data-range=\"30\"]')?.getAttribute('aria-pressed')==='true'")
                assert page.locator("[data-range='30']").get_attribute("aria-pressed")=="true"
                page.get_by_role("button",name="Vista general",exact=True).click()
                page.screenshot(path="test-artifacts/light-fixture.png",full_page=True)
                page.set_viewport_size({"width":390,"height":844});page.screenshot(path="test-artifacts/mobile-fixture.png",full_page=True)
                assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth")
                assert not errors,errors
                browser.close()
                print("Browser smoke: 7 views, search, period, settings, theme, responsive, zero JS exceptions")
        finally:server.shutdown();server.server_close();t.join();store.db.close()
if __name__=="__main__":main()
