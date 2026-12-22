import { loadTerrain } from "./relief.js";
import { makeAtlas, places } from "./atlas.js";

const home = { lon: 112, lat: 15, zoom: 1 };
const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
const wrap = lon => ((lon + 180) % 360 + 360) % 360 - 180;
const reduced = matchMedia("(prefers-reduced-motion: reduce)");

// Labels are regular buttons. Keep each beside its projected facility, then
// try above or below before allowing a label to cover another hit target.
export function placeLabels(labels, hits, {width, height, top, bottom}, reserved=[]) {
  const occupied = hits.map(({ x, y, r }) => ({ x: x - r, y: y - r, w: r * 2, h: r * 1.46 }));
  occupied.push(...reserved);
  for (const { id, button } of labels) {
    const hit = hits.find(h => h.id === id);
    button.hidden = !hit || hit.x < 0 || hit.x > width || hit.y < top || hit.y > height - bottom;
    if (button.hidden) continue;
    const { x, y, r } = hit;
    const w = button.offsetWidth, h = button.offsetHeight;
    const left = [x - r - 7 - w, y - r * .35 - h / 2];
    const right = [x + r + 7, left[1]];
    const options = [
      id === "hongkong" ? left : right,
      [x - w / 2, y - r - h - 7],
      [x - w / 2, y + r * .47 + 7],
      id === "hongkong" ? right : left,
    ];
    const spot = options.map(([a, b]) => ({
      x: clamp(a, 7, width - w - 7), y: clamp(b, top, height - bottom - h), w, h
    })).find(p => !occupied.some(o => p.x < o.x + o.w + 3 && o.x < p.x + w + 3 &&
      p.y < o.y + o.h + 3 && o.y < p.y + h + 3));
    if (!spot) { button.hidden = true; continue; }
    occupied.push(spot);
    button.style.left = Math.round(spot.x) + "px";
    button.style.top = Math.round(spot.y) + "px";
  }
}

export function createWorld(host, {onSelect, onView, onError, onHover, study = false}) {
  const canvas = document.createElement("canvas");
  canvas.setAttribute("aria-hidden", "true");
  const view = {
    ...home, light: "porcelain", time: 0, stage: "idle", progress: 0,
    layers: { clouds: true, waves: true, grid: false, link: true },
    emphasis: Object.fromEntries(places.map(p => [p.id, 0]))
  };
  let paint, size, drag, hits = [], frame, previous, dirty = true;
  let paused = reduced.matches;
  let loading = false, suspended = false;
  function request(layout = true) {
    if (layout) dirty = true;
    if (!suspended && !frame && canvas.isConnected && paint && !document.hidden) frame = requestAnimationFrame(draw);
  }
  function draw(now) {
    frame = null;
    if (suspended || !canvas.isConnected || !size || !paint || document.hidden) return;
    const moving = !paused && !reduced.matches;
    if (!dirty && previous && now - previous < 1000 / 24) {
      if (moving) request(false);
      return;
    }
    const dt = previous ? clamp((now - previous) / 1000, 0, .1) : 0;
    if (moving) view.time += dt;
    for (const place of places) {
      const active = view.hover === place.id || (view.stage === "relay" && place.key === "B") ||
        (view.stage === "target" && place.key === "C");
      // Ease just the facility, keeping its geographic anchor and hit area fixed.
      const current = view.emphasis[place.id];
      view.emphasis[place.id] = moving ? current + clamp(Number(active) - current, -dt * 4, dt * 5) : 0;
    }
    previous = now;
    const scale = size.base * view.zoom / 1000;
    try {
      hits = paint(view, {...size, scale, fast: !!drag?.moved});
      if (dirty) onView(hits, size, view);
      if (!canvas.dataset.ready) canvas.dataset.ready = "true";
    } catch (error) {
      hide();
      onError(error);
      return;
    }
    dirty = false;
    if (moving) request(false);
  }
  function resize() {
    if (suspended || !canvas.isConnected) return;
    const width = host.clientWidth, height = host.clientHeight;
    if (!width || !height) return;
    const narrow = width <= 700;
    const landscape = width>620 && height<=560;
    const top = study ? 50 : landscape ? 60 : width<=780 ? 149 : width<=980 ? 110 : 76;
    const bottom = study ? 54 : landscape ? 80 : width<=1000 ? 144 : 103 + Math.min(height * .04, 60);
    const maxHeight = Math.max(160, height - top - bottom);
    const base = Math.min(width * (narrow ? .94 : .88), maxHeight * 1.005);
    const ratio = Math.min(Math.max(1.45, devicePixelRatio || 1), 2, 3200 / Math.max(width, height));
    const dx = width / 2;
    const dy = (height + top - bottom) / 2 - base * .013;
    size = { width, height, ratio, base, dx, dy, top, bottom };
    if (canvas.width !== Math.round(width * ratio)) canvas.width = Math.round(width * ratio);
    if (canvas.height !== Math.round(height * ratio)) canvas.height = Math.round(height * ratio);
    request();
  }
  // Interpolate a temporary view. A directory choice on the far side
  // turns the globe along the shorter longitude first. Never overwrite
  // the user's camera, layer preferences or saved geographic position.
  function suspend() {
    suspended = true;
    cancelAnimationFrame(frame);
    frame = drag = previous = null;
    highlight(null);
  }
  function resume() {
    suspended = false;
    resize();
    cancelAnimationFrame(frame);
    draw(performance.now());
  }
  function flight(id, focal) {
    const place = places.find(p => p.id === id);
    const hit = hits.find(h => h.id === id && h.x >= 0 && h.x <= size.width && h.y >= 0 && h.y <= size.height);
    const turn = !!place && !hit;
    const ease = v => {
      const t = clamp(v, 0, 1);
      return t * t * (3 - 2 * t);
    };
    return { turn, geographic: !!place, draw(t, progress) {
      const pose = {...view, focus: id, approach: progress};
      const shift = turn ? ease(t / .34) : 0;
      if (turn) {
        pose.lon += wrap(place.lon - view.lon) * shift;
        pose.lat += (place.lat - view.lat) * shift;
      }
      const k = ease(progress / .69);
      const pan = ease(progress / .48);
      const scale = place ? Math.pow(Math.max(1.9, 4.8 / view.zoom), k) : 1 - k * .24;
      const x = hit?.x ?? size.dx, y = hit?.y ?? size.dy;
      const dx = x + (size.dx - x) * scale + (place ? (focal.x - x) * pan : -size.base * k * .17);
      const dy = y + (size.dy - y) * scale + (place ? (focal.y - y) * pan : 0);
      paint(pose, {...size, dx, dy, scale: size.base * view.zoom * scale / 1000, fast:turn && shift < 1 && t > 0});
    }};
  }
  function show(light, position) {
    view.light = light;
    if (position) Object.assign(view, { lon: position.lon ?? home.lon, lat: position.lat ?? home.lat, zoom: position.zoom ?? 1 });
    if (!canvas.isConnected) host.prepend(canvas);
    resize();
    if (paint) {
      // The workspace can restore focus to a city immediately after
      // switching back from the list. Position its buttons synchronously.
      cancelAnimationFrame(frame);
      draw(performance.now());
      return;
    }
    if (loading) return;
    loading = true;
    loadTerrain().then(data => {
      paint = makeAtlas(canvas, data);
      request();
    }).catch(error => {
      loading = false;
      if (canvas.isConnected) { hide(); onError(error); }
    });
  }
  function highlight(id) {
    if (id === view.hover) return;
    view.hover = id;
    onHover?.(id);
    request(paused);
  }
  function hide() {
    suspended = false;
    highlight(null);
    canvas.remove();
    cancelAnimationFrame(frame);
    frame = drag = previous = null;
    hits = [];
    for (const place of places) view.emphasis[place.id] = 0;
    view.stage = "idle";
    view.progress = 0;
  }
  function move(lon, lat, zoom) {
    highlight(null);
    view.lon = wrap(lon);
    view.lat = clamp(lat, -85, 85);
    view.zoom = clamp(zoom, .72, 2.5);
    request();
  }
  function reset() { move(home.lon, home.lat, home.zoom); }
  function zoomBy(factor) { move(view.lon, view.lat, view.zoom * factor); }
  function rotate(dx, dy) { move(view.lon + dx, view.lat + dy, view.zoom); }
  function hitAt(e) {
    const rect = canvas.getBoundingClientRect();
    return hits.find(({ x, y, r }) =>
      Math.hypot(e.clientX - rect.left - x, e.clientY - rect.top - y + r * .27) <= Math.max(17, r));
  }

  canvas.addEventListener("pointerdown", e => {
    if (e.button !== 0 || !e.isPrimary) return;
    drag = { id: e.pointerId, x: e.clientX, y: e.clientY, lon: view.lon, lat: view.lat };
    canvas.setPointerCapture(e.pointerId);
    canvas.style.cursor = "grabbing";
  });
  canvas.addEventListener("pointermove", e => {
    if (!drag) {
      const hit = hitAt(e);
      canvas.style.cursor = hit ? "pointer" : "grab";
      if (e.pointerType !== "touch") highlight(hit?.id);
      return;
    }
    if (e.pointerId !== drag.id || !size) return;
    const dx = e.clientX - drag.x, dy = e.clientY - drag.y;
    if (!drag.moved && Math.hypot(dx, dy) <= 4) return;
    drag.moved = true;
    const degrees = 165 / (size.base * view.zoom);
    move(drag.lon - dx * degrees, drag.lat + dy * degrees, view.zoom);
  });
  canvas.addEventListener("pointerleave", () => highlight(null));
  function endDrag(e) {
    if (!drag || drag.id !== e.pointerId) return;
    const hit = e.type === "pointerup" && !drag.moved && hitAt(e);
    canvas.style.cursor = "grab";
    drag = null;
    request();
    if (hit) onSelect(hit);
  }
  for (const type of ["pointerup","pointercancel","lostpointercapture"]) canvas.addEventListener(type, endDrag);
  canvas.addEventListener("wheel", e => {
    e.preventDefault();
    zoomBy(Math.exp(-clamp(e.deltaY, -120, 120) * .0016));
  }, {passive:false});
  document.addEventListener("visibilitychange", () => {
    previous = null;
    request();
  });
  reduced.addEventListener("change", () => {paused = reduced.matches; request();});

  return {
    canvas, show, hide, resize, zoomBy, rotate, reset, highlight, suspend, resume, flight,
    position: () => ({lon:view.lon, lat:view.lat, zoom:view.zoom}),
    setPosition({lon,lat,zoom}) { move(lon,lat,zoom); },
    setLight(value) {view.light = value; request();},
    setLayer(layer, value) {view.layers[layer] = value; request();},
    setPaused(value) {paused = value; previous = null; request();},
    trace(stage, progress = 0) {
      const changed = view.stage !== stage;
      view.stage = stage;
      view.progress = clamp(progress, 0, 1);
      // A longer stage caption may move a label to the opposite side.
      // Lay it out before the next paint, even when motion is reduced.
      if (changed && size && hits.length && canvas.isConnected) onView(hits, size, view);
      request(changed);
    }
  };
}
