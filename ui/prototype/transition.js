// Both projections remain live during the handoff. Move only the outgoing
// canvas out of the layout, so every new control works from the first frame.
import * as THREE from "../node_modules/three/build/three.module.js";

const up = new THREE.Vector3(0, 1, 0);
const smooth = (a, b, t) => {
  const u = Math.max(0, Math.min(1, (t - a) / (b - a)));
  return u * u * (3 - 2 * u);
};

export function sceneTravel(world, renderer, host) {
  let finish;
  function settle() { return finish?.(); }
  function begin(entering, id, camera, scene, dispose, interrupted) {
    const laptop = id === "laptop";
    const outgoing = entering ? world.canvas : renderer.domElement;
    const rect = outgoing.getBoundingClientRect();
    const width = window.innerWidth, height = window.innerHeight;
    const layer = document.createElement("div");
    layer.className = "outgoing-scene";
    Object.assign(layer.style, {
      left: rect.left + "px", top: rect.top + "px",
      width: rect.width + "px", height: rect.height + "px"
    });
    // Preserve the outgoing model until the return zoom has cleared it.
    document.body.append(layer);
    layer.append(outgoing);
    if (entering) world.suspend();
    return function start(nodeCamera, nodeScene) {
      if (!entering) world.suspend();
      const cam = entering ? nodeCamera : camera;
      const model = entering ? nodeScene : scene;
      const device = renderer.domElement;
      const near = entering ? host.getBoundingClientRect() : rect;
      const focal = { x: near.left + near.width / 2, y: near.top + near.height * .54 };
      const startZoom = cam.zoom;
      const eye = cam.position.clone();
      const orientation = cam.quaternion.clone();
      const target = cam.userData.target ?? new THREE.Vector3(0, 1.15, .05);
      const projection = world.flight(id, focal);
      const { geographic } = projection;
      const duration = geographic ? (projection.turn ? 1050 : 850) : 560;
      const root = document.body;
      root.dataset.flight = entering ? "approach" : "return";
      root.dataset.destination = id;
      const reverse = interrupted?.id === id && interrupted.entering !== entering;
      const from = reverse ? interrupted.t : entering ? 0 : 1;
      const startTime = performance.now();
      let frame, t = from;
      function renderModel(t) {
        const orbit = 1 - t;
        cam.position.copy(eye).sub(target).applyAxisAngle(up, orbit * (laptop ? -.24 : .32)).add(target);
        cam.position.y += orbit * 1.65;
        cam.lookAt(target);
        cam.zoom = startZoom * (1 - orbit * (geographic ? .46 : .17));
        cam.updateProjectionMatrix();
        renderer.render(model, cam);
      }
      finish = () => {
        finish = null;
        cancelAnimationFrame(frame);
        delete root.dataset.flight;
        delete root.dataset.destination;
        for (const name of ["--world-ui","--node-ui"]) root.style.removeProperty(name);
        layer.remove();
        device.style.removeProperty("opacity");
        world.canvas.style.removeProperty("opacity");
        if (entering) {
          world.hide();
          cam.position.copy(eye);
          cam.quaternion.copy(orientation);
          cam.zoom = startZoom;
          cam.updateProjectionMatrix();
          if (!renderer.getContext().isContextLost()) renderer.render(model, cam);
        } else {
          dispose(scene);
          world.resume();
        }
        return {id, entering, t};
      };
      function tick(now) {
        if (width !== window.innerWidth || height !== window.innerHeight) return settle();
        const elapsed = Math.max(0, now - startTime) / duration;
        t = from + (entering ? elapsed : -elapsed);
        if (entering ? t >= 1 : t <= 0) return settle();
        // A hidden destination needs a short orbit before the same approach.
        const progress = projection.turn ? Math.max(0, (t - .29) / .71) : t;
        const fade = smooth(.35, .69, progress);
        const reveal = geographic ? smooth(.42, .63, progress) : fade;
        const appear = smooth(.4, .97, progress);
        const worldAlpha = 1 - smooth(.05, .28, t);
        const nodeAlpha = smooth(.51, .91, progress);
        root.style.setProperty("--world-ui", worldAlpha);
        root.style.setProperty("--node-ui", nodeAlpha);
        world.canvas.style.opacity = 1 - fade;
        device.style.opacity = reveal;
        if (fade < 1) projection.draw(t, progress);
        if (reveal > 0) renderModel(appear);
        frame = requestAnimationFrame(tick);
      }
      tick(startTime);
    };
  }
  return { begin, settle };
}
