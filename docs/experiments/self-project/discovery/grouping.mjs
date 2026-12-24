// Offline projection check. Read only the per-device item arrays on stdin.
// Print aggregate counts, never labels, service IDs, projects or receipts.
import {readFileSync} from "node:fs";
import {organizedGroups,purpose} from "../../../../ui/cognition/world/organization.js";

const reports=JSON.parse(readFileSync(0,"utf8"));
const columns=["device","current","running","history","failed","system","deployments","containers","unrecognized","unrecognized_running","linked"];
console.log(columns.join("\t"));
const seen=new Set();
for(const key of ["A","B","C","D"]){
  const items=reports[key];
  const current=items.filter(r=>r.current);
  const programs=items.map(observation=>({id:observation.id,name:observation.role,observation}));
  const device={programs,projects:[]};
  const filters={
    overview:r=>r.current,current:r=>r.current,history:r=>!r.current,
    running:r=>r.current&&r.running,stopped:r=>r.current&&!r.running,
    unknown:r=>r.current&&!r.projects.length,failed:r=>r.current&&r.state==="failed",
    containers:r=>r.current&&r.source!=="systemd",system:r=>r.current&&purpose(r).kind==="system"
  };
  for(const item of items){
    if(!Number.isInteger(item.id)||seen.has(item.id))throw Error("duplicate or missing service identity");
    seen.add(item.id);
  }
  for(const [filter,wanted] of Object.entries(filters)){
    const expected=new Set(items.filter(wanted).map(r=>r.id));
    const actual=organizedGroups(device,filter).flatMap(g=>g.items);
    if(actual.some(n=>!expected.delete(n.id))||expected.size)throw Error(key+" mismatch in "+filter);
  }
  const groups=organizedGroups(device);
  const unknown=current.filter(r=>purpose(r).kind==="unknown");
  const count=fn=>items.filter(fn).length;
  console.log([key,current.length,count(filters.running),count(filters.history),count(filters.failed),
    groups.find(g=>g.kind==="system")?.items.length??0,new Set(current.filter(r=>r.source==="compose").map(r=>r.scope)).size,
    count(filters.containers),unknown.length,unknown.filter(r=>r.running).length,
    current.filter(r=>r.projects.length).length].join("\t"));
}
