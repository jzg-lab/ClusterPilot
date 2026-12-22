// Only the opt-in owner release emits protected external scripts and styles.
// The loopback development page remains self-contained.
import {build} from "esbuild";
import {readFile,mkdir,writeFile} from "node:fs/promises";
import {fileURLToPath} from "node:url";
process.chdir(fileURLToPath(new URL("..",import.meta.url)));
const read=p=>readFile(p,"utf8");
const [shell,css,pilot,credits]=await Promise.all([
  read("cognition/index.html"),read("cognition/style.css"),read("cognition/pilot.css"),
  Promise.all(["three","lucide"].map(name=>read("node_modules/"+name+"/LICENSE")))
]);
const bundle=await build({absWorkingDir:process.cwd(),entryPoints:["cognition/app.js"],bundle:true,minify:true,write:false,
  target:"es2022",format:"iife",legalComments:"inline",banner:{js:"/*!\n"+credits.join("\n")+"\n*/"}});
const js=bundle.outputFiles[0].text.replace(/<\/script/gi,"<\\/script");
if(process.argv.includes("--web")){
  await mkdir("web-dist/static",{recursive:true});
  const html=shell.replace("<!--style-->",'<link rel="stylesheet" href="/static/cognition.css">')
    .replace("<!--app-->",'<script src="/static/cognition.js"></script>')
    .replace("<body>",'<body data-published>')
    .replace("双网工作区","认知网络")
    .replace('<div class="brand">','<a class="brand" href="/?view=devices" title="返回设备管理" aria-label="返回设备管理">')
    .replace("ClusterPilot</span></div>","ClusterPilot</span></a>");
  await Promise.all([writeFile("web-dist/cognition.html",html),
    writeFile("web-dist/static/cognition.css",css),
    writeFile("web-dist/static/cognition.js",js)]);
}else{
  await mkdir("concept-dist",{recursive:true});
  const html=shell.replace("<!--style-->",()=>"<style>"+css+"\n"+pilot+"</style>")
    .replace("<!--app-->",()=>"<script>"+js+"</script>");
  await writeFile("concept-dist/cognition.html",html);
  console.log("Built local workspace",Buffer.byteLength(html),"bytes");
}
