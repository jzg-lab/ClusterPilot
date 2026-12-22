import * as THREE from "../node_modules/three/build/three.module.js";
import { createModel, disposeScene } from "./models.js";
import { createWorld, placeLabels } from "./world.js";
import { sceneTravel } from "./transition.js";
import { places } from "./atlas.js";
import { nodes, projects, projectIDs, choose } from "./world-data.js";
import { perspectives } from "./perspectives.js";
import { inspector } from "./inspector.js";
import { navigation } from "./navigation.js";

const host = document.querySelector("#viewport");
let context = {lens:"geo", device:"tokyo", project:"website", request:"q2"};
let collection, overlay, replay, geoReturn, rotationDrag, ignoreClick;
let renderer, camera, scene, resizeObserver, travel, hinge;
let activeLayer = "earth", selectedNodeId = null, selectedView = "space", selectedProjectId = "website";
let zoom = 1, lightMode = "scene", routeTimer = null, routeFrame = null;
let serverStacks = [], expandedServer = null, serverFrame = null;
let catalogMode = false, worldFailed = false, returnFocus = null;
const pointer = new THREE.Vector2();
const raycaster = new THREE.Raycaster();
const $ = id => document.getElementById(id);
$("node-count").textContent = Object.keys(nodes).length;
const panels = inspector(navigate);
const trail = navigation(snapshot,restore);
const labels = places.map(place => {
  const button = host.querySelector('.map-label[data-node-id="' + place.id + '"]');
  button.querySelector(".map-coords").textContent = formatCoords(place);
  return {id: place.id, button};
});
const world = createWorld(host, {
  onSelect: hit => enterNode(hit.id),
  onHover: showPreview,
  onView(hits, size, view) {
    $("world-loading").hidden = true;
    $("coordinates").textContent = formatCoords(view);
    const summary=[$("route-back"),...$("activity").children].filter(el=>el.getClientRects().length);
    placeLabels(labels,hits,size,summary.map(el=>({
      x:el.parentElement.offsetLeft+el.offsetLeft,y:el.parentElement.offsetTop+el.offsetTop,
      w:el.offsetWidth,h:el.offsetHeight
    })));
    if (view.hover) showPreview(view.hover);
  },
  onError(error) {
    console.warn("Unable to draw the globe", error);
    worldFailed = true;
    makeScene();
  }
});

function formatCoords({lon,lat}) {
  return Math.abs(lat).toFixed(2) + "°" + (lat < 0 ? "S" : "N") + "  " +
    Math.abs(lon).toFixed(2) + "°" + (lon < 0 ? "W" : "E");
}
function showPreview(id) {
  const preview = $("facility-preview");
  const label = labels.find(item => item.id === id)?.button;
  for (const {button} of labels) {
    button.classList.toggle("previewing", button === label);
    button.removeAttribute("aria-describedby");
  }
  preview.hidden = !label || label.hidden || activeLayer !== "earth";
  if (preview.hidden) return;
  const {name, role} = nodes[id];
  $("preview-name").textContent = name;
  $("preview-role").textContent = role;
  $("preview-coords").textContent = label.querySelector(".map-coords").textContent;
  $("preview-assets").textContent = new Set(Object.values(projects).map(p => p.server)).size + " 台服务器 · " + Object.keys(projects).length + " 个关联项目";
  label.setAttribute("aria-describedby", preview.id);
  const x = label.offsetLeft + label.offsetWidth / 2 - preview.offsetWidth / 2;
  const y = label.offsetTop - preview.offsetHeight - 10;
  preview.style.left = Math.max(8, Math.min(x, host.clientWidth - preview.offsetWidth - 8)) + "px";
  preview.style.top = (y > 75 ? y : label.offsetTop + label.offsetHeight + 10) + "px";
}
for (const {button,id} of labels) {
  button.addEventListener("pointerenter", e => { if (e.pointerType !== "touch") world.highlight(id); });
  button.addEventListener("focus", () => { if (button.matches(":focus-visible")) world.highlight(id); });
  button.addEventListener("pointerleave", () => world.highlight(null));
  button.addEventListener("blur", () => world.highlight(null));
}
function setDirectory(open) {
  const isEarth = activeLayer === "earth";
  if (!open) $("access-devices").open = false;
  $("story-panel").hidden = activeLayer === "lens" || (isEarth && !open && !catalogMode && !worldFailed);
  $("story-panel").setAttribute("aria-label", isEarth ? "节点目录" : "节点详情");
  $("directory-toggle").setAttribute("aria-expanded", String(isEarth && !$("story-panel").hidden));
}
function setLayers(open) {
  $("layers-panel").hidden = !open;
  $("layers-toggle").setAttribute("aria-expanded", String(open));
}
function closeMenus() {
  setDirectory(false);
  setLayers(false);
}
function currentModelView() {
  if (activeLayer === "earth") return "earth";
  return nodes[selectedNodeId]?.model ?? "datacenter";
}
function lightForScene() {
  if (lightMode !== "scene") return lightMode;
  return activeLayer === "earth" ? "porcelain" : nodes[selectedNodeId]?.model === "workspace" ? "study" : "focus";
}
function updatePanel() {
  const isEarth = activeLayer === "earth";
  const node = nodes[selectedNodeId];
  const inLens = activeLayer === "lens";
  panels.update(context);
  $("step-back").hidden=!trail.canBack() || isEarth;
  $("route-back").hidden=!replay;
  $("activity").hidden=!!replay;
  const unavailable = (isEarth && worldFailed) || catalogMode;
  document.body.dataset.layer = activeLayer;
  document.body.classList.toggle("catalog-mode", unavailable);
  document.body.classList.toggle("no-globe", isEarth && worldFailed);
  $("webgl-fallback").hidden = !unavailable;
  $("webgl-fallback").textContent = isEarth && worldFailed ? "地球加载失败，可从目录进入节点。" :
    "三维设备暂不可用，可在目录查看项目。";
  closeMenus();
  const isServer = node?.model === "datacenter";
  const isLaptop = node?.model === "laptop";
  const expanded = expandedServer !== null;
  const projectView = selectedView === "project";
  $("earth-content").hidden = !isEarth;
  $("node-views").hidden = isEarth || inLens;
  $("open-portfolio").hidden = activeLayer!=="node" || !projectView;
  $("space-content").hidden = isEarth || projectView;
  $("project-content").hidden = isEarth || !projectView;
  $("back-to-world").hidden = isEarth;
  $("crumb-separator").hidden = activeLayer!=="node";
  $("node-crumb").hidden = activeLayer!=="node";
  $("node-crumb").textContent = node?.name ?? "";
  if (isEarth) $("world-crumb").setAttribute("aria-current", "page");
  else $("world-crumb").removeAttribute("aria-current");
  $("world-crumb").classList.toggle("current", isEarth);
  $("world-crumb").classList.toggle("ancestor", !isEarth);
  host.dataset.scene = inLens ? context.lens : isEarth ? "earth" : node.model;
  host.dataset.light = lightForScene();
  for (const {button} of labels) button.hidden = true;
  $("route-replay").hidden = !isEarth;
  $("server-toggle").hidden = !isServer;
  $("personal-toggle").hidden = activeLayer!=="node" || isServer;
  $("device-tag").hidden = true;
  if (inLens) return;
  if (isEarth) {
    $("panel-title").textContent = "节点目录";
    return;
  }

  const site = places.find(p => p.id === selectedNodeId);
  const projectsHere = Object.keys(node.copies);
  const total = projectsHere.length;
  $("panel-eyebrow").textContent = node.kind;
  $("panel-index").textContent = site ? formatCoords(site) : isLaptop ? "随身设备" : "常驻设备";
  $("panel-title").textContent = expanded ? node.name + " · 服务器 " + projects[expandedServer].server :
    isServer ? node.city + "数据中心" : node.name;
  $("panel-copy").textContent = isServer ?
    (expanded ? "CPU · 内存 · 存储" : node.role + " · " + node.name) :
    (isLaptop ? "MacBook · 便携电脑" : "Mac mini · 桌面主机");
  $("scene-kicker").textContent = isServer ? node.name : "个人主机";
  $("scene-location").textContent = isServer ? node.role : node.name;
  $("server-toggle").textContent = expanded ? "收起结构" : projectView ? "展开关联服务器" : "展开服务器";
  $("server-toggle").setAttribute("aria-expanded", String(expanded));
  $("server-toggle").setAttribute("aria-label", expanded ? "收起服务器结构" : "展开服务器并查看关联项目");
  $("personal-toggle").textContent = isLaptop ? (projectView ? "收起屏幕" : "掀开屏幕") :
    (projectView ? "返回工作台" : "查看项目");
  $("personal-toggle").setAttribute("aria-expanded", String(projectView));

  for (const button of $("node-views").querySelectorAll("[data-view]")) {
    const selected = button.dataset.view === selectedView;
    button.setAttribute("aria-selected", String(selected));
    button.tabIndex = selected ? 0 : -1;
  }
  $("space-kind").textContent = isServer ? "白色叠层服务器 × 3" : isLaptop ? "MacBook" : "Mac mini";
  $("space-description").textContent = catalogMode ? "切换到「项目」查看模拟记录。" :
    isServer ? "点选服务器，展开机身并查看它关联的项目。" :
    isLaptop ? "掀开屏幕查看本机项目。外出时，仍可从常驻空间找到这台电脑。" :
    "点选桌上的小银盒，查看保存在这台 Mac 上的项目。";
  $("node-role").textContent = node.role;
  $("node-location").textContent = node.location;
  $("node-projects").textContent = total + " 个";
  $("place-label").textContent = isServer ? "地点" : "常驻空间";
  $("current-place").hidden = isServer;
  $("actual-place").textContent = isLaptop ? "未知" : "位置未登记";
  $("project-heading").textContent = expanded ? "服务器里的项目" : isServer ? "此节点上的项目" : "本机项目";
  $("project-count").textContent = String(expanded ? 1 : total).padStart(2,"0");
  $("project-copy").hidden = !isServer || expanded || catalogMode;
  $("project-copy").textContent = "选择项目，定位对应服务器。";
  for (const button of document.querySelectorAll(".project-row")) {
    const id = button.dataset.projectId;
    const selected = id === selectedProjectId;
    button.hidden = !projectsHere.includes(id) || (expanded && id !== expandedServer);
    button.classList.toggle("selected", selected);
    button.setAttribute("aria-pressed", String(selected));
    button.querySelector(".project-index").textContent = isServer ? projects[id].server : String(projectsHere.indexOf(id)+1).padStart(2,"0");
    button.querySelector("small").textContent = node.copies[id] ?? "";
  }
  $("panel-status").textContent = projectView ? "已选 · " + projects[selectedProjectId].title : "模拟资产";
}
function stage(device) {
  const controller=serverStacks.find(stack=>stack.id===scene.userData.project)??hinge;
  const root=controller?.root??scene.getObjectByName("device");
  const part=collection?collection.device(device):root&&{root,controller};
  return {camera,scene,part,width:host.clientWidth,height:host.clientHeight,labelLayout:collection?.labelLayout};
}
function makeScene(previousNode,turn=0) {
  const interrupted = travel?.settle();
  stopRoutePlayback();
  const entering = activeLayer !== "earth";
  const betweenStages = entering && scene && (activeLayer==="lens")!==!!collection &&
    !motion.matches && !catalogMode && !document.hidden;
  const device=betweenStages&&(selectedNodeId||scene.userData.node);
  const before=betweenStages&&stage(device);
  collection?.dispose();
  collection=null;
  const animated = previousNode && travel && !motion.matches && !catalogMode && !worldFailed &&
    world.canvas.dataset.ready && !document.hidden && (entering ? world.canvas.isConnected : scene);
  const start = animated && travel.begin(entering, previousNode, camera, scene, disposeScene, interrupted);
  if (serverFrame !== null) cancelAnimationFrame(serverFrame);
  serverFrame = null;
  delete host.dataset.moving;
  clearDeviceTag();
  updatePanel();
  if (scene && !start && !before) disposeScene(scene);
  scene = camera = null;
  serverStacks = [];
  hinge = null;
  if (activeLayer === "earth") {
    if (!start) renderer?.domElement.remove();
    if (!worldFailed) world.show(lightForScene());
    if (start) start();
    return;
  }
  if (!start) world.hide();
  if (catalogMode) return;
  if (!renderer.domElement.isConnected) host.prepend(renderer.domElement);
  if (activeLayer === "lens") {
    collection=perspectives(host,renderer,lightForScene(),pickObject,()=>paused);
    ({scene,camera}=collection);
    collection.show(context,zoom,false,turn);
    if(start)start(camera,scene,collection.labelLayout);
    if(before)travel.exchange(before,stage(device),disposeScene);
    return;
  }
  ({ scene, camera, serverStacks, hinge } = createModel(currentModelView(), lightForScene(), {
    studio: true, screenOpen: selectedView === "project",
    selectedProject: selectedView === "project" ? selectedProjectId : "none",
    expandedServer
  }));
  scene.userData.node=selectedNodeId;
  scene.userData.project=selectedProjectId;
  updateDisplay();
  resize();
  if (start) start(camera, scene);
  if(before)travel.exchange(before,stage(device),disposeScene);
}
function updateDisplay() {
  const screen = scene?.getObjectByName("display");
  if (!screen) return;
  const copies = Object.keys(nodes[selectedNodeId].copies);
  screen.setFolders(copies.length, selectedView === "project" ? copies.indexOf(selectedProjectId) : -1);
}
function animateEquipment() {
  cancelAnimationFrame(serverFrame);
  if (catalogMode || !scene) return;
  updateDisplay();
  const changes = serverStacks.map(stack => {
    stack.setSelected(selectedView === "project" && stack.id === selectedProjectId);
    return { stack, from:stack.progress, to:stack.id === expandedServer ? 1 : 0 };
  });
  if (hinge) changes.push({stack:hinge, from:hinge.progress, to:selectedView === "project" ? 1 : 0});
  const distance = Math.max(0, ...changes.map(change => Math.abs(change.to - change.from)));
  const duration = motion.matches ? 0 : (hinge ? 590 : 450) * distance;
  const start = performance.now();
  function step(now) {
    const t = duration ? Math.min(1, Math.max(0,(now - start) / duration)) : 1;
    const eased = t * t * (3 - 2 * t);
    for (const {stack,from,to} of changes) stack.setExpanded(from + (to - from) * eased);
    render();
    if (t < 1) serverFrame = requestAnimationFrame(step);
    else { serverFrame = null; delete host.dataset.moving; }
  }
  if (duration) host.dataset.moving = hinge ? "screen" : "server";
  step(start);
}
function switchContent(view, projectId = selectedProjectId, expand = false) {
  if (activeLayer !== "node" || !nodes[selectedNodeId].copies[projectId]) return;
  travel?.settle();
  selectedProjectId = projectId;
  if(scene)scene.userData.project=projectId;
  context={...choose(context,"projects",projectId),lens:"geo",device:selectedNodeId};
  selectedView = view;
  expandedServer = expand && currentModelView() === "datacenter" ? projectId : null;
  updatePanel();
  animateEquipment();
}
function toggleServerExpansion() {
  if (currentModelView() === "datacenter") switchContent("project", selectedProjectId, !expandedServer);
}
function togglePersonalDevice() {
  switchContent(selectedView === "space" ? "project" : "space");
}

function deviceFromPointer(event) {
  if (activeLayer !== "node" || !scene || catalogMode || document.body.dataset.flight) return;
  const rect = renderer.domElement.getBoundingClientRect();
  pointer.x = (event.clientX - rect.left) / rect.width * 2 - 1;
  pointer.y = -(event.clientY - rect.top) / rect.height * 2 + 1;
  raycaster.setFromCamera(pointer, camera);
  const hit = raycaster.intersectObjects(scene.children, true).find(item=>!item.object.userData.shadow);
  let object = hit?.object;
  if (object?.name === "display") {
    const index = object.folderAt(hit.uv);
    if (index >= 0) return {device:object, projectId:Object.keys(nodes[selectedNodeId].copies)[index]};
  }
  while (object && object !== scene) {
    if (object.userData.serverId || object.name === "device") return {device:object};
    object = object.parent;
  }
}
function selectFromCanvas(event) {
  if (ignoreClick) {ignoreClick=false;return;}
  if(collection){
    const key=collection.objectAt(event);
    if(key)pickObject(key);
    return;
  }
  const hit = deviceFromPointer(event);
  if (!hit) return;
  if (hit.projectId) return selectProject(hit.projectId);
  const id = hit.device.userData.serverId;
  if (id) switchContent("project", id, expandedServer !== id);
  else togglePersonalDevice();
}
let hoveredDevice = null;
function showDeviceTag(event) {
  if (rotationDrag && collection) {
    const change=event.clientX-rotationDrag.x;
    if(Math.abs(event.clientX-rotationDrag.start)>4) ignoreClick=true;
    rotationDrag.x=event.clientX;
    collection.rotate(change*.009);
    return;
  }
  if (collection) {
    if(document.body.dataset.flight)return;
    if(event.pointerType!=="touch") {
      const key=collection.objectAt(event);
      renderer.domElement.style.cursor=key?"pointer":"grab";
      collection.hint(key);
    }
    return;
  }
  if (event.pointerType === "touch") return;
  const device = deviceFromPointer(event)?.device;
  if (hoveredDevice === device) return;
  hoveredDevice = device;
  renderer.domElement.style.cursor = device ? "pointer" : "default";
  updateDeviceTag();
}
function clearDeviceTag() {
  hoveredDevice = null;
  renderer?.domElement.style.removeProperty("cursor");
  $("device-tag").hidden = true;
}
function updateDeviceTag() {
  const tag = $("device-tag");
  const id = hoveredDevice?.userData.serverId || expandedServer;
  const stack = serverStacks.find(s => s.id === id);
  const anchor = stack?.root ?? hoveredDevice;
  tag.hidden = !anchor || anchor.name === "display" || activeLayer !== "node";
  if (tag.hidden) return;
  const point = (hinge?.labelAnchor ?? anchor).getWorldPosition(new THREE.Vector3());
  if (!hinge) point.y += stack ? 1.59 + stack.progress * 1.02 : .24;
  point.project(camera);
  tag.textContent = stack ? "服务器 " + projects[id].server : nodes[selectedNodeId].name;
  const x = host.clientWidth * (point.x + 1) / 2;
  const y = host.clientHeight * (1 - point.y) / 2;
  if (hinge && y < tag.offsetHeight + 30) { tag.hidden = true; return; }
  tag.style.left = THREE.MathUtils.clamp(x, tag.offsetWidth/2 + 6, host.clientWidth - tag.offsetWidth/2 - 6) + "px";
  tag.style.top = Math.max(42, y - 24) + "px";
}
// The camera is only one part of a return location. Restore the selected
// assembly and record as well, even when reached through search or Pi.
function snapshot() {
  return {
    activeLayer,selectedNodeId,selectedProjectId,selectedView,expandedServer,
    context,overlay,replay,zoom,position:world.position(),geoReturn,
    turn:collection?.turn()??0, directory:activeLayer==="earth"&&!$("story-panel").hidden,
    accessDevices:$("access-devices").open,
    filters:overlay?.kind==="compare"?{ram:$("ram-limit").value,disk:$("disk-limit").value}:null
  };
}
function showLens(animated=true, turn=0) {
  travel?.settle();
  updatePanel();
  collection?.show(context,zoom,animated,turn);
}
function closeOverlay(){
  overlay=null;
  if ($("world-dialog").open) $("world-dialog").close();
  $("dialog-body").replaceChildren();
}
function restore(frame) {
  const from=activeLayer;
  const old=selectedNodeId;
  const sameScene=from===frame.activeLayer && old===frame.selectedNodeId &&
    frame.context.lens===context.lens && frame.context.project===context.project &&
    frame.context.device===context.device && frame.context.request===context.request &&
    frame.zoom===zoom && frame.turn===(collection?.turn()??0);
  const hadOverlay=!!overlay;
  if(!frame.overlay)closeOverlay();
  ({activeLayer,selectedNodeId,selectedProjectId,selectedView,expandedServer,
    context,overlay,replay,zoom,geoReturn}=frame);
  if (!sameScene || (!hadOverlay&&!overlay)) {
    // A replay recentres the globe. Restore its saved orientation even if
    // we are first returning to a record or a device, with the globe hidden.
    if(!worldFailed)world.setPosition(frame.position);
    if (activeLayer==="lens" && collection) showLens(true,frame.turn);
    else {
      const crossing=(from==="earth")!==(activeLayer==="earth");
      makeScene(crossing && (selectedNodeId||old||"overview"), frame.turn);
    }
    if(activeLayer==="earth"&&frame.directory) {
      setDirectory(true);
      $("access-devices").open=frame.accessDevices;
    }
    if(replay)playRequestPath();
  }
  if (overlay) panels.open(overlay.kind,overlay.id,context,frame.filters);
}
function pickObject(key) {
  const [kind,id]=key.split(":");
  if(kind==="metric")return navigate(key);
  if(kind==="device")return navigate((context.lens==="resources"?"node:":"resources:")+id);
  if(kind==="project")return navigate(context.lens==="projects"?"preview":"projects:"+id);
  if(kind==="agent")return navigate(context.lens==="agents"?"record:"+context.request:"agents:"+id);
  if(kind==="studio")return navigate("clients");
}
function navigate(target) {
  let [kind,id]=target.split(":");
  if(kind==="back")return trail.back();
  if(kind==="node")return enterNode(id);
  if(kind==="geo") {
    if (activeLayer==="lens" && geoReturn?.selectedNodeId) {
      if(geoReturn.selectedNodeId!==context.device || geoReturn.context.project!==context.project)
        return enterNode(context.device);
      trail.push();
      restore({...geoReturn, context:{...geoReturn.context,request:context.request}});
      return;
    }
    return goToWorld();
  }
  if(kind==="pending") {
    navigate("projects:website");
    return navigate("review");
  }
  if(kind==="running") {kind="agents";id="render";}
  if(kind==="replay") {
    trail.push();
    closeOverlay();
    context={...context,lens:"geo"};
    activeLayer="earth";selectedNodeId=null;expandedServer=null;selectedView="space";
    replay=true;zoom=1;
    makeScene("overview");
    window.scrollTo(0,0);
    $("route-back").focus({preventScroll:true});
    playRequestPath();
    return;
  }
  if(["search","preview","metric","compare","record","versions","review","ask","impact","clients"].includes(kind)) {
    if(kind==="record") {
      const step=projects[context.project].steps.find(item=>item.id===id);
      if(!step)return;
      // Record selection is part of the underlying view, not a temporary
      // dialog state. A subsequent question must refer to this same step.
      context={...context,request:id,device:step.device};
      panels.selectRequest(context);
      collection?.selectRequest(context);
    }
    trail.push();
    overlay={kind,id};
    panels.open(kind,id,context);
    return;
  }
  const found=kind==="find"?id:null;
  if(found) {
    kind="projects";
    id=projectIDs.find(key=>projects[key].steps.some(r=>r.id===found));
  }
  const next=choose(context,kind,id);
  if(found) {
    if(!id)return;
    next.request=found;
    next.device=projects[id].steps.find(step=>step.id===found).device;
  }
  const sameView=next.lens===context.lens && next.project===context.project && next.device===context.device;
  if(sameView) {
    if(!overlay)return;
    if(overlay.kind==="clients")return trail.back();
  }
  // The work and its assistant share a floor plan. Keep the user's chosen
  // framing so the three machines stay put even after a drag or zoom.
  const sameWork=next.project===context.project &&
    (context.lens==="projects"&&next.lens==="agents" || context.lens==="agents"&&next.lens==="projects");
  const turn=sameWork && collection ? collection.turn() : 0;
  trail.push();
  if (activeLayer==="node")geoReturn={...snapshot(),overlay:null,geoReturn:null};
  closeOverlay();
  const from=activeLayer;
  const focused=document.activeElement;
  const samePicker=focused?.closest("#asset-picker");
  context=next;
  selectedProjectId=context.project;
  selectedNodeId=null;
  activeLayer="lens";
  selectedView="space";
  expandedServer=null;
  if(!sameWork)zoom=1;
  replay=false;
  if (collection||from==="lens"&&catalogMode) showLens(true,turn);
  else makeScene(from==="earth"&&"overview");
  window.scrollTo(0,0);
  if(samePicker) $("asset-picker").querySelector('[aria-pressed="true"]').focus({preventScroll:true});
  else if(!focused?.closest(".perspectives")) $("insight-title").focus({preventScroll:true});
  if (found) {
    overlay={kind:"record",id:found};
    panels.open(overlay.kind,found,context);
  }
}
$("search-show").onclick=()=>navigate("search");
$("route-back").onclick=$("step-back").onclick=()=>trail.back();

function goToWorld() {
  if (activeLayer === "earth" && !replay) {
    closeMenus();
    stopRoutePlayback();
    resetView();
    return;
  }
  trail.push();
  const from = selectedNodeId || (activeLayer==="lens" && "overview");
  replay=null;
  geoReturn=null;
  context={...context,lens:"geo"};
  window.scrollTo(0,0);
  activeLayer = "earth"; selectedNodeId = null; selectedView = "space"; expandedServer = null; zoom = 1;
  makeScene(from);
  if (returnFocus) {
    const previous = returnFocus;
    returnFocus = null;
    requestAnimationFrame(() => {
      if (activeLayer !== "earth") return;
      const target = previous.closest(".location-row") && $("story-panel").hidden ? $("directory-toggle") : previous;
      if (target.getClientRects().length) target.focus({preventScroll:true});
      else $("brand-home").focus({preventScroll:true});
    });
  }
}
function enterNode(id) {
  if (!nodes[id]) return;
  trail.push();
  replay=null;
  geoReturn=null;
  const fromWorld = activeLayer === "earth";
  if (fromWorld) {
    const source = document.activeElement.closest("[data-node-id]");
    returnFocus = source?.dataset.nodeId === id ? source :
      labels.find(label => label.id === id)?.button ?? $("directory-toggle");
  }
  selectedProjectId = !fromWorld && nodes[id].copies[context.project] ? context.project : Object.keys(nodes[id].copies)[0];
  context={...choose(context,"projects",selectedProjectId),device:id,lens:"geo"};
  activeLayer = "node"; selectedNodeId = id; selectedView = "space"; expandedServer = null; zoom = 1;
  window.scrollTo(0,0);
  makeScene(fromWorld && id);
  $("story-panel").scrollTop = 0;
  $("panel-title").focus({preventScroll:true});
}
function setNodeView(view) {
  if (view === "space" || view === "project") switchContent(view);
}
function selectProject(id) {
  if (id !== expandedServer) switchContent("project", id);
}
function render() {
  if (catalogMode || !renderer || !scene || !camera) return;
  camera.zoom = zoom; camera.updateProjectionMatrix();
  scene.updateMatrixWorld(true);
  renderer.render(scene, camera);
  updateDeviceTag();
}
function resize() {
  if (activeLayer === "earth") { world.resize(); return; }
  if (document.body.dataset.flight==="exchange")return;
  if (collection) {collection.resize(zoom);return;}
  if (catalogMode || !renderer || !camera) return;
  const width = host.clientWidth, height = host.clientHeight;
  if (!width || !height) return;
  renderer.setSize(width, height, false);
  const [h,w] = {datacenter:[6.45,7.8], workspace:[5,5.25], laptop:[5.16,5.35]}[currentModelView()];
  const visibleHeight = Math.max(h, w * height / width);
  camera.left = -visibleHeight * width / height / 2; camera.right = visibleHeight * width / height / 2;
  camera.top = visibleHeight / 2; camera.bottom = -visibleHeight / 2; camera.updateProjectionMatrix(); render();
}
function setLight(value) {
  lightMode = value;
  if (activeLayer !== "earth") { makeScene(null,collection?.turn()); return; }
  host.dataset.light = lightForScene();
  world.setLight(lightForScene());
}

function updateRouteStage(stage) {
  host.dataset.routeState = stage;
  const messages = {
    idle: ["", "", "播放模拟过程"],
    source: ["等待中继", "等待执行", "小银盒发起"],
    relay: ["中继中", "等待到达", "经香港中继"],
    target: ["中继完成", "执行完成", "完成 · 重播"]
  }[stage];
  labels.forEach(({button}, index) => button.querySelector(".route-status").textContent = messages[index]);
  for (const el of document.querySelectorAll("[data-node-id]")) {
    const key = {workspace:"source", hongkong:"relay", tokyo:"target"}[el.dataset.nodeId];
    el.classList.toggle("route-current", key === stage);
  }
  for (const step of document.querySelectorAll("[data-route-step]")) {
    if (step.dataset.routeStep === stage) step.setAttribute("aria-current", "step");
    else step.removeAttribute("aria-current");
  }
  world.trace(stage, stage === "target" ? 1 : 0);
  $("route-hint").textContent = messages[2];
  $("route-replay").setAttribute("aria-label", stage === "idle" ? "播放本次模拟请求路径" : "重新播放本次模拟请求路径");
}
function stopRoutePlayback() {
  clearTimeout(routeTimer);
  cancelAnimationFrame(routeFrame);
  routeTimer = routeFrame = null;
  updateRouteStage("idle");
}
function playRequestPath() {
  if (activeLayer !== "earth") return;
  stopRoutePlayback();
  closeMenus();
  // Return to East Asia even when a user has turned the sites out of view.
  world.reset();
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) {
    updateRouteStage("target");
    return;
  }
  updateRouteStage("source");
  routeTimer = window.setTimeout(() => {
    routeTimer = null;
    updateRouteStage("relay");
    const started = performance.now();
    function advance(now) {
      const progress = Math.min(1, (now - started) / 1880);
      if (progress < 1) {
        world.trace("relay", progress);
        routeFrame = requestAnimationFrame(advance);
      } else {
        routeFrame = null;
        updateRouteStage("target");
      }
    }
    routeFrame = requestAnimationFrame(advance);
  }, document.body.dataset.flight==="return"?1260:770);
}
function zoomBy(multiplier) {
  if (activeLayer === "earth") return world.zoomBy(multiplier);
  zoom = THREE.MathUtils.clamp(zoom * multiplier, .78, collection?1.18:1.42);
  if(collection)return collection.resize(zoom);
  render();
}
function resetView() {
  if (activeLayer === "earth") return world.reset();
  zoom = 1;
  if(collection)return collection.show(context,1,false);
  render();
}
function setCatalogMode(enabled) {
  catalogMode = enabled;
  if (enabled) expandedServer = null;
  makeScene();
}
function init() {
  resizeObserver = new ResizeObserver(resize); resizeObserver.observe(host);
  try {
    renderer = new THREE.WebGLRenderer({ alpha: true, antialias: true, powerPreference: "high-performance" });
    renderer.setPixelRatio(Math.min(devicePixelRatio || 1, 1.5)); renderer.outputColorSpace = THREE.SRGBColorSpace;
    renderer.toneMapping = THREE.ACESFilmicToneMapping; renderer.toneMappingExposure = 1.08;
    renderer.shadowMap.enabled = false;
    renderer.domElement.setAttribute("aria-hidden", "true");
    travel = sceneTravel(world, renderer, host);
    const canvas=renderer.domElement;
    canvas.addEventListener("pointerdown",e=>{
      ignoreClick=false;
      if(!collection||!e.isPrimary||e.button!==0)return;
      rotationDrag={start:e.clientX,x:e.clientX};
      canvas.setPointerCapture(e.pointerId);
    });
    canvas.addEventListener("lostpointercapture",()=>{rotationDrag=null;});
    canvas.addEventListener("click", selectFromCanvas);
    renderer.domElement.addEventListener("pointermove", showDeviceTag);
    renderer.domElement.addEventListener("pointerleave", () => { collection?.hint(); clearDeviceTag(); updateDeviceTag(); });
    renderer.domElement.addEventListener("webglcontextlost", event => {
      event.preventDefault();
      setCatalogMode(true);
    });
    renderer.domElement.addEventListener("webglcontextrestored", () => setCatalogMode(false));
    makeScene();
  } catch (error) {
    console.warn("Concept scene unavailable", error);
    setCatalogMode(true);
  }
}

for (const type of ["pointerdown", "keydown", "wheel", "resize", "pagehide", "visibilitychange"]) {
  window.addEventListener(type, event => {
    if (!document.body.dataset.flight) return;
    // Navigation can reverse the flight from its current frame. Other
    // actions settle immediately so hit testing uses the final camera.
    if (document.body.dataset.flight==="exchange") return travel.settle();
    if (type === "keydown" && ["Escape", "1", "2", "3"].includes(event.key)) return;
    if (type === "pointerdown" && event.target.closest("#brand-home,#world-crumb,#back-to-world,[data-node-id]")) return;
    travel.settle();
  }, {capture:true, passive:true});
}
document.querySelectorAll("[data-node-id]").forEach(button => button.addEventListener("click", () => enterNode(button.dataset.nodeId)));
document.querySelector("#world-crumb").addEventListener("click", goToWorld);
document.querySelector("#brand-home").addEventListener("click", event => { event.preventDefault(); goToWorld(); });
document.querySelector("#back-to-world").addEventListener("click", goToWorld);
document.querySelectorAll("#node-views [data-view]").forEach(button => button.addEventListener("click", () => setNodeView(button.dataset.view)));
document.querySelector("#node-views").addEventListener("keydown", event => {
  if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
  const tabs = [...document.querySelectorAll("#node-views [data-view]")];
  const currentIndex = tabs.indexOf(document.activeElement);
  if (currentIndex < 0) return;
  event.preventDefault();
  const nextIndex = event.key === "Home" ? 0 : event.key === "End" ? tabs.length - 1 : (currentIndex + (event.key === "ArrowRight" ? 1 : tabs.length - 1)) % tabs.length;
  tabs[nextIndex].focus(); setNodeView(tabs[nextIndex].dataset.view);
});
document.querySelectorAll(".project-row").forEach(button => button.addEventListener("click", () => selectProject(button.dataset.projectId)));
document.querySelector("#light-mode").addEventListener("change", event => setLight(event.currentTarget.value));
$("server-toggle").addEventListener("click", toggleServerExpansion);
$("personal-toggle").addEventListener("click", togglePersonalDevice);
document.querySelector("#route-replay").addEventListener("click", playRequestPath);
document.querySelector("#zoom-in").addEventListener("click", () => zoomBy(1.1));
document.querySelector("#zoom-out").addEventListener("click", () => zoomBy(.9));
document.querySelector("#reset-view").addEventListener("click", resetView);
window.addEventListener("keydown", event => {
  if (event.defaultPrevented || event.isComposing || $("world-dialog").open) return;
  if (event.key!=="Escape" && event.target.closest("select,input,textarea,[contenteditable=true]")) return;
  if(event.key==="/"||((event.metaKey||event.ctrlKey)&&event.key.toLowerCase()==="k")){
    event.preventDefault(); navigate("search");return;
  }
  if(event.altKey||event.ctrlKey||event.metaKey)return;
  if(collection&&["ArrowLeft","ArrowRight"].includes(event.key)){
    event.preventDefault();
    collection.rotate(event.key==="ArrowLeft"?-.12:.12);
  }
  if (event.key === "1") goToWorld();
  if (event.key === "2") { if (activeLayer !== "node") enterNode("tokyo"); else setNodeView("space"); }
  if (event.key === "3") { if (activeLayer !== "node") enterNode("tokyo"); setNodeView("project"); }
  if (event.key === "Escape") {
    if (!$("layers-panel").hidden) { setLayers(false); $("layers-toggle").focus(); }
    else if (activeLayer==="node" && expandedServer) toggleServerExpansion();
    else if (activeLayer==="node" && selectedView==="project") setNodeView("space");
    else if (activeLayer!=="earth"||replay) trail.back();
    else if (!$("story-panel").hidden && !catalogMode && !worldFailed) { setDirectory(false); $("directory-toggle").focus(); }
    else if (host.dataset.routeState !== "idle") stopRoutePlayback();
    else resetView();
  }
  if (activeLayer === "earth" && event.key.startsWith("Arrow")) {
    const delta = {ArrowLeft:[-6,0],ArrowRight:[6,0],ArrowUp:[0,6],ArrowDown:[0,-6]}[event.key];
    if (delta) {event.preventDefault(); world.rotate(...delta);}
  }
  if (event.key === "+" || event.key === "=") zoomBy(1.1);
  if (event.key === "-") zoomBy(.9);
});
$("directory-toggle").addEventListener("click", () => {
  setLayers(false);
  const opening = $("story-panel").hidden;
  setDirectory(opening);
  if (opening) document.querySelector(".location-row").focus({preventScroll:true});
});
$("directory-close").addEventListener("click", () => {
  setDirectory(false);
  $("directory-toggle").focus();
});
$("layers-toggle").addEventListener("click", () => {
  setDirectory(false);
  setLayers($("layers-panel").hidden);
});
$("layers-panel").addEventListener("change", event => {
  const {checked, dataset} = event.target;
  if (dataset.layer === "grid") host.classList.toggle("show-grid", checked);
  world.setLayer(dataset.layer, checked);
});
document.addEventListener("pointerdown", event => {
  if (activeLayer === "earth" && !event.target.closest("#layers-toggle,#layers-panel,#story-panel,#directory-toggle")) closeMenus();
});
const motion = matchMedia("(prefers-reduced-motion: reduce)");
const ambientButton = $("ambient-toggle");
let paused = motion.matches;
function updateMotion() {
  ambientButton.hidden = motion.matches;
  ambientButton.setAttribute("aria-label", paused ? "播放环境动画" : "暂停环境动画");
  ambientButton.title = ambientButton.getAttribute("aria-label");
  ambientButton.querySelector("path").setAttribute("d", paused ? "M7 5 18 12 7 19Z" : "M8 5v14m8-14v14");
  world.setPaused(paused);
}
ambientButton.addEventListener("click", () => {
  paused = !paused;
  updateMotion();
});
motion.addEventListener("change", () => {
  travel?.settle();
  paused = motion.matches;
  updateMotion();
  if (paused && serverFrame !== null) animateEquipment();
  if (paused && collection) collection.resize(zoom,true);
  if (paused && ["source","relay"].includes(host.dataset.routeState)) {
    stopRoutePlayback();
    updateRouteStage("target");
  }
});
window.addEventListener("pagehide", () => {
  resizeObserver.disconnect();
  cancelAnimationFrame(serverFrame);
  stopRoutePlayback();
  world.hide();
});
window.addEventListener("pageshow", event => {
  if (event.persisted) { resizeObserver.observe(host); makeScene(); }
});
updateMotion();
init();
