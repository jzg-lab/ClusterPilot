import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import {AnswerView} from "../ui/answer-view.ts";

const cases=new Map(readFileSync(0,"utf8").trim().split("\n").map(x=>{
  const item=JSON.parse(x);
  const saved=JSON.parse(readFileSync(new URL("./answers/"+item.case+".json",import.meta.url)));
  assert.deepEqual(item.answers,saved);
  return [item.case,item.answers];
}));
assert.equal(cases.size,5);
const now=Date.parse("2026-12-16T00:00:00Z");
for(const answers of cases.values()){
  const view=new AnswerView();
  for(const answer of answers){
    view.select(answer.source,answer.agent);
    assert(view.replace(answer,now));
    const {list,space}=view.locate(now);
    for(const rows of [list,space]){
      assert.deepEqual(rows.map(r=>[r.id,r.generation,r.reference,r.preview]),
        answer.copies.map(r=>[r.node,r.generation,r.reference,r.preview]));
    }
    assert.equal(list.length,Object.values(answer.counts).reduce((a,b)=>a+b,0));
    for(const [i,c] of answer.copies.entries()){
      assert.equal(c.publish,false);
      assert.deepEqual(view.detail(c.reference,now),c);
      assert.deepEqual(list[i].resources,c.capacity_state==="current"?c.capacity.value:undefined);
    }
  }
}
const [normal]=cases.get("normal");
assert.deepEqual(normal.counts,{ready:1,denied:1});
assert.equal(Object.keys(normal.versions).length,2);
assert.equal(cases.get("conflict")[0].counts.conflict,1);
assert.equal(cases.get("unavailable")[0].counts.unreachable,1);
assert.equal(cases.get("unavailable")[1].counts.expired,1);
assert.deepEqual(cases.get("departure").map(x=>[x.impact.task,x.impact.host]),[
  ["independent","only_relay"],["independent","within_scope"],["independent","unknown"],
  ["needs_source","needs_handoff"],["check_original_id","unknown"]]);
const [before,after,other,empty]=cases.get("narrowed");
const view=new AnswerView();
assert(view.replace(before,now));
const old=view.locate(now,"Tokyo").list[0].reference;
assert(view.detail(old,now));
assert(view.replace(after,now));
assert(!view.replace(other,now));
assert.equal(view.locate(now).list[0].agent,undefined);
assert.deepEqual(view.locate(now).list[0].resource_agents,[after.agent]);
for(const row of [after,other]){
  for(const hidden of ["Tokyo",old,"a".repeat(40),"7".repeat(32)])assert(!JSON.stringify(row).includes(hidden));
}
assert.equal(view.detail(old,now),undefined);
assert.deepEqual(view.locate(now,"Tokyo").space,[]);
assert.equal(view.locate(now).list.length,1);
assert(!view.replace(before,now));
assert.equal(view.locate(now),null);
assert(view.replace(empty,now));
assert.deepEqual(view.locate(now),{list:[],space:[],complete:true});
assert.equal(view.locate(Date.parse(empty.valid_until)),null);
view.select(other.source,other.agent);
assert(!view.replace(empty,now));
assert(view.replace(other,now));
assert(!view.replace({...other,evidence_version:other.evidence_version-1},now));
assert.equal(view.locate(now),null);
for(const change of [{read_revision:false},{read_capacity:false},{read_capacity:"false"},
  {publish:true},{generation:0},{unexpected_id:"hidden"},{preview:"unsupported_action"},
  {capacity_state:"unknown"},{capacity:{...other.copies[0].capacity,at:"2026-12-15T00:00:00Z"}},
  {revision:{...other.copies[0].revision,value:{commit:"invalid",branch:"main"}}}]){
  const invalid=structuredClone(other);
  Object.assign(invalid.copies[0],change);
  assert(!view.replace(invalid,now));
  assert.equal(view.locate(now),null);
}
for(const invalid of [null,{...other,complete:"false"},{...other,source:31}]){
  assert(view.replace(other,now));
  assert(!view.replace(invalid,now));
  assert.equal(view.locate(now),null);
}
const ready=structuredClone(normal);
const candidate=ready.copies.find(c=>c.preview==="ready");
candidate.reachable=false;
assert(!new AnswerView().replace(ready,now));
assert(view.replace(other,now));
const copy=view.locate(now).list[0];
copy.resources.cpu_threads=99;
assert.deepEqual(view.detail(copy.reference,now),other.copies[0]);
console.log("Five read-only projections passed for list, 3D and scoped API, including revocation and expiry.");
