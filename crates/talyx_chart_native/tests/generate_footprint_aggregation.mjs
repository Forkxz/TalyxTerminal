// Direct original frontend TS implementation: no native code is involved.
import { readFileSync, writeFileSync } from "node:fs";
import { registerHooks } from "node:module";
registerHooks({resolve(specifier,context,next) {
  if (specifier.endsWith("/footprintAggregation")) specifier += ".ts";
  return next(specifier,context);
}});
const {aggregateFootprintBar} = await import("../../../modules/chart/frontend/engine/footprintAggregation.ts");
const {computeAutoFootprintStep} = await import("../../../modules/chart/frontend/engine/footprintLayout.ts");
const folder = new URL("./fixtures/",import.meta.url);
const source=readFileSync(new URL("footprint_market_golden.ndjson",folder),"utf8");
const market=source.trim().split("\n").map(JSON.parse);
const bars=market.flatMap(e=>e.payload?.bars??(e.payload?.bar?[e.payload.bar]:[]));
const cases=[];
const add=(name,bar,base,step,ratio=3,run=3)=>cases.push({
 name,bar,base,step,ratio,run,expected:aggregateFootprintBar(bar,step,base,ratio,run)
});
for(const [i,b] of bars.entries()) {
  for(const step of [.5,1,1.5,2,5]) add(`market-${i}-${step}`,b,.5,step);
}
const edge=(levels,poc)=>({...bars[0],poc,levels:levels.map(([price,buyVolume,sellVolume,totalVolume])=>({
 price,buyVolume,sellVolume,totalVolume,delta:buyVolume-sellVolume,buyImbalance:false,sellImbalance:false
})),buyImbalanceRuns:[],sellImbalanceRuns:[]});
add("negative-rounding-neutral",edge([[-.3,4,1,7],[-.2,5,0,6],[-.1,1,5,7],[0,2,2,4],[.1,0,8,9]],-.3),.1,.2,3,1);
add("poc-midpoint-tie",edge([[100,4,1,5],[102,4,1,5],[104,4,1,5],[106,4,1,5]],104),1,2);
add("contiguous-run-and-gap",edge([[100,1,0,1],[102,9,0,9],[104,9,0,9],[106,9,0,9],[112,9,0,9],[114,9,0,9]],102),1,2,3,2);
add("zero-buckets",edge([[100,0,0,0],[102,0,0,0]],100),1,2);
const stepCases=[];
for (const base of [.01,.1,.25,.5,1,2.5]) for (const target of [7,15]) for(const ppx of [0,.01,.08,.15,.45,1.5,18,123]) {
 stepCases.push({base,target,ppx,expected:computeAutoFootprintStep(base,ppx,target)});
}
writeFileSync(new URL("footprint_aggregation_golden.json",folder),JSON.stringify({cases,stepCases})+"\n");
// Same original received bars; a null request step is legal auto scope. No payload changes.
for(const e of market)e.scope.requestedStep=null;
writeFileSync(new URL("footprint_auto_market_fixture.ndjson",folder),market.map(JSON.stringify).join("\n")+"\n");
const chart=readFileSync(new URL("footprint_chart_fixture.ndjson",folder),"utf8").trim().split("\n").map(JSON.parse);
chart[0].document.display.footprint.step=null;
writeFileSync(new URL("footprint_auto_chart_fixture.ndjson",folder),chart.map(JSON.stringify).join("\n")+"\n");
console.log(`Original web aggregateFootprintBar: ${cases.length} cases, computeAutoFootprintStep: ${stepCases.length} cases`);
