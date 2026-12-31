/* Exercise actual shipped preferences functions; no browser or network required. */
"use strict";
const fs=require("fs"),vm=require("vm"),assert=require("assert"),path=require("path");
const src=fs.readFileSync(path.join(__dirname,"../wiregauge/static/app.js"),"utf8");
const code=src.slice(src.indexOf("function setLiveRange("),src.indexOf('document.querySelectorAll("[data-range]").forEach(b=>b.addEventListener'));
const buttons=[30,60,120].map(n=>({dataset:{range:String(n)},active:false,pressed:"",classList:{toggle(_,v){this.owner.active=v}},setAttribute(_,v){this.pressed=v}}));
buttons.forEach(b=>b.classList.owner=b);
const context={document:{documentElement:{dataset:{}},querySelectorAll:()=>buttons},liveRange:120,lastPreferredRange:null};
vm.createContext(context);vm.runInContext(code,context);
context.applyPersonalization({accent:"iris",density:"compact",live_range:60});
assert.equal(context.liveRange,60);assert.equal(context.document.documentElement.dataset.accent,"iris");assert.equal(context.document.documentElement.dataset.density,"compact");assert.equal(buttons[1].pressed,"true");
context.setLiveRange(30);context.applyPersonalization({accent:"ocean",density:"comfortable",live_range:60});
assert.equal(context.liveRange,30,"poll must not reset manually selected chart range");
context.applyPersonalization({accent:"invalid",density:"bad",live_range:120});assert.equal(context.liveRange,120);
assert.equal(context.document.documentElement.dataset.accent,"radar");assert.equal(context.document.documentElement.dataset.density,"comfortable");
assert.equal(buttons.filter(b=>b.pressed==="true").length,1);
console.log("Personalization: persistent preferences, manual chart range preservation, invalid fallback, aria-pressed: PASS");
