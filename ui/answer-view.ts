// Read-only adapter. The API has already restricted the contents and made
// the decisions. This module never imports a sample or displays stale rows.
import {currentCapacity} from "./capacity.js";
import {pathNames} from "./topology.js";

type Freshness = "current"|"expired"|"unknown";
type Sample = {at:string, sampled_at:string, request_id:string, value:Record<string,unknown>};
type Copy = {node:string, generation:number, project:string, reference:string,
  reachable:boolean|null, read_capacity:boolean, read_revision:boolean, publish:false, preview:string,
  capacity:Sample|null, capacity_state:Freshness, revision:Sample|null, revision_state:Freshness};
type Answer = {schema:number, source:string,agent:string,as_of:string,valid_until:string,
  policy_version:number,evidence_version:number,complete:boolean,copies:Copy[]};

const identifier=(s:unknown)=>typeof s==="string"&&/^[A-Za-z0-9_-]{1,64}$/.test(s);
const previews=new Set(["ready","unsupported","denied","unreachable","unknown","expired","conflict","insufficient"]);
const copyFields=new Set(["node","generation","project","reference","reachable","read_revision",
  "read_capacity","capacity_state","revision_state","capacity","revision","preview","publish"]);

// Keep this transport check independent of the server's business decisions.
// A copy is returned to the detail pane, so check even the non-displayed fields.
function validSample(sample:Sample|null,state:Freshness,asOf:number,until:number,kind:"revision"|"capacity"){
  if(sample===null)return state==="unknown";
  if(!sample||typeof sample!=="object"||Object.keys(sample).length!==4||
     typeof sample.request_id!=="string"||!/^[0-9a-f]{32}$/.test(sample.request_id)||
     typeof sample.at!=="string"||typeof sample.sampled_at!=="string")return false;
  // Rust compares Unix seconds. The actual response can include fractional seconds.
  const received=Math.floor(Date.parse(sample.at)/1000)*1000;
  const sampled=Math.floor(Date.parse(sample.sampled_at)/1000)*1000;
  const expires=Math.min(received,sampled)+120000;
  if(!(received<=asOf&&sampled<=received+10000)||
     !(state==="current"&&until<=expires||state==="expired"&&expires<=asOf))return false;
  const value=sample.value;
  if(!value||typeof value!=="object")return false;
  if(kind==="revision"){
    return Object.keys(value).length===2&&(typeof value.branch==="string"||value.branch===null)&&
      typeof value.commit==="string"&&/^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(value.commit)&&!/^0+$/.test(value.commit);
  }
  if(Object.keys(value).length!==7||!identifier(value.os)||!identifier(value.arch)||
     typeof value.cpu_threads!=="number"||!Number.isInteger(value.cpu_threads)||
     value.cpu_threads<1||value.cpu_threads>0xffffffff)return false;
  return ["memory","disk"].every(prefix=>{
    const total=value[prefix+"_total_bytes"],available=value[prefix+"_available_bytes"];
    return typeof total==="number"&&Number.isSafeInteger(total)&&total>0&&
      typeof available==="number"&&Number.isSafeInteger(available)&&available>=0&&available<=total;
  });
}

export class AnswerView {
  #answer:Answer|null=null;
  #subject:string|null=null;
  #floor=new Map<string,{policy:number,evidence:number,asOf:number}>();
  #rows=new Map<string,Copy>();
  clear() {this.#answer=null; this.#rows.clear()}
  // Bind on the authenticated caller change, before issuing requests.
  // An outstanding response cannot switch the current viewer.
  select(source:string,agent:string) {
    this.clear();
    this.#subject=JSON.stringify([source,agent]);
  }
  replace(answer:Answer,now:number) {
    if(!answer||!identifier(answer.source)||!identifier(answer.agent)){
      this.clear();return false;
    }
    const key=JSON.stringify([answer.source,answer.agent]);
    if(this.#subject!==null&&this.#subject!==key)return false;
    this.clear();
    const floor=this.#floor.get(key);
    const asOf=Date.parse(answer.as_of),until=Date.parse(answer.valid_until);
    const policy=answer.policy_version,evidence=answer.evidence_version;
    if(answer.schema!==1||typeof answer.complete!=="boolean"||!Array.isArray(answer.copies)||
      typeof answer.as_of!=="string"||typeof answer.valid_until!=="string"||
      !Number.isSafeInteger(policy)||policy<1||!Number.isSafeInteger(evidence)||evidence<1||
      (floor&&(policy<floor.policy||asOf<floor.asOf||
        (policy===floor.policy&&evidence<floor.evidence)))||
      !(asOf<=now&&now<until&&until-asOf<=30000)) return false;
    const ids=new Set<string>();
    for(const copy of answer.copies){
      if(!copy||!identifier(copy.node)||!identifier(copy.project)||!Number.isSafeInteger(copy.generation)||copy.generation<1||
        Object.keys(copy).some(field=>!copyFields.has(field))||!previews.has(copy.preview)||
        (copy.reachable!==null&&typeof copy.reachable!=="boolean")||
        typeof copy.reference!=="string"||!/^[0-9a-f]{64}$/.test(copy.reference)||ids.has(copy.node)||this.#rows.has(copy.reference)||
        copy.read_revision!==true||typeof copy.read_capacity!=="boolean"||copy.publish!==false||
        !validSample(copy.capacity,copy.capacity_state,asOf,until,"capacity")||
        !validSample(copy.revision,copy.revision_state,asOf,until,"revision")||
        (!copy.read_capacity&&(copy.capacity!==null||copy.capacity_state!=="unknown"))||
        (copy.preview==="ready"&&(!answer.complete||copy.reachable!==true||copy.capacity_state!=="current"||
          copy.revision_state!=="current"))){
        this.clear();return false;
      }
      ids.add(copy.node);
      this.#rows.set(copy.reference,structuredClone(copy));
    }
    this.#subject=key;
    this.#floor.set(key,{policy,evidence,asOf});
    this.#answer=structuredClone(answer);
    return true;
  }
  #current(now:number){
    const a=this.#answer;
    if(!a||!(Date.parse(a.as_of)<=now&&now<Date.parse(a.valid_until)))this.clear();
    return this.#answer;
  }
  detail(reference:string,now:number){
    return this.#current(now)?structuredClone(this.#rows.get(reference)):undefined;
  }
  locate(now:number,search=""){
    const a=this.#current(now);
    if(!a)return null;
    const list=[],space=[];
    for(const copy of this.#rows.values()){
      if(![copy.node,copy.project].some(x=>x.toLowerCase().includes(search.toLowerCase())))continue;
      const id=copy.node, source=a.source, agent=a.agent;
      const event=structuredClone(copy.capacity);
      const row={id,generation:copy.generation,reference:copy.reference,
        projects:[{project:copy.project,node:id}],resource_agents:copy.read_capacity?[agent]:[],
        capacity:event&&copy.capacity_state==="current"?{...event,resources:event.value,
          action:"resources",result:"ok",source,agent,node:id}:null};
      const resources=currentCapacity(row,source,agent,now);
      list.push({...row,resources,preview:copy.preview});
      // Reachability does not establish the path type or a relay identity.
      space.push({id,label:id,generation:copy.generation,reference:copy.reference,
        kind:"unknown",link:"unknown",pathLabel:pathNames.unknown,preview:copy.preview});
    }
    return {list,space,complete:a.complete};
  }
}
