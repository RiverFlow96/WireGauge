/* Execute the shipped byte formatters, including old config and unavailable values. */
"use strict";
const fs=require("fs"),vm=require("vm"),assert=require("assert"),path=require("path");
const src=fs.readFileSync(path.join(__dirname,"../wiregauge/static/app.js"),"utf8");
const context=vm.createContext({state:{config:{units:"bits"}}});
vm.runInContext(src.slice(src.indexOf("const nf="),src.indexOf("const total=")),context);
for(const [value,expected] of [[0,"0 B/s"],[1000,"1 KB/s"],[1e6,"1 MB/s"],[1e9,"1 GB/s"],[null,"—"],[undefined,"—"],[NaN,"—"],[-1,"—"]]){
    assert.equal(context.speed(value),expected);
}
assert.equal(context.speed(1000*125000),"125 MB/s","1 Gbit/s nominal link = 125 MB/s");
assert.equal(context.bytes(1000),"1 KB");
assert.equal(context.bytes(1e6),"1 MB");
assert(src.includes("speed(i.link_mbps*125000)"));
assert(!src.includes("n*=8"));
console.log("Byte units: SI rates, nominal link conversion, old settings and unknown vs zero: PASS");
