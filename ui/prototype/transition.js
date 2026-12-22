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
    return function start(nodeCamera, nodeScene, labelLayout) {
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
          labelLayout?.();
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
        if (nodeAlpha > 0) labelLayout?.();
        frame = requestAnimationFrame(tick);
      }
      tick(startTime);
    };
  }
  // Both stages use orthographic projections. Match their centres, camera
  // angles and pixels per world unit so the physical device can travel as
  // one mesh while its surroundings are folded away and rebuilt.
  function exchange(before, after, dispose) {
    const {scene,camera}=after;
    const old=new THREE.Group(), incoming=new THREE.Group();
    for(const child of [...scene.children]) if(!child.isLight)incoming.add(child);
    for(const child of [...before.scene.children]) if(!child.isLight)old.add(child);
    scene.add(old,incoming);
    const units=stage=>stage.height*stage.camera.zoom/(stage.camera.top-stage.camera.bottom);
    const factor=units(before)/units(after);
    const center=camera.userData.target;
    old.quaternion.copy(camera.quaternion).multiply(before.camera.quaternion.clone().invert());
    old.position.copy(before.camera.userData.target).applyQuaternion(old.quaternion)
      .multiplyScalar(-factor).add(center);
    old.position.add(new THREE.Vector3(before.width-after.width,after.height-before.height,0)
      .multiplyScalar(.5/units(after)).applyQuaternion(camera.quaternion));
    old.scale.setScalar(factor);
    const origin=old.position.clone();
    const pose=({root,controller})=>({
      point:root.getWorldPosition(new THREE.Vector3()),
      rotation:root.getWorldQuaternion(new THREE.Quaternion()),
      size:root.getWorldScale(new THREE.Vector3()).x,
      progress:controller?.progress
    });
    const shared=before.part&&after.part;
    const source=shared?pose(before.part):{point:center};
    const target=shared?pose(after.part):{point:center};
    // Both layouts share the same projection during the move. A short
    // arc in front keeps the two sets of meshes from intersecting.
    const lift=new THREE.Vector3(0,Math.min(96,Math.abs(after.width-before.width)*.22),Math.min(510,after.height*.61))
      .multiplyScalar(1/units(after)).applyQuaternion(camera.quaternion);
    const parent=shared?.root.parent;
    if(shared) {
      before.part.root.visible=false;
      scene.attach(shared.root);
    }
    let frame;
    const start=performance.now();
    const body=document.body;
    body.dataset.flight="exchange";
    finish=()=>{
      finish=null;
      cancelAnimationFrame(frame);
      delete body.dataset.flight;
      body.style.removeProperty("--node-ui");
      if(shared) {
        shared.root.position.copy(target.point);
        shared.root.scale.setScalar(target.size);
        shared.root.quaternion.copy(target.rotation);
        shared.controller?.setExpanded(target.progress);
        incoming.position.set(0,0,0);
        incoming.scale.setScalar(1);
        parent.attach(shared.root);
      }
      scene.remove(old,incoming);
      for(const child of [...incoming.children])scene.add(child);
      dispose(old);
      dispose(before.scene);
      if(!renderer.getContext().isContextLost())renderer.render(scene,camera);
      after.labelLayout?.();
    };
    function tick(now) {
      const t=(now-start)/570;
      if(t>=1)return settle();
      const move=smooth(0,1,t);
      const leave=smooth(0,shared ? .59:.76,t);
      const arrive=smooth(shared ? .39:.16,1,t);
      old.visible=leave<1;
      old.scale.setScalar(factor*(1-leave));
      old.position.lerpVectors(origin,source.point,leave);
      incoming.visible=arrive>0;
      incoming.scale.setScalar(arrive);
      incoming.position.copy(target.point).multiplyScalar(1-arrive);
      if(shared) {
        shared.root.position.lerpVectors(source.point,target.point,move);
        shared.root.position.add(lift.clone().multiplyScalar(Math.sin(move*Math.PI)));
        shared.root.quaternion.slerpQuaternions(source.rotation,target.rotation,move);
        shared.root.scale.setScalar(THREE.MathUtils.lerp(source.size,target.size,move));
        shared.controller?.setExpanded(THREE.MathUtils.lerp(source.progress,target.progress,move));
      }
      // Reveal labels only once the devices have separated far enough to
      // read. While they settle, project the endpoints again on each frame.
      const reveal=smooth(.64,.99,t);
      body.style.setProperty("--node-ui",reveal);
      renderer.render(scene,camera);
      if(reveal>0)after.labelLayout?.();
      frame=requestAnimationFrame(tick);
    }
    tick(start);
  }
  return { begin, settle, exchange };
}
