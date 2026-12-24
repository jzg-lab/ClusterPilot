import {build} from "esbuild";
import {readFile,writeFile,mkdir,copyFile,rm} from "node:fs/promises";
import {fileURLToPath} from "node:url";
import {createHash} from "node:crypto";
import {resolve} from "node:path";

const web=process.argv.includes("--web");
const arg=process.argv.indexOf("--prepare");
if(web&&(arg>0||process.argv.includes("--preview")))throw new Error("Cannot combine domain and preview builds");
const inputFile=arg>0?resolve(process.argv[arg+1]):null;
process.chdir(fileURLToPath(new URL(".",import.meta.url)));
const common={absWorkingDir:process.cwd(),bundle:true,minify:true,target:"es2022",format:"esm",legalComments:"inline"};
const index=await readFile("index.html","utf8");
const license=(await Promise.all(["three","lucide"].map(async name=>await readFile("node_modules/"+name+"/LICENSE","utf8")))).join("\n");
const banner={js:"/*!\n"+license+"\n*/"};
if(process.argv.includes("--preview")||inputFile){
  const bundle=await build({...common,banner,entryPoints:["app.js"],write:false,define:{__PREVIEW__:"true",__DOMAIN__:"false"}});
  const css=await readFile("style.css","utf8");
  const source=bundle.outputFiles[0].text.replaceAll("</script","<\\/script");
  if(inputFile){
    const data=JSON.stringify({index,css,source});
    await writeFile(inputFile,data,{mode:0o600,flag:"wx"});
    console.log(createHash("sha256").update(data).digest("hex"));
  }
  const html=index.replace('<link rel="stylesheet" href="/style.css">',()=>"<style>"+css+"</style>")
    .replace('<script type="module" src="/static/app.js"></script>',()=>'<script type="module">'+source+'</script>');
  if(!inputFile)await writeFile("preview.html",html);
}else{
  const dest=web?"web-dist/":"";
  if(web){
    await mkdir(dest,{recursive:true});
    await copyFile("style.css",dest+"style.css");
    const cognition=process.argv.includes("--cognition");
    if(cognition)await import("./cognition/build.mjs");
    else await Promise.all(["cognition.html","static/cognition.css","static/cognition.js","static/terrain.bin"].map(file=>rm(dest+file,{force:true})));
    await writeFile(dest+"index.html",index.replace("<body>",cognition?'<body class="web-start" data-cognition>':'<body class="web-start">'));
  }
  await build({...common,banner,entryPoints:[web?"web-entry.js":"app.js"],outfile:dest+"static/app.js",
    define:{__PREVIEW__:"false",__DOMAIN__:String(web)},external:["./scene.js"]});
  await build({...common,banner,entryPoints:[web?"web-scene.js":"scene.js"],outfile:dest+"static/scene.js",
    define:web ? {__VALLEY_IMAGE__:JSON.stringify("data:image/jpeg;base64," + await readFile("prototype/assets/valley.jpg","base64"))} : {},
    loader:{".html":"text",".css":"text"}});
}
