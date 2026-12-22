// Only project observations from the selected source. A relay's identity is
// never inferred from a neighbour snapshot.
const ns = "http://www.w3.org/2000/svg";
const color = {direct:"#438d75", relay:"#dc883e", unknown:"#a29184"};
export const pathNames = {direct:"直连", relay:"中继", visible:"可见", absent:"未见", unknown:"未知"};
export const isDesktop = kind => ["desktop","laptop"].includes(kind);
const svg = (name, attrs) => {
  const el = document.createElementNS(ns, name);
  for (const [key, value] of Object.entries(attrs)) el.setAttribute(key, value);
  return el;
};
function deviceArt(kind, selected, source) {
  const root = svg("svg", {viewBox:"0 0 164 140",class:"art","aria-hidden":true});
  const tone = selected ? "#ea7024" : source ? "#997557" : "#c4b2a2";
  const path = (d, fill, stroke="none", width=1) => root.append(svg("path", {d,fill,stroke,"stroke-width":width,"stroke-linejoin":"round"}));
  path("M4 95 82 56 160 95 160 103 82 141 4 103Z", "#d6c5b5");
  path("M4 95 82 56 160 95 82 134Z",selected?"#ffe0bf":"#ede6dc",tone,1.7);
  path("M14 95 82 61 150 95 82 129Z","#fcf6ee",tone,.7);
  if (isDesktop(kind)) {
    path("M39 98 70 83 106 101 76 116Z","#c5bdb4");
    path("M62 75 75 81 75 103 62 97Z","#998f85");
    path("M75 81 88 75 88 97 75 103Z","#d1cfca");
    path("M27 18 34 14 128 61 128 109 121 113 27 66Z","#ede5dd","#c7b9aa",1);
    path("M27 18 121 65 121 113 27 66Z","#504a45");
    path("M31 24 117 67 117 106 31 63Z","#2f3033");
    for (let i=0;i<4;i++) path(`M40 ${36+7*i}l${[38,60,45,22][i]} ${[19,30,22.5,11][i]}`,"none",i===1?"#7cb79b":"#ee9a54",2);
    path("M31 103 48 94 83 111 65 120Z","#f0e5d5");
  } else {
    for(let i=0;i<(source?4:3);i++){
      const y=89-i*17;
      path(`M26 ${y-13}l56 28v14L26 ${y+1}Z`,"#fff9f3","#cab6a5",.7);
      path(`M82 ${y+15}l56 -28v14L82 ${y+29}Z`,"#d2ccc4","#bfb3a8",.7);
      path(`M26 ${y-13}l56 -28 56 28 -56 28Z`,"#fffdf9","#e4d9cc",.8);
      path(`M30 ${y-9}l48 24v9L30 ${y}Z`,"#403e3c");
      for(let j=0;j<3;j++)root.append(svg("circle",{cx:36+j*6,cy:y-2+j*3,r:1.6,fill:j===0?"#7adabd":"#ffb462"}));
      for(let j=0;j<6;j++)path(`M${96+j*3} ${y+12-j*1.5}v5`,"none","#8c7f72",1.3);
    }
    const y = source ? 24:41;
    for(let i=-3;i<=3;i++)path(`M${71+i*4} ${y-5-i*2}l22 11`,"none","#b6a795",1.6);
  }
  return root;
}

function positions(count){
  if(count===1)return [[.5,.41]];
  if(count===2)return [[.27,.42],[.73,.42]];
  if(count===3)return [[.50,.23],[.20,.63],[.80,.63]];
  if(count===4)return [[.431,.46],[.16,.65],[.682,.21],[.81,.645]];
  const cols=Math.ceil(Math.sqrt(count));
  return Array.from({length:count},(_,i)=>[(i%cols+.5)/cols,(Math.floor(i/cols)+.40)/Math.ceil(count/cols)]);
}

export function topology({select, fallback}){
  const byId = id=>document.getElementById(id);
  const stage=byId("stage"), layer=byId("devices"), lines=byId("lines"), world=byId("world");
  let scene, key, sequence=0;
  function dispose(){
    scene?.dispose();
    scene=null;
    world.hidden=true;
    world.replaceChildren();
    byId("space-tools").hidden=true;
  }
  async function draw(view,items,selected){
    const small=stage.clientWidth<560;
    const next=JSON.stringify([view,items,selected,small]);
    if(next===key)return;
    key=next;
    const request=++sequence;
    const focused=layer.contains(document.activeElement) ? document.activeElement.dataset.device : null;
    layer.replaceChildren();
    lines.replaceChildren();
    byId("blank").hidden=true;
    if(view==="list"||items.length===0){dispose();return;}
    if(items.length>(small?4:9)){
      dispose();
      byId("blank").textContent="当前设备较多，请在下方按名称或 ID 筛选，或切到列表查看。";
      byId("blank").hidden=false;
      return;
    }
    const coords=positions(items.length);
    if(small&&items.length===4)coords.splice(0,4,[.26,.25],[.26,.68],[.74,.25],[.74,.68]);
    const buttons=items.map((item,index)=>{
      const active=item.id===selected;
      const [x,y]=coords[index];
      const button=document.createElement("button");
      button.type="button";
      button.dataset.device=item.id;
      button.setAttribute("aria-pressed",active);
      button.className="device";
      button.style.left=x*100+"%";
      button.style.top=y*100+"%";
      button.onclick=()=>select(item.id);
      const caption=document.createElement("span");
      caption.className="caption";
      const title=document.createElement("strong");
      title.textContent=item.label;
      const status=document.createElement("small");
      status.className=item.metric?"metric":item.link;
      status.textContent=index===0?"观察来源":item.metric||pathNames[item.link]||"未知";
      if(item.metric)button.title=item.label+" · "+item.metric+" · "+(pathNames[item.link]||"未知");
      caption.append(title,status);
      button.append(deviceArt(item.kind,active,index===0), caption);
      layer.append(button);
      if(focused===item.id)button.focus({preventScroll:true});
      return button;
    });
    function drawLines(points){
      lines.replaceChildren();
      for (let index=1;index<points.length;index++){
        const {link,id}=items[index];
        const [x,y]=points[index];
        const attrs={x1:points[0][0]+"%",y1:points[0][1]+"%",x2:x+"%",y2:y+"%",
          stroke:color[link]||color.unknown,"stroke-width":id===selected?2.8:1.9,
          "stroke-dasharray":link==="direct"?"none":link==="relay"?"9 7":"2 7","stroke-linecap":"round"};
        lines.append(svg("line",attrs));
      }
    }
    for(const button of buttons)button.firstChild.hidden=view==="space";
    if(view==="map"){
      dispose();
      drawLines(coords.map(([x,y])=>[x*100,y*100+6]));
      return;
    }
    const fail=()=>{
      if(request===sequence){
        key=null;
        dispose();
        fallback("当前设备无法使用 3D，已保留选择并切回关系图。");
      }
    };
    try{
      const {createScene}=await import("./scene.js");
      if(request!==sequence)return;
      world.hidden=false;
      byId("space-tools").hidden=false;
      scene??=createScene(world,select,()=>{key=null;fallback("3D 连接中断，已切回关系图。")});
      scene.show(items,coords,selected,points=>{
        points.forEach(([x,y],i)=>{
          buttons[i].style.left=x+"%";
          buttons[i].style.top=`calc(${y}% - ${buttons[i].offsetHeight/2-30}px)`;
          buttons[i].firstChild.style.visibility="hidden";
        });
        drawLines(points);
      });
    }catch(err){console.warn("3D unavailable",err);fail()}
  }
  for(const command of ["rotate","larger","smaller","reset"])byId(command).onclick=()=>scene?.move(command);
  return {draw,invalidate:()=>{key=null}};
}
