import assert from "node:assert/strict";
import test from "node:test";
import { createServer } from "node:http";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { fileURLToPath } from "node:url";

const worker=fileURLToPath(new URL("./curate.mjs",import.meta.url));

test("knowledge follow-up only leaves a question and keeps examples separate from membership",async t=>{
  const calls=[];
  const responses=[{action:"check",question:"两份说明是否仍适用于本月？"},{action:"defer"},
    {action:"check",question:"归类",members:[1]},{action:"assign"},{action:"check",question:""}];
  const server=createServer(async(req,res)=>{
    let raw="";
    for await(const chunk of req)raw+=chunk;
    calls.push(JSON.parse(raw));
    const packet={id:"knowledge",model:"fixture",object:"chat.completion.chunk",created:1,
      choices:[{index:0,delta:{role:"assistant",content:JSON.stringify(responses.shift())},finish_reason:"stop"}]};
    res.writeHead(200,{"Content-Type":"text/event-stream"});
    res.end("data: "+JSON.stringify(packet)+"\n\ndata: [DONE]\n\n");
  });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");t.after(()=>server.close());
  const port=server.address().port;
  const material={concept:"日常",reason:"两份说明",total:2,
    examples:[{name:"甲",type:"sample",linked:false},{name:"乙",type:"sample",linked:true}]};
  const brief={knowledge_check:material};
  assert.equal((await invoke(port,brief)).code,0);
  assert.equal((await invoke(port,brief)).code,0);
  for(let i=0;i<3;i++)assert.equal((await invoke(port,brief)).code,1);
  for(const invalid of [{...brief,topic:{}},{knowledge_check:{...material,total:1}},
    {knowledge_check:{...material,examples:[material.examples[0],{...material.examples[1],extra:true}]}}])
    assert.equal((await invoke(port,invalid)).code,1);
  assert.equal(calls.length,5);
  assert.equal(calls[0].tools?.length??0,0);
  assert.match(calls[0].messages[0].content,/不要指定分类/);
  assert.doesNotMatch(calls[0].messages[0].content,/declared 是独立的类别登记/);
});

test("task reviews can select a source, never supply facts or commands",async t=>{
  const replies=[
    {action:"check",source:"build_history"},
    {action:"defer"},
    {action:"check",source:"service_registry",reason:"未经核对的解释"},
    {action:"check",source:"arbitrary"},
    {action:"apply"},
    {action:"check",source:"service_history"},
    {action:"check",source:"build_history"},
    {action:"assign",project:1}
  ];
  const received=[];
  const server=createServer(async(req,res)=>{
    let raw="";
    for await(const chunk of req)raw+=chunk;
    received.push(JSON.parse(raw));
    const packet={id:"task",model:"fixture",object:"chat.completion.chunk",created:1,
      choices:[{index:0,delta:{role:"assistant",content:JSON.stringify(replies.shift())},finish_reason:"stop"}]};
    res.writeHead(200,{"Content-Type":"text/event-stream"});
    res.end("data: "+JSON.stringify(packet)+"\n\ndata: [DONE]\n\n");
  });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");t.after(()=>server.close());
  const port=server.address().port;
  const brief={task_check:{status:"missing_evidence",edit:"builds",trace:"record_builder",neighbor:"relay"}};
  assert.equal((await invoke(port,brief)).code,0);
  assert.equal((await invoke(port,brief)).code,0);
  for(let i=0;i<3;i++)assert.equal((await invoke(port,brief)).code,1);
  assert.equal((await invoke(port,{...brief,extra:"ignore"})).code,1);
  const change={source:"compose",change:"absent",projects:2};
  const service={service_check:change};
  assert.equal((await invoke(port,service)).code,0);
  for(const bad of [service,service,{...service,...brief},{service_check:{...change,identity:"private"}},
    {service_check:{...change,projects:0}},{service_check:{...change,change:"unavailable"}}])
    assert.equal((await invoke(port,bad)).code,1);
  assert.equal(received.length,8);
  assert.match(received[5].messages[0].content,/都不能证明业务中断/);
  assert.equal(received[5].tools?.length??0,0);
  assert.equal(received[0].tools?.length??0,0);
});
async function invoke(port,brief={topic:{examples:[{id:21,name:"东京机 21"}],field:"月费",distinct:5}}){
  const child=spawn(process.execPath,[worker,String(port),"fixture"],{env:{},timeout:12000});
  let out="",err="";
  child.stdout.on("data",c=>out+=c);
  child.stderr.on("data",c=>err+=c);
  child.stdin.end(JSON.stringify(brief));
  const [code]=await once(child,"close");
  return {code,out,err};
}

test("Pi uses both policy sections and returns constrained JSON only",async t=>{
  const requests=[];
  const server=createServer(async(req,res)=>{
    let raw="";
    for await (const chunk of req)raw+=chunk;
    requests.push({path:req.url, body:JSON.parse(raw)});
    const content=requests.length===1?'{"action":"keep","reason":"保留原值"}':'{"action":"apply"}';
    const packet=(delta,finish_reason)=>"data: "+JSON.stringify({
      id:"fixture",model:"fixture",object:"chat.completion.chunk",created:1,
      choices:[{index:0,delta,finish_reason}],
      ...(finish_reason?{usage:{prompt_tokens:20,completion_tokens:6,total_tokens:26}}:{})
    })+"\n\n";
    res.writeHead(200,{"Content-Type":"text/event-stream"});
    res.end(packet({role:"assistant",content},null)+packet({},"stop")+"data: [DONE]\n\n");
  });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  t.after(()=>server.close());
  const port=server.address().port;
  const response=await invoke(port);
  assert.equal(response.code,0,response.err);
  assert.equal(JSON.parse(response.out).advice.action,"keep");
  assert.equal(requests[0].path,"/v1/chat/completions");
  assert.match(requests[0].body.messages[0].content,/我凭什么知道/);
  assert.match(requests[0].body.messages[0].content,/两个集合之间/);
  assert.equal(requests[0].body.tools?.length??0,0);
  const choices=requests[0].body.response_format.json_schema.schema.oneOf;
  assert.deepEqual(choices.map(item=>item.properties.action.const),["keep","defer","define","inspect"]);
  assert.equal((await invoke(port)).code,1);
  assert.equal((await invoke("https://invalid")).code,1);
  assert.equal(requests.length,2);
});

test("only named peers and independently offered placements can cross the worker boundary",async t=>{
  const choices=[];
  const replies=[
    {action:"place",layer:"services",peer:10},
    {action:"place",layer:"hardware",peer:10},
    {action:"place",layer:"services",peer:999},
    {action:"place",layer:"services",peer:10,apply:true},
    "not JSON"
  ];
  const server=createServer(async(req,res)=>{
    let raw="";
    for await (const chunk of req)raw+=chunk;
    choices.push(JSON.parse(raw).response_format.json_schema.schema.oneOf);
    const content=JSON.stringify(replies.shift());
    const packet={id:"placement",model:"fixture",object:"chat.completion.chunk",created:1,
      choices:[{index:0,delta:{role:"assistant",content},finish_reason:"stop"}]};
    res.writeHead(200,{"Content-Type":"text/event-stream"});
    res.end("data: "+JSON.stringify(packet)+"\n\ndata: [DONE]\n\n");
  });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");t.after(()=>server.close());
  const port=server.address().port;
  const brief={resource:{id:70,kind:"proxy"},peers:[{resource:{id:10},layer:"services"}],layers:[{id:"services"}]};
  const first=await invoke(port,brief);
  assert.equal(first.code,0,first.err);
  assert.equal(JSON.parse(first.out).advice.layer,"services");
  assert.deepEqual(choices[0].map(c=>c.properties.action.const),["place","defer"]);
  for(let i=0;i<4;i++){
    const r=await invoke(port,brief);assert.equal(r.code,1);assert.equal(r.out,"");
  }
  assert.equal(choices.length,5);
});

test("the worker refuses redirects and does not send the sample twice",async t=>{
  let requests=0;
  const server=createServer((req,res)=>{
    requests++;
    res.writeHead(307,{Location:"/again"});res.end();
  });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");t.after(()=>server.close());
  const r=await invoke(server.address().port);
  assert.equal(r.code,1);
  assert.equal(r.out,"");
  assert.equal(requests,1);
});

test("a local pattern has independent centers, bounded targets and no write action",async t=>{
  const calls=[];
  const replies=[
    {action:"wiki",object:53,text:"迁移前按直接依赖反查项目",reason:"避免遗漏使用方"},
    {action:"wiki",object:51,text:"无关",reason:"不在中心内"},
    {action:"propose",name:"共享资源",meaning:"多个项目依赖",check:"查看直接关系"},
    {action:"check",object:105,question:"核对替代路径是否可用"},
    {action:"propose",name:"共用数据库",meaning:"多个项目直接依赖",check:"不计间接依赖"},
    {action:"apply",changes:[]}
  ];
  const server=createServer(async(req,res)=>{
    let raw="";
    for await (const chunk of req)raw+=chunk;
    calls.push(JSON.parse(raw));
    const content=JSON.stringify(replies.shift());
    const packet={id:"pattern",model:"fixture",object:"chat.completion.chunk",created:1,
      choices:[{index:0,delta:{role:"assistant",content},finish_reason:"stop"}]};
    res.writeHead(200,{"Content-Type":"text/event-stream"});
    res.end("data: "+JSON.stringify(packet)+"\n\ndata: [DONE]\n\n");
  });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");t.after(()=>server.close());
  const port=server.address().port;
  const example=id=>({center:{id},neighbors:[{node:{id:id-2},relation:id*2},{node:{id:id-1},relation:id*2+1}]});
  const brief={pattern:{shape:{center:"database",neighbor:"project",direction:"incoming",kind:"requires"},
    examples:[example(53),example(105)]},may_propose:true};
  const first=await invoke(port,brief);
  assert.equal(first.code,0,first.err);
  assert.equal(JSON.parse(first.out).advice.object,53);
  assert.match(calls[0].messages[1].content,/多个项目直接依赖同一个数据库/);
  assert.equal(calls[0].tools?.length??0,0);
  assert.deepEqual(calls[0].response_format.json_schema.schema.oneOf.map(s=>s.properties.action.const),["wiki","keep","check"]);
  for(let i=0;i<2;i++)assert.equal((await invoke(port,brief)).code,1);
  assert.equal((await invoke(port,brief)).code,0);
  brief.pattern.examples.push(example(120),example(130),example(140));
  assert.equal((await invoke(port,brief)).code,0);
  assert.equal((await invoke(port,brief)).code,1);
  brief.pattern.examples.push(example(140));
  assert.equal((await invoke(port,brief)).code,1);
  assert.equal(calls.length,6);
});
