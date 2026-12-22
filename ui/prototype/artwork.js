// Local, fictional deliverables. The same artwork is used on the physical
// displays and in the full-size viewer. No page loads from inside a preview.
const valley = new Image();
valley.src = typeof __VALLEY_IMAGE__ === "string" ? __VALLEY_IMAGE__ : "./assets/valley.jpg";
const images = new Map();

export function artwork(id) {
  if (images.has(id)) return images.get(id);
  const canvas = document.createElement("canvas");
  canvas.width = 1280;
  canvas.height = 768;
  const c = canvas.getContext("2d");
  const fill = (color,x,y,w,h) => { c.fillStyle = color; c.fillRect(x,y,w,h); };
  const circle = (color,x,y,r) => {
    c.beginPath();
    c.arc(x,y,r,0,Math.PI*2);
    c.fillStyle = color;
    c.fill();
  };
  function text(s, x, y, size, color, weight = 550) {
    c.fillStyle = color;
    c.font = weight + " " + size + "px -apple-system, 'PingFang SC', sans-serif";
    c.fillText(s, x, y);
  }
  if (id === "website") {
    fill("#fffcf6",0,0,1280,768);
    circle("#ec7328",65,47,13);
    text("野径",97,60,38,"#493a31",680);
    text("山林志",920,56,25,"#a64913",620);
    text("画廊",1056,56,25,"#4b433e");
    text("关于",1160,56,25,"#4b433e");
    fill("#8d6545",0,94,1280,674);
    function paint() {
      if (valley.naturalWidth) c.drawImage(valley,0,94,1280,714);
      const shade = c.createLinearGradient(0,270,0,768);
      shade.addColorStop(0,"#20160900"); shade.addColorStop(1,"#221705cf");
      fill(shade,0,250,1280,518);
      text("山行 · 落日篇",58,589,26,"#fff4da");
      text("慢下来，往山里走。",52,681,68,"white",660);
      text("01    /    06",1080,683,26,"white");
      canvas.dispatchEvent(new Event("paint"));
    }
    if (valley.complete) paint();
    else valley.addEventListener("load",paint,{once:true});
  } else if (id === "folio") {
    fill("#e6e5cd",0,0,1280,768);
    circle("#ec8848",931,264,188);
    for (let i=0;i<8;i++) {
      c.fillStyle = ["#acc1af","#9db4a1","#87a899","#799e8e","#5e8d80","#3b786b","#2d665b","#1d5047"][i];
      c.beginPath();
      c.moveTo(0,375+i*49);
      c.bezierCurveTo(390,655+i*23,742,95+i*80,1280,360+i*41);
      c.lineTo(1280,768); c.lineTo(0,768); c.fill();
    }
    text("山河之间",65,176,102,"#20493d",640);
    text("野径  /  作品选集",71,248,31,"#30554e");
    text("设计稿",72,706,27,"#fffaf4");
    text("24 P",1122,706,27,"#fffaf4");
  } else {
    fill("#e8dccd",0,0,1280,768);
    text("山野器物",76,150,70,"#50342b",630);
    text("素材清单",996,139,34,"#674c40");
    for (let i=0;i<2;i++) {
      const x=75+i*592;
      fill("#f8f2eb",x,218,536,467);
      c.strokeStyle="#c29165"; c.lineWidth=5; c.beginPath();
      c.roundRect(x+208,349,120,100,16);
      c.moveTo(x+208,423); c.lineTo(x+254,376); c.lineTo(x+328,441); c.stroke();
      circle("#c29165",x+294,378,10);
      text(["缺少背包主图","缺少水壶主图"][i],x+150,545,39,"#85502d");
    }
  }
  images.set(id,canvas);
  return canvas;
}
