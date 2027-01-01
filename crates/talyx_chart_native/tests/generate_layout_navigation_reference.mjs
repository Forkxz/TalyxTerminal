// The exact original web pure clamp/centering functions, evaluated directly.
import {readFileSync,writeFileSync,mkdtempSync,rmSync} from "node:fs";
import {tmpdir} from "node:os";
import {join} from "node:path";
import {pathToFileURL} from "node:url";
import {createHash} from "node:crypto";
const read=path=>readFileSync(new URL(path,import.meta.url),"utf8");
const layout=read("../../../modules/chart/frontend/chart/layoutSync.ts");
const navigation=read("../../../modules/chart/frontend/engine/chartViewNavigation.ts");
const scale=read("../../../modules/chart/frontend/engine/chartViewScale.ts");
const slice=(src,start,end)=>{
  const a=src.indexOf(start),b=src.indexOf(end,a+start.length);
  if(a<0||b<a)throw Error("Original source moved");
  return src.slice(a,b);
};
const margin=scale.match(/^export const RIGHT_MARGIN = \d+;/m)?.[0];
if(!margin)throw Error("original RIGHT_MARGIN absent");
const source=margin+"\n"+
  slice(layout,"export function clampSyncedDateRange(","export function createLayoutSyncDispatcher")+
  slice(navigation,"export function centeredRange(","export interface CrosshairAt");
const tmp=mkdtempSync(join(tmpdir(),"talyx-nav-reference-"));
try {
  const p=join(tmp,"ref.ts");writeFileSync(p,source);
  const {clampSyncedDateRange,centeredRange}=await import(pathToFileURL(p).href);
  const dateCases=[
    [1000,5000,null,null],[1000,5000,5000,null],[1000,5000,4000,null],
    [1000,5000,2000,4000],[1000,5000,2000,6000],[1000,5000,2000,500],
    [4000,5000,2000,4000],[1000,1001,1000,null],[1000,5000,500,4800],
    [1000,5000,900,1200],[-5000,1000,-1000,null],[1000,5000,3999,4000]
  ].map(([from,to,target,source])=>({from,to,target,source,expected:clampSyncedDateRange({fromTime:from,toTime:to},target,source)}));
  const centers=[
    [10,0,20,100],[3,5,25,100],[98,20,40,100],[0,0,40,10],[4,0,40,10],
    [0,0,20,1],[1,0,20,3],[79.2,0,25,80],[6.5,-8,2,80],[300,30,60,100]
  ].map(([at,from,to,bars])=>({at,from,to,bars,expected:centeredRange(at,{from,to},bars)}));
  writeFileSync(new URL("./fixtures/layout_navigation_reference.json",import.meta.url),JSON.stringify({
    sourceSha256:createHash("sha256").update(source).digest("hex"),dateCases,centers
  })+"\n");
  console.log(dateCases.length,"original replay range cases and",centers.length,"centering cases");
}finally{rmSync(tmp,{recursive:true,force:true})}
