// Reference the original frontend functions directly; only resolve its
// isDarkHex re-export to the pure original source to avoid loading a DOM.
import { readFileSync, writeFileSync } from "node:fs";
import { registerHooks } from "node:module";
registerHooks({resolve(s,ctx,next){
  if(s.endsWith("/footprintPrimitive"))s=s.replace(/footprintPrimitive$/,"footprintLayout.ts");
  if(s.endsWith("/footprintAggregation"))s+=".ts";
  return next(s,ctx);
}});
const {HeatmapPrimitive,heatColor,bipolarHeatColor,buildHeatmapColumns}=await import("../../../modules/chart/frontend/engine/heatmapPrimitive.ts");
const folder=new URL("./fixtures/",import.meta.url);
const grids=[];
const colorCases=[];
const columnCases=[];
for(const mode of ["bipolar","intensity","replay"]){
 const frames=readFileSync(new URL("liquidation_heatmap_"+mode+"_golden.ndjson",folder),"utf8").trim().split("\n").map(JSON.parse);
 const g=frames.filter(f=>f.heatmapGrid).at(-1).heatmapGrid;
 const p=new HeatmapPrimitive({background:"#000000"});p.setDualChannelGrid(g);
 const p95=p.channelP95();
 grids.push({mode,p95});
 for(const dark of [true,false]){
  const levels=[...g.columns[0].levels.slice(0,4),...g.columns.at(-1).levels.filter((_,i)=>i%15===0)];
  for(const l of levels){
    const expected=g.colorMode==="intensity"?heatColor((l.longQty+l.shortQty)/Math.max(1e-9,p95.total),dark):bipolarHeatColor(l.longQty/Math.max(1e-9,p95.long),l.shortQty/Math.max(1e-9,p95.short),dark);
    colorCases.push({mode:g.colorMode,p95,dark,level:l,expected});
  }
 }
 for(const [name,xs,spacing,width] of [["dense",[1,1.5,2.2,3.1],1,720],["separate",[8,14,20,26],8,720]]){
  const input=g.columns.slice(0,4).map((c,i)=>({entry:{snap:c,inferredStep:g.priceStep},x:xs[i]}));
  columnCases.push({name:mode+"-"+name,mode,xs,spacing,width,expected:buildHeatmapColumns(input,spacing,width)});
 }
}
for(const dark of [true,false]){
 for(const mode of ["intensity","bipolar"]) {
  for(const [longQty,shortQty] of [[0,0],[.01,.02],[.04,0],[.45,.1],[.5,.5],[0,1],[2,3]]){
    const p95={total:1,long:1,short:1};
    const level={price:50000,longQty,shortQty};
    const expected=mode==="intensity"?heatColor(longQty+shortQty,dark):bipolarHeatColor(longQty,shortQty,dark);
    colorCases.push({mode,p95,dark,level,expected});
  }
 }
}
writeFileSync(new URL("liquidation_heatmap_render_reference.json",folder),JSON.stringify({grids,colorCases,columnCases})+"\n");
console.log(grids.length,"P95 grids,",colorCases.length,"color cases,",columnCases.length,"pixel column cases");
