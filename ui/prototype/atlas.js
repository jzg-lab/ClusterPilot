// Adapted from the user-supplied 微缩服务器地球.html. All drawing uses
// a radius of 500 units. HTML labels and hit tests use the same projection.
import { geographic as geo, makeRelief } from "./relief.js";

export const places = [
  { id: "hongkong", key: "B", lon: 114.17, lat: 22.32 },
  { id: "tokyo", key: "C", lon: 139.69, lat: 35.68 },
];
export function makeAtlas(canvas, data, registered) {
  const locs = (registered ?? places).map(place => ({ ...place, p: geo(place.lon, place.lat) }));
  const C = canvas.getContext("2d"),
    R = 500,
    { sin, cos, min, max, sqrt, abs, hypot, acos, PI } = Math,
    d = PI / 180,
    TAU = PI * 2;
  const clamp = (x, a = 0, b = 1) => max(a, min(b, x)),
    soft = (v) => clamp(v) ** 2 * (3 - 2 * clamp(v));
  let high, draft, highSize;
  function off(w, h = w) {
    const el = canvas.ownerDocument.createElement("canvas");
    el.width = w;
    el.height = h;
    return el;
  }
  function fill(g, ...a) {
    a.forEach((col, i) => g.addColorStop(i / (a.length - 1), col));
    return g;
  }
  const radial = (x, y, r, ...a) => fill(C.createRadialGradient(x, y, 0, x, y, r), ...a);
  const linear = (x, y, u, v, ...a) => fill(C.createLinearGradient(x, y, u, v), ...a);
  function ellipse(x, y, w, h, color) {
    C.beginPath();
    C.ellipse(x, y, w, h, 0, 0, TAU);
    C.fillStyle = color;
    C.fill();
  }
  function dot(x, y, r, color) {
    ellipse(x, y, r, r, color);
  }
  function ring(x, y, w, h, color, s = 1) {
    C.beginPath();
    C.ellipse(x, y, w, h, 0, 0, TAU);
    C.strokeStyle = color;
    C.lineWidth = s;
    C.stroke();
  }
  function glow(x, y, w, h, ...colors) {
    C.save();
    C.translate(x, y);
    C.scale(1, h / w);
    dot(0, 0, w, radial(0, 0, w, ...colors));
    C.restore();
  }
  function line(x, y, u, v, col, w = 1) {
    C.beginPath();
    C.moveTo(x, y);
    C.lineTo(u, v);
    C.strokeStyle = col;
    C.lineWidth = w;
    C.stroke();
  }
  function poly(col, pts) {
    C.beginPath();
    C.moveTo(...pts[0]);
    for (let i = 1; i < pts.length; i++) C.lineTo(...pts[i]);
    C.closePath();
    C.fillStyle = col;
    C.fill();
  }
  let ca = 1,
    sa = 0,
    ct = 1,
    st = 0;
  const proj = ([a, b, c], r = R) => {
    let h = a * sa + c * ca;
    return [(a * ca - c * sa) * r, (st * h - ct * b) * r, h * ct + st * b];
  };
  function ground(surface, light) {
    glow(1, 539, 326, 30, "#582d1534", "#8a603022", "#93704e07", "#66462900");
    glow(0, 538, 172, 13, "#5533241f", "#8e624300");
    const aura = C.createRadialGradient(0, 0, 488, 0, 0, 525);
    aura.addColorStop(0, "#f7b36a39");
    aura.addColorStop(0.5, "#ffb15110");
    aura.addColorStop(1, "#ff993300");
    dot(0, 0, 525, aura);

    C.save();
    C.beginPath();
    C.arc(0, 0, R, 0, TAU);
    C.clip();
    dot(0, 0, R + 4, "#ede0d5");
    C.imageSmoothingQuality = "high";
    C.drawImage(surface, -R, -R, 2 * R, 2 * R);
    glow(445, -100, 339, 353, "#ffab5a44", "#ffbb761c", "#ffd79500");
    glow(280, 199, 294, 220, "#91e5e630", "#66e8f116", "#a5f6ed00");
    if (light === "dusk") {
      dot(0, 0, R, linear(-320, -360, 380, 420, "#ffc4821e", "#b379593d", "#544b658a"));
      glow(-336, -340, 403, 348, "#ffdb9f66", "#ffd39000");
    } else if (light === "day") {
      dot(0, 0, R, linear(-300, -300, 400, 450, "#fffdea14", "#b2e7ff36"));
    }
    let rim = C.createRadialGradient(0, 0, R * 0.8, 0, 0, R);
    rim.addColorStop(0, "#fff9f000");
    rim.addColorStop(0.63, "#fffdf72c");
    rim.addColorStop(0.94, "#ffefd285");
    rim.addColorStop(1, "#fff9e7ec");
    dot(0, 0, R, rim);
    C.restore();
    ring(
      0,
      0,
      R - 0.65,
      R - 0.65,
      linear(-340, -380, 467, 75, "#ffffff", "#ffcc905e", "#ffffff", "#ffad647a", "#fff8dc"),
      1.8,
    );
  }
  let random = 39016;
  const rand = () => {
    random = (Math.imul(random, 1664525) + 1013904223) >>> 0;
    return random / 4294967296;
  };
  const cloudBanks = [
    [25, 42, 1.2],
    [187, 13, 1.15],
    [48, -26, 0.94],
    [145, -59, 0.63],
    [-113, 39, 0.98],
    [-144, -25, 1.1],
    [-28, -41, 0.84],
    [-41, 58, 1.13],
    [87, 67, 0.8],
    [160, -24, 0.95],
  ];
  const mist = cloudBanks.map(([lon, lat, size]) => {
    const points = [];
    for (let i = 0; i < 110; i++) {
      const f = rand() * 2 - 1,
        v = rand() * 2 - 1,
        k = (1 - abs(f) * 0.8) * size;
      const u = lon + f * 15 * size,
        l = lat + v * 2 * k + 0.85 * sin(8 * f);
      points.push([u, l, k * (9 + rand() * 19), R + 12 + rand() * 14 - abs(f) * 6, rand() * 0.52 + 0.4]);
    }
    return points;
  });
  const puff = off(128),
    pc = puff.getContext("2d");
  pc.fillStyle = fill(
    pc.createRadialGradient(56, 39, 3, 64, 64, 63),
    "#ffffffc8",
    "#fffcf6a0",
    "#fffdfb68",
    "#eee6dc2e",
    "#fff4e300",
  );
  pc.fillRect(0, 0, 128, 128);
  function air(t) {
    for (const bank of mist) {
      C.save();
      for (const [a, b, s, h, k] of bank) {
        const [x, y, z] = proj(geo(a + t * 0.44, b + 0.24 * sin(t * 0.25 + a)), h);
        if (z < -0.26) continue;
        const rr = clamp(hypot(x, y) / R);
        C.globalAlpha = k * (0.12 + 0.87 * soft((rr - 0.56) / 0.36)) * soft((z + 0.26) / 0.28);
        C.drawImage(puff, x - s * 1.58, y - s, 3.16 * s, 1.84 * s);
      }
      C.restore();
    }
  }
  const wavespec = [
    [153, 7, 40, 3.7],
    [172, -9, 53, 4.3],
    [75, -30, 26, 2.6],
    [-143, 18, 48, 4],
    [-115, -19, 49, 4.5],
    [-26, 21, 34, 3],
    [-18, -21, 38, 4],


  ];
  function waves(t) {
    C.save();
    C.beginPath();
    C.arc(0, 0, R - 3, 0, TAU);
    C.clip();
    for (let [lon, lat, width, amp] of wavespec) {
      const [xc, yc, zc] = proj(geo(lon, lat));
      if (zc < -0.25) continue;
      let af = clamp((zc + 0.25) * 2.2);
      C.save();
      C.globalAlpha = af * 0.78;
      glow(xc, yc, width * 4, 45, "#77ccc962", "#b7e6da35", "#89ddd800");
      for (let k = 0; k < 12; k++) {
        const m = k / 11;
        function wave(u) {
          const env = sin(PI * u),
            a = lon + width * (u - 0.5),
            b =
              lat +
              amp *
                env *
                (sin(u * TAU * 1.42 + 0.042 * lon - t * 0.41 + 0.89 * m) +
                  1.6 * (m - 0.5) * cos(u * TAU * 0.8 + t * 0.29)) +
              (u - 0.5) * 3;
          return proj(geo(a, b), R + 2);
        }
        const a = wave(0),
          b = wave(1);
        let g = C.createLinearGradient(a[0], a[1], b[0], b[1]);
        g.addColorStop(0, "#ffffff00");
        g.addColorStop(0.26, k % 3 ? "#fffefaeb" : "#68b7aece");
        g.addColorStop(0.69, k % 3 ? "#ffffffed" : "#fff2cbe8");
        g.addColorStop(1, "#fffde900");
        C.strokeStyle = g;
        C.lineWidth = k % 4 === 0 ? 1.22 : 0.85;
        C.beginPath();
        let last = false;
        for (let j = 0; j <= 74; j++) {
          let [x, y, z] = wave(j / 74);
          if (z < 0.02) {
            last = false;
            continue;
          }
          if (!last) C.moveTo(x, y);
          else C.lineTo(x, y);
          last = true;
        }
        C.stroke();
        if (k === 2 || k === 8) {
          const u = (0.345 + 0.1 * k + 0.076 * t + lon / 60) % 1,
            [x, y, z] = wave(u < 0 ? u + 1 : u);
          if (z > 0.1) {
            glow(x, y, 10, 10, "#fffcea", "#ffe9ad00");
            dot(x, y, 1.9, "#fff");
          }
        }
      }
      C.restore();
    }
    C.restore();
  }
  // Orthographic miniatures. Faces and details are projected in a local rack coordinate system.
  function site(m, t, main, active, emphasis) {
    const { x, y } = m;
    const sz = m.size;
    C.save();
    C.translate(x, y);
    C.scale(sz, sz);
    const a = (33 + x * 0.021) * d,
      ca = cos(a),
      sa = sin(a),
      e = 0.38 + y * 0.0001,
      ct = sqrt(1 - e * e);
    const iso = (u, v, h) => [u * ca - v * sa, (u * sa + v * ca) * e - h * ct];

    C.save();
    if (registered) {
      C.scale(.65, .66);
      glow(5, 9, 94, 33, "#4e2a1975", "#79513530", "#5e402500");
      if (active) ring(0, 0, 74, e * 74, "#ed84289a", 2.5);
    } else {
      glow(7, 10, 108, 37, "#4e2a19ae", "#79513548", "#5e402500");
      glow(0, 0, 108, 40, "#ff9a43ba", "#ffb76e68", "#ffc57800");
      for (let k = 0; k < 2; k++) {
        const f = (t * 0.38 + k * 0.5) % 1,
          r = 72 + f * (active ? 43 : 23);
        const alp = C.globalAlpha;
        C.globalAlpha = alp * (1 - f) * 0.9;
        ring(0, 0, r, e * r, "#ff8629", active ? 2.5 : 1.35);
        C.globalAlpha = alp;
      }
    }
    ellipse(0, 4, 69, 69 * e + 2, linear(-72, 0, 74, 0, "#efac74", "#ffc18b", "#cb6b29", "#ffb059"));
    ellipse(0, 1, 69, 69 * e + 1, "#ffecd1");
    ring(0, 0, 70, 70 * e, "#ff942a", 1.9);
    ellipse(0, 0, 64, 64 * e + 1, linear(-64, 8, 63, 3, "#f8d0a0", "#fff7d4", "#ffaf56"));
    ellipse(0, 1, 59, 59 * e + 2, linear(-60, 0, 58, 0, "#fff", "#ba8263", "#eeb184"));
    ellipse(0, -3, 59, 59 * e, linear(-51, -23, 54, 15, "#fff", "#ecd8c5", "#fff3e7"));
    ring(0, -3, 59, 59 * e, "#fffbea", 1.3);
    glow(1, -2, 59, 19, "#563d2f8e", "#7c5d4656", "#73503800");
    C.restore();
    // On focus the miniature rises slightly above its fixed locating ring.
    const lift = soft(emphasis);
    C.translate(0, -3 - 5 * lift);
    C.scale(1 + .13 * lift, 1 + .13 * lift);
    C.lineJoin = "round";
    C.lineCap = "round";
    function block(u, v, w, b, h, n) {
      const p = (i, j, a) => iso(u + i, v + j, a);
      const face = (color, ...pts) => {
        poly(color, pts);
        C.strokeStyle = "#84624644";
        C.lineWidth = 0.6;
        C.stroke();
      };
      const [a0, b0] = p(0, b, 0),
        [a1, b1] = p(w, b, 0),
        [a2, b2] = p(w, 0, 0);
      face(linear(a2, b2, a1, b1, "#a98f7c", "#fff0db", "#d1bba9"), p(w, 0, 0), p(w, b, 0), p(w, b, h), p(w, 0, h));
      face(linear(a0, b0, a1, b0, "#fbf4ea", "#fdf7ef", "#d8c5b3"), p(0, b, 0), p(w, b, 0), p(w, b, h), p(0, b, h));
      face(
        linear(a0, b0 - h, a2, b2 - h, "#fff0dc", "#fff", "#f6e9da"),
        p(0, 0, h),
        p(w, 0, h),
        p(w, b, h),
        p(0, b, h),
      );
      const outline = (color, l, r) => line(...l, ...r, color, 1);
      outline("#fffef3", p(0, b, h), p(w, b, h));
      outline("#fffef3", p(w, 0, h), p(w, b, h));
      const center = p(w * 0.5, b * 0.48, h);
      ellipse(...center, w * 0.34, w * 0.34 * e, "#bfac99");
      ellipse(...center, w * 0.29, w * 0.29 * e, "#807167");
      for (let f = 0; f < 6; f++) {
        const k = (f * PI) / 3 + t * 1.6;
        line(...center, center[0] + w * 0.25 * cos(k), center[1] + w * 0.25 * e * sin(k), "#e9dece", 1.1);
      }
      dot(...center, 1.3, "#fff");
      const front = (x, z) => p(x, b, z);
      face("#b5a79a", front(2, 3), front(w - 2, 3), front(w - 2, h - 3), front(2, h - 3));
      face("#665e5b", front(3, 4), front(w - 3, 4), front(w - 3, h - 4), front(3, h - 4));
      for (let j = 6; j < h - 4; j += 3.8) {
        outline(j % 2 ? "#b5a596" : "#c2ae9b", front(4, j), front(w - 4, j));
        const l = front(5, j + 1.4);
        dot(...l, 1.07, sin(t * 4.5 + j * 5 + n) > 0.1 ? "#ff973d" : "#fff2a6");
      }
      for (let j = 1; j < 5; j++) {
        const y0 = (b * j) / 5;
        line(...p(w, y0, 3), ...p(w, y0, h - 3), j === 3 ? "#ee984f" : "#90786664", 0.85);
      }
      dot(...p(2, 2, h + 1), 1.75, "#fb792e");
    }
    // Three server silhouettes correspond to the three floor stacks in the close-up.
    block(-35, -15, 26, 25, 53, 1);
    block(-6, -17, 26, 27, main ? 66 : 57, 2);
    block(-12, 12, 22, 21, 23, 3);
    if (registered) { C.restore(); return; }
    if (main) person(35, 5, 1, t);
    const a1 = (t * 1.1) % TAU;
    glow(69 * cos(a1), 69 * e * sin(a1), 13, 10, "#ffffffee", "#ffaf4533", "#ff8b3400");
    dot(69 * cos(a1), 69 * e * sin(a1), 2.45, "#fff8d3");
    C.restore();
  }
  function person(x, y, r, t) {
    C.save();
    C.translate(x, y);
    C.scale(r, r);
    const wave = sin(t * 1.8);
    glow(4, 0, 17, 4, "#815c42a1", "#986c4a00");
    line(-4, -19, -5, -2, "#7b6861", 4.6);
    line(2, -19, 5, -2, "#5b5761", 4.4);
    line(-8, -1, -4, -1, "#47382f", 3);
    line(2, 0, 6, 0, "#47382f", 3);
    line(-6, -32, -9, -25, "#d85b16", 4);
    line(-9, -25, -13, -29, "#d9915b", 2.5);
    C.beginPath();
    C.roundRect(-7, -37, 14, 20, 4);
    C.fillStyle = linear(-7, 0, 8, 0, "#ff7224", "#ffac57", "#e55213");
    C.fill();
    line(-6, -21, 6, -21, "#fff0cc", 2);
    C.save();
    C.translate(-10, -29 + wave);
    C.rotate(-0.3);
    C.fillStyle = "#333d40";
    C.fillRect(-6, -5, 9, 8);
    C.fillStyle = "#bfebe2";
    C.fillRect(-5, -4, 6, 5);
    C.restore();
    line(4, -32, 3, -25, "#f47622", 4.2);
    line(3, -25, -5, -28 + wave, "#ffefd4", 3.5);
    dot(-5, -28 + wave, 1.6, "#df9659");
    C.translate(-1, -40 + wave * 0.5);
    C.rotate(-0.15 + 0.06 * wave);
    ellipse(-0.7, -2, 5.7, 7, "#e4a66c");
    ellipse(0.45, -4, 6.4, 5.9, "#503b31");
    ellipse(-4, -5, 4.3, 2.5, "#634939");
    ellipse(3.5, -1, 2.8, 4.4, "#4d382e");
    dot(0.7, 0, 1.6, "#f1bc84");
    dot(-4.8, -0.3, 0.58, "#382019");
    C.restore();
  }
  function link(a, b, stage, progress) {
    const u = a.p,
      v = b.p,
      theta = acos(clamp(u[0] * v[0] + u[1] * v[1] + u[2] * v[2], -1, 1));
    if (theta >= 1.73 || theta < 0.03) return;
    const L = hypot(b.x - a.x, b.y - a.y);
    if (L < 87) return;
    const projectLine = (q) => {
      const f = sin(theta * (1 - q)) / sin(theta),
        g = sin(q * theta) / sin(theta);
      const [x, y] = proj(
        [u[0] * f + v[0] * g, u[1] * f + v[1] * g, u[2] * f + v[2] * g],
        R + 65 * theta * sin(PI * q),
      );
      const arc = sin(PI * q) * min(95, L * 0.29) * (((b.lon - a.lon + 540) % 360) - 180 > 18 ? 1 : -1);
      return [x - ((b.y - a.y) * arc) / L, y + ((b.x - a.x) * arc) / L];
    };
    C.save();
    C.globalAlpha = min(a.opacity, b.opacity);
    C.beginPath();
    for (let i = 0; i <= 44; i++) {
      let p = projectLine(i / 44);
      if (i === 0) C.moveTo(...p);
      else C.lineTo(...p);
    }
    C.strokeStyle = "#ff91412b";
    C.lineWidth = 7;
    C.stroke();
    C.strokeStyle = "#fffbe3";
    C.lineWidth = 4;
    C.stroke();
    C.setLineDash([5, 5]);
    C.strokeStyle = stage === "relay" ? "#ff6e13" : "#ea7b2a";
    C.lineWidth = 2.3;
    C.stroke();
    C.setLineDash([]);
    if (stage === "source" || stage === "target") {
      C.restore();
      return;
    }
    const q = stage === "relay" ? progress : 0.55,
      [x, y] = projectLine(q);
    if (stage === "relay") {
      C.beginPath();
      C.moveTo(a.x, a.y);
      for (let i = 1; i <= 40; i++) C.lineTo(...projectLine((q * i) / 40));
      C.lineWidth = 2.8;
      C.strokeStyle = "#ff7515";
      C.stroke();
    }
    for (let i = 0; i < 10; i++) {
      const f = max(0, q - i * 0.008);
      line(...projectLine(f), ...projectLine(max(0, f - 0.008)), "rgba(255,160,42," + (1 - i / 10) + ")", 2);
    }
    glow(x, y, 24, 24, "#ffb426df", "#ffb43147", "#ffac2900");
    dot(x, y, 5.4, "#ffae2d");
    dot(x, y, 4.2, "#fffee4");
    C.restore();
  }
  // The graticule is an optional reference layer, clipped to the near hemisphere.
  function grid() {
    C.save();
    C.lineWidth = 1;
    C.strokeStyle = "#83634869";
    C.setLineDash([3, 4]);
    C.beginPath();
    for (const parallel of [true, false]) {
      const limit = parallel ? 75 : 180;
      const span = parallel ? 180 : 90;
      for (let i = -limit; i < limit + (parallel ? 1 : 0); i += 15) {
        let lineStarted = false;
        for (let j = -span; j <= span; j += 2) {
          const [x, y, z] = proj(parallel ? geo(j, i) : geo(i, j));
          if (z < 0.04) {
            lineStarted = false;
            continue;
          }
          if (lineStarted) C.lineTo(x, y);
          else C.moveTo(x, y);
          lineStarted = true;
        }
      }
    }
    C.stroke();
    C.restore();
  }
  return function draw(view, frame) {
    const { lon, lat, light, time, stage, progress, layers } = view;
    const { scale, dx, dy, ratio, fast } = frame;
    ca = cos(lon * d);
    sa = sin(lon * d);
    ct = cos(lat * d);
    st = sin(lat * d);
    const density = scale * ratio;
    C.setTransform(1, 0, 0, 1, 0, 0);
    C.clearRect(0, 0, canvas.width, canvas.height);
    C.setTransform(density, 0, 0, density, dx * ratio, dy * ratio);
    // Keep a separate fast raster for drag. Zoom reuses the full-size cache.
    if (fast) draft ??= makeRelief(data, 460);
    else {
      const size = clamp(Math.ceil((frame.base * ratio) / 240) * 240, 960, 1680);
      if (size !== highSize) {
        highSize = size;
        high = makeRelief(data, size);
      }
    }
    ground((fast ? draft : high)(view, proj), light);
    if (layers.grid) grid();
    if (layers.waves) waves(time);
    if (layers.clouds) air(time);
    const visible = locs
      .map((m) => {
        const [x, y, z] = proj(m.p);
        const size = registered
          ? (m.home ? .70 : .57) * (.74 + .26 * z) * clamp(.57 / scale, 1, 1.20)
          : (m.key === "B" ? 1.13 : 0.93) * (0.62 + 0.38 * z) * clamp(0.67 / scale, 1, 1.26);
        return { ...m, x, y, z, size, opacity: soft((z - 0.09) / 0.19) };
      })
      .filter((m) => m.z > 0.09);
    if (view.approach && locs.some(place => place.id === view.focus)) {
      for (const marker of visible) {
        if (marker.id !== view.focus) marker.opacity *= 1 - soft(view.approach * 3.1);
      }
    }
    if (!registered && visible.length === 2) {
      const [a, b] = visible;
      const gap = hypot(a.x - b.x, a.y - b.y);
      const compression = min(1, gap / ((a.size + b.size) * 78));
      a.size *= compression;
      b.size *= compression;
      if (layers.link || stage !== "idle") link(a, b, stage, progress);
    }
    const hits = [];
    for (const m of visible) {
      const compact = m.z < 0.24 || m.size < 0.42;
      const active = view.focus === m.id || view.hover === m.id || (stage === "relay" && m.key === "B") || (stage === "target" && m.key === "C");
      C.save();
      C.globalAlpha = m.opacity;
      if (view.focus === m.id && view.approach > 0) {
        const bloom = sin(PI * clamp(view.approach * 1.52));
        const radius = m.size * (68 + 66 * view.approach);
        C.save();
        C.globalAlpha *= bloom;
        glow(m.x, m.y, radius * 1.6, radius * .66, "#ffb55e88", "#ff882000");
        ring(m.x, m.y, radius, radius * .39, "#ff851e", 1.65);
        ring(m.x, m.y, radius + 5, (radius + 5) * .39, "#fffcf1", 1.1);
        C.restore();
        C.globalAlpha *= 1 - soft((view.approach - .34) / .11);
      }
      if (compact) {
        glow(m.x, m.y, 24, 24, "#ffac53aa", "#ff972900");
        dot(m.x, m.y, 10, "#fff");
        dot(m.x, m.y, 7, "#eb7624");
      } else site(m, time, registered ? m.home : m.key === "B", active, view.emphasis[m.id]);
      C.restore();
      if (m.opacity > 0.37)
        hits.push({
          id: m.id,
          key: m.key,
          lon: m.lon,
          lat: m.lat,
          x: dx + m.x * scale,
          y: dy + m.y * scale,
          r: compact ? 8 : m.size * 70 * scale,
        });
    }
    // Let the model emerge through the selected site's ring. Clearing the
    // centre first avoids superimposing two sets of machines in the blend.
    const focus = visible.find(m => m.id === view.focus);
    if (focus && view.approach > .35) {
      const clear = soft((view.approach - .35) / .19);
      const radius = focus.size * (110 + 195 * clear);
      C.save();
      C.globalCompositeOperation = "destination-out";
      C.globalAlpha = clear;
      glow(focus.x, focus.y, radius, radius * .72, "#000", "#000", "#0000");
      C.restore();
    }
    return hits;
  };
}
