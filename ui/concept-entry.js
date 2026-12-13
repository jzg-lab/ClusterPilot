// Local files cannot reliably import ES modules. Use the same classic script
// as the standalone HTML on disk, and keep live source modules for HTTP.
(() => {
  const {module, bundle} = document.currentScript.dataset;
  function showError() {
    const message = document.createElement("main");
    message.setAttribute("role", "alert");
    message.style.cssText = "display:block;max-width:36rem;margin:10vh auto;padding:1.5rem;line-height:1.7";
    const title = document.createElement("h1");
    title.textContent = "原型资源未加载";
    const link = document.createElement("a");
    link.href = "../concept-dist/" + bundle + ".html";
    link.textContent = "打开完整离线版";
    const note = document.createElement("p");
    note.textContent = "若尚未生成离线版，请在项目根目录运行 npm run concept --prefix ui，再刷新此页。";
    message.append(title, link, note);
    document.body.replaceChildren(message);
  }
  function loadBundle() {
    const script = document.createElement("script");
    script.src = "../concept-dist/" + bundle + ".js";
    script.onerror = showError;
    document.head.append(script);
  }
  if (location.protocol === "file:") return loadBundle();
  const source = document.createElement("script");
  source.type = "module";
  source.src = module;
  source.onerror = () => {
    console.warn("Source modules could not load. Using the last concept build.");
    loadBundle();
  };
  document.head.append(source);
})();
