import page from "./prototype/index.html";
import css from "./prototype/style.css";
export {createScene} from "./scene.js";

export async function openGlobe() {
  // Import only the two visible sections of the bundled local template.
  // No module loader, import map, inline script or production data is needed.
  const template = new DOMParser().parseFromString(page, "text/html");
  const header = template.querySelector("header.topbar");
  const dashboard = document.createElement("a");
  dashboard.id = "dashboard-link";
  dashboard.href = "/?view=devices";
  dashboard.textContent = "设备管理";
  dashboard.title = "离开模拟世界，打开真实设备目录";
  header.querySelector(".brand").after(dashboard);
  if(document.body.hasAttribute("data-cognition")){
    const graph = document.createElement("a");
    graph.id = "cognition-link";
    graph.href = "/?view=cognition";
    for(const [a, name] of [[dashboard,"设备管理"],[graph,"认知网络"]]){
      const suffix = document.createElement("span");
      suffix.textContent = name.slice(2);
      a.setAttribute("aria-label", name);
      a.replaceChildren(name.slice(0,2),suffix);
    }
    graph.title = "查看 ClusterPilot 真实项目";
    dashboard.after(graph);
  }
  const styles = document.createElement("style");
  styles.textContent = css;
  document.querySelector('link[rel="stylesheet"]').replaceWith(styles);
  document.body.dataset.layer = "earth";
  document.body.replaceChildren(header, template.querySelector("main.app-shell"));
  await import("./prototype/prototype.js");
}
