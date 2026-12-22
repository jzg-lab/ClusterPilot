import { contactShadow, display, notebook } from "./equipment.js";
import { assembly } from "./circuits.js";
import * as THREE from "../node_modules/three/build/three.module.js";
import { RoundedBoxGeometry } from "../node_modules/three/examples/jsm/geometries/RoundedBoxGeometry.js";

export function disposeScene(target) {
  if (!target) return;
  const resources=new Set();
  target.traverse(object => {
    if(object.shadow)resources.add(object.shadow);
    if(object.geometry)resources.add(object.geometry);
    if(object.material) (Array.isArray(object.material) ? object.material : [object.material]).forEach(material => {
      if (material.map) resources.add(material.map);
      resources.add(material);
    });
  });
  for(const resource of resources)resource.dispose();
  target.clear();
}

// The concept scenes use local sample data only. Each view owns its geometry
// and materials so a scene can be replaced without keeping stale GPU objects.
export function createModel(view, lightMode = "dusk", options = {}) {
  let camera, hinge;
  let serverStacks = [];
  const colors = {
    coral: 0xc8785d,
    coralLight: 0xe7a27b,
    teal: 0x568d82,
    tealLight: 0x88b9a8,
    parchment: 0xe4e5de,
    ivory: 0xf6f6f1,
    ink: 0x28373b,
    shadow: 0x273338
  };

  // One device has dozens of identical vents. Share those immutable
  // geometries and finishes within this scene, while every mesh keeps its
  // own transform. Dynamic display textures are made separately.
  const shapes=new Map(), finishes=new Map();
  function part(parent,position,key,build,finish) {
    if(!shapes.has(key))shapes.set(key,build());
    const paint=JSON.stringify(finish);
    if(!finishes.has(paint))finishes.set(paint,new THREE.MeshStandardMaterial(finish));
    const mesh=new THREE.Mesh(shapes.get(key),finishes.get(paint));
    mesh.position.set(...position);
    mesh.castShadow=mesh.receiveShadow=true;
    parent.add(mesh);
    return mesh;
  }
  function rounded(parent, position, size, color, radius = .05, material = {}) {
    const curve=Math.min(radius,...size.map(v=>v/3));
    return part(parent,position,"round/"+size+"/"+curve,()=>new RoundedBoxGeometry(...size,2,curve),
      {color,roughness:.72,metalness:.04,...material});
  }
  function box(parent, position, size, color, material = {}) {
    return part(parent,position,"box/"+size,()=>new THREE.BoxGeometry(...size),
      {color,roughness:.78,...material});
  }
  function sphere(parent, position, radius, color, material = {}) {
    return part(parent,position,"sphere/"+radius,()=>new THREE.SphereGeometry(radius,18,14),
      {color,roughness:.72,...material});
  }
  function addLighting(target) {
    const daylight = lightMode === "day";
    const sky = daylight ? 0xf1f8ff : 0xfff7ee;
    const ground = daylight ? 0xa1a3a0 : 0xb59f90;
    target.add(new THREE.HemisphereLight(sky, ground, lightMode === "dusk" ? 1.29 : 1.92));
    const key = new THREE.DirectionalLight(lightMode === "dusk" ? 0xffcb9d : 0xfff4e7, daylight ? 2.8 : 2.54);
    key.position.set(-5.5, 8, 6.5); key.castShadow = true; key.shadow.mapSize.set(1536, 1536);
    key.shadow.camera.left = -9; key.shadow.camera.right = 9; key.shadow.camera.top = 9; key.shadow.camera.bottom = -9;
    key.shadow.bias = -.0003; key.shadow.radius = 4; target.add(key);
    const fill = new THREE.DirectionalLight(daylight ? 0xcadffe : 0xd9e3f7, daylight ? 1.35 : 1.16);
    fill.position.set(6, 4, -5); target.add(fill);
    if(view==="collection") {
      // The collection uses pixels as units. Keep the sun and its shadow
      // camera far from the miniatures as the viewport changes size.
      key.position.set(1120,2870,890);
      key.shadow.mapSize.set(1024,1024);
      key.shadow.normalBias=1.4;
      key.shadow.radius=6;
      key.shadow.intensity=.82;
      fill.position.set(-1410,820,730);
      const bounce=new THREE.DirectionalLight(0xffe7cc,.86);
      bounce.position.set(-560,1080,-1730);
      target.add(bounce);
      const floor=new THREE.Mesh(new THREE.PlaneGeometry(6400,6400),
        new THREE.ShadowMaterial({opacity:.168,color:0x754625,depthWrite:false}));
      floor.rotation.x=-Math.PI/2;
      floor.position.y=-.25;
      floor.receiveShadow=true;
      floor.userData.shadow=true;
      target.add(floor);
      return key.shadow.camera;
    }
  }
  function addGround(target, color = 0xe7eae6) {
    const ground = new THREE.Mesh(
      new THREE.PlaneGeometry(80, 80),
      new THREE.MeshStandardMaterial({ color, roughness: .96, metalness: 0 })
    );
    ground.rotation.x = -Math.PI / 2;
    ground.position.y = -.025;
    ground.receiveShadow = true;
    target.add(ground);
    return ground;
  }
  function addMonitor(parent, x, y, z) {
    const alloy = { roughness: .46, metalness: .27 };
    rounded(parent, [x, y + .82, z], [1.89, 1.21, .073], 0xc7c7c6, .032, alloy);
    rounded(parent, [x, y + .82, z + .04], [1.884, 1.204, .019], 0x242429, .013);
    display(parent, 1.79, 1.117, [x, y + .82, z + .052]);
    rounded(parent, [x, y + .23, z - .06], [.295, .45, .055], 0xcac8c4, .01, alloy);
    rounded(parent, [x, y + .017, z + .065], [.52, .034, .45], 0xdeddda, .016, alloy);
    contactShadow(parent, x, z + .065, .52, .45, y + .003);
  }
  function addMacMini(parent, x, y, z, scale = 1) {
    rounded(parent, [x, y + .106 * scale, z], [1.05 * scale, .205 * scale, .92 * scale], options.finish ?? 0xdadad8, .096 * scale, { roughness: .34, metalness: .38 });
    rounded(parent, [x, y + .014 * scale, z], [.925 * scale, .034 * scale, .798 * scale], 0x43413f, .02 * scale);
    for(let i=0;i<3;i++) {
      rounded(parent,[x,y+.21*scale,z+(i-1)*.051*scale],[(.17-Math.abs(i-1)*.056)*scale,.003*scale,.033*scale],0x9a9791,.001,{metalness:.42});
    }
    for(const dx of [-.36,-.22]) rounded(parent, [x + dx*scale, y+.11*scale, z+.462*scale], [.093*scale,.033*scale,.011], 0x333339,.006);
    contactShadow(parent, x, z, 1.02*scale, .88*scale, y+.002);
    const led = new THREE.Mesh(new THREE.SphereGeometry(.018 * scale, 12, 10), new THREE.MeshStandardMaterial({ color: colors.coralLight, emissive: 0x67382c, emissiveIntensity: .36 }));
    led.position.set(x + .4 * scale, y + .12 * scale, z + .462 * scale); parent.add(led);
  }
  function addWorkspaceFurniture(group) {
    rounded(group, [-1.15, 1.54, .05], [3.55, .16, 1.67], 0xe5d4c2, .055, { roughness: .76 });
    box(group, [-1.15, 1.34, -.61], [3.18, .28, .08], 0x9da39f);
    for (const x of [-2.72, .42]) for (const z of [-.62, .71]) rounded(group, [x, .72, z], [.105, 1.49, .105], 0x7b716b, .025);
    const center = -1.15;
    const surface = 1.62;
    addMonitor(group, center, surface, -.46);
    rounded(group, [center, 1.642, .4], [1.075, .04, .385], 0xaaa7a1, .02);
    for (let row = 0; row < 5; row++) for (let col = 0; col < 14; col++) {
      if (row === 4 && col > 3 && col < 9) continue;
      const spacebar = row === 4 && col === 3;
      const x = center + (col - 6.5 + (spacebar ? 2.5 : 0)) * .074;
      box(group, [x, 1.664, .258 + row * .07], [spacebar ? .434 : .064, .015, .059], 0xfffcf7);
    }
    contactShadow(group, center, .4, 1.08, .4, surface + .002);
    const mouse = sphere(group, [-.29, 1.654, .4], .1, 0xfffcf8);
    mouse.scale.set(.94, .52, 1.57);
    mouse.rotation.y = .15;
    contactShadow(group, -.29, .4, .14, .22, surface + .002);
    const device = new THREE.Group(); device.name = "device";
    device.position.set(center + (options.slot === "left" ? -1.29 : 1.29), surface, -.18);
    device.scale.setScalar(.53);
    addMacMini(device, 0, 0, 0);
    group.add(device);
  }
  function makeWorkspace() {
    const room = new THREE.Scene(); addLighting(room); if (!options.studio) addGround(room, 0xf4eae3);
    const root = new THREE.Group(); root.position.x = -1.18; room.add(root);
    addWorkspaceFurniture(root);
    if (options.studio) {
      contactShadow(root,-1.15,.05,3.64,1.62).material.opacity=.24;
      for(const x of [-2.72,.42])for(const z of [-.62,.71]) contactShadow(root,x,z,.19,.17);
    }
    camera = new THREE.OrthographicCamera(-6.45, 6.45, 4.2, -4.2, .1, 80);
    camera.userData.target = new THREE.Vector3(-2.33, 1.48, 0);
    camera.position.set(3.57, 6.22, 9.5); camera.lookAt(camera.userData.target);
    return room;
  }
  function makeLaptop() {
    const scene = new THREE.Scene();
    addLighting(scene);
    hinge = notebook(scene, rounded);
    hinge.setExpanded(options.screenOpen ? 1 : 0);
    camera = new THREE.OrthographicCamera(-4,4,3.4,-3.4,.1,80);
    camera.userData.target = new THREE.Vector3(0, 1, 0);
    camera.position.set(5.8, 5.9, 10.7);
    camera.lookAt(camera.userData.target);
    return scene;
  }
  // Only the separate workspace study animates a project stack on the Mac.
  // The server prototype uses its own CPU / RAM / SSD assembly.
  function makeStudyProjects() {
    const study = new THREE.Scene(); addLighting(study); addGround(study);
    const root = new THREE.Group();
    root.position.x = -2.72;
    study.add(root);
    const finish = options.finish ?? 0xd6d8d3;
    rounded(root, [0, .09, 0], [2.42, .19, 2.02], colors.ink, .07);
    rounded(root, [0, .21, 0], [2.64, .14, 2.24], finish, .06);
    rounded(root, [0, 1.22, 0], [2.64, .2, 2.24], finish, .08).name = "cover";
    for (const x of [-1.17, 1.17]) {
      rounded(root, [x, 0, -.98], [.06, 3.55, .06], colors.ink, .02).name = "rail";
    }
    for (const layer of options.layers) {
      const tray = new THREE.Group();
      tray.name = layer.id;
      root.add(tray);
      rounded(tray, [0, 0, 0], [2.44, .2, 1.78], layer.selected ? colors.ivory : finish, .06);
      rounded(tray, [0, .11, 0], [2.22, .035, 1.56], layer.color, .01);
      rounded(tray, [-.87, 0, .9], [.38, .07, .025], layer.color, .01);
    }
    camera = new THREE.OrthographicCamera(-4, 4, 3.5, -3.5, .1, 80);
    return study;
  }
  function textPlate(parent, text, position, width, height) {
    const canvas = document.createElement("canvas"); canvas.width = 256; canvas.height = 96;
    const context = canvas.getContext("2d");
    context.clearRect(0, 0, canvas.width, canvas.height);
    context.fillStyle = "#f5f5ef"; context.font = "600 44px Arial, sans-serif";
    context.textAlign = "center"; context.textBaseline = "middle";
    context.fillText(text, canvas.width / 2, canvas.height / 2 + 1);
    const texture = new THREE.CanvasTexture(canvas); texture.colorSpace = THREE.SRGBColorSpace;
    const mesh = new THREE.Mesh(
      new THREE.PlaneGeometry(width, height),
      new THREE.MeshBasicMaterial({ map: texture, transparent: true, depthWrite: false })
    );
    mesh.position.set(...position); parent.add(mesh);
    return mesh;
  }
  function addServerStack(parent, x, z, projectId, selectedProject, expandedServer) {
    const root = new THREE.Group();
    root.position.set(x, 0, z); root.name = "server-" + projectId;
    root.userData.serverId = projectId; parent.add(root);

    contactShadow(root,0,0,1.52,1.25);
    const dark = 0x383537;
    const porcelain = 0xfffdfa;
    const modules = [], boards=[];
    const moduleNames = ["SSD", "RAM", "CPU"];
    const baseYs = [.25, .65, 1.05];
    const openOffsets = [0, .22, .47];

    rounded(root, [0, .065, 0], [1.48, .13, 1.23], 0x343b3d, .04, { roughness: .68, metalness: .24 });
    for (const xFoot of [-.57, .57]) for (const zFoot of [-.43, .43]) {
      rounded(root, [xFoot, .02, zFoot], [.18, .07, .17], 0x444c4d, .025, { roughness: .72, metalness: .18 });
    }

    moduleNames.forEach((name, index) => {
      const layer = new THREE.Group();
      layer.position.y = baseYs[index]; layer.name = "server-" + projectId + "-" + name.toLowerCase();
      root.add(layer);
      rounded(layer, [0, .13, 0], [1.42, .28, 1.14], porcelain, .055, { roughness: .4, metalness: .22 });
      rounded(layer, [0, .13, .586], [1.33, .205, .035], dark, .018, { roughness: .52, metalness: .12 });
      for (let vent = 0; vent < 17; vent++) {
        box(layer, [-.582 + vent * .047, .13, .61], [.018, .14, .014], 0x82847e, { roughness: .73 });
      }
      for (let vent = 0; vent < 8; vent++) {
        rounded(layer, [.725, .08 + vent * .025, -.34 + vent * .085], [.012, .012, .052], 0x9ca5a0, .004, { roughness: .78 });
      }
      textPlate(layer, name, [.48, .135, .614], .22, .08);
      sphere(layer, [.28, .145, .612], .018, colors.tealLight, { emissive: 0x1b463d, emissiveIntensity: .16, roughness: .3 });
      sphere(layer, [.34, .145, .612], .014, colors.coralLight, { emissive: 0x56301f, emissiveIntensity: .1, roughness: .3 });
      modules.push(layer);
    });

    const lid = new THREE.Group(); lid.position.y = 1.44; lid.name = "server-" + projectId + "-cover"; root.add(lid);
    rounded(lid, [0, .075, 0], [1.5, .15, 1.22], 0xfffefc, .065, { roughness: .38, metalness: .2 });
    rounded(lid, [0, .045, .62], [1.34, .045, .035], 0x939b96, .018, { roughness: .48, metalness: .24 });
    for (let vent = 0; vent < 12; vent++) {
      rounded(lid, [-.47 + vent * .085, .154, -.2], [.025, .012, .52], 0xb3aca5, .009, { roughness: .72 });
    }
    textPlate(lid, "CLUSTER PILOT", [-.02, .155, .28], .5, .07).rotation.x = -Math.PI / 2;
    const selectedMark = rounded(root, [0, .11, .635], [1.16, .035, .025], 0xff933e, .01, { roughness: .48, emissive:0xff741d, emissiveIntensity:.64 });
    selectedMark.visible = projectId === selectedProject;

    const stack = {
      id: projectId, root, modules, progress: 0,
      setExpanded(progress) {
        this.progress = THREE.MathUtils.clamp(progress, 0, 1);
        modules.forEach((layer, index) => {
          layer.position.y = baseYs[index] + openOffsets[index] * this.progress;
          const open=this.progress>.02;
          if(open&&!boards[index])boards[index]=assembly(layer,moduleNames[index],{rounded,box});
          if(boards[index])boards[index].visible=open;
        });
        lid.position.y = 1.44 + 1.02 * this.progress;
        lid.rotation.x = -.025 * this.progress;
      },
      setSelected(selected) { selectedMark.visible = selected; }
    };
    if (projectId === expandedServer) stack.setExpanded(1);
    return stack;
  }
  function makeDataCenter() {
    const scene = new THREE.Scene(); addLighting(scene);
    const selectedProject = options.selectedProject ?? "none";
    const expandedServer = options.expandedServer ?? null;
    serverStacks = [
      addServerStack(scene, -2.18, .25, "folio", selectedProject, expandedServer),
      addServerStack(scene, 0, -.28, "website", selectedProject, expandedServer),
      addServerStack(scene, 2.18, .25, "store", selectedProject, expandedServer)
    ];
    camera = new THREE.OrthographicCamera(-5.4, 5.4, 3.9, -3.9, .1, 80);
    camera.userData.target = new THREE.Vector3(0, 1.11, .05);
    camera.position.set(5.7, 6.18, 10.8);
    camera.lookAt(camera.userData.target);
    return scene;
  }

  // The world perspectives share the same units, finishes and assemblies as
  // the geographic close-ups. Instantiate only objects that come into view.
  if (view === "collection") {
    const scene = new THREE.Scene();
    const shadowCamera=addLighting(scene);
    function device(group, id) {
      if (id === "workspace") {
        const root = new THREE.Group();
        root.scale.setScalar(1.6);
        group.add(root);
        addMacMini(root, 0, 0, 0);
        return {root};
      }
      if (id === "laptop") {
        const controller = notebook(group, rounded);
        controller.setExpanded(1);
        return {root:group.getObjectByName("device"),controller};
      }
      const controller = addServerStack(group, 0, 0, id, null, null);
      return {root:controller.root,controller};
    }
    return {scene, device, rounded, box, sphere, shadowCamera};
  }
  const views = { laptop: makeLaptop, workspace: makeWorkspace, datacenter: makeDataCenter, project: makeStudyProjects };
  const scene = views[view]();
  return { scene, camera, serverStacks, hinge };
}
