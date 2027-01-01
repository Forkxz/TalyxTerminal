// Direct literal original TypeScript geometry function and declarations.
// No native geometry participates in the reference.
import {readFileSync,writeFileSync,mkdtempSync,rmSync} from "node:fs";
import {tmpdir} from "node:os";
import {join} from "node:path";
import {pathToFileURL} from "node:url";
import {createHash} from "node:crypto";
const folder=new URL("./fixtures/",import.meta.url);
const source=readFileSync(new URL("../../../modules/chart/frontend/engine/realizedLiquidationsPrimitive.ts",import.meta.url),"utf8");
const start=source.indexOf("export const DEFAULT_PROFILE_WIDTH_RATIO");
const end=source.indexOf("export class RealizedLiquidationsPrimitive");
if(start<0||end<start)throw new Error("original source changed");
const pure=source.slice(start,end);
const temp=mkdtempSync(join(tmpdir(),"talyx-realized-ref-"));
try{
 const p=join(temp,"profile.ts");
 // defaultRealizedLiqColors not invoked by pure geometry; its imported
 // resolver is left intact but unused. Type-only Row reference is erased.
 writeFileSync(p,pure);
 const {computeRealizedProfileBars}=await import(pathToFileURL(p).href);
 const cases=[];
 for(const name of ["left","right","visible","replay"]){
   const frame=readFileSync(new URL("realized_profile_"+name+"_golden.ndjson",folder),"utf8").trim().split("\n").map(JSON.parse).filter(f=>f.profileRows).at(-1);
   for(const dock of ["left","right"])for(const width of [90,800,1440]){
      const priceToY=p=>400-(p-50000)*.5;
      const height=760,widthRatio=.22;
      cases.push({name,dock,width,height,widthRatio,expected:computeRealizedProfileBars(frame.profileRows,{mediaWidth:width,mediaHeight:height,dock,widthRatio,priceToY})});
   }
 }
 const edge=[
 {priceLow:50000,priceHigh:50010,priceMid:50005,longUsd:60000,shortUsd:40000},
 {priceLow:50050,priceHigh:50060,priceMid:50055,longUsd:0,shortUsd:50000},
 {priceLow:50070,priceHigh:50080,priceMid:50075,longUsd:0,shortUsd:0},
 {priceLow:53000,priceHigh:53100,priceMid:53050,longUsd:50,shortUsd:100},
 ];
 for(const dock of ["left","right"]) {
   const priceToY=p=>p===50010?null:400-(p-50000)*2;
   cases.push({name:"edge",rows:edge,dock,width:800,height:500,widthRatio:.2,expected:computeRealizedProfileBars(edge,{mediaWidth:800,mediaHeight:500,dock,widthRatio:.2,priceToY})});
 }
 writeFileSync(new URL("realized_profile_render_reference.json",folder),JSON.stringify({sourceSha256:createHash("sha256").update(pure).digest("hex"),cases})+"\n");
 console.log(cases.length,"actual original geometry cases");
}finally{rmSync(temp,{recursive:true,force:true});}
