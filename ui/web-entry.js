// The two pages have mutually exclusive entry points. Preserve deep links
// to Pi and keep the simulated globe completely separate from inventory.
const view = new URLSearchParams(location.search).get("view");
document.body.classList.remove("web-start");
if (!["devices", "chat", "model"].includes(view)) {
  if (location.hash) history.replaceState(null, "", location.pathname + location.search);
  document.title = "ClusterPilot · 地球预览";
  const loading = document.createElement("main");
  loading.className = "globe-loading";
  loading.setAttribute("role", "status");
  const back = document.createElement("a");
  back.href = "/?view=devices";
  back.textContent = "设备管理";
  loading.append("正在加载地球预览…", back);
  document.body.replaceChildren(loading);
  window.addEventListener("pageshow", event => { if (event.persisted) location.reload(); });
  try {
    const {openGlobe} = await import("./scene.js");
    await openGlobe();
  } catch {
    loading.replaceChildren("地球预览加载失败，请刷新或重新登录。", back);
    document.body.replaceChildren(loading);
  }
} else {
  const globe = document.createElement("a");
  globe.href = "/";
  globe.className = "globe-link";
  globe.textContent = "地球预览";
  globe.title = "打开地球预览（模拟数据）";
  document.querySelector(".nav .brand").after(globe);
  if(document.body.hasAttribute("data-cognition")){
    globe.textContent = "现实空间";
    globe.title = "回到地球与设备目录";
    const graph = document.createElement("a");
    graph.className = "graph-link";
    graph.href = "/?view=cognition";
    graph.textContent = "数字空间";
    globe.after(graph);
  }
  await import("./app.js");
}
