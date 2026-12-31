// Executes the actual atlas functions against a tiny DOM contract fixture.
// This is a logic/structure test, not a browser layout or Wayland test.
"use strict";
const fs=require("node:fs"),vm=require("node:vm"),assert=require("node:assert/strict"),path=require("node:path");
const root=path.resolve(__dirname,"..");
class E{
    constructor(tag){this.tag=tag;this.children=[];this.attrs={};this.dataset={};this.events={};this.value="";this.textContent="";this.disabled=false;this.checked=false;}
    setAttribute(k,v){this.attrs[k]=String(v)}
    append(...xs){for(const x of xs){if(x.tag==="#fragment")this.children.push(...x.children);else this.children.push(x)}}
    replaceChildren(...xs){this.children=[];this.append(...xs)}
    addEventListener(k,fn){this.events[k]=fn}
    get classList(){return {toggle:(v,on)=>{const st=new Set((this.attrs.class||"").split(/\s+/).filter(Boolean));if(on)st.add(v);else st.delete(v);this.attrs.class=[...st].join(" ")},contains:(v)=>(this.attrs.class||"").split(/\s+/).includes(v),remove:(v)=>{this.attrs.class=(this.attrs.class||"").split(/\s+/).filter(x=>x!==v).join(" ")}}}
    querySelectorAll(s){assert.equal(s,"[data-code]");return this.children.filter(x=>x.dataset.code)}
}
const elements=new Map();
const rows=JSON.parse(fs.readFileSync(path.join(root,"wiregauge/static/world.json"),"utf8"));
const $=id=>{if(!elements.has(id))elements.set(id,new E(id));return elements.get(id)};
const svg=(tag,attrs)=>{const e=new E(tag);Object.entries(attrs).forEach(([k,v])=>e.setAttribute(k,v));return e};
const calls=[];
const ctx=vm.createContext({
    $,svg,element:(tag,cls,text)=>{let e=new E(tag);e.setAttribute("class",cls);e.textContent=text;return e},
    state:{tunnels:["wg0"],geo:{country:"Alemania",code:"DE",checked:1798732800}},
    document:{createDocumentFragment:()=>new E("#fragment")},
    put:(id,text)=>{$(id).textContent=text},show:(id,yes)=>{$(id).visible=yes},
    request:async route=>{calls.push(route);if(route==="world.json")return rows;if(route==="api/vpn")return {available:true};throw Error("Unexpected backend action "+route)},
    Intl,Date,console
});
const src=fs.readFileSync(path.join(root,"wiregauge/static/app.js"),"utf8");
vm.runInContext(src.slice(src.indexOf("let vpnData=null"),src.indexOf("async function vpnConnect")),ctx);
(async()=>{
    await vm.runInContext("Promise.all([loadVpn(),loadVpn()])",ctx);
    assert.equal(calls.filter(x=>x==="world.json").length,1,"duplicate map requests");
    assert.equal($("map-countries").children.length,rows.length);
    assert.equal($("vpn-country").children.length,rows.length);
    const byCode=code=>$("map-countries").children.find(x=>x.dataset.code===code);
    assert(byCode("DE").classList.contains("verified"));
    assert.equal($("map-markers").children.length,1);
    assert($("vpn-connect").disabled,"country action requires paid confirmation and a selection");
    byCode("US").events.click();
    assert(byCode("US").classList.contains("target"));
    assert(byCode("DE").classList.contains("verified"));
    assert.equal($("map-markers").children.length,2);
    assert($("vpn-connect").disabled);
    $("vpn-paid").checked=true;vm.runInContext("markMap()",ctx);
    assert(!$("vpn-connect").disabled);
    byCode("DE").events.click();
    assert(byCode("DE").classList.contains("target")&&byCode("DE").classList.contains("verified"));
    assert.equal($("map-markers").children.length,2);
    assert.equal($("map-markers").children.at(-1).attrs.class,"atlas-marker destination");
    ctx.state.geo={error:"offline"};
    vm.runInContext("markMap()",ctx);
    assert(!byCode("DE").classList.contains("verified"));
    assert.equal($("map-markers").children.length,1);
    assert.equal($("map-current-country").textContent,"Sin verificar");
    // Optional actual SVG export for vector rasterization, using the same JS output.
    if(process.argv[2]){
        ctx.state.geo={country:"Alemania",code:"DE",checked:1798732800};byCode("US").events.click();
        const esc=x=>String(x).replaceAll("&","&amp;").replaceAll("<","&lt;").replaceAll('"',"&quot;");
        const serialize=e=>"<"+e.tag+" "+Object.entries(e.attrs).map(([k,v])=>k+'="'+esc(v)+'"').join(" ")+">"+esc(e.textContent)+e.children.map(serialize).join("")+"</"+e.tag+">";
        const groups=["map-grid","map-countries","map-annotations","map-markers"];
        const css=fs.readFileSync(path.join(root,"wiregauge/static/style.css"),"utf8").split("/* 0.3.1:")[1];
        const tokens=Object.fromEntries(Array.from(css.matchAll(/(--atlas-[\w-]+):([^;}]+)/g)).slice(process.argv[3]==="light"?11:0,process.argv[3]==="light"?22:11).map(m=>[m[1],m[2]]));
        const mapCss=css.slice(css.indexOf(".atlas-grid-line"),css.indexOf(".map-wait")).replace(/\[data-theme="light"\] /g,"").replace(/var\((--atlas-[\w-]+)\)/g,(_,k)=>tokens[k]||"#ffffff").replaceAll("var(--mono)","monospace").replace(/transition:[^;}]+;?/g,"").replace(/font:([^;]+);/g,(_,v)=>"font-size:"+(v.match(/(\d+)px/)?.[1]||"9")+"px;font-family:monospace;");
        fs.writeFileSync(process.argv[2],'<svg xmlns="http://www.w3.org/2000/svg" width="1517" height="632" viewBox="-34 -10 948 395"><rect x="-34" y="-10" width="948" height="395" fill="'+tokens["--atlas-ocean"]+'"/><style>'+mapCss+'</style>'+groups.map(k=>"<g>"+$(k).children.map(serialize).join("")+"</g>").join("")+"</svg>");
    }
    console.log("Atlas: offline loading, concurrent requests, pointer selection, verified/selected/same-country semantics, plan guard, failure state: PASS");
})().catch(e=>{console.error(e);process.exitCode=1});
