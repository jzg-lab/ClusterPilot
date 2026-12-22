// Standalone mockups. This command never reads the deployed UI or its config.
import {build} from "esbuild";
import {mkdir, readFile, writeFile} from "node:fs/promises";
import {fileURLToPath} from "node:url";
import {createHash} from "node:crypto";

process.chdir(fileURLToPath(new URL(".", import.meta.url)));
const dist = "concept-dist";
await mkdir(dist, {recursive:true});
const credits = (await Promise.all(["three","lucide"].map(name =>
  readFile("node_modules/" + name + "/LICENSE","utf8")))).join("\n");
for (const [folder, source] of [["prototype","prototype"], ["study","app"]]) {
  const file = name => readFile(folder + "/" + name, "utf8");
  const [shell, css, bundle] = await Promise.all([
    file("index.html"), file("style.css"), build({
      entryPoints:[folder + "/" + source + ".js"], bundle:true, minify:true,
      define:folder === "prototype" ? {
        __VALLEY_IMAGE__: JSON.stringify("data:image/jpeg;base64," + await readFile("prototype/assets/valley.jpg","base64"))
      } : {},
      target:"es2022", format:"iife", write:false, legalComments:"inline",
      banner:{js:"/*!\n" + credits + "\nLand data: Natural Earth (public domain).\n*/"}
    })
  ]);
  const script = bundle.outputFiles[0].text.replace(/<\/script/gi,"<\\/script");
  const html = shell.replace(/\s*<script type="importmap">[\s\S]*?<\/script>/,"")
    .replace('<link rel="stylesheet" href="./style.css">', () => "<style>" + css + "</style>")
    .replace(`<script src="../concept-entry.js" data-module="./${source}.js" data-bundle="${folder}"></script>`, () => "<script>" + script + "</script>");
  if (!html.includes(script) || !html.includes(css) || /<script [^>]*src=/.test(html)) {
    throw Error("Review the concept page dependencies");
  }
  // The source index can also be opened by double-clicking after a build.
  await writeFile(dist + "/" + folder + ".js",bundle.outputFiles[0].text);
  await writeFile(dist + "/" + folder + ".html",html);
  console.log(folder,Buffer.byteLength(html),createHash("sha256").update(html).digest("hex"));
}
