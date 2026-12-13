"use strict";
// Clear the Mac's single-use fragment before loading the rest of the page.
// It is never a query parameter and never a durable browser credential.
let handoff = location.pathname === "/access" && location.hash.startsWith("#connect=")
  ? location.hash.slice(9) : "";
if (location.hash) history.replaceState(null, "", location.pathname + location.search);

const byId = id => document.getElementById(id);
const supported = Boolean(window.PublicKeyCredential && navigator.credentials);
const home = "/" + location.search;
let busy = false;
let current;

function show(name) {
  for (const id of ["loading", "signin", "setup", "access"]) byId(id).hidden = id !== name;
  byId("card").classList.toggle("manage", name === "access");
  byId("back").hidden = name !== "access";
  document.title = (name === "access" ? "登录与设备" : "登录") + " · ClusterPilot";
}

function hint(message = "", error = false) {
  byId("hint").textContent = message;
  byId("hint").classList.toggle("error", error);
}

async function post(path, data = {}) {
  const response = await fetch(path, {
    method:"POST", headers:{"Content-Type":"application/json"}, body:JSON.stringify(data),
    credentials:"same-origin", signal:AbortSignal.timeout(15000)
  });
  if (response.status === 204) return;
  const result = await response.json();
  if (!response.ok) {
    const err = new Error(result.error || "请求失败，请重试。");
    err.status = response.status;
    throw err;
  }
  return result;
}

async function run(action) {
  if (busy) return;
  busy = true;
  const controls = document.querySelectorAll("button:not(:disabled), input:not(:disabled)");
  controls.forEach(el => {el.disabled = true});
  hint();
  try {
    await action();
  } catch (error) {
    if (!byId("loading").hidden) show("signin");
    if (error.status === 403 && !byId("access").hidden) await refresh().catch(() => {});
    if (error.name === "NotAllowedError" || error.name === "AbortError") {
      hint("验证已取消或超时。你可以重试，或使用其他登录方式。", true);
    } else if (error.name === "InvalidStateError") {
      hint("这里已经保存过通行密钥，可以直接使用。", true);
    } else if (error.status) {
      hint(error.message, true);
    } else {
      hint("未能完成操作，请检查网络连接后刷新重试。", true);
    }
  } finally {
    controls.forEach(el => {el.disabled = false});
    busy = false;
  }
}

// Older Safari versions support passkeys but lack the JSON conversion helpers.
function decode(text) {
  return Uint8Array.from(atob(text.replace(/-/g,"+").replace(/_/g,"/")), c => c.charCodeAt(0));
}
function encode(buffer) {
  return btoa(String.fromCharCode(...new Uint8Array(buffer))).replace(/\+/g,"-").replace(/\//g,"_").replace(/=+$/,"");
}
function options(json, create) {
  if (create && PublicKeyCredential.parseCreationOptionsFromJSON)
    return PublicKeyCredential.parseCreationOptionsFromJSON(json);
  if (!create && PublicKeyCredential.parseRequestOptionsFromJSON)
    return PublicKeyCredential.parseRequestOptionsFromJSON(json);
  json.challenge = decode(json.challenge);
  if (json.user) json.user.id = decode(json.user.id);
  for (const cred of json.allowCredentials || json.excludeCredentials || []) cred.id = decode(cred.id);
  return json;
}
function serialize(credential) {
  if (credential.toJSON) return credential.toJSON();
  const response = {};
  const raw = credential.response;
  for (const name of ["clientDataJSON","attestationObject","authenticatorData","signature","userHandle"])
    if (raw[name]) response[name] = encode(raw[name]);
  if (raw.getTransports) response.transports = raw.getTransports();
  return {
    id:credential.id, rawId:encode(credential.rawId), type:credential.type, response,
    clientExtensionResults:credential.getClientExtensionResults(),
    authenticatorAttachment:credential.authenticatorAttachment
  };
}

async function passkey(create, remember = false) {
  const path = create ? "/auth/register/" : "/auth/login/";
  const request = await post(path + "start", {remember});
  const publicKey = options(request.publicKey, create);
  hint("请在系统弹窗中确认。");
  const credential = create ? await navigator.credentials.create({publicKey})
                            : await navigator.credentials.get({publicKey});
  await post(path + "finish", serialize(credential));
  hint();
}

const date = value => new Date(value).toLocaleString("zh-CN", {
  year:"numeric", month:"numeric", day:"numeric", hour:"2-digit", minute:"2-digit", hour12:false
});

async function welcome() {
  const info = await post("/auth/access");
  if (info.keys.length || !supported) return location.replace(home);
  const local = info.browsers.find(b => b.current);
  byId("welcome").textContent = local.remember ? "已信任此浏览器" : "已临时登录";
  byId("next").textContent = (local.remember ? "接下来 30 天，打开网址就能直接进入。" : "关闭浏览器或登录到期后，需要重新验证。")
    + "建议在自己的设备上设置通行密钥，以后可用指纹、面容或设备密码登录。";
  show("setup");
}

function rename(entry) {
  const dialog = byId("edit");
  const input = byId("alias");
  input.placeholder = entry.name;
  input.value = entry.alias || "";
  byId("edit-form").onsubmit = event => {
    event.preventDefault();
    dialog.close();
    run(async () => {
      await post("/auth/rename", {id:entry.id, alias:input.value.trim()});
      await refresh();
    });
  };
  dialog.showModal();
  input.select();
}

function row(list, title, detail, action, callback, editable) {
  const li = document.createElement("li");
  const label = document.createElement("div");
  label.textContent = title;
  if (editable) {
    const edit = document.createElement("button");
    edit.className = "link rename";
    edit.title = "修改名称";
    edit.setAttribute("aria-label", "修改名称 " + title);
    edit.textContent = "改名";
    edit.onclick = () => rename(editable);
    label.append(edit);
  }
  const description = document.createElement("small");
  description.textContent = detail;
  label.append(description);
  li.append(label);
  if (callback) {
    const button = document.createElement("button");
    button.className = "link action";
    button.textContent = action;
    button.onclick = () => run(callback);
    li.append(button);
  }
  byId(list).append(li);
}

async function remove(kind, id, question) {
  if (!confirm(question)) return;
  const result = await post("/auth/remove", {kind, id});
  if (result.signedOut) return location.replace("/");
  await refresh();
  hint(kind === "key" ? "已移除通行密钥，相关浏览器已退出。" : "已退出所选浏览器。");
}

async function logout() {
  await post("/logout");
  location.replace("/");
}

async function refresh() {
  let info;
  try {
    info = await post("/auth/access");
  } catch (error) {
    if (error.status === 401) return location.replace("/");
    throw error;
  }
  current = info.browsers.find(b => b.current);
  const canVerify = supported && info.keys.length > 0;
  byId("summary").textContent = current.remember
    ? "此浏览器可直接进入，直到 " + date(current.until) + "。退出后需要重新登录。"
    : "本次为临时登录，最晚于 " + date(current.until) + " 结束。";
  byId("trust").hidden = current.remember || !info.fresh;
  byId("verify").hidden = info.fresh;
  byId("unlock").hidden = !canVerify;
  byId("verify-note").textContent = canVerify
    ? "修改登录设置前，请重新验证身份。"
    : "修改登录设置前，请在管理 Mac 上重新打开「启用免登录.command」，或退出后用登录码验证。";
  byId("keys").replaceChildren();
  byId("add").hidden = !info.fresh || !supported;
  if (!info.keys.length) row("keys", "尚未设置", supported
    ? "设置后，你可以用指纹、面容或设备密码登录。" : "请使用支持通行密钥的浏览器。");
  for (const k of info.keys) {
    const linked = info.currentKey === k.id;
    row("keys", (k.alias || k.name) + (linked ? " · 本次使用" : ""),
      (k.alias ? k.name + " · " : "") + "创建于 " + date(k.created), "移除",
      info.fresh && (() => remove("key", k.id, "移除通行密钥「" + (k.alias || k.name) + "」？通过它登录的浏览器都会退出。"
        + (info.keys.length === 1 ? "这是最后一枚，之后需要管理 Mac 协助登录。" : ""))), info.fresh && k);
  }
  byId("others").hidden = info.browsers.length < 2 || !info.fresh;
  byId("browsers").replaceChildren();
  for (const b of info.browsers.sort((a,b) => Number(b.current) - Number(a.current))) {
    row("browsers", (b.alias || b.name) + (b.current ? " · 当前" : ""),
      (b.alias ? b.name + " · " : "") + (b.remember ? "已信任" : "临时登录") + " · " + date(b.until) + " 到期",
      b.current ? "退出" : "移除",
      b.current ? logout : info.fresh && (() => remove("browser", b.id,
        "让「" + (b.alias || b.name) + "」退出并取消对此浏览器的信任？")), info.fresh && b);
  }
  show("access");
}

async function init() {
  byId("cancel").onclick = () => byId("edit").close();
  byId("passkey").hidden = !supported;
  byId("intro").textContent = supported ? byId("intro").textContent : "此浏览器暂不支持通行密钥。请使用其他登录方式。";
  byId("remember").checked = false;
  byId("passkey").onclick = () => run(async () => {
    await passkey(false, byId("remember").checked);
    location.replace(home);
  });
  byId("create").onclick = () => run(async () => {
    await passkey(true);
    location.replace(home);
  });
  byId("add").onclick = () => run(async () => {
    await passkey(true);
    await refresh();
    hint("通行密钥已保存。");
  });
  byId("unlock").onclick = () => run(async () => {
    await passkey(false, current.remember);
    await refresh();
  });
  byId("trust").onclick = () => run(async () => {
    await post("/auth/trust");
    await refresh();
  });
  byId("others").onclick = () => run(() => remove("others", "", "退出其他所有浏览器并取消对它们的信任？"));
  document.querySelector("#signin form").onsubmit = event => {
    event.preventDefault();
    const code = byId("code").value.trim().replace(/[- ]/g, "").toUpperCase();
    if (!/^[A-Z2-7]{12}$/.test(code)) {
      hint("请填写 12 位登录码，可包含连字符。", true);
      byId("code").select();
      return;
    }
    run(async () => {
      byId("code").value = "";
      await post("/login", {code, remember:byId("remember").checked});
      await welcome();
    });
  };
  if (handoff) {
    const ticket = handoff;
    handoff = "";
    await post("/auth/connect", {ticket, remember:true});
    await welcome();
  } else if (location.pathname === "/access") {
    await refresh();
  } else {
    // Following an external link may withhold the Strict cookie on the first GET.
    if ((await post("/auth/status")).signedIn) location.replace(home);
    else show("signin");
  }
}

window.addEventListener("DOMContentLoaded", () => run(init));
window.addEventListener("pageshow", event => {if (event.persisted) location.reload()});
