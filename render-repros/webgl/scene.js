import * as T from 'three';
import { RoomEnvironment } from 'three/addons/environments/RoomEnvironment.js';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { HDRLoader } from 'three/addons/loaders/HDRLoader.js';
import { FontLoader } from 'three/addons/loaders/FontLoader.js';
import { TextGeometry } from 'three/addons/geometries/TextGeometry.js';
import { EffectComposer } from 'three/addons/postprocessing/EffectComposer.js';
import { RenderPass } from 'three/addons/postprocessing/RenderPass.js';
import { UnrealBloomPass } from 'three/addons/postprocessing/UnrealBloomPass.js';
import { OutputPass } from 'three/addons/postprocessing/OutputPass.js';
import { FXAAPass } from 'three/addons/postprocessing/FXAAPass.js';
import { SMAAPass } from 'three/addons/postprocessing/SMAAPass.js';

function view(width) {
  const renderer = new T.WebGLRenderer({antialias:true});
  renderer.setSize(width, 180);
  document.body.appendChild(renderer.domElement);
  return renderer;
}

export async function setup(name) {
  const width = name === 'pair' ? 160 : 320;
  const renderer = view(width);
  const scene = new T.Scene();
  scene.background = new T.Color(0x182344);
  const camera = new T.PerspectiveCamera(42, width / 180, .1, 30);
  camera.position.set(0, 1, 5);
  camera.lookAt(0, 0, 0);
  const sun = new T.DirectionalLight(0xffeed8, 3);
  sun.position.set(3, 4, 2);
  scene.add(sun, new T.HemisphereLight(0xeefaff, 0x8274ff, 1));
  const box = new T.BoxGeometry(1.7, 1.7, 1.7);
  const gold = new T.MeshStandardMaterial({color:0xff9850});
  let subject = new T.Mesh(box, gold);
  let draw = () => renderer.render(scene, camera);
  if (name === 'texture' || name === 'sprites') {
    const map = await new T.TextureLoader().loadAsync('./tiles.png');
    map.colorSpace = T.SRGBColorSpace;
    if (name === 'texture') subject.material = new T.MeshBasicMaterial({map});
    else {
      subject = new T.Group();
      for (let i = -2; i <= 2; ++i) {
        const s = new T.Sprite(new T.SpriteMaterial({map, rotation:i * .4, opacity:.8, transparent:true}));
        s.position.set(i, Math.sin(i), 0);
        subject.add(s);
      }
    }
  } else if (name === 'labels') {
    const canvas = document.createElement('canvas');
    canvas.width = 256;
    canvas.height = 128;
    const ctx = canvas.getContext('2d');
    const map = new T.CanvasTexture(canvas);
    map.colorSpace = T.SRGBColorSpace;
    subject = new T.Mesh(new T.PlaneGeometry(4, 2), new T.MeshBasicMaterial({map}));
    draw = t => {
      ctx.fillStyle = '#0d9884';
      ctx.fillRect(0, 0, 256, 128);
      ctx.fillStyle = 'white';
      ctx.font = 'bold 42px sans-serif';
      ctx.fillText('Stage ' + (1 + Math.round(t * 6)), 35, 78);
      map.needsUpdate = true;
      renderer.render(scene, camera);
    };
  } else if (name === 'pcf' || name === 'vsm') {
    renderer.shadowMap.enabled = true;
    renderer.shadowMap.type = name === 'pcf' ? T.PCFShadowMap : T.VSMShadowMap;
    sun.castShadow = subject.castShadow = true;
    sun.shadow.mapSize.set(256, 256);
    const floor = new T.Mesh(new T.PlaneGeometry(14, 14), new T.MeshStandardMaterial());
    floor.receiveShadow = true;
    floor.rotation.x = -Math.PI / 2;
    floor.position.y = -1.05;
    scene.add(floor);
  } else if (name === 'instances') {
    subject = new T.InstancedMesh(box, gold, 21);
    for (let i = 0; i < 21; ++i) {
      subject.setMatrixAt(i, new T.Matrix4().makeScale(.3,.3,.3).setPosition(i % 7 - 3, Math.floor(i / 7) - 1, 0));
      subject.setColorAt(i, new T.Color().setHSL(i / 21, .9, .6));
    }
  } else if (name === 'bloom' || name === 'smaa') {
    const composer = new EffectComposer(renderer);
    composer.addPass(new RenderPass(scene, camera));
    if (name === 'bloom') {
      composer.addPass(new UnrealBloomPass(new T.Vector2(width, 180), .8, .4, .3));
      composer.addPass(new FXAAPass());
    } else {
      composer.addPass(new SMAAPass());
    }
    composer.addPass(new OutputPass());
    draw = () => composer.render(1 / 6);
  } else if (name === 'msaa' || name === 'mrt') {
    const target = new T.WebGLRenderTarget(width, 180, name === 'msaa' ? {samples:4} : {count:2});
    if (name === 'mrt') subject.material = new T.ShaderMaterial({
      glslVersion:T.GLSL3,
      vertexShader:'out vec2 v; void main(){v=uv;gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.);}',
      fragmentShader:'in vec2 v; layout(location=0)out vec4 a;layout(location=1)out vec4 b;void main(){a=vec4(1.);b=vec4(v,.8,1.);}'
    });
    const screen = new T.Scene();
    screen.add(new T.Mesh(new T.PlaneGeometry(2, 2), new T.MeshBasicMaterial({map:target.textures.at(-1)})));
    const ortho = new T.OrthographicCamera(-1, 1, 1, -1, 0, 1);
    draw = () => {
      renderer.setRenderTarget(target);
      renderer.render(scene, camera);
      renderer.setRenderTarget(null);
      renderer.render(screen, ortho);
    };
  } else if (name === 'particles') {
    subject = new T.Group();
    for (const blending of [T.NormalBlending, T.AdditiveBlending]) {
      const points = new T.Points(new T.TorusGeometry(1,.35,12,40),
        new T.PointsMaterial({size:.12, transparent:true, opacity:.5, depthWrite:false, blending,
                              color:blending === T.NormalBlending ? 0xff4050 : 0x22aaee}));
      points.position.x = blending === T.NormalBlending ? -.6 : .6;
      subject.add(points);
    }
  } else if (name === 'shader') {
    subject.material = new T.ShaderMaterial({
      glslVersion:T.GLSL3,
      vertexShader:'out vec3 n;void main(){n=normalMatrix*normal;gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.);}',
      fragmentShader:'in vec3 n;out vec4 color;void main(){color=vec4(.5+.5*n,1.);}'
    });
  } else if (name === 'room') {
    const generator = new T.PMREMGenerator(renderer);
    const room = new RoomEnvironment();
    scene.environment = generator.fromScene(room, .04).texture;
    generator.dispose();
    room.dispose();
    gold.metalness = 1;
    gold.roughness = .18;
    subject.geometry = new T.TorusKnotGeometry(.85,.26,100,16);
  } else if (name === 'model' || name === 'gltf') {
    const url = name === 'model' ? './triangle.glb' : './triangle.gltf';
    let loaded = 0;
    const model = await new Promise((resolve, reject) => {
      new GLTFLoader().load(url, resolve, event => { loaded = event.loaded; }, reject);
    });
    if (!loaded) throw Error('Missing model progress');
    subject = model.scene;
    if (name === 'gltf' && !subject.children[0].material.map) throw Error('Missing model texture');
  } else if (name === 'hdr') {
    const map = await new HDRLoader().loadAsync('./colors.hdr');
    subject.material = new T.MeshBasicMaterial({map});
  } else if (name === 'font') {
    const font = await new FontLoader().loadAsync('./helvetiker_regular.typeface.json');
    subject.geometry = new TextGeometry('Video', {font, size:.95, depth:.24}).center();
  } else if (name === 'files') {
    const [shape, color] = await Promise.all([
      new T.FileLoader().setResponseType('json').loadAsync('./shape.json'),
      new T.FileLoader().setResponseType('text').loadAsync('./color.txt')
    ]);
    subject.geometry = new T.TorusGeometry(shape.radius, shape.tube, 24, 64);
    gold.color.set(color);
  } else if (name === 'resize') {
    draw = t => {
      renderer.setSize(t < .5 ? 320 : 160, t < .5 ? 180 : 90, false);
      renderer.render(scene, camera);
    };
  } else if (name === 'pair') {
    const other = view(width);
    draw = () => {
      renderer.render(scene, camera);
      subject.rotation.y *= -1;
      other.render(scene, camera);
      if (other.getContext().getError()) throw Error('Second draw failed');
    };
  }
  scene.add(subject);
  return t => {
    subject.rotation.y = t * 1.4;
    subject.rotation.z = t * .25;
    draw(t);
    const error = renderer.getContext().getError();
    if (error) throw Error('GL error ' + error);
  };
}
