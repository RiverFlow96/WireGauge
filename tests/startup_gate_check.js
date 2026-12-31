/* Deterministic test of the shipped splash controller; no browser required. */
"use strict";
const fs=require("node:fs"),path=require("node:path"),vm=require("node:vm"),assert=require("node:assert/strict");
const src=fs.readFileSync(path.join(__dirname,"../wiregauge/static/app.js"),"utf8");
const gate=src.slice(src.indexOf("function createStartupGate("),src.indexOf('startupSettled=createStartupGate('));
function fixture({hidden=false,startup="on",motion="system",reduced=false}={}){
    let now=0,id=0,removed=false,exiting=false,flights=0;
    const callbacks=new Map(),windowEvents=new Map(),docEvents=new Map(),overlayEvents=new Map();
    function schedule(cb,delay){callbacks.set(++id,{cb,at:now+delay});return id}
    function advance(to){
        assert(to>=now);
        for(;;){
            const next=[...callbacks].filter(([,v])=>v.at<=to).sort((a,b)=>a[1].at-b[1].at||a[0]-b[0])[0];
            if(!next)break;callbacks.delete(next[0]);now=next[1].at;next[1].cb();
        }
        now=to;
    }
    const document={visibilityState:hidden?"hidden":"visible",querySelector:()=>({getBoundingClientRect:()=>({x:0,y:0,width:38,height:38,right:38,bottom:38,top:0})}),addEventListener:(e,cb)=>docEvents.set(e,cb),removeEventListener:e=>docEvents.delete(e)};
    const overlay={remove:()=>{removed=true},classList:{add:s=>{assert.equal(s,"startup-exiting");exiting=true}},querySelector:()=>({getBoundingClientRect:()=>({x:50,y:50,width:96,height:96}),animate:()=>flights++}),addEventListener:(e,cb)=>overlayEvents.set(e,cb)};
    const motionQuery={matches:reduced,addEventListener:(e,cb)=>windowEvents.set("motion",cb),removeEventListener:e=>windowEvents.delete("motion")};
    const window={matchMedia:()=>motionQuery,addEventListener:(e,cb)=>windowEvents.set(e,cb),removeEventListener:e=>windowEvents.delete(e)};
    const ctx=vm.createContext({window,document,innerHeight:720,performance:{now:()=>now},setTimeout:schedule,clearTimeout:i=>callbacks.delete(i),requestAnimationFrame:cb=>schedule(cb,16)});
    vm.runInContext(gate,ctx);
    const settle=ctx.createStartupGate(overlay,{startup,motion});
    return {settle,advance,setVisible(v){document.visibilityState=v?"visible":"hidden";docEvents.get("visibilitychange")?.()},event(e){windowEvents.get(e)?.()},end(){overlayEvents.get("animationend")?.({target:overlay})},get removed(){return removed},get exiting(){return exiting},get flights(){return flights}};
}
let x=fixture();x.settle();x.advance(1500);assert(!x.exiting&&!x.removed);
x.advance(1532);assert(x.exiting&&x.flights===1);x.advance(2292);assert(x.removed);
x=fixture();x.advance(4500);assert(!x.exiting&&!x.removed,"slow dashboard must not vanish");
x.settle();assert(x.exiting);x.end();assert(x.removed);
x=fixture({hidden:true});x.settle();x.advance(9999);assert(!x.exiting&&!x.removed);
x.setVisible(true);x.advance(11500);assert(!x.exiting);x.advance(11531);assert(x.exiting);x.end();assert(x.removed);
x=fixture();x.settle();x.advance(1000);x.setVisible(false);x.advance(5000);assert(!x.exiting);
x.setVisible(true);x.advance(6531);assert(!x.exiting);x.advance(6532);assert(x.exiting);
x=fixture();x.event("resize");x.advance(2000);assert(!x.removed,"native initial resize is not user interaction");
x.event("pointerdown");assert(x.removed);x.settle();x.advance(5000);assert.equal(x.flights,0);
for(const opts of [{startup:"off"},{motion:"reduce"},{reduced:true}])assert(fixture(opts).removed);
// An eventual explicit error has the same visual-ready contract as a dashboard;
// the 6s AbortController in poll prevents a stalled initial request waiting forever.
assert.match(src,/timeout=setTimeout\(\(\)=>abort\.abort\(\),6000\)/);
assert.match(src,/finally\{clearTimeout\(timeout\);refreshing=false;startupSettled\(\)\}/);
console.log("Startup gate: visible minimum, slow render, hidden-to-visible, resize, interaction, motion, and bounded state request: PASS");
