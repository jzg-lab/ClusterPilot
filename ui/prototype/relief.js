// Orthographic relief adapted from the supplied 微缩服务器地球.html.
// The bytes are hillshade and a land mask, not elevations or telemetry.
import terrain from "./assets/relief.js";

const rad = Math.PI / 180;
const clamp = (n, lo, hi) => Math.max(lo, Math.min(hi, n));
export function geographic(lon, lat) {
  const r = Math.cos(lat * rad);
  return [r * Math.sin(lon * rad), Math.sin(lat * rad), r * Math.cos(lon * rad)];
}
export function projection(lon, lat) {
  const ca = Math.cos(lon * rad), sa = Math.sin(lon * rad);
  const ct = Math.cos(lat * rad), st = Math.sin(lat * rad);
  return ([a, b, c], r = 500) => {
    const h = a * sa + c * ca;
    return [(a * ca - c * sa) * r, (st * h - ct * b) * r, h * ct + st * b];
  };
}

export async function decodePacked(encoded, samples) {
  const data = atob(encoded);
  const packed = new Uint8Array(data.length);
  for (let i = 0; i < data.length; i++) packed[i] = data.charCodeAt(i);
  return decodeTerrain(new Blob([packed]).stream(), samples);
}

// Samples per degree, shared by the hillshade, coastal dots and moving longitude.
export async function decodeTerrain(stream, samples = 12) {
  const width = 360 * samples, height = 180 * samples;
  const raw = stream.pipeThrough(new DecompressionStream("gzip"));
  const map = new Uint8Array(await new Response(raw).arrayBuffer());
  if (map.length !== width * height) throw Error("地形数据不完整");

  // Equally spaced samples on the sphere. The denser amber stipple is
  // decorative coastal relief, never a set of additional facilities.
  const dots = [];
  const diagonal = Math.round(1.5 * samples) * (width + 1);
  const nearby = [samples, -samples, samples * width, -samples * width, diagonal, -diagonal];
  for (const coast of [false, true]) {
    const rows = coast ? 422 : 150;
    for (let j = 0; j < rows; j++) {
      const lat = 90 - 180 * (j + .5) / rows;
      const count = Math.round(2 * rows * Math.cos(lat * rad));
      for (let i = 0; i < count; i++) {
        const lon = 360 * (i + .5) / count - 180;
        const pos = Math.floor((90 - lat) * samples) * width + Math.floor((lon + 180) * samples);
        if ((map[pos] >= 94) !== coast) continue;
        if (coast && !nearby.some(offset => map[pos + offset] < 94)) continue;
        const phase = Math.sin(j * 1.788 + i * 2.054);
        const jitter = coast ? phase * .18 : 0;
        dots.push([...geographic(lon + jitter, lat - jitter), coast, phase]);
      }
    }
  }
  return { map, dots, samples };
}
let loaded;
export const loadTerrain = () => loaded ??= decodePacked(terrain);

const rgb = (r, g, b) => 0xff000000 | clamp(r, 0, 255) |
  (clamp(g, 0, 255) << 8) | (clamp(b, 0, 255) << 16);

// Precompute colour for every pair of light level and relief sample.
function palette() {
  const colors = new Uint32Array(65536);
  for (let q = 0; q < 256; q++) {
    const h = q / 255;
    for (let v = 0; v < 256; v++) {
      if (v >= 94) {
        const t = (v - 226) * 3.1, shade = (1 - h) * 36;
        colors[q * 256 + v] = rgb(255 - shade + t * .71, 249 - shade * 1.08 + t * .96, 244 - shade * 1.12 + t * 1.06);
      } else {
        const t = (v - 83) * 1.26;
        colors[q * 256 + v] = rgb(208 + 42 * h + t * .8, 199 + 41 * h + t, 195 + 39 * h + t * 1.05);
      }
    }
  }
  return colors;
}
const colors = palette();

export function makeRelief({ map, dots, samples = 12 }, size, surface = document.createElement("canvas")) {
  const width = 360 * samples, height = 180 * samples;
  surface.width = surface.height = size;
  const ctx = surface.getContext("2d");
  const image = ctx.createImageData(size, size);
  const pixels = new Uint32Array(image.data.buffer);
  const offsets = new Uint32Array(size * size);
  const light = new Uint16Array(size * size);
  const fraction = new Uint8Array(size * size);
  let lastLat, lastLon;

  // Changing longitude only shifts a row. Recalculate the inverse projection
  // on tilt, with the same north and prime meridian as the site projection.
  function projectRows(lat) {
    const st = Math.sin(lat * rad), ct = Math.cos(lat * rad);
    for (let y = 0; y < size; y++) {
      const b = (2 * y + 1) / size - 1;
      for (let x = 0; x < size; x++) {
        const a = (2 * x + 1) / size - 1;
        const i = y * size + x;
        const depth = 1 - a * a - b * b;
        if (depth <= 0) { offsets[i] = 0xffffffff; continue; }
        const z = Math.sqrt(depth);
        const latitude = Math.asin(clamp(st * z - ct * b, -1, 1));
        const longitude = Math.atan2(a, ct * z + st * b);
        const row = clamp(Math.floor((.5 - latitude / Math.PI) * height), 0, height - 1);
        const u = (.5 + longitude / (2 * Math.PI)) * width;
        offsets[i] = row * width + Math.min(width - 1, Math.floor(u));
        fraction[i] = (u - Math.floor(u)) * 256;
        light[i] = (clamp(.49 - .235 * a - .365 * b + .34 * z, 0, 1) * 255 | 0) << 8;
      }
    }
  }

  function stipple(project) {
    for (const point of dots) {
      const [a, b, z] = project(point, 1);
      if (z < .12) continue;
      const coast = point[3];
      const x = (a + 1) * .5 * size - .5, y = (b + 1) * .5 * size - .5;
      const r = size * (coast ? .00114 : .00109) * (.55 + .45 * z);
      const alpha = Math.min(1, (z - .12) * 2) * (coast ? .69 + .23 * point[4] : .55);
      for (let j = Math.max(0, Math.ceil(y - r - .5)); j <= Math.min(size - 1, y + r + .5); j++) {
        const yy = (j - y) * (j - y);
        for (let k = Math.max(0, Math.ceil(x - r - .5)); k <= Math.min(size - 1, x + r + .5); k++) {
          const w = Math.min(1, r + .5 - Math.sqrt((x - k) ** 2 + yy)) * alpha;
          if (w <= 0) continue;
          const id = j * size + k, v = pixels[id], t = 1 - w;
          pixels[id] = rgb((v & 255) * t + (coast ? 254 : 154) * w,
            (v >> 8 & 255) * t + (coast ? 152 : 98) * w, (v >> 16 & 255) * t + (coast ? 82 : 62) * w);
        }
      }
    }
  }

  return function render({ lon, lat }, project) {
    if (lat === lastLat && lon === lastLon) {
      // A worker transfers the bitmap after each paint, clearing the surface.
      if (surface.transferToImageBitmap) ctx.putImageData(image, 0, 0);
      return surface;
    }
    if (lat !== lastLat) projectRows(lat);
    lastLat = lat;
    lastLon = lon;
    const shift = ((lon * samples % width + width) % width) * 256 | 0;
    for (let i = 0; i < offsets.length; i++) {
      const start = offsets[i];
      if (start === 0xffffffff) continue;
      const offset = shift + fraction[i], delta = offset >> 8;
      const u = start + delta - (start % width + delta >= width ? width : 0);
      const a = colors[light[i] + map[u]];
      const b = colors[light[i] + map[u % width === width - 1 ? u - width + 1 : u + 1]];
      if (a === b) { pixels[i] = a; continue; }
      // Interpolate packed RGB channels in parallel along each latitude.
      const w = offset & 255;
      pixels[i] = 0xff000000 |
        ((((a & 0xff00ff) * (256 - w) + (b & 0xff00ff) * w) >>> 8) & 0xff00ff) |
        ((((a & 0xff00) * (256 - w) + (b & 0xff00) * w) >>> 8) & 0xff00);
    }
    stipple(project);
    ctx.putImageData(image, 0, 0);
    return surface;
  };
}
