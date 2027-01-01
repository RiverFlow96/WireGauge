"use strict";
const $=id=>document.getElementById(id);
const put=(id,v)=>{$(id).textContent=v};
const show=(id,yes)=>$(id).classList.toggle("hidden",!yes);
const svgNS="http://www.w3.org/2000/svg";
let startupSettled=()=>{};
let state=null,currentView="dashboard",appRows=[],socketRows=[],daysRows=[],settingsLoaded=false,refreshing=false,lastIface="",appQuery=0,historyQuery=0,liveRange=120,lastPreferredRange=null,graphPaused=false,pausedSeries=null;
const views={dashboard:"Vista general",applications:"Aplicaciones",interfaces:"Interfaces",connections:"Conexiones",speedtest:"Prueba de velocidad",history:"Historial","vpn-page":"VPN",settings:"Ajustes"};
const nf=new Intl.NumberFormat("es-ES",{maximumFractionDigits:2});
function bytes(n){n=Math.max(0,Number(n)||0);const units=["B","KB","MB","GB","TB"];let i=0;while(n>=1000&&i<4){n/=1000;i++}return nf.format(n)+" "+units[i]}
function speed(n){if(typeof n!=="number"||!Number.isFinite(n)||n<0)return "—";let i=0;const units=["B/s","KB/s","MB/s","GB/s","TB/s"];while(n>=1000&&i<4){n/=1000;i++}return nf.format(n)+" "+units[i]}
const total=r=>(r?.rx||0)+(r?.tx||0);
function element(tag,className,text){const e=document.createElement(tag);if(className)e.className=className;if(text!==undefined)e.textContent=text;return e}
function svg(tag,attrs){const e=document.createElementNS(svgNS,tag);Object.entries(attrs).forEach(([k,v])=>e.setAttribute(k,String(v)));return e}
async function request(route,body,signal){const options=body===undefined?{}:{method:"POST",headers:{"Content-Type":"application/json"},body:JSON.stringify(body)};if(signal)options.signal=signal;const r=await fetch(route,options);if(!r.ok){let problem;try{problem=await r.json()}catch{}throw new Error(problem?.error||"HTTP "+r.status)}const d=await r.json();if(d?.error&&route==="api/config")throw new Error(d.error);return d}
function toast(s){put("toast",s);show("toast",true);clearTimeout(toast.timer);toast.timer=setTimeout(()=>show("toast",false),3500)}
function setView(v){if(!views[v])return;currentView=v;document.querySelectorAll(".view").forEach(e=>e.classList.toggle("selected",e.id===v));document.querySelectorAll(".nav").forEach(e=>{e.classList.toggle("active",e.dataset.view===v);e.setAttribute("aria-current",e.dataset.view===v?"page":"false")});put("crumb",views[v]);if(v==="connections")loadConnections();if(v==="history")loadHistory();if(v==="applications")loadApps();if(v==="settings"){syncSettings();updateStatus()}if(v==="vpn-page")loadVpn();if(v==="speedtest")refreshSpeedTest();window.scrollTo(0,0)}
document.querySelectorAll("[data-view],[data-jump]").forEach(b=>b.addEventListener("click",()=>setView(b.dataset.view||b.dataset.jump)));
function syncOptions(select,list,selected,recommended){const options=[["auto","Automática"+(recommended?" · "+(list.find(x=>x.name===recommended)?.display_name||recommended):"")],...list.filter(i=>i.kind!=="loopback").map(i=>[i.name,(i.display_name||i.name)+" · "+({wifi:"Wi-Fi",ethernet:"Ethernet",tunnel:"Túnel",virtual:"Virtual"}[i.kind]||i.kind)])];if(selected!=="auto"&&!options.some(x=>x[0]===selected))options.push([selected,selected+" (no disponible)"]);const key=JSON.stringify(options);if(select.dataset.options!==key){select.replaceChildren(...options.map(([value,label])=>{const o=element("option","",label);o.value=value;return o}));select.dataset.options=key}select.value=selected}
function syncSettings(){if(!state)return;const c=state.config;syncOptions($("setting-iface"),state.interfaces||[],c.interface,state.recommended);$("budget").value=c.budget_gb;$("warning").value=c.warning;$("theme").value=c.theme;$("startup-animation").checked=c.startup_animation!==false;$("motion").value=c.motion||"system";$("accent").value=c.accent||"radar";$("accent-swatch").dataset.preset=$("accent").value;$("density").value=c.density||"comfortable";$("live-range").value=String(c.live_range||120);settingsLoaded=true}
function drawLive(){const chart=$("live-chart");chart.replaceChildren();const data=(graphPaused&&pausedSeries?pausedSeries:state?.series||[]).slice(-liveRange),w=640,h=240,left=66,right=4,top=12,bottom=9,yh=h-top-bottom,xw=w-left-right;const peak=Math.max(0,...data.map(d=>Math.max(d.rx,d.tx)));const max=Math.max(1,peak*1.14);for(let i=0;i<=4;i++){const y=top+i*yh/4;chart.append(svg("line",{x1:left,x2:w-right,y1:y,y2:y,class:"chart-grid"}));const label=svg("text",{x:0,y:y+4,class:"chart-number"});label.textContent=speed(max*(1-i/4));chart.append(label)}
if(data.length){const points=k=>data.map((e,i)=>[left+xw*(liveRange-data.length+i)/Math.max(1,liveRange-1),top+yh*(1-Math.min(e[k]/max,1))]);let rx=points("rx"),tx=points("tx");const path=a=>a.map(([x,y],i)=>(i?"L":"M")+x.toFixed(1)+","+y.toFixed(1)).join(" ");chart.append(svg("path",{d:path(rx)+" L "+rx.at(-1)[0]+","+(h-bottom)+" L "+rx[0][0]+","+(h-bottom)+" Z",class:"chart-area"}));chart.append(svg("path",{d:path(rx),class:"chart-path-rx"}));chart.append(svg("path",{d:path(tx),class:"chart-path-tx"}));if(data.length===1){chart.append(svg("circle",{cx:rx[0][0],cy:rx[0][1],r:3,class:"bar-rx"}))}}
put("peak","Pico: "+speed(data.length?peak:null));put("peak-value",data.length?speed(peak):"Sin muestras");put("live-start","hace "+liveRange+" s");put("live-mid","hace "+Math.round(liveRange/2)+" s");put("live-description",graphPaused?"Vista pausada · el registro sigue activo":"Últimos "+liveRange+" segundos")}
function renderAppsTop(){const root=$("top-apps");root.replaceChildren();const apps=state.apps||[];if(!apps.length){root.append(element("p","empty",state.capabilities?.platform==="windows"?"Atribución de bytes por proceso no disponible en Windows.":state.capture.active?"Esperando tráfico de aplicaciones…":"Activa la captura para obtener mediciones por aplicación."));return}for(const a of apps.slice(0,5)){const row=element("div","app-row");row.append(element("span","app-avatar",a.app.slice(0,1).toUpperCase()),element("span","app-name",a.app),element("span","app-value",bytes(total(a))));root.append(row)}}
function renderState(){const c=state.config,iface=(state.interfaces||[]).find(x=>x.name===state.selected),today=state.totals.today,month=state.totals.month;document.documentElement.dataset.theme=c.theme;document.documentElement.dataset.motion=c.motion||"system";applyPersonalization(c);
const healthText=state.error?"Error de medición":state.metadata_stale?"Medición parcial":"Colector activo";if ($("health").dataset.status!==healthText){put("health",healthText);$("health").prepend(element("span","dot"));$("health").dataset.status=healthText;}$("health").classList.toggle("offline",!!state.error);syncOptions($("iface"),state.interfaces||[],c.interface,state.recommended);
if(!graphPaused){put("dl",state.live.ts&&state.live.rx_observed!==false?speed(state.live.rx):"Sin muestras");put("ul",state.live.ts&&state.live.tx_observed!==false?speed(state.live.tx):"Sin muestras");}put("today",bytes(total(today)));put("month",bytes(total(month)));put("total-recorded",bytes(total(state.totals.total)));put("today-meta","↓ "+bytes(today.rx)+" · ↑ "+bytes(today.tx));put("month-meta","↓ "+bytes(month.rx)+" · ↑ "+bytes(month.tx));put("dl-meta",state.live.ts?"Última muestra del colector":"Esperando primera muestra");put("ul-meta",state.live.ts?"Última muestra del colector":"Esperando primera muestra");
put("active-iface",iface?.display_name||state.selected||"Sin interfaz");put("local-ip",iface?.addresses?.find(a=>a.family==="inet")?.ip||"—");put("vpn",(state.tunnels||[]).map(n=>state.interfaces?.find(i=>i.name===n)?.display_name||n).join(", ")||(state.metadata_stale?"Estado de túnel no disponible":"Ningún túnel detectado"));
renderGeo();drawLive();renderAppsTop();
put("app-status",state.capture.active?"Captura de aplicaciones activa · "+state.app_interface:"Captura por proceso no activa. Los datos anteriores se conservan.");
const percentage=state.budget_percent;put("budget-badge",percentage===null?"Sin límite":nf.format(percentage)+"% utilizado");$("budget-bar").value=Math.min(100,percentage||0);put("budget-used",bytes(total(month))+" usados");put("budget-total",c.budget_gb?bytes(c.budget_gb*1e9)+" límite":"Sin límite");
let warning=state.error||(state.metadata_stale?"Metadatos de red no disponibles. Los contadores siguen registrándose.":null)||(!iface?"La interfaz seleccionada no está disponible.":null);if(!warning&&percentage!==null&&percentage>=c.warning)warning="Aviso: has usado "+nf.format(percentage)+"% de tu presupuesto mensual.";
if(warning)put("banner",warning);show("banner",!!warning);
put("history-today",bytes(total(today)));put("history-month",bytes(total(month)));put("history-total",bytes(total(state.totals.total)));
put("capture-title",state.capture.active?"Captura de aplicaciones activa":"Activa la captura de aplicaciones");
put("capture-description",state.capture.active?"Se está registrando el tráfico TCP/UDP por proceso.":state.capture_control?.message||"Inicia la captura y autoriza el acceso en el diálogo del sistema.");
put("capture-command","wiregauge capture"+(state.app_interface&&/^[A-Za-z0-9_.:@-]+$/.test(state.app_interface)&&!state.app_interface.startsWith("-")?" --interface "+state.app_interface:""));
put("capture-target","Interfaz de atribución: "+(state.app_interface||"Selecciona un túnel")+(state.app_interface!==state.selected?" · consumo físico separado":""));
const ctl=state.capture_control||{};$( "start-capture").disabled=!ctl.available||!state.app_interface||["active","starting","stopping"].includes(ctl.phase)||state.capture.active;$( "stop-capture").disabled=!["active","starting"].includes(ctl.phase);
if(!ctl.available&&!state.capture.active)put("capture-description","Instala el componente de captura Linux para iniciar desde la ventana.");
const windows=state.capabilities?.platform==="windows";
if(windows){put("capture-title","Atribución por proceso no disponible");put("capture-description","Windows: bytes por aplicación no disponibles en esta versión. Consulta Conexiones para ver sockets y procesos visibles.");put("capture-target","La medición de interfaces e historial sí está activa.");put("capture-command","No disponible en Windows");put("app-status","Windows: bytes por aplicación no disponibles.");$("start-capture").disabled=true;$("stop-capture").disabled=true;$("copy-capture").disabled=true;$("vpn-paid").disabled=true;$("diagnostic").disabled=true;put("diagnostic-result","Prueba de gateway vinculada a interfaz no disponible en Windows.")}
show("export-apps",!windows);
renderVpn();
put("footer-status","Datos locales · "+new Date(state.now*1000).toLocaleTimeString("es-ES"));
if(currentView==="applications"){if($("period").value==="today"){appRows=state.apps||[]}renderAppTable()}
if(currentView==="interfaces")renderInterfaces();
if(currentView==="history"&&$("history-days").value==="30"){daysRows=state.history;renderHistory()}
if(!settingsLoaded&&currentView==="settings")syncSettings();
}
function renderGeo(){const d=state.geo||{};put("public-ip",d.ip||"Sin consultar");put("country",d.error||([d.country,d.city].filter(Boolean).join(" · ")||"País no identificado"));put("isp",d.isp||"—");if(d.checked&&!d.error)put("country",[d.country,d.city," · "+new Date(d.checked*1000).toLocaleTimeString("es-ES")].filter(Boolean).join(" "))}
async function poll(){if(refreshing)return;refreshing=true;const abort=new AbortController(),timeout=setTimeout(()=>abort.abort(),6000);try{const fresh=await request("api/state",undefined,abort.signal);state=fresh;const key=fresh.selected+"|"+fresh.app_interface;const changed=lastIface!==key;lastIface=key;renderState();if(changed){if(graphPaused){graphPaused=false;pausedSeries=null;$("pause").textContent="Pausar gráfica";$("pause").setAttribute("aria-pressed","false")}if(currentView==="applications")loadApps();if(currentView==="history")loadHistory();}}catch(e){put("health","Servicio no disponible");$("health").classList.add("offline");put("banner","No se puede leer el colector local. Los últimos datos siguen visibles.");show("banner",true)}finally{clearTimeout(timeout);refreshing=false;startupSettled()}}
function cell(tr,txt){const td=element("td","",txt);td.title=String(txt);tr.append(td)}
function emptyTable(body,cols,text){const row=element("tr"),td=element("td","empty",text);td.colSpan=cols;row.append(td);body.append(row)}
function renderAppTable(){const tbody=$("apps-body");tbody.replaceChildren();const needle=$("app-search").value.toLowerCase();const live=new Map((state?.capture?.live||[]).map(a=>[a.app,a]));const rows=appRows.filter(a=>a.app.toLowerCase().includes(needle));if(!rows.length){emptyTable(tbody,6,state?.capabilities?.platform==="windows"?"Windows: atribución de bytes por proceso no disponible.":needle?"Sin resultados":"No hay datos de aplicaciones en este periodo.");return}
for(const a of rows){const tr=element("tr"),l=live.get(a.app);cell(tr,a.app);cell(tr,l?speed(l.rx_rate):"—");cell(tr,l?speed(l.tx_rate):"—");cell(tr,bytes(a.rx));cell(tr,bytes(a.tx));cell(tr,bytes(total(a)));tbody.append(tr)}}
async function loadApps(){if(!state)return;const n=++appQuery;try{const rows=await request("api/apps?period="+$("period").value);if(n!==appQuery)return;appRows=rows;renderAppTable()}catch{toast("No se pudo cargar el periodo.")}}
function renderInterfaces(){const root=$("interface-grid");root.replaceChildren();const interfaces=state.interfaces||[];if(!interfaces.length)root.append(element("p","empty","No se encontraron interfaces"));for(const i of interfaces){const card=element("article","card"),head=element("div","card-head"),title=element("div","interface-title");title.append(element("span","metric-icon",i.kind==="wifi"?"⌁":i.kind==="tunnel"?"⇄":"↔"),element("h2","",i.display_name||i.name));head.append(title,element("span","badge",i.state));card.append(head,element("p","interface-meta",i.kind+" · "+(i.mac||"MAC no disponible")),element("p","interface-meta",i.addresses?.map(a=>a.ip+(a.prefix==null?"":"/"+a.prefix)).join(" · ")||"Sin direcciones"),element("p","interface-meta","Gateway: "+(i.gateway||"—")+" · enlace: "+(i.link_mbps?speed(i.link_mbps*125000):"—")));const stat=element("div","interface-stats");for(const [label,value] of [["Rx desde kernel",bytes(i.rx)],["Tx desde kernel",bytes(i.tx)]]){const div=element("div");div.append(element("b","",value),element("small","",label));stat.append(div)}card.append(stat,element("p","micro","Errores: "+i.errors+" · Descartados: "+i.dropped));if(i.kind!=="loopback"){const b=element("button","text-btn",i.name===state.selected?"Interfaz seleccionada":"Seleccionar para medir →");b.disabled=i.name===state.selected;b.addEventListener("click",()=>changeIface(i.name));card.append(b)}root.append(card)}const dns=$("dns");dns.replaceChildren(...(state.dns||[]).map(d=>element("code","",d)));if(!dns.children.length)dns.append(element("p","empty","No detectado."))}
async function loadConnections(){put("socket-count","Cargando…");try{const result=await request("api/connections");socketRows=result.rows;put("socket-count",result.error||socketRows.length+" conexiones visibles (máx. 300)");renderConnections()}catch{put("socket-count","No se pudo consultar ss.");socketRows=[];renderConnections()}}
function renderConnections(){const body=$("socket-body");body.replaceChildren();const needle=$("socket-search").value.toLowerCase();const rows=socketRows.filter(r=>Object.values(r).some(v=>String(v).toLowerCase().includes(needle)));if(!rows.length){emptyTable(body,5,"No hay conexiones visibles.");return}for(const r of rows){const tr=element("tr");[r.protocol.toUpperCase(),r.state,r.local,r.peer,r.process].forEach(v=>cell(tr,v));body.append(tr)}}
function drawHistory(rows){const chart=$("history-chart");chart.replaceChildren();const w=840,h=260,left=65,top=12,bottom=25,xw=w-left-8,yh=h-top-bottom,max=Math.max(1,...rows.map(total));for(let j=0;j<=4;j++){const y=top+j*yh/4;chart.append(svg("line",{x1:left,x2:w-8,y1:y,y2:y,class:"chart-grid"}));const t=svg("text",{x:0,y:y+4,class:"chart-number"});t.textContent=bytes(max*(1-j/4));chart.append(t)}const width=xw/Math.max(1,rows.length);rows.forEach((r,i)=>{if(!r.observed)return;const x=left+i*width+width*.12,rx=r.rx/max*yh,tx=r.tx/max*yh;for(const [y,bh,cl] of [[top+yh-rx,rx,"bar-rx"],[top+yh-rx-tx,tx,"bar-tx"]]){let b=svg("rect",{x,y,width:Math.max(.3,width*.76),height:bh,rx:Math.min(3,width*.14),class:cl});const title=svg("title",{});title.textContent=r.day+": "+bytes(total(r));b.append(title);chart.append(b)}});
if(rows.length){for(const [i,anchor] of [[0,"start"],[Math.floor(rows.length/2),"middle"],[rows.length-1,"end"]]){const t=svg("text",{x:left+(i/(Math.max(1,rows.length-1)))*xw,y:h-4,"text-anchor":anchor,class:"chart-number"});t.textContent=rows[i].day;chart.append(t)}}}
function renderHistory(){drawHistory(daysRows);const body=$("history-body");body.replaceChildren();put("history-range",daysRows.length+" días");for(const r of [...daysRows].reverse()){const tr=element("tr");[r.day,bytes(r.rx),bytes(r.tx),bytes(total(r)),r.observed?"Observado":"Sin muestra"].forEach(v=>cell(tr,v));body.append(tr)}}
async function loadHistory(){if(!state)return;const n=++historyQuery;try{const rows=await request("api/history?days="+$("history-days").value);if(n!==historyQuery)return;daysRows=rows;renderHistory()}catch{toast("No se pudo cargar el historial")}}
async function changeIface(v){try{await request("api/config",{interface:v});settingsLoaded=false;await poll();toast("Interfaz actualizada.")}catch{toast("No se pudo seleccionar la interfaz.")}}
$("refresh").addEventListener("click",poll);$("iface").addEventListener("change",()=>changeIface($("iface").value));$("geo").addEventListener("click",async()=>{const b=$("geo");b.disabled=true;b.textContent="Consultando…";try{state.geo=await request("api/geo",{});renderGeo()}catch{toast("No se pudo consultar la IP pública.")}finally{b.disabled=false;b.textContent="Consultar IP y país"}});
$("period").addEventListener("change",()=>{$("export-apps").href="api/export-apps?period="+$("period").value;loadApps()});$("app-search").addEventListener("input",renderAppTable);$("history-days").addEventListener("change",loadHistory);$("socket-search").addEventListener("input",renderConnections);$("reload-connections").addEventListener("click",loadConnections);
$("copy-capture").addEventListener("click",async()=>{try{await navigator.clipboard.writeText($("capture-command").textContent);toast("Comando copiado.")}catch{toast("Copia manualmente el comando.")}});
$("settings-form").addEventListener("submit",async e=>{e.preventDefault();try{await request("api/config",{interface:$("setting-iface").value,units:"bytes",budget_gb:Number($("budget").value),warning:Number($("warning").value),theme:$("theme").value,startup_animation:$("startup-animation").checked,motion:$("motion").value,accent:$("accent").value,density:$("density").value,live_range:Number($("live-range").value)});put("save-status","Guardado");await poll();syncSettings();toast("Preferencias guardadas.")}catch{put("save-status","No se pudo guardar.")}});
$("diagnostic").addEventListener("click",async()=>{const b=$("diagnostic");b.disabled=true;put("diagnostic-result","Midiendo…");try{const d=await request("api/diagnostics",{});put("diagnostic-result",d.error||("Gateway "+d.gateway+" · Latencia media: "+(d.latency_ms===null?"sin respuesta":nf.format(d.latency_ms)+" ms")+" · Pérdida: "+nf.format(d.loss_percent)+"%"))}catch{put("diagnostic-result","No se pudo realizar la prueba.")}finally{b.disabled=false}});
function setLiveRange(value){
    liveRange=[30,60,120].includes(value)?value:120;
    document.querySelectorAll("[data-range]").forEach(x=>{const selected=Number(x.dataset.range)===liveRange;x.classList.toggle("active",selected);x.setAttribute("aria-pressed",selected?"true":"false")});
}
function applyPersonalization(c){
    document.documentElement.dataset.accent=["radar","ocean","iris","ember"].includes(c.accent)?c.accent:"radar";
    document.documentElement.dataset.density=c.density==="compact"?"compact":"comfortable";
    const preferred=[30,60,120].includes(c.live_range)?c.live_range:120;
    if(lastPreferredRange!==preferred){setLiveRange(preferred);lastPreferredRange=preferred}
}
document.querySelectorAll("[data-range]").forEach(b=>b.addEventListener("click",()=>{setLiveRange(Number(b.dataset.range));if(state)drawLive()}));
$("accent").addEventListener("change",()=>{$("accent-swatch").dataset.preset=$("accent").value});
$("pause").addEventListener("click",()=>{graphPaused=!graphPaused;pausedSeries=graphPaused?(state?.series||[]).map(x=>({...x})):null;$("pause").textContent=graphPaused?"Reanudar gráfica":"Pausar gráfica";$("pause").setAttribute("aria-pressed",graphPaused?"true":"false");if(state){if(!graphPaused)renderState();else drawLive()}});
let vpnData=null,worldLoaded=false,worldLoading=null,vpnBusy=false;
const mapRows=new Map();
function mapText(group,attrs,label){const t=svg("text",attrs);t.textContent=label;group.append(t)}
function drawAtlasGrid(){
    const grid=$("map-grid"),labels=$("map-annotations");
    grid.replaceChildren();labels.replaceChildren();
    for(let lon=-180;lon<=180;lon+=30){
        const x=(lon+180)*2.5;
        grid.append(svg("line",{x1:x,x2:x,y1:0,y2:375,class:"atlas-grid-line"}));
        if(lon!==-180&&lon!==180)mapText(labels,{x,y:384,"text-anchor":"middle",class:"atlas-coordinate"},lon===0?"0°":Math.abs(lon)+"°"+(lon<0?" O":" E"));
    }
    for(let lat=-60;lat<=60;lat+=30){
        const y=(85-lat)*2.5;
        grid.append(svg("line",{x1:0,x2:900,y1:y,y2:y,class:lat===0?"atlas-equator":"atlas-grid-line"}));
        mapText(labels,{x:-6,y:y+3,"text-anchor":"end",class:"atlas-coordinate"},lat===0?"0°":Math.abs(lat)+"°"+(lat<0?" S":" N"));
    }
    for(const [x,y,name] of [[75,246,"OCÉANO PACÍFICO"],[332,165,"ATLÁNTICO"],[641,266,"ÍNDICO"],[852,242,"PACÍFICO"]]){
        mapText(labels,{x,y,"text-anchor":"middle",class:"atlas-ocean"},name);
    }
}
function mapMarker(code,kind){
    const row=mapRows.get(code);
    if(!row||!row.anchor)return;
    const [x,y]=row.anchor,g=svg("g",{transform:"translate("+x+" "+y+")",class:"atlas-marker "+kind});
    if(kind==="origin"){
        g.append(svg("circle",{r:11,class:"atlas-pin-halo"}),svg("circle",{r:6,class:"atlas-pin-ring"}),svg("circle",{r:2.5,class:"atlas-pin-core"}));
    }else{
        g.append(svg("path",{d:"M 0,-13 L 13,0 L 0,13 L -13,0 Z",class:"atlas-pin-target"}));
    }
    const title=svg("title",{});title.textContent=row.label+" · "+(kind==="origin"?"Última IP verificada":"Destino seleccionado");g.append(title);
    $("map-markers").append(g);
}
function markMap(){
    const selected=$("vpn-country").value,geo=state?.geo||{},verified=geo.error?"":geo.code||"";
    const map=$("world-map");const markerKey=selected+"|"+verified;
    if(map.dataset.markerKey!==markerKey){
        map.dataset.markerKey=markerKey;
        for(const p of $("map-countries").querySelectorAll("[data-code]")){
            p.classList.toggle("target",p.dataset.code===selected);
            p.classList.toggle("verified",p.dataset.code===verified);
        }
        $("map-markers").replaceChildren();
        // On the same country the cyan diamond surrounds the verified green ring.
        mapMarker(verified,"origin");mapMarker(selected,"destination");
    }
    const selectedRow=mapRows.get(selected);
    const currentName=(!geo.error&&geo.country)||mapRows.get(verified)?.label||"Sin verificar";
    put("map-current-country",currentName);
    put("map-current-detail",geo.error?"Última consulta sin resultado.":!geo.checked?"Verifica tu IP para marcar la ubicación.":(!mapRows.has(verified)?"País verificado sin marcador en este mapa.":"Consulta "+new Date(geo.checked*1000).toLocaleTimeString("es-ES")+" · ubicación por país"));
    put("map-selected-country",selectedRow?.label||"Sin seleccionar");
    put("map-selected-detail",selectedRow?(selected===verified?"Coincide con la última IP verificada.":"Selección local; no confirma conexión."):"Cambiar la selección no cambia tu conexión.");
    $("vpn-connect").disabled=vpnBusy||!vpnData?.available||!selected||!$("vpn-paid").checked;
    $("vpn-fastest").disabled=vpnBusy||!vpnData?.available;
}
function renderVpn(){
    if(!state)return;
    put("vpn-tunnel",(state.tunnels||[]).map(n=>state.interfaces?.find(i=>i.name===n)?.display_name||n).join(", ")||(state.metadata_stale?"Estado no disponible":"No detectado"));
    put("vpn-current-country",state.geo?.error?"Sin verificar":state.geo?.country||"Sin verificar");markMap();
}
async function loadAtlas(){
    if(worldLoaded)return;
    if(worldLoading)return worldLoading;
    show("map-wait",true);put("map-wait","Cargando mapa local…");
    worldLoading=(async()=>{
        try{
            const rows=await request("world.json");let names;try{names=new Intl.DisplayNames(["es"],{type:"region"})}catch{}
            const countries=rows.map(x=>({...x,label:names?.of(x.code)||x.name})).sort((a,b)=>a.label.localeCompare(b.label,"es"));
            const root=$("map-countries"),select=$("vpn-country");
            const shapes=document.createDocumentFragment(),options=document.createDocumentFragment();
            drawAtlasGrid();
            for(const r of countries){
                mapRows.set(r.code,r);
                const shape=r.path?svg("path",{d:r.path,"fill-rule":"evenodd"}):svg("circle",{cx:r.point[0],cy:r.point[1],r:3});
                shape.setAttribute("class","country-shape");shape.dataset.code=r.code;
                // All countries are also accessible with the native keyboard selector.
                const tip=svg("title",{});tip.textContent=r.label+" ("+r.code+")";shape.append(tip);
                shape.addEventListener("click",()=>{select.value=r.code;markMap()});
                shapes.append(shape);
                const option=element("option","",r.label+" ("+r.code+")");option.value=r.code;options.append(option);
            }
            root.replaceChildren(shapes);select.append(options);
            worldLoaded=true;$("world-map").dataset.markerKey="";
            show("map-wait",false);markMap();
        }catch(e){put("map-wait","No se pudo cargar el mapa local.");throw e}
        finally{worldLoading=null}
    })();
    return worldLoading;
}
async function loadVpn(){
    // The offline atlas is usable even if Proton CLI is absent or its status fails.
    try{await loadAtlas()}catch(e){put("vpn-result",e.message)}
    try{
        vpnData=await request("api/vpn");put("vpn-cli-status",vpnData.supported===false?"No disponible en Windows":vpnData.available?"CLI detectada":"CLI no instalada");
        $("vpn-cli-status").classList.toggle("is-available",vpnData.available);if(vpnData.supported===false)put("vpn-result","El mapa y la consulta IP funcionan; el control de Proton VPN no está disponible en Windows.");
    }catch(e){vpnData=null;put("vpn-cli-status","Estado no disponible");$("vpn-cli-status").classList.remove("is-available");put("vpn-result",e.message)}
    renderVpn();markMap();
}
async function vpnConnect(mode){
    const country=$("vpn-country").value;
    if(!window.confirm(mode==="country"?"¿Solicitar a Proton la conexión a "+country+"? Puede interrumpir temporalmente Internet.":"¿Solicitar a Proton la conexión recomendada? Puede interrumpir temporalmente Internet."))return;
    vpnBusy=true;markMap();put("vpn-result","Solicitando conexión al cliente oficial…");
    try{const r=await request("api/vpn/connect",mode==="country"?{mode,country,paid:$("vpn-paid").checked}:{mode});put("vpn-result",r.error||r.message);await poll()}catch(e){put("vpn-result",e.message)}finally{vpnBusy=false;markMap()}
}
$("vpn-country").addEventListener("change",markMap);$("vpn-paid").addEventListener("change",markMap);
$("vpn-refresh").addEventListener("click",loadVpn);$("vpn-connect").addEventListener("click",()=>vpnConnect("country"));
$("vpn-fastest").addEventListener("click",()=>vpnConnect("fastest"));
$("vpn-check-ip").addEventListener("click",async()=>{const b=$("vpn-check-ip");b.disabled=true;try{const d=await request("api/geo",{});if(state){state.geo=d;renderGeo();renderVpn()}put("vpn-result",d.error||"País verificado: "+d.country)}catch(e){put("vpn-result",e.message)}finally{b.disabled=false}});
$("start-capture").addEventListener("click",async()=>{try{const r=await request("api/capture/start",{});toast(r.error||"Autoriza el diálogo de permisos.");await poll()}catch(e){toast(e.message)}});
$("stop-capture").addEventListener("click",async()=>{try{await request("api/capture/stop",{});await poll()}catch(e){toast(e.message)}});
let updateData=null,updateBusy=false;
function renderUpdate(d){
    updateData=d;
    put("update-current",d.current);put("update-target",d.latest||d.available||"—");
    put("update-channel",({idle:"Sin consultar",current:"Al día",available:"Cambios disponibles",full_available:"Paquete completo",staged:"Preparada",untrusted:"Sin confianza",unavailable:"No disponible",error:"Error de consulta",installer:"Instalador disponible"})[d.status]||"No disponible");
    put("update-trust",(d.installer_mode||d.status==="installer")?"Instalador manual; comprueba SHA-256. No se ha verificado firma de código.":d.trusted_key?"Clave pública local disponible. Los datos descargados se verifican antes de preparar.":"Canal sin clave pública de confianza. Descarga bloqueada.");
    put("update-channel-description",d.installer_mode?"Canal estable · instalador manual":d.status==="installer"?"Canal estable · instalador manual alternativo":d.appimage_mode?"Canal estable · AppImage por bloques":"Canal estable · archivos diferenciales");
    show("update-installer",d.status==="installer");if(d.status==="installer"){put("update-installer-url",d.download_url);put("update-checksum-url",d.checksum_url||"Consulta SHA256SUMS en la release.");}
    const canStage=["available","full_available"].includes(d.status);
    const hasEstimate=canStage&&Number.isFinite(d.download_bytes)&&d.download_bytes>=0;
    show("update-plan",hasEstimate);
    if(hasEstimate){
        let text="Descarga: "+bytes(d.download_bytes)+" · Reutilización: "+bytes(d.reuse_bytes||0);
        if(d.changed_files?.length)text+=" · "+d.changed_files.length+" archivo(s) modificado(s): "+d.changed_files.join(", ");
        if(Number.isInteger(d.changed_blocks))text+=" · "+d.changed_blocks+" bloque(s) faltante(s)";
        if(d.full_required)text+=" · Se requiere confirmación de descarga completa";
        put("update-plan",text);
    }
    put("update-stage",d.full_required||d.status==="full_available"?"Descargar completo…":"Descargar cambios");
    put("update-result",d.message);$("update-stage").disabled=updateBusy||!canStage;$("update-check").disabled=updateBusy;
    show("update-install",d.status==="staged");
    if(d.status==="staged"){
        if(d.appimage_mode){
            put("update-install-guide","Cierra WireGauge y abre manualmente esta nueva AppImage desde tu gestor de archivos:");
            put("update-command",d.stage+"\nSHA-256: "+d.sha256);
        }else{
            put("update-install-guide","Cierra la ventana y detén el servicio. Aplica desde tu terminal:");
            put("update-command","systemctl --user stop wiregauge.service\nwiregauge update-apply "+d.available+" --confirm\nsystemctl --user start wiregauge.service");
        }
    }
}
async function updateStatus(){if(updateBusy)return;try{renderUpdate(await request("api/update"))}catch(e){put("update-result",e.message)}}
async function updateAction(stage){
    if(updateBusy)return;
    let full=false;
    if(stage){
        if(!["available","full_available"].includes(updateData?.status)||!updateData.available)return;
        full=updateData.full_required===true||updateData.status==="full_available";
        const estimate=Number.isFinite(updateData.download_bytes)?" ("+bytes(updateData.download_bytes)+")":"";
        const prompt=full?"No hay suficiente reutilización diferencial. ¿Confirmas la descarga completa"+estimate+" de WireGauge "+updateData.available+"? No se instalará todavía.":"¿Descargar únicamente los cambios"+estimate+" de WireGauge "+updateData.available+"? No se instalará todavía.";
        if(!window.confirm(prompt))return;
    }
    updateBusy=true;$("update-stage").disabled=true;$("update-check").disabled=true;
    put("update-result",stage?"Descargando y verificando firma y SHA-256…":"Consultando el canal estable y calculando los cambios…");
    try{const d=await request(stage?"api/update/stage":"api/update/check",stage?{version:updateData.available,confirm:true,confirm_full:full}:{});updateBusy=false;renderUpdate(d)}
    catch(e){updateBusy=false;put("update-result",e.message);$("update-check").disabled=false;$("update-stage").disabled=!["available","full_available"].includes(updateData?.status)}
}
$("copy-installer").addEventListener("click",async()=>{try{await navigator.clipboard.writeText($("update-installer-url").textContent);toast("Enlace copiado.")}catch{toast("Copia el enlace manualmente.")}});
$("update-check").addEventListener("click",()=>updateAction(false));$("update-stage").addEventListener("click",()=>updateAction(true));
// The opening signature remains until a dashboard render (or its explicit
// error state) and the minimum visibly painted duration have both completed.
function createStartupGate(startupRadar,rootPrefs){
    if(!startupRadar)return ()=>{};
    const reduceMotion=window.matchMedia("(prefers-reduced-motion: reduce)");
    const skipEvents=["pointerdown","keydown","wheel"];
    const minimum=1500,fadeDuration=560;
    let readyTimer,cleanupTimer,finished=false,exiting=false,settled=false,paintedAt=null,paintGeneration=0;
    const visible=()=>document.visibilityState!=="hidden";
    function finishStartup(){
        if(finished)return;finished=true;paintGeneration++;
        clearTimeout(readyTimer);clearTimeout(cleanupTimer);startupRadar.remove();
        for(const event of skipEvents)window.removeEventListener(event,finishStartup,true);
        reduceMotion.removeEventListener?.("change",finishStartup);
        document.removeEventListener("visibilitychange",visibilityChanged);
    }
    function flyToBrand(){
        const logo=startupRadar.querySelector(".startup-logo"),brand=document.querySelector(".brand img");
        if(finished||!logo||!brand||!logo.animate)return;
        const a=logo.getBoundingClientRect(),b=brand.getBoundingClientRect();
        if(!a.width||!b.width||b.right<0||b.bottom<0||b.top>innerHeight)return;
        const x=b.x+b.width/2-a.x-a.width/2,y=b.y+b.height/2-a.y-a.height/2,scale=b.width/a.width;
        logo.animate([{transform:"translate(0,0) scale(1)"},{transform:`translate(${x}px,${y}px) scale(${scale})`}],
            {duration:fadeDuration,easing:"cubic-bezier(.45,0,.22,1)",fill:"forwards"});
    }
    function tryExit(){
        clearTimeout(readyTimer);
        if(finished||exiting||!settled||paintedAt===null||!visible())return;
        const remaining=minimum-(performance.now()-paintedAt);
        if(remaining>0){readyTimer=setTimeout(tryExit,remaining);return}
        exiting=true;flyToBrand();startupRadar.classList.add("startup-exiting");
        // Fallback only after an actual exit has begun, never to hide a loading screen.
        cleanupTimer=setTimeout(finishStartup,fadeDuration+200);
    }
    function armPaint(){
        if(finished||exiting||!visible())return;
        const generation=++paintGeneration;
        // Two frames ensure the splash was painted, including WebViews which
        // initialize while hidden or resize during their first presentation.
        requestAnimationFrame(()=>requestAnimationFrame(()=>{
            if(finished||exiting||generation!==paintGeneration||!visible())return;
            paintedAt=performance.now();tryExit();
        }));
    }
    function visibilityChanged(){
        if(!visible()){paintGeneration++;paintedAt=null;clearTimeout(readyTimer)}
        else if(!exiting){armPaint()}
    }
    if(rootPrefs.startup!=="on"||rootPrefs.motion==="reduce"||reduceMotion.matches){finishStartup();return ()=>{}}
    for(const event of skipEvents)window.addEventListener(event,finishStartup,{capture:true,once:true});
    reduceMotion.addEventListener?.("change",finishStartup,{once:true});
    document.addEventListener("visibilitychange",visibilityChanged);
    startupRadar.addEventListener("animationend",e=>{if(exiting&&e.target===startupRadar)finishStartup()});
    armPaint();
    return ()=>{settled=true;if(rootPrefs.motion==="reduce"){finishStartup();return}tryExit()};
}
startupSettled=createStartupGate($("startup-radar"),document.documentElement.dataset);
poll();setInterval(poll,1500);


// Speed test is user-initiated; the backend owns the run so navigation does not restart it.
let speedState=null,speedRequest=false,speedTimer=0,speedRevision=0;
const speedPhases={idle:"Lista",latency:"Midiendo latencia",download:"Descargando",upload:"Subiendo",
    completed:"Completada",failed:"Prueba incompleta",cancelled:"Cancelada"};
const speedStages=["latency","download","upload"];
function renderSpeedTest(data){
    if(!data||!Object.hasOwn(speedPhases,data.phase))return;
    speedState=data;
    const running=data.running===true;
    put("speed-phase",data.cancel_requested&&running?"Cancelando":speedPhases[data.phase]);
    put("speed-down",speed(data.download_bytes_per_s));put("speed-up",speed(data.upload_bytes_per_s));
    const ms=v=>typeof v==="number"&&Number.isFinite(v)&&v>=0?nf.format(v)+" ms":"—";
    put("speed-latency",ms(data.latency_ms));put("speed-jitter",ms(data.jitter_ms));
    put("speed-down-sample",data.download_sample_bytes!=null?"Muestra: "+bytes(data.download_sample_bytes):"Sin medir");
    put("speed-up-sample",data.upload_sample_bytes!=null?"Muestra: "+bytes(data.upload_sample_bytes):"Sin medir");
    put("speed-payload",data.id?bytes(data.scheduled_payload_bytes)+" / "+bytes(data.max_payload_bytes):"—");
    let message=data.cancel_requested&&running?"Cancelando al finalizar la solicitud HTTPS en curso…":
        data.phase==="completed"?"Prueba completada. Resultados de las últimas muestras válidas.":
        data.phase==="failed"?(data.error||"No fue posible finalizar la prueba.") :
        data.phase==="cancelled"?"Prueba cancelada. Los resultados parciales siguen visibles.":
        data.phase==="idle"?"Selecciona un modo para empezar.":"Midiendo la ruta de salida de tu sistema…";
    if($("speed-status").textContent!==message)put("speed-status",message);
    const active=speedStages.indexOf(data.phase);
    document.querySelectorAll("[data-speed-stage]").forEach((el,index)=>{
        const done=data.phase==="completed" || (active>=0&&index<active) ||
            (index===0&&data.latency_ms!=null) || (index===1&&data.download_bytes_per_s!=null&&data.phase!=="download") ||
            (index===2&&data.upload_bytes_per_s!=null&&data.phase==="completed");
        el.classList.toggle("complete",done);
        el.classList.toggle("active",running&&index===active);
        if(running&&index===active)el.setAttribute("aria-current","step");else el.removeAttribute("aria-current");
    });
    $("speed-start").disabled=running||speedRequest;
    $("speed-cancel").disabled=!running||data.cancel_requested||speedRequest;
    $("speed-mode").disabled=running||speedRequest;
}
function scheduleSpeedTest(){
    clearTimeout(speedTimer);
    // Continue observing a run even if the user switches to the dashboard.
    if(currentView==="speedtest"||speedState?.running)speedTimer=setTimeout(refreshSpeedTest,speedState?.running?700:3500);
}
async function refreshSpeedTest(){
    if(speedRequest)return;
    speedRequest=true;const revision=++speedRevision;
    const abort=new AbortController(),timeout=setTimeout(()=>abort.abort(),5000);
    try{
        const data=await request("api/speedtest",undefined,abort.signal);
        if(revision===speedRevision){speedRequest=false;renderSpeedTest(data)}
    }catch{
        if(revision===speedRevision)put("speed-status","No se pudo consultar la medición. Reintentando…");
    }finally{
        clearTimeout(timeout);
        if(revision===speedRevision){speedRequest=false;scheduleSpeedTest()}
    }
}
async function speedAction(cancel){
    if(speedRequest||!speedState||(!cancel&&speedState?.running)||(cancel&&!speedState?.running))return;
    speedRequest=true;const revision=++speedRevision;clearTimeout(speedTimer);
    $("speed-start").disabled=true;$("speed-cancel").disabled=true;$("speed-mode").disabled=true;
    const abort=new AbortController(),timeout=setTimeout(()=>abort.abort(),5000);
    try{
        const data=await request(cancel?"api/speedtest/cancel":"api/speedtest/start",
            cancel?{id:speedState.id}:{mode:$("speed-mode").value,confirm:true},abort.signal);
        if(revision===speedRevision){speedRequest=false;renderSpeedTest(data)}
    }catch(e){
        if(revision===speedRevision){put("speed-status",e.message);toast(e.message)}
    }finally{
        clearTimeout(timeout);
        if(revision===speedRevision){speedRequest=false;void refreshSpeedTest()}
    }
}
$("speed-mode").addEventListener("change",()=>put("speed-budget",$("speed-mode").value==="full"?
    "Hasta 27,85 MB de carga útil, más sobrecarga. Las muestras aumentan según la velocidad.":
    "Hasta 2,4 MB de datos de prueba, más sobrecarga de red. Usa muestras mayores solo si la conexión es rápida."));
$("speed-start").addEventListener("click",()=>speedAction(false));
$("speed-cancel").addEventListener("click",()=>speedAction(true));
