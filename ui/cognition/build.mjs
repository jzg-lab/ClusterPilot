// Only the opt-in owner release emits protected external scripts and styles.
// The loopback development page remains self-contained.
import {build} from "esbuild";
import {resolve} from "node:path";
import {graphUI} from "./ontobraid.mjs";
import {gzipSync,gunzipSync} from "node:zlib";
import {readFile,mkdir,writeFile} from "node:fs/promises";
import {fileURLToPath} from "node:url";
import terrain from "../prototype/assets/relief.js";
process.chdir(fileURLToPath(new URL("..",import.meta.url)));
const read=p=>readFile(p,"utf8");
const lab=process.argv.includes("--service-lab");
const published=process.argv.includes("--web")||lab;
const [shell,css,pilot,credits]=await Promise.all([
  read("cognition/index.html"),read(new URL("style.css",graphUI)),read("cognition/pilot.css"),
  Promise.all(["three","lucide"].map(name=>read("node_modules/"+name+"/LICENSE")))
]);
// A quarter-size preview of the same land mask can be turned before the full map arrives.
function preview(){
  const map=gunzipSync(Buffer.from(terrain,"base64")),small=new Uint8Array(1080*540);
  if(map.length!==4320*2160)throw Error("Unexpected terrain size");
  for(let y=0;y<540;y++)for(let x=0;x<1080;x++){
    const v=map[(4*y+2)*4320+4*x+2];
    small[y*1080+x]=v<94?83:Math.min(255,226+12*Math.round((v-226)/12));
  }
  return gzipSync(small,{level:9}).toString("base64");
}
const worker=published?await build({absWorkingDir:process.cwd(),entryPoints:["cognition/world/terrain-worker.js"],
  bundle:true,minify:true,write:false,target:"es2022",format:"iife"}):null;
const shared=resolve(fileURLToPath(graphUI));
const bundle=await build({absWorkingDir:process.cwd(),entryPoints:["cognition/app.js"],bundle:true,minify:true,write:false,
  alias:{ontobraid:shared},nodePaths:[resolve("node_modules")],
  plugins:[{name:"host-view",setup(build){
    // Shared views must use ClusterPilot's authenticated RPC and session handling.
    build.onResolve({filter:/^\.\/view\.js$/},({resolveDir})=>{
      if(resolveDir===shared)return {path:resolve("cognition/view.js")};
    });
  }}],
  define:{__WORLD__:String(published),__SERVICE_LAB__:String(lab),__MAP_PREVIEW__:JSON.stringify(published&&!lab?preview():""),
    __TERRAIN_WORKER__:JSON.stringify(worker?.outputFiles[0].text??"")},
  target:"es2022",format:"iife",legalComments:"inline",banner:{js:"/*!\n"+credits.join("\n")+"\n*/"}});
const js=bundle.outputFiles[0].text.replace(/<\/script/gi,"<\\/script");
if(published){
  const output=lab?"concept-dist/services":"web-dist";
  await mkdir(output+"/static",{recursive:true});
  if(!lab)await writeFile(output+"/static/terrain.bin",Buffer.from(terrain,"base64"));
  const [world,technician,art,styles,connections,shelf]=await Promise.all(
    ["index.html","technician.html","art.html","style.css","connections.css","shelf.css"].map(file=>read("cognition/world/"+file)));
  const modes=shell.match(/<nav id="modes"[\s\S]*?<\/nav>/)[0];
  const html=shell.replace("<!--style-->",'<link rel="stylesheet" href="/static/cognition.css">')
    .replace("<!--app-->",'<script src="/static/cognition.js"></script>')
    .replace("<body>",lab?'<body data-published data-service-lab>':'<body data-published>')
    .replace("双网工作区","我的资源")
    .replace('<div class="brand">',`<div class="home-menu">
      <button id="catalog-toggle" aria-label="资源目录" aria-expanded="false" aria-controls="resources"><i data-icon="PanelLeft"></i></button>
      <a class="brand" href="/" title="我的资源">`)
    .replace("ClusterPilot</span></div>","ClusterPilot</span></a></div>")
    .replace(modes,`<nav id="spaces" aria-label="空间">
      <button id="real" aria-pressed="true"><i data-icon="Globe"></i>现实空间</button>
      <button id="digital" aria-pressed="false"><i data-icon="Waypoints"></i>数字空间</button>
    </nav>`)
    .replace('<span>连接中</span>',`<span>连接中</span>
      <button id="ask-pi" aria-label="问管理员" title="问管理员" aria-expanded="false" aria-controls="conversation"><i data-icon="MessageCircle"></i></button>
      <a id="dashboard-link" href="/?view=devices" title="设备管理与设置"><i data-icon="SlidersHorizontal"></i>设备管理</a>`)
    .replace("<main>",()=>"<main>\n"+world.replace("<!--technician-->",()=>technician+art)+
      modes.replace('aria-label="查看方式">','aria-label="查看方式"><button data-mode="host" aria-pressed="false"><i data-icon="Layers3"></i>服务关系</button>'));
  await Promise.all([writeFile(output+"/cognition.html",html),
    writeFile(output+"/static/cognition.css",css+"\n"+styles+"\n"+connections+"\n"+shelf),
    writeFile(output+"/static/cognition.js",js)]);
}else{
  await mkdir("concept-dist",{recursive:true});
  const html=shell.replace("<!--style-->",()=>"<style>"+css+"\n"+pilot+"</style>")
    .replace("<!--app-->",()=>"<script>"+js+"</script>");
  await writeFile("concept-dist/cognition.html",html);
  console.log("Built local workspace",Buffer.byteLength(html),"bytes");
}
