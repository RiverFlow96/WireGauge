/* Exercise the real update center renderer with offline fixture responses. */
"use strict";
const fs=require("node:fs"),vm=require("node:vm"),assert=require("node:assert/strict"),path=require("node:path");
const nodes=new Map(),calls=[],prompts=[];let decision=false;
function $(id){if(!nodes.has(id))nodes.set(id,{textContent:"",disabled:false,visible:true});return nodes.get(id)}
const ctx=vm.createContext({
    $,put:(id,text)=>{$(id).textContent=text},show:(id,visible)=>{$(id).visible=visible},
    bytes:n=>n+" B",
    request:async(route,body)=>{calls.push({route,body});return {current:"0.6.0",available:"0.7.0",status:"staged",mode:"delta",message:"Preparada."}},
    window:{confirm:prompt=>{prompts.push(prompt);return decision}}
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
    await ctx.updateAction(true);assert.deepEqual(calls,[]);assert.deepEqual(prompts,[]);
    ctx.renderUpdate({...base,status:"error",latest:null,message:"No se pudo conectar."});
    assert.equal($("update-target").textContent,"—");
    assert.equal($("update-channel").textContent,"Error de consulta");
    assert(!$("update-installer").visible);assert($("update-stage").disabled);
    ctx.renderUpdate({...base,installer_mode:false,status:"available",available:"0.5.1",latest:"0.5.1",trusted_key:true});
    assert(!$("update-stage").disabled);assert(!$("update-installer").visible);
    const delta={...base,installer_mode:false,status:"available",mode:"delta",available:"0.7.0",latest:"0.7.0",trusted_key:true,download_bytes:7,reuse_bytes:100,changed_files:["wiregauge-backend"],full_required:false};
    ctx.renderUpdate(delta);assert.equal($("update-stage").textContent,"Descargar cambios");
    assert.match($("update-plan").textContent,/7 B.*100 B.*1 archivo/);
    assert($("update-plan").visible);await ctx.updateAction(true);assert.equal(calls.length,0);
    decision=true;await ctx.updateAction(true);assert.equal(calls.length,1);
    assert.equal(JSON.stringify(calls[0]),JSON.stringify({route:"api/update/stage",body:{version:"0.7.0",confirm:true,confirm_full:false}}));
    ctx.renderUpdate({...delta,status:"full_available",mode:"full",full_required:true,download_bytes:500,reuse_bytes:0});
    assert.equal($("update-stage").textContent,"Descargar completo…");
    decision=false;await ctx.updateAction(true);assert.equal(calls.length,1);assert.match(prompts.at(-1),/descarga completa/);
    decision=true;await ctx.updateAction(true);assert.equal(calls.length,2);assert(calls[1].body.confirm_full);
    ctx.renderUpdate({...delta,status:"staged",mode:"appimage_delta",appimage_mode:true,stage:"/private/new.AppImage",sha256:"a".repeat(64)});
    assert.match($("update-install-guide").textContent,/manualmente/);assert.match($("update-command").textContent,/SHA-256/);
    assert(!($("update-command").textContent.includes("systemctl")));
    console.log("Update discovery: secure delta estimates, explicit full consent, manual AppImage stage, network failure and equal version: PASS");
})().catch(e=>{console.error(e);process.exitCode=1});
