// Direct original TS single-channel HeatmapPrimitive / buildHeatmapColumns.
// Raw fixture values are from actual Market writer/page and book_row.
import {readFileSync,writeFileSync} from "node:fs";
import {registerHooks} from "node:module";
registerHooks({resolve(s,ctx,next){
  if(s.endsWith("/footprintPrimitive"))s=s.replace(/footprintPrimitive$/,"footprintLayout.ts");
  if(s.endsWith("/footprintAggregation"))s+=".ts";
  return next(s,ctx)
}});
const {HeatmapPrimitive,buildHeatmapColumns,heatColor}=await import("../../../modules/chart/frontend/engine/heatmapPrimitive.ts");
const folder=new URL("./fixtures/",import.meta.url);
const frames=readFileSync(new URL("orderbook_market_golden.ndjson",folder),"utf8").trim().split("\n").map(JSON.parse);
const bucket=(ns)=>Math.floor(Number(BigInt(ns)/1000000n)/60000)*60000;
const snap=(time,book)=>({time,levels:[...book.bids.map(([price,qty])=>({price:Number(price),qty:Number(qty),side:"bid"})),
  ...book.asks.map(([price,qty])=>({price:Number(price),qty:Number(qty),side:"ask"}))]});
const p=new HeatmapPrimitive({background:"#000"});
for(const f of frames){
 const r=f.payload;
 if(f.kind==="history")p.mergeSnapshots(r.columns.time.map((t,i)=>snap(bucket(t),JSON.parse(r.columns.levels[i]))));
 else if(r?.type==="replace")p.mergeSnapshots(r.page.columns.time.map((t,i)=>snap(bucket(t),{bids:r.page.columns.bids[i],asks:r.page.columns.asks[i]})));
 else if(r?.type==="update")p.upsertSnapshot(snap(bucket(r.row.time),r.row));
}
const p95=p.channelP95(),cases=[];
for(const [name,xs,spacing,width,entries] of [["dense",[1,1.4,2.2,3.1],1,720,p.entries.slice(-4)],
 ["separate",[8,14,20,26],8,720,p.entries.slice(0,4)]]){
 const visible=entries.map((entry,i)=>({entry,x:xs[i]}));
 cases.push({name,xs,spacing,width,times:entries.map(e=>e.snap.time),expected:buildHeatmapColumns(visible,spacing,width)});
}
// Both book sides at one price must use max single qty in dense layout, never sum.
const edge=[
 {snap:{time:1,levels:[{price:100,qty:2,side:"bid"},{price:100,qty:7,side:"ask"}]},inferredStep:0},
 {snap:{time:2,levels:[{price:100,qty:4,side:"bid"}]},inferredStep:0}
];
cases.push({name:"same-price-single-peak",xs:[1,1.5],spacing:1,width:720,edge:edge.map(e=>e.snap),expected:buildHeatmapColumns(edge.map((entry,i)=>({entry,x:[1,1.5][i]})),1,720)});
const colors=[0,.03,.04,.4,.5,1,2].flatMap(q=>[true,false].map(dark=>({q,dark,expected:heatColor(q,dark)})));
writeFileSync(new URL("orderbook_render_reference.json",folder),JSON.stringify({p95,cases,colors})+"\n");
console.log(p.snapshotCount(),"actual original single-channel snapshots;",cases.length,"geometry and",colors.length,"color references");
