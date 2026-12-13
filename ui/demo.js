// Included exclusively in the standalone offline preview.
export function previewSnapshot(source="A"){
  const at=Math.floor(Date.now()/1000);
  const time=delta=>new Date((at-delta)*1000).toISOString();
  const names={A:"中控 A",B:"香港 B",C:"东京 C",Mac:"家中 Mac"};
  const observations=source==="A" ? {B:"direct",C:"relay",Mac:"relay"} : {A:"direct",C:"direct",Mac:"unknown"};
  const nodes=Object.entries(observations).map(([id,link])=>{
    const ok=id==="B"||id==="A"||source==="B"&&id==="C";
    const failed=id==="C"&&source==="A";
    const agent=source==="A"?"management":"build";
    const [threads,ram,free,size,disk]=id==="Mac"?[10,32,8.5,1024,243]:id==="C"?[1,1,.28,15,2.3]:[4,4,1.6,50,27.4];
    const bytes=gib=>Math.floor(gib*1073741824);
    return {
      source,id,link,kind:id==="Mac"?"desktop":"server",
      location:({B:"香港",C:"东京",Mac:"家中"})[id],
      private_host:"cp-"+id.toLowerCase()+".invalid",
      agents:id!=="Mac"||source==="B"?[agent]:[],
      resource_agents:[agent],
      read_windows:source==="A"&&id==="C"?[{
        scope:{node:id,version:2,source:"B",agent:"observer",read_hostname:true,read_resources:true},
        result:"ok",confirmed_id:"c1".repeat(16),confirmed_unix:at-300,read_until_unix:at-300+604800
      }]:[],
      projects:source==="A"&&id==="Mac"?[{project:"ClusterPilot",node:id,last_success_at:time(80)}]:[],
      capacity:{source,agent,node:id,result:"ok",action:"resources",at:time(5),sampled_at:time(5),
        request_id:"00000000000000000000000000000001",
        resources:{os:id==="Mac"?"macos":"linux",arch:id==="Mac"?"aarch64":"x86_64",cpu_threads:threads,
          memory_total_bytes:bytes(ram),memory_available_bytes:bytes(free),
          disk_total_bytes:bytes(size),disk_available_bytes:bytes(disk)}},
      last_success:ok?time(76):failed?time(1100):null,
      latest:ok||failed?{source,agent,action:"hostname",request_id:("000000000000000000000000000000"+source.charCodeAt(0).toString(16)+id.charCodeAt(0).toString(16)).slice(-32),
        result:failed?"unreachable":"ok",hostname:ok?"cp-"+id.toLowerCase()+"-node":null,
        sampled_at:ok?time(76):null,at:time(failed?50:76)}:null,
    };
  });
  return {at,names,nodes,source,agent:source==="A"?"management":"build",observed_at:at-3};
}
