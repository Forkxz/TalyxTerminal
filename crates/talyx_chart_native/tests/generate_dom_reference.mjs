// Direct literal extraction of existing pure DOM functions and existing
// useMemo math. No rewriting the web logic into a second expected algorithm.
import {readFileSync,writeFileSync,mkdtempSync,rmSync} from "node:fs";
import {tmpdir} from "node:os";
import {join} from "node:path";
import {pathToFileURL} from "node:url";
import {registerHooks} from "node:module";
import {createHash} from "node:crypto";
const folder=new URL("./fixtures/",import.meta.url);
const source=readFileSync(new URL("../../../modules/chart/frontend/rail/DomPanel.tsx",import.meta.url),"utf8");
const start=source.indexOf("const ROW_HEIGHT_PX =");
const end=source.indexOf("export function DomPanel(");
const bodyStart=source.indexOf("    const a = buildLadderRows(book?.asks");
const bodyEnd=source.indexOf("  }, [book?.asks",bodyStart);
if (start<0||end<start||bodyStart<end||bodyEnd<bodyStart)throw new Error("Original DOM source changed");
const pure=source.slice(start,end);
const modelBody=source.slice(bodyStart,bodyEnd);
const digest=createHash("sha256").update(pure+modelBody).digest("hex");
const temp=mkdtempSync(join(tmpdir(),"talyx-dom-ref-"));
try{
 const p=join(temp,"dom-reference.ts");writeFileSync(p,pure+"\nexport function model(book: {asks:[number,number][],bids:[number,number][]},levelsPerSide:number) {\n"+modelBody+"\n}\n");
 const {computeDomLevelsForHeight,model}=await import(pathToFileURL(p).href);
 registerHooks({resolve(s,ctx,next){if(s.endsWith("/footprintAggregation"))s+=".ts";return next(s,ctx)}});
 const {fmtCompactQty}=await import("../../../modules/chart/frontend/engine/footprintLayout.ts");
 const {formatPrice}=await import("../../../modules/chart/frontend/engine/precision.ts");
 const read=name=>readFileSync(new URL(name,folder),"utf8").trim().split("\n").map(JSON.parse);
 const live=read("orderbook_market_golden.ndjson").filter(x=>x.payload?.type==="update").at(-1).payload.row;
 const last={asks:live.asks.map(x=>x.map(Number)),bids:live.bids.map(x=>x.map(Number))};
 const replay=read("orderbook_replay_market_golden.ndjson")[1];
 const cutoff=replay.scope.replayCutoff;
 const i=replay.payload.columns.time.findLastIndex(t=>Number(BigInt(t)/1000000n)+60000<=cutoff+1);
 const historic=JSON.parse(replay.payload.columns.levels[i]);
 const cases=[];
 for(const [name,book] of [["actual session",last],["actual recorded replay",historic],
  ["empty",{asks:[],bids:[]}],["one-sided",{asks:[[100.01,.0042],[100.02,.12345]],bids:[]}],
  ["crossed",{asks:[[100,4]],bids:[[101,7]]}],["same-price",{asks:[[100,4]],bids:[[100,7]]}],
  ["out-of-order",{asks:[[102,8.25],[101,2.5],[103,.005]],bids:[[97,1e4],[99,.000009],[98,1e9]]}]]){
   for(const levels of [8,20,50])cases.push({name,book,levels,expected:model(book,levels)});
 }
 const heights=[null,0,29,30,31,260,350,410,780,2070,10000].map(h=>({h,expected:computeDomLevelsForHeight(h===null?NaN:h)}));
 const quantities=[0,1e-8,1.1e-6,.000094,.00012345,.0042,.00999,.01234,.123456,1.125,2.675,10,10.55,99.99,100.5,999,1234,12345,1234567,1234567890].map(n=>({n,expected:fmtCompactQty(n)}));
 const prices=[[-0.00004,4],[2.675,2],[1.125,2],[67213.7,1],[103.17,2],[.00012345,8],[1234.5,0],[999.995,2]].map(([n,d])=>({n,d,expected:formatPrice(n,d)}));
 writeFileSync(new URL("dom_render_reference.json",folder),JSON.stringify({sourceSha256:digest,cases,heights,quantities,prices})+"\n");
 console.log(cases.length,"ladder cases",heights.length,"heights",quantities.length,"quantity and",prices.length,"price format references");
}finally{rmSync(temp,{recursive:true,force:true});}
