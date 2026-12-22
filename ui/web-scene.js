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
  const styles = document.createElement("style");
  styles.textContent = css;
  document.querySelector('link[rel="stylesheet"]').replaceWith(styles);
  document.body.dataset.layer = "earth";
  document.body.replaceChildren(header, template.querySelector("main.app-shell"));
  await import("./prototype/prototype.js");
}
