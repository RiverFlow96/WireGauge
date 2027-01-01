"""End-to-end contract test of the compiled Rust backend, on Linux or Windows.
Uses an isolated data directory. No actual VPN connection, IP lookup, ping or privilege request.
"""
from __future__ import annotations
import json,os,queue,socket,sqlite3,subprocess,sys,tempfile,threading,time
from pathlib import Path
from contextlib import closing
from urllib import request,error
from urllib.parse import urlsplit

class NoRedirect(request.HTTPRedirectHandler):
    def redirect_request(self,*args,**kwargs):
        return None
opener=request.build_opener(request.ProxyHandler({}),NoRedirect())

def main():
    binary=Path(sys.argv[1]).resolve() if len(sys.argv)>1 else Path("native/target/debug")/("wiregauge-backend.exe" if os.name=="nt" else "wiregauge-backend")
    assert binary.is_file(),binary
    with tempfile.TemporaryDirectory(prefix="wiregauge-contract-") as tmp:
        base=Path(tmp);env=os.environ.copy()
        env["XDG_DATA_HOME"]=str(base);env["LOCALAPPDATA"]=str(base)
        data=base/"WireGauge/data" if os.name=="nt" else base/"flownet"
        data.mkdir(parents=True)
        db=data/"traffic.sqlite3"
        with closing(sqlite3.connect(db)) as sql, sql:
            # Exact original schema, so a schema-incompatible migration cannot pass.
            sql.executescript("""CREATE TABLE traffic (day TEXT, iface TEXT, rx INTEGER NOT NULL, tx INTEGER NOT NULL, PRIMARY KEY(day,iface));
            CREATE TABLE minute (ts INTEGER, iface TEXT, rx INTEGER NOT NULL, tx INTEGER NOT NULL, PRIMARY KEY(ts,iface));
            CREATE TABLE apps (day TEXT, iface TEXT, app TEXT, rx INTEGER NOT NULL, tx INTEGER NOT NULL, PRIMARY KEY(day,iface,app));
            CREATE TABLE config (key TEXT PRIMARY KEY,value TEXT NOT NULL);
            INSERT INTO config VALUES ('budget_gb','23'); INSERT INTO config VALUES ('theme','"light"');
            INSERT INTO traffic VALUES ('2099-01-01','legacy-sentinel',123,456);""")
        process=subprocess.Popen([str(binary),"--parent"],env=env,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
        logged=queue.Queue()
        reader=threading.Thread(target=lambda:logged.put(process.stdout.readline().strip()),daemon=True)
        reader.start()
        try:
            url=logged.get(timeout=25);parsed=urlsplit(url)
            assert parsed.hostname=="127.0.0.1" and parsed.port and len(parsed.path.split("/")[1])>=32
            def req(path,data=None,headers=None):
                h=dict(headers or {})
                body=None if data is None else json.dumps(data).encode()
                if body is not None:h["Content-Type"]="application/json"
                with opener.open(request.Request(url+path,data=body,headers=h),timeout=5) as r:
                    return r.read(),r.headers
            def get(path):return json.loads(req(path)[0])
            def post(path,data,headers=None):return json.loads(req(path,data,headers)[0])
            def status(code,call):
                try:call()
                except error.HTTPError as exc:assert exc.code==code,(exc.code,code)
                else:raise AssertionError(f"expected HTTP {code}")
            assert get("api/health")["ok"]
            end=time.monotonic()+12
            while True:
                state=get("api/state")
                if state["interfaces"]:break
                assert time.monotonic()<end,state.get("error");time.sleep(.25)
            assert state["collector"]=="rust" and state["config"]["budget_gb"]==23 and state["config"]["theme"]=="light"
            assert state["capabilities"]["platform"]==("windows" if os.name=="nt" else "linux")
            assert all(isinstance(r["rx"],int) and r["rx"]>=0 and r["tx"]>=0 for r in state["interfaces"])
            assert all("name" in r and "display_name" in r and "addresses" in r for r in state["interfaces"])
            new=post("api/config",{"accent":"iris","density":"compact","live_range":30,"motion":"reduce","startup_animation":False})
            assert new["accent"]=="iris" and new["budget_gb"]==23
            html,h=req("");assert b'data-accent="iris"' in html and b'data-startup="off"' in html and "frame-ancestors 'none'" in h["Content-Security-Policy"]
            req("app.js");req("style.css");assert len(get("world.json"))==176
            assert len(get("api/history?days=7"))==7
            csv,head=req("api/export");assert b"rx_bytes" in csv and "wiregauge-historial.csv" in head["Content-Disposition"]
            assert isinstance(get("api/connections")["rows"],list)
            assert get("api/update")["installer_mode"] is True or get("api/update")["trusted_key"] is False
            assert isinstance(get("api/vpn")["available"],bool)
            speed=get("api/speedtest")
            assert speed["phase"]=="idle" and not speed["running"] and speed["download_bytes_per_s"] is None
            status(400,lambda:post("api/speedtest/start",{"mode":"quick"}))
            status(400,lambda:post("api/speedtest/start",{"mode":"quick","confirm":True,"url":"http://127.0.0.1"}))
            status(400,lambda:post("api/speedtest/cancel",{"id":123}))
            status(403,lambda:post("api/speedtest/start",{"mode":"quick","confirm":True},{"Origin":"https://evil.example"}))
            assert get("api/speedtest")["phase"]=="idle"  # no real network measurements in CI
            status(400,lambda:post("api/config",{"live_range":90}))
            status(400,lambda:post("api/config",{"startup_animation":1}))
            status(413,lambda:post("api/config",{"extra":"a"*1_048_577}))
            status(400,lambda:post("api/vpn/connect",{"mode":"country","country":"../","paid":True}))
            status(403,lambda:post("api/config",{"theme":"dark"},{"Origin":"https://evil.example"}))
            status(403,lambda:req("api/state",headers={"Host":"example.invalid"}))
            status(403,lambda:req("api/state",headers={"Sec-Fetch-Site":"cross-site"}))
            status(403,lambda:req("api/state",headers={"Origin":"https://evil.example"}))
            status(404,lambda:req("%2e%2e/traffic.sqlite3"))
            status(403,lambda:post("api/ingest",{}))
            status(403,lambda:post("api/ingest",{},{"X-WireGauge-Capture":"wrong"}))
            def raw_http(headers,body=b"",method="POST"):
                start=f"{method} {parsed.path}api/config HTTP/1.1\r\n"
                fields="".join(f"{k}: {v}\r\n" for k,v in headers)
                with socket.create_connection(("127.0.0.1",parsed.port),timeout=4) as c:
                    c.sendall((start+fields+"Connection: close\r\n\r\n").encode("ascii")+body)
                    c.shutdown(socket.SHUT_WR)
                    raw=c.recv(2048).decode("ascii","replace")
                    return int(raw.split(" ",2)[1])
            host=f"127.0.0.1:{parsed.port}"
            assert raw_http([("Host",host),("Host","evil.test"),("Content-Type","application/json"),("Content-Length","2")],b"{}") in (400,403,413)
            assert raw_http([("Host",host),("Content-Type","application/json"),("Content-Length","2"),("Content-Length","2")],b"{}") in (400,403,413)
            assert raw_http([("Host",host),("Content-Type","application/json"),("Transfer-Encoding","chunked")],b"2\r\n{}\r\n0\r\n\r\n") in (400,403,413)
            status(404,lambda:req("unknown"))
            status(404,lambda:opener.open(f"http://127.0.0.1:{parsed.port}/api/state",timeout=3))
            status(400,lambda:post("api/update/stage",{"version":"99.0.0","confirm":True}))
            duplicate=subprocess.run([str(binary),"--parent"],env=env,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=8)
            assert duplicate.returncode!=0 and not duplicate.stdout
            if os.name=="nt":
                assert not state["capabilities"]["native_process_bytes"]
                assert not get("api/vpn")["supported"]
                assert get("api/apps")==[]
                status(400,lambda:post("api/capture/start",{}))
            chrome=os.environ.get("WIREGAUGE_TEST_CHROMIUM")
            if chrome:
                from playwright.sync_api import sync_playwright,expect
                with sync_playwright() as p:
                    browser=p.chromium.launch(executable_path=chrome,args=["--no-sandbox","--disable-dev-shm-usage"])
                    page=browser.new_page(viewport={"width":1400,"height":900})
                    errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
                    page.goto(url);expect(page.locator("html")).to_have_attribute("data-accent","iris")
                    expect(page.locator("#active-iface")).not_to_have_text("—")
                    page.get_by_role("button",name="Aplicaciones",exact=True).click()
                    page.get_by_role("button",name="Interfaces",exact=True).click()
                    expect(page.locator("#interface-grid article")).not_to_have_count(0)
                    page.get_by_role("button",name="Conexiones",exact=True).click()
                    expect(page.locator("#socket-count")).not_to_contain_text("Cargando")
                    page.get_by_role("button",name="VPN",exact=True).click()
                    expect(page.locator("#world-map [data-code]")).to_have_count(176)
                    page.locator("#vpn-country").select_option("US")
                    expect(page.locator("#map-selected-country")).not_to_have_text("Sin seleccionar")
                    assert page.locator("#vpn-connect").is_disabled()
                    page.get_by_role("button",name="Historial",exact=True).click()
                    expect(page.locator("#history-body tr")).to_have_count(30)
                    page.get_by_role("button",name="Ajustes",exact=True).click()
                    expect(page.locator("#update-current")).not_to_have_text("—")
                    page.locator("#theme").select_option("dark")
                    page.get_by_role("button",name="Guardar ajustes").click()
                    expect(page.locator("html")).to_have_attribute("data-theme","dark")
                    page.set_viewport_size({"width":390,"height":844})
                    assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth")
                    assert not errors,errors
                    # Test actual launch document, not an independent animation fixture.
                    for theme,size in (("dark",{"width":1152,"height":720}),("light",{"width":390,"height":700})):
                        post("api/config",{"theme":theme,"motion":"system","startup_animation":True,"accent":"radar"})
                        launch=browser.new_page(viewport=size,reduced_motion="no-preference")
                        launch.on("pageerror",lambda e:errors.append(str(e)))
                        launch.on("console",lambda m:errors.append(m.text) if "Content Security Policy" in m.text else None)
                        launch.goto(url,wait_until="domcontentloaded")
                        signature=launch.locator("#startup-radar")
                        expect(signature).to_be_visible(timeout=800)
                        assert signature.get_attribute("aria-hidden")=="true"
                        assert signature.evaluate("e=>getComputedStyle(e).pointerEvents")=="none"
                        assert launch.locator(".startup-logo").get_attribute("src")==launch.locator(".brand img").get_attribute("src")
                        expect(launch.locator("html")).to_have_attribute("data-theme",theme)
                        assert launch.evaluate("document.documentElement.scrollWidth <= innerWidth")
                        recording=os.environ.get("WIREGAUGE_TEST_STARTUP_GIF") if theme=="dark" else None
                        if recording:
                            from PIL import Image
                            from io import BytesIO
                            frames=[];durations=[];started=time.monotonic();last=started
                            while time.monotonic()-started<2.4:
                                frames.append(Image.open(BytesIO(launch.screenshot())).convert("RGB"));now=time.monotonic()
                                durations.append(max(40,round((now-last)*1000)));last=now
                                time.sleep(.045)
                            expect(signature).to_have_count(0,timeout=3000)
                            launch.wait_for_timeout(350)
                            frames.append(Image.open(BytesIO(launch.screenshot())).convert("RGB"));durations.append(1800)
                            frames[0].save(recording,save_all=True,append_images=frames[1:],duration=durations,loop=0,disposal=2,optimize=True)
                        expect(signature).to_have_count(0,timeout=3000)
                        expect(launch.locator("#active-iface")).not_to_have_text("—")
                        launch.close()
                    # Wordmark is measured using text range bounds, not only container size.
                    for theme in ("light","dark"):
                        post("api/config",{"theme":theme,"motion":"reduce","startup_animation":False})
                        brand_page=browser.new_page(viewport={"width":1440,"height":900})
                        brand_page.goto(url)
                        for width in (1440,1181,1180,1152,1024,801,800,600,481,480,390,320):
                            brand_page.set_viewport_size({"width":width,"height":720})
                            bounds=brand_page.evaluate("""()=>{
                                const sidebar=document.querySelector('.sidebar'),brand=sidebar.querySelector('.brand'),logo=brand.querySelector('img'),title=brand.querySelector('strong'),subtitle=brand.querySelector('small');
                                const area=sidebar.getBoundingClientRect(),picture=logo.getBoundingClientRect(),box=brand.getBoundingClientRect();
                                function measured(el){const range=document.createRange();range.selectNodeContents(el);const r=range.getBoundingClientRect();return {visible:el.getClientRects().length>0,right:r.right,left:r.left,width:r.width};}
                                return {right:area.right,left:area.left,brandRight:box.right,logoRight:picture.right,logoWidth:picture.width,title:measured(title),subtitle:measured(subtitle),text:title.textContent};
                            }""")
                            assert bounds["logoWidth"]>=32,(theme,width,bounds)
                            assert bounds["text"]=="WireGauge"
                            if 481<=width<=800:
                                assert not bounds["title"]["visible"],(theme,width,bounds)
                            else:
                                title=bounds["title"]
                                assert title["visible"] and title["width"]>0,(theme,width,bounds)
                                assert title["left"]>=bounds["logoRight"] and title["right"]<=bounds["right"]-3,(theme,width,bounds)
                                if bounds["subtitle"]["visible"]:
                                    assert bounds["subtitle"]["right"]<=bounds["right"]-3,(theme,width,bounds)
                        brand_page.close()
                    print("Native brand: full text bounds in expanded desktop/mobile, intentional icon-only rail: 24 viewport/theme cases PASS")
                    post("api/config",{"theme":"light","motion":"system","startup_animation":True})
                    # Genuine input skips the overlay; native initial resize does not.
                    for event in ("click","keyboard"):
                        launch=browser.new_page(viewport={"width":1152,"height":720});launch.goto(url,wait_until="domcontentloaded")
                        expect(launch.locator("#startup-radar")).to_be_visible(timeout=800)
                        if event=="click":
                            launch.get_by_role("button",name="Ajustes",exact=True).click()
                            expect(launch.locator("#settings")).to_be_visible()
                        else:launch.keyboard.press("Tab")
                        expect(launch.locator("#startup-radar")).to_have_count(0,timeout=300);launch.close()
                    # Hold the first real /api/state response. A delayed dashboard
                    # must wait, while a compositor-driven resize cannot skip it.
                    delayed=browser.new_page(viewport={"width":1152,"height":720},reduced_motion="no-preference")
                    pending=[]
                    delayed.route("**/api/state",lambda route:pending.append(route))
                    delayed.goto(url,wait_until="domcontentloaded")
                    delayed.set_viewport_size({"width":1120,"height":700})
                    delayed.wait_for_timeout(2100)
                    assert pending,"initial state request expected"
                    expect(delayed.locator("#startup-radar")).to_be_visible()
                    pending[0].continue_()
                    delayed.unroute("**/api/state")
                    expect(delayed.locator("#startup-radar")).to_have_count(0,timeout=3000)
                    expect(delayed.locator("#active-iface")).not_to_have_text("—")
                    delayed.close()
                    # Both preference paths prevent even the first visible frame.
                    for startup,motion,system in ((False,"system","no-preference"),(True,"reduce","no-preference"),(True,"system","reduce")):
                        post("api/config",{"startup_animation":startup,"motion":motion})
                        launch=browser.new_page(reduced_motion=system);launch.goto(url,wait_until="domcontentloaded")
                        expect(launch.locator("#startup-radar")).to_have_count(0,timeout=500);launch.close()
                    post("api/config",{"startup_animation":False,"motion":"reduce","theme":"dark","accent":"iris"})
                    assert not errors,errors
                    print("Native startup: light/dark, desktop/mobile, motion/disabled, click/keyboard, real logo, no JS/CSP errors: PASS")
                    browser.close()
                print("Native backend browser: seven views, map, persistent settings, responsive; zero JS exceptions: PASS")
        finally:
            process.stdin.close()
            try:
                try:code=process.wait(timeout=10)
                except subprocess.TimeoutExpired:process.kill();process.wait();raise
                assert code==0,"Backend did not exit cleanly"
            finally:
                reader.join(timeout=2)
                process.stdout.close();process.stderr.close()
                assert not reader.is_alive(),"Readiness reader did not exit"
        assert not (data/"session.json").exists()
        with closing(sqlite3.connect(db)) as sql, sql:
            assert sql.execute("SELECT rx,tx FROM traffic WHERE iface='legacy-sentinel'").fetchone()==(123,456)
            assert json.loads(sql.execute("SELECT value FROM config WHERE key='accent'").fetchone()[0])=="iris"
        # On Windows an open SQLite handle also prevents this explicit rename.
        # Check after both Python connections and the Rust process have closed.
        moved=db.with_name("traffic-cleanup-probe.sqlite3")
        db.rename(moved);moved.rename(db)
        if os.name!="nt":
            # Real filesystem rejection paths, isolated fixture only.
            sentinel=base/"keep-me";sentinel.write_text("do not change")
            lock=data/"service.lock";lock.unlink();lock.symlink_to(sentinel)
            failed=subprocess.run([str(binary),"--parent"],env=env,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=8)
            assert failed.returncode!=0 and not failed.stdout and sentinel.read_text()=="do not change"
            lock.unlink()
            session_file=data/"session.json";session_file.symlink_to(sentinel)
            failed=subprocess.run([str(binary),"--parent"],env=env,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=8)
            assert failed.returncode!=0 and sentinel.read_text()=="do not change"
            session_file.unlink()
            print("Native backend security: non-followed lock/session symlinks, no target mutation: PASS")
    # Only report success after the isolated directory and SQLite WAL are removed.
    assert not base.exists(),"Temporary data directory was not cleaned up"
    print("Native backend smoke: private session, real adapter counters, API/CSV/map, legacy DB, settings, lock, security and complete fixture cleanup: PASS")
if __name__=="__main__":main()
