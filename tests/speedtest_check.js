/* Real client functions, fake backend. Never contact the public speed test endpoint. */
"use strict";
const fs=require("fs"),vm=require("vm"),assert=require("assert/strict"),path=require("path");
const nodes=new Map(),calls=[],steps=[];
function node(id){
    if(!nodes.has(id))nodes.set(id,{textContent:"",disabled:false,value:"quick",listeners:{},
        addEventListener(k,v){this.listeners[k]=v}});
    return nodes.get(id);
}
for(const name of ["latency","download","upload"]){
    const classes=new Set();
    steps.push({dataset:{speedStage:name},classList:{toggle:(k,v)=>v?classes.add(k):classes.delete(k)},
        classes,attrs:{},setAttribute(k,v){this.attrs[k]=v},removeAttribute(k){delete this.attrs[k]}});
}
const empty={id:0,phase:"idle",running:false,cancel_requested:false,latency_ms:null,jitter_ms:null,
    download_bytes_per_s:null,upload_bytes_per_s:null,max_payload_bytes:0,scheduled_payload_bytes:0};
const started={...empty,id:1,phase:"latency",running:true,max_payload_bytes:2400000};
let next=empty;
const ctx=vm.createContext({
    $:node,put:(id,v)=>node(id).textContent=v,toast:()=>{},
    document:{querySelectorAll:()=>steps},currentView:"speedtest",nf:new Intl.NumberFormat("es-ES"),
    speed:n=>n==null?"—":n+" B/s",bytes:n=>n+" B",
    request:async(route,body)=>{calls.push({route,body});return next},
    AbortController,setTimeout:()=>1,clearTimeout:()=>{}
});
const src=fs.readFileSync(path.join(__dirname,"../wiregauge/static/app.js"),"utf8");
vm.runInContext(src.slice(src.indexOf("let speedState=null")),ctx);
(async()=>{
    assert.equal(calls.length,0);
    await ctx.refreshSpeedTest();
    assert.equal(calls[0].route,"api/speedtest");assert.equal(calls[0].body,undefined);
    assert.equal(node("speed-down").textContent,"—");assert.equal(node("speed-start").disabled,false);
    next=started;
    await ctx.speedAction(false);
    assert.equal(calls[1].route,"api/speedtest/start");
    assert.deepEqual(JSON.parse(JSON.stringify(calls[1].body)),{mode:"quick",confirm:true});
    await new Promise(resolve=>setImmediate(resolve));
    assert.equal(node("speed-start").disabled,true);assert.equal(node("speed-cancel").disabled,false);
    const before=calls.length;await ctx.speedAction(false);assert.equal(calls.length,before);
    next={...started,cancel_requested:true};
    await ctx.speedAction(true);await new Promise(resolve=>setImmediate(resolve));
    assert.equal(calls[before].route,"api/speedtest/cancel");assert.equal(calls[before].body.id,1);
    assert.equal(node("speed-cancel").disabled,true);
    ctx.renderSpeedTest({...started,phase:"completed",running:false,download_bytes_per_s:1500000,upload_bytes_per_s:200000,
        latency_ms:25,jitter_ms:2,download_sample_bytes:1000000,upload_sample_bytes:250000,scheduled_payload_bytes:1350000});
    assert.equal(node("speed-down").textContent,"1500000 B/s");assert.equal(node("speed-up").textContent,"200000 B/s");
    assert.equal(node("speed-latency").textContent,"25 ms");assert(steps.every(x=>x.classes.has("complete")));
    ctx.renderSpeedTest({...started,running:false,phase:"failed",error:"servidor no disponible"});
    assert.equal(node("speed-up").textContent,"—");assert.equal(node("speed-status").textContent,"servidor no disponible");
    assert.equal(node("speed-start").disabled,false);
    console.log("speed-test UI contract ok");
})().catch(e=>{console.error(e);process.exitCode=1});
