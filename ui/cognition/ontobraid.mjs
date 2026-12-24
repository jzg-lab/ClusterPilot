// Resolve the same locked checkout as the Rust host, including in offline builds.
import {execFileSync} from "node:child_process";
import {fileURLToPath,pathToFileURL} from "node:url";

const manifest=fileURLToPath(new URL("../../node-rs/Cargo.toml",import.meta.url));
const host=execFileSync("rustc",["-vV"],{encoding:"utf8"}).match(/^host: (.+)$/m)[1];
const {packages}=JSON.parse(execFileSync("cargo",["metadata","--format-version=1","--locked",
  "--manifest-path",manifest,"--filter-platform",host],{maxBuffer:8*1024*1024}));
const engines=packages.filter(p=>p.name==="ontobraid");
if(engines.length!==1)throw Error("Expected exactly one locked OntoBraid dependency");
export const graphUI=new URL("studio/ui/cognition/",pathToFileURL(engines[0].manifest_path));
