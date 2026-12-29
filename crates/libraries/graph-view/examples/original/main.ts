/** three.js and camera-controls with the scene of our example page, and the same `View` for the page tests to hold. */
import CameraControls from 'camera-controls';
import {
  AdditiveBlending, Box3, BufferAttribute, BufferGeometry, LineSegments, Matrix4, NormalBlending, PerspectiveCamera, Points, Quaternion, Raycaster, Scene,
  ShaderMaterial, Sphere, Spherical, Vector2, Vector3, Vector4, WebGLRenderer,
} from 'three';
import scene from '../scene.json';
import broken from '../shaders/broken.frag?raw';
import linesFragment from '../shaders/lines.frag?raw';
import linesVertex from '../shaders/lines.vert?raw';
import nodesFragment from '../shaders/nodes.frag?raw';
import nodesVertex from '../shaders/nodes.vert?raw';

CameraControls.install({ THREE: { Vector2, Vector3, Vector4, Quaternion, Matrix4, Spherical, Box3, Sphere, Raycaster } });

function geometry(parts: Record<string, [number[], number]>): BufferGeometry {
  const made = new BufferGeometry();
  for (const [name, [data, size]] of Object.entries(parts)) made.setAttribute(name, new BufferAttribute(new Float32Array(data), size));
  return made;
}

const fine = (values: number[]): number[] => values.map((value) => value * 1e4);
const place = ({ x, y, z }: Vector3): number[] => fine([x, y, z]);

class View {
  private readonly renderer: WebGLRenderer;
  private readonly scene = new Scene();
  private readonly camera = new PerspectiveCamera(45, 1.5, 0.1, 4000);
  private readonly controls: CameraControls;
  private readonly layers: [LineSegments<BufferGeometry, ShaderMaterial>, Points<BufferGeometry, ShaderMaterial>];
  private readonly heard: string[] = [];

  constructor(private readonly canvas: HTMLCanvasElement, isBroken: boolean) {
    this.renderer = new WebGLRenderer({ canvas, antialias: true, alpha: true, powerPreference: 'high-performance' });
    this.renderer.setClearColor(0x000000, 0);
    const plain = { transparent: true, depthWrite: false };
    this.layers = [
      new LineSegments(
        geometry({ position: [scene.lines, 3], strength: [scene.strengths, 1] }),
        new ShaderMaterial({ ...plain, vertexShader: linesVertex, fragmentShader: linesFragment, blending: NormalBlending, uniforms: { opacity: { value: 0.6 } } }),
      ),
      new Points(
        geometry({ position: [scene.points, 3], tint: [scene.tints, 3], size: [scene.sizes, 1], nobody: [scene.sizes, 1] }),
        new ShaderMaterial({ ...plain, vertexShader: nodesVertex, fragmentShader: isBroken ? broken : nodesFragment, blending: AdditiveBlending, uniforms: { glow: { value: 1 }, unused: { value: 1 } } }),
      ),
    ];
    this.scene.add(...this.layers);
    this.show([0, 1]);
    this.controls = new CameraControls(this.camera, canvas);
    this.controls.minDistance = 1;
    this.controls.maxDistance = 600;
    this.controls.smoothTime = 0.18;
    this.controls.draggingSmoothTime = 0.1;
    this.controls.dollyToCursor = true;
    for (const name of ['controlstart', 'control', 'controlend', 'transitionstart'] as const) this.controls.addEventListener(name, () => this.heard.push(name));
  }

  resize(width: number, height: number, ratio: number): void {
    this.renderer.setPixelRatio(ratio);
    this.renderer.setSize(width, height, false);
    this.camera.aspect = width / height;
    this.camera.updateProjectionMatrix();
  }

  look(position: number[], target: number[], animate: boolean): void {
    void this.controls.setLookAt(position[0], position[1], position[2], target[0], target[1], target[2], animate);
  }

  frame(delta: number): boolean {
    const moved = this.controls.update(delta);
    this.draw();
    return moved;
  }

  draw(): void { this.renderer.render(this.scene, this.camera); }

  show(order: ArrayLike<number>): void {
    this.layers.forEach((layer, index) => {
      layer.renderOrder = Array.from(order).indexOf(index);
      layer.visible = layer.renderOrder !== -1;
    });
  }

  shine(glow: number, opacity: number): void {
    this.layers[1].material.uniforms.glow.value = glow;
    this.layers[0].material.uniforms.opacity.value = opacity;
  }

  write(layer: number, name: string, data: Float32Array): void {
    const attribute = this.layers[layer].geometry.getAttribute(name) as BufferAttribute;
    attribute.array.set(data);
    attribute.needsUpdate = true;
  }

  lose(): void { this.renderer.forceContextLoss(); }

  pick(x: number, y: number): number[] {
    const { left, top, width, height } = this.canvas.getBoundingClientRect();
    const raycaster = new Raycaster();
    raycaster.params.Points.threshold = 2.2;
    raycaster.setFromCamera(new Vector2((x - left) / width * 2 - 1, (y - top) / height * -2 + 1), this.camera);
    return raycaster.intersectObject(this.layers[1], false).map(({ index }) => index ?? -1);
  }

  state(): string {
    const { left, top, width, height } = this.canvas.getBoundingClientRect();
    const { x, y, z, w } = this.camera.quaternion;
    const seen = new Vector3();
    return JSON.stringify({
      heard: this.heard,
      active: this.controls.active,
      position: place(this.controls.getPosition(new Vector3())),
      target: place(this.controls.getTarget(new Vector3())),
      camera: place(this.camera.position),
      turn: fine([x, y, z, w]),
      zoom: this.camera.zoom * 1e4,
      points: scene.sizes.map((_, index) => {
        seen.fromArray(scene.points, index * 3).project(this.camera);
        return [left + (seen.x + 1) / 2 * width, top + (1 - seen.y) / 2 * height];
      }),
    });
  }

  free(): void {
    this.controls.dispose();
    for (const { geometry: shape, material } of this.layers) { shape.dispose(); material.dispose(); }
    this.renderer.dispose();
  }
}

/** As the original's hook follows its container. */
class Sizes {
  private readonly all: number[] = [];
  private readonly observer: ResizeObserver;

  constructor(element: Element, heard: (width: number, height: number) => void) {
    this.observer = new ResizeObserver(([entry]) => {
      const { width, height } = entry.contentRect;
      this.all.push(width, height);
      heard(width, height);
    });
    this.observer.observe(element);
  }

  heard(): number[] { return this.all; }

  free(): void { this.observer.disconnect(); }
}

Object.assign(window, { part: { View, Sizes } });
document.documentElement.dataset.started = 'yes';
