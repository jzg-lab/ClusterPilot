// Spatial overview of the same topology. Registered heights determine the
// vertical axis. Within a plane, retain the neighborhood's planar footprint.
// A second placement gets an outline, never an extra edge or object ID.
export function registeredLevels(page,positions){
  if(!page.layers?.length)return null;
  const groups=new Map(),seen=new Set();
  for(const {name,depth,objects} of page.layers){
    if(!groups.has(depth))groups.set(depth,{depth,names:[],indices:new Set()});
    const g=groups.get(depth);
    g.names.push(name);
    for(const id of objects){
      const i=positions.get(id);
      if(i==null)continue;
      g.indices.add(i);seen.add(i);
    }
  }
  const rows=[...groups.values()].filter(g=>g.indices.size).sort((a,b)=>a.depth-b.depth);
  if(rows.length<2||rows.length>8)return null;
  for(const concept of [false,true]){
    const other=new Set();
    page.nodes.forEach((node,i)=>{
      if(!seen.has(i)&&(node.class==="concept")===concept)other.add(i);
    });
    if(other.size)rows.push({names:[concept?"抽象网":"未分层"],indices:other});
  }
  const rank=new Int8Array(positions.size).fill(-1),duplicates=[];
  rows.forEach(({indices},r)=>{
    for(const i of indices){
      if(rank[i]<0)rank[i]=r;
      else duplicates.push({i,r});
    }
  });
  return {rows,rank,duplicates};
}

const palette=["#417a72","#58779c","#97705d","#856e99","#6b804b","#927282","#4f8394","#716857"];
// Perspective divided by the screen depth, including the planes themselves.
// Refit once per view angle. The footprint is independent of the selection.
export function projectLayers(stack,layout,box,pose,w,h,cx,cy,px,py,radii,visible,degree){
  const {rows,rank,duplicates}=stack;
  const ca=Math.cos(pose.angle),sa=Math.sin(pose.angle);
  const tilt=Math.max(.075,Math.min(1.32,.32+pose.tilt+.29));
  const cp=Math.cos(tilt),sp=Math.sin(tilt);
  const tall=w<h;
  const length=tall?.88:1.32,depth=tall?.64:.75;
  const gap=Math.min(tall?.32:.235,1.35/(rows.length-1));
  let x,y,p;
  function transform(a,b,r){
    const u=a*length,v=b*depth,up=(r-(rows.length-1)*.5)*gap;
    const z=v*ca-u*sa;
    p=3.35/(3.35-(z*cp+up*sp));
    x=(u*ca+v*sa)*p;
    y=(z*sp-up*cp)*p;
  }
  let x1=Infinity,x2=-Infinity,y1=Infinity,y2=-Infinity;
  stack.plates=rows.map((g,r)=>{
    const coords=[[-.54,-.54],[.54,-.54],[.54,.54],[-.54,.54]].map(([a,b])=>{
      transform(a,b,r);
      x1=Math.min(x1,x);x2=Math.max(x2,x);y1=Math.min(y1,y);y2=Math.max(y2,y);
      return {x,y};
    });
    return {g,coords,color:g.depth==null?"#80716b":palette[r%palette.length]};
  });
  const size=Math.max(1,Math.min((w-(tall?30:85))/(x2-x1),(h-(tall?78:100))/(y2-y1)));
  const unit=Math.max(.01,size/Math.max(box.w,box.h))*pose.zoom;
  const left=cx+unit*pose.x-(x1+x2)*.5*size*pose.zoom,top=cy+unit*pose.y-(y1+y2)*.5*size*pose.zoom;
  const X=u=>left+u*size*pose.zoom,Y=v=>top+v*size*pose.zoom;
  for(const plate of stack.plates)for(const pt of plate.coords){pt.x=X(pt.x);pt.y=Y(pt.y)}
  const point=(i,r)=>transform((layout.x[i]-box.x)/box.w,(layout.y[i]-box.y)/box.h,r);
  for(const d of duplicates){
    point(d.i,d.r);
    d.x=X(x);d.y=Y(y);
  }
  let shown=0;
  const base=Math.min(3.6,Math.max(.79,Math.sqrt(w*h/px.length)*.074));
  for(let i=0;i<px.length;i++){
    point(i,rank[i]);px[i]=X(x);py[i]=Y(y);
    const density=Math.min(1,Math.sqrt(240/rows[rank[i]].indices.size));
    const weight=.68+Math.min(1.62,Math.sqrt(degree[i])*.33);
    radii[i]=Math.max(.76,Math.min(12,weight*base*density*Math.sqrt(pose.zoom)*p));
    visible[i]=px[i]>-18&&px[i]<w+18&&py[i]>-18&&py[i]<h+18;
    shown+=visible[i];
  }
  return {unit,shown};
}

export function drawLayers(ctx,stack,w,h,zoom){
  for(const {g,coords,color} of stack.plates){
    ctx.beginPath();
    for(const {x,y} of coords)ctx.lineTo(x,y);
    ctx.closePath();
    ctx.fillStyle=color+"0d";ctx.fill();
    ctx.strokeStyle=color+"73";ctx.lineWidth=1;
    if(g.depth==null)ctx.setLineDash([4,5]);
    ctx.stroke();ctx.setLineDash([]);
  }
  const small=w<560,rects=[];
  if(zoom>2.8)return rects;
  for(const {g,coords,color} of stack.plates){
    const at=coords.reduce((a,b)=>a.x<b.x?a:b);
    const label=g.names.length===1?g.names[0]:g.names[0]+" 等 "+g.names.length+" 层";
    const name=label.length>13?label.slice(0,12)+"…":label;
    const text=small?name.slice(0,5):name+"  ·  "+g.indices.size;
    ctx.font="550 "+(small?10:12)+"px -apple-system, BlinkMacSystemFont, 'PingFang SC', sans-serif";
    const width=Math.ceil(ctx.measureText(text).width)+(small?12:19),height=small?18:25;
    const x=Math.max(5,at.x-width*.65);
    let y=at.y-height-4;
    if(at.x<0){
      // Keep layer names at the visible edge of a cropped plane.
      const slice=[];
      for(let i=0;i<coords.length;i++){
        const a=coords[i],b=coords[(i+1)%coords.length];
        if((a.x<5)!==(b.x<5))slice.push(a.y+(b.y-a.y)*(5-a.x)/(b.x-a.x));
      }
      if(!slice.length)continue;
      y=(Math.min(...slice)+Math.max(...slice)-height)*.5;
    }
    if(at.x>w-8||y<(small?26:34)||y+height>h||rects.some(r=>Math.abs(y-r.y)<height+3))continue;
    ctx.beginPath();ctx.roundRect(x+.5,y+.5,width,height,7);
    ctx.fillStyle="#fffdfaf5";ctx.fill();
    ctx.strokeStyle=color+"66";ctx.lineWidth=1;ctx.stroke();
    ctx.fillStyle=color;ctx.textBaseline="middle";ctx.textAlign="center";
    ctx.fillText(text,x+width/2,y+height/2+.5);
    rects.push({x,y,w:width,h:height});
  }
  return rects;
}
