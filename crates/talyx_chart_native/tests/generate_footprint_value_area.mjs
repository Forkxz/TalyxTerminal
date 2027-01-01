// Call the original TS pure function on original Market aggregator rows;
// no native implementation is used to produce expected values.
import { readFileSync, writeFileSync } from "node:fs";
import { computeValueArea } from "../../../modules/chart/frontend/engine/footprintAggregation.ts";
const folder = new URL("./fixtures/", import.meta.url);
const source=readFileSync(new URL("footprint_market_golden.ndjson",folder),"utf8");
const records=source.trim().split("\n").map(JSON.parse).flatMap(e=>e.payload?.bars??(e.payload?.bar?[e.payload.bar]:[]));
const cases=records.map(b=>({name:`market-${b.time}-${b.volume}`,levels:b.levels,poc:b.poc,expected:computeValueArea(b.levels,b.poc)}));
// Explicit tied-neighbor, zero, absent-POC and singleton examples.
const levels=(vols)=>vols.map((totalVolume,i)=>({price:100+i,buyVolume:totalVolume,sellVolume:0,totalVolume,delta:totalVolume,buyImbalance:false,sellImbalance:false}));
for(const [name,vols,poc] of [["tie-up",[4,6,4],101],["zero",[0,0],101],["no-poc",[1,7,2],null],["single",[7],100],["empty",[],null]]){
  const l=levels(vols);cases.push({name,levels:l,poc,expected:computeValueArea(l,poc)});
}
writeFileSync(new URL("footprint_value_area_golden.json",folder),JSON.stringify(cases)+"\n");
console.log(`Original web computeValueArea: ${cases.length} cases`);
