/* Exercise the real update center renderer with offline fixture responses. */
"use strict";
const fs=require("node:fs"),vm=require("node:vm"),assert=require("node:assert/strict"),path=require("node:path");
const nodes=new Map(),calls=[];
function $(id){if(!nodes.has(id))nodes.set(id,{textContent:"",disabled:false,visible:true});return nodes.get(id)}
const ctx=vm.createContext({
    $,put:(id,text)=>{$(id).textContent=text},show:(id,visible)=>{$(id).visible=visible},
    request:async()=>{calls.push("request");throw Error("unexpected request")},
    window:{confirm:()=>{throw Error("manual download must not prompt to stage")}}
});
const src=fs.readFileSync(path.join(__dirname,"../wiregauge/static/app.js"),"utf8");
vm.runInContext(src.slice(src.indexOf("let updateData=null"),src.indexOf('$("copy-installer").addEventListener')),ctx);
const base={current:"0.5.0",latest:"0.5.0",available:null,installer_mode:true,message:"Ya tienes la última versión estable."};
ctx.renderUpdate({...base,status:"current"});
assert.equal($("update-target").textContent,"0.5.0");
assert.equal($("update-channel").textContent,"Al día");
assert($("update-stage").disabled);assert(!$("update-installer").visible);
ctx.renderUpdate({...base,installer_mode:false,status:"installer",latest:"0.5.1",available:"0.5.1",download_url:"https://github.com/RiverFlow96/WireGauge/releases/download/v0.5.1/WireGauge-v0.5.1-linux-x86_64.AppImage",checksum_url:"https://github.com/RiverFlow96/WireGauge/releases/download/v0.5.1/SHA256SUMS"});
assert.equal($("update-target").textContent,"0.5.1");
assert($("update-installer").visible);assert($("update-stage").disabled);
assert.match($("update-checksum-url").textContent,/SHA256SUMS$/);
assert.match($("update-trust").textContent,/Instalador manual/);
(async()=>{
    await ctx.updateAction(true);assert.deepEqual(calls,[]);
    ctx.renderUpdate({...base,status:"error",latest:null,message:"No se pudo conectar."});
    assert.equal($("update-target").textContent,"—");
    assert.equal($("update-channel").textContent,"Error de consulta");
    assert(!$("update-installer").visible);assert($("update-stage").disabled);
    ctx.renderUpdate({...base,installer_mode:false,status:"available",available:"0.5.1",latest:"0.5.1",trusted_key:true});
    assert(!$("update-stage").disabled);assert(!$("update-installer").visible);
    console.log("Update discovery: equal, manual alternative, checksum, blocked staging, network error, signed source available: PASS");
})().catch(e=>{console.error(e);process.exitCode=1});
