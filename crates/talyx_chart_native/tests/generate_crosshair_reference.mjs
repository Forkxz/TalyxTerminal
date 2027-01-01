// Execute exact original web price-key/upperBound/navigation method literals
// against checked-in canonical fixture rows. A minimal fake view records the
// original method's decisions; it does not reimplement the expected algorithm.
import {readFileSync,writeFileSync,mkdtempSync,rmSync} from "node:fs";
import {tmpdir} from "node:os";
import {join} from "node:path";
import {pathToFileURL} from "node:url";
import {createHash} from "node:crypto";
const read=path=>readFileSync(new URL(path,import.meta.url),"utf8");
const binding=read("../../../modules/chart/frontend/chart/binding.ts");
const map=read("../../../modules/chart/frontend/engine/timeMap.ts");
const nav=read("../../../modules/chart/frontend/engine/chartViewNavigation.ts");
const slice=(src,start,end)=>{
  const a=src.indexOf(start),b=src.indexOf(end,a+start.length);
  if(a<0||b<a)throw Error("Original source moved: "+start);
  return src.slice(a,b);
};
const priceKey=slice(binding,"export function crosshairPriceKey(","export interface BindingEvents");
const upper=slice(map,"export function upperBound(","/** A straight drawing");
const method=slice(nav,"  showCrosshairAt(time:","  /** Show the bars between two times");
const source=priceKey+"\n"+upper+"\nexport class TestNavigation {\n"+method+"\n}";
const dir=mkdtempSync(join(tmpdir(),"talyx-crosshair-reference-"));
try{
  const p=join(dir,"reference.ts");writeFileSync(p,source);
  const {crosshairPriceKey,TestNavigation}=await import(pathToFileURL(p).href);
  const frames=read("./fixtures/alert_chart_fixture.ndjson").trim().split("\n").map(JSON.parse);
  const base=frames[0].document;
  const clones=[
    ["same",{},{}], ["different interval",{},{timeframe:"5m"}],
    ["different instrument",{instrumentId:"reference-other"},{}],
    ["mark",{},{priceBasis:"mark"}],["split",{},{adjustment:"split"}],
    ["anchor",{},{adjustmentAnchor:"earliest"}],["import",{},{importId:"csv-1"}],
    ["default-null",{},{priceBasis:null,adjustment:null,adjustmentAnchor:null,importId:null}],
  ].map(([name,instrument,series])=>{
    const doc={...base,instrument:{...base.instrument,...instrument},series:{...base.series,...series}};
    return {name,doc,key:crosshairPriceKey(doc),same:crosshairPriceKey(doc)===crosshairPriceKey(base)};
  });
  const indices=[0,1,4,5,6,7];
  const rows=frames[1];
  const bars=Object.fromEntries(["time","closeTime","open","high","low","close","volume"].map(k=>[k,indices.map(i=>rows[k][i])]));
  const tests=[
    ["before",bars.time[0]-1],["first-open",bars.time[0]],["first-last-ms",bars.closeTime[0]-1],
    ["next-open",bars.time[1]],["gap-start",bars.closeTime[1]],["gap-middle",bars.time[2]-1],
    ["post-gap",bars.time[2]],["inside",bars.time[3]+1234],["last-ms",bars.closeTime.at(-1)-1],
    ["last-exclusive",bars.closeTime.at(-1)],["far-future",bars.closeTime.at(-1)+100000],
    ["leave",null]
  ];
  function run(time,price,range){
    const view=new TestNavigation();let index=null,placed=null,horz=true;
    view.host={getBars:()=>bars,getMain:()=>({priceToCoordinate:p=>100-(p-bars.close[2])*20}),
      getApplied:()=>bars.time.length,getType:()=>"candles",getBox:()=>null,getPricePaneHeight:()=>200,
      chart:{clearCrosshairPosition(){placed=null},setCrosshairPosition(p,t){placed={price:p,time:t}},
        timeScale:()=>({getVisibleLogicalRange:()=>range})}};
    view.isFollowing=()=>false;view.setHorzLineVisible=value=>{horz=value};
    view.readoutListeners=[value=>{index=value}];
    view.showCrosshairAt(time,{price,hideHorzWithoutPrice:true});
    return {index,kind:placed?(horz?"price":"vertical"):"hidden",time:placed?.time??null,price:horz?(placed?.price??null):null};
  }
  const cases=tests.map(([name,time])=>({name,time,full:run(time,null,{from:0,to:5}),partial:run(time,null,{from:1,to:4})}));
  const geometry=[null,bars.close[2],bars.close[2]+100,bars.close[2]-100].map(price=>({price,result:run(bars.time[2],price,{from:0,to:5})}));
  const out={sourceSha256:createHash("sha256").update(source).digest("hex"),indices,keys:clones,cases,geometry};
  writeFileSync(new URL("./fixtures/crosshair_reference.json",import.meta.url),JSON.stringify(out)+"\n");
  console.log(clones.length,"identity references;",cases.length,"time/range cases;",geometry.length,"price projection cases");
}finally{rmSync(dir,{recursive:true,force:true})}
