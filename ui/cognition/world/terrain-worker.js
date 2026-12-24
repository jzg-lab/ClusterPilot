import {makeRelief,projection} from "../../prototype/relief.js";

let terrain,paint,draft,size;
self.onmessage=({data})=>{
  if(data.map){terrain=data;return}
  if(data.preview){
    draft??=makeRelief(terrain,data.size,new OffscreenCanvas(data.size,data.size));
  }else if(size!==data.size){
    size=data.size;
    paint=makeRelief(terrain,size,new OffscreenCanvas(size,size));
  }
  const bitmap=(data.preview?draft:paint)(data,projection(data.lon,data.lat)).transferToImageBitmap();
  self.postMessage({...data,bitmap},[bitmap]);
};
