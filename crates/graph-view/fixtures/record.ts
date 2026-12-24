// What three.js and camera-controls themselves answer, for the parts this crate has. Numbers are rounded to six
// places: the last digit of a sine differs between two programs, and a closer cut would show that by chance.
import CameraControls from 'camera-controls';
import {
  Box3, BufferAttribute, BufferGeometry, Color, Matrix4, PerspectiveCamera, Points, Quaternion, Raycaster, Sphere,
  Spherical, Vector2, Vector3, Vector4,
} from 'three';

type Triple = [number, number, number];
interface Area { x: number; y: number; width: number; height: number }
interface PointerInput { id: number; kind: 'mouse' | 'touch' | 'pen'; buttons: number; x: number; y: number }

export type Step =
  | { do: 'look'; position: Triple; target: Triple; animate: boolean }
  | { do: 'update'; delta: number }
  /** What drawing a frame does to the camera. */
  | { do: 'frame' }
  | { do: 'down' | 'move' | 'up' | 'cancel'; pointer: PointerInput }
  | { do: 'wheel'; deltaY: number; byLine: boolean; ctrl: boolean; x: number; y: number }
  | { do: 'orbit'; point: Triple }
  /** The next time the view stops, as the graph does it with a pivot that waits. A new one takes its place. */
  | { do: 'orbitWhenAsleep'; point: Triple }
  | { do: 'forward'; distance: number; animate: boolean }
  | { do: 'truck'; x: number; y: number; animate: boolean }
  | { do: 'area'; area: Area };

interface Setting { area: Area; dollyToCursor: boolean; maxDistance: number }

const round = (value: number): number => Math.round(value * 1e6) / 1e6 + 0;
const triple = ({ x, y, z }: Vector3): Triple => [round(x), round(y), round(z)];

class Heard {
  readonly listeners: Array<[string, (event: unknown) => void]> = [];
  addEventListener(name: string, listener: (event: unknown) => void): void {
    this.listeners.push([name, listener]);
  }
  removeEventListener(name: string, listener: (event: unknown) => void): void {
    const at = this.listeners.findIndex((entry) => entry[0] === name && entry[1] === listener);
    if (at !== -1) this.listeners.splice(at, 1);
  }
  tell(name: string, event: unknown): void {
    for (const [known, listener] of [...this.listeners]) if (known === name) listener(event);
  }
}

class Canvas extends Heard {
  readonly ownerDocument = new Heard();
  readonly style: Record<string, string> = {};
  constructor(public area: Area) { super(); }
  getBoundingClientRect(): object {
    return { left: this.area.x, top: this.area.y, width: this.area.width, height: this.area.height };
  }
  setAttribute(): void {}
}

function play(setting: Setting, steps: Step[]): unknown[] {
  class Rect { constructor(public x = 0, public y = 0, public width = 0, public height = 0) {} get left(): number { return this.x; } get top(): number { return this.y; } }
  (globalThis as unknown as { DOMRect: unknown }).DOMRect = Rect;
  CameraControls.install({ THREE: { Vector2, Vector3, Vector4, Quaternion, Matrix4, Spherical, Box3, Sphere, Raycaster } });
  const canvas = new Canvas(setting.area);
  const camera = new PerspectiveCamera(45, setting.area.width / setting.area.height, 0.1, 4000);
  const controls = new CameraControls(camera, canvas as unknown as HTMLElement);
  controls.minDistance = 1;
  controls.maxDistance = setting.maxDistance;
  controls.smoothTime = 0.18;
  controls.draggingSmoothTime = 0.1;
  controls.dollyToCursor = setting.dollyToCursor;
  let events: string[] = [];
  let asleep = (): void => {};
  for (const name of ['control', 'controlstart', 'controlend', 'transitionstart'] as const) {
    controls.addEventListener(name, () => events.push(name));
  }
  const pointerEvent = ({ id, kind, buttons, x, y }: PointerInput): object => ({
    pointerId: id, pointerType: kind, buttons, clientX: x, clientY: y, movementX: 0, movementY: 0,
    cancelable: true, preventDefault: () => {},
  });

  return steps.map((step) => {
    events = [];
    let moved: boolean | null = null;
    switch (step.do) {
      case 'look': void controls.setLookAt(...step.position, ...step.target, step.animate); break;
      case 'update': moved = controls.update(step.delta); break;
      case 'frame': camera.updateMatrixWorld(); break;
      case 'down': canvas.tell('pointerdown', pointerEvent(step.pointer)); break;
      case 'move': canvas.ownerDocument.tell('pointermove', pointerEvent(step.pointer)); break;
      case 'up': canvas.ownerDocument.tell('pointerup', pointerEvent(step.pointer)); break;
      case 'cancel': canvas.tell('pointercancel', pointerEvent(step.pointer)); break;
      case 'wheel':
        canvas.tell('wheel', {
          deltaX: 0, deltaY: step.deltaY, deltaMode: step.byLine ? 1 : 0, ctrlKey: step.ctrl,
          clientX: step.x, clientY: step.y, preventDefault: () => {},
        });
        break;
      case 'orbit': controls.setOrbitPoint(...step.point); break;
      case 'orbitWhenAsleep': {
        controls.removeEventListener('sleep', asleep);
        asleep = (): void => {
          controls.removeEventListener('sleep', asleep);
          controls.update(0);
          controls.setOrbitPoint(...step.point);
        };
        controls.addEventListener('sleep', asleep);
        break;
      }
      case 'forward': void controls.forward(step.distance, step.animate); break;
      case 'truck': void controls.truck(step.x, step.y, step.animate); break;
      case 'area': canvas.area = step.area; break;
    }
    const { x, y, z, w } = camera.quaternion;
    return {
      events,
      moved,
      active: controls.active,
      position: triple(controls.getPosition(new Vector3())),
      target: triple(controls.getTarget(new Vector3())),
      camera: triple(camera.position),
      rotation: [round(x), round(y), round(z), round(w)],
      zoom: round(camera.zoom),
    };
  });
}

const AREA: Area = { x: 40, y: 60, width: 1200, height: 700 };
const SETTING: Setting = { area: AREA, dollyToCursor: true, maxDistance: 600 };
const START: Step = { do: 'look', position: [60, 45, 110], target: [2, -3, 5], animate: false };
const frames = (count: number, delta = 1 / 60): Step[] =>
  Array.from({ length: count }, (): Step[] => [{ do: 'update', delta }, { do: 'frame' }]).flat();
const pointer = (x: number, y: number, buttons = 1, kind: PointerInput['kind'] = 'mouse', id = 1): PointerInput => ({ id, kind, buttons, x, y });

const drag = (buttons: number, kind: PointerInput['kind'] = 'mouse'): Step[] => [
  START, ...frames(3),
  { do: 'down', pointer: pointer(400, 300, buttons, kind) }, ...frames(1),
  { do: 'move', pointer: pointer(430, 310, buttons, kind) },
  // The second move of a frame waits for the next one.
  { do: 'move', pointer: pointer(450, 320, buttons, kind) }, ...frames(2),
  { do: 'move', pointer: pointer(520, 380, buttons, kind) }, ...frames(4),
  { do: 'up', pointer: pointer(520, 380, 0, kind) }, ...frames(60),
];

/** Every kind of step in an order nobody would think of, the same one each time. */
function mixed(seed: number, count: number): Step[] {
  let state = seed;
  const random = (): number => { state = (state * 1664525 + 1013904223) >>> 0; return state / 4294967296; };
  const between = (low: number, high: number): number => Math.round((low + random() * (high - low)) * 1000) / 1000;
  const place = (): Triple => [between(-60, 60), between(-60, 60), between(-60, 60)];
  const down = new Map<number, PointerInput>();
  const steps: Step[] = [START];
  while (steps.length < count) {
    const roll = random();
    if (roll < 0.5) steps.push({ do: 'update', delta: random() < 0.1 ? 0.1 : between(0.004, 0.034) }, { do: 'frame' });
    else if (roll < 0.6) {
      const id = 1 + Math.floor(random() * 4);
      const kind = id === 1 ? 'mouse' : 'touch';
      const made = pointer(between(40, 1240), between(60, 760), kind === 'mouse' ? [1, 2, 4, 3][Math.floor(random() * 4)] : 1, kind, id);
      if (down.has(id)) continue;
      down.set(id, made);
      steps.push({ do: 'down', pointer: made });
    } else if (roll < 0.8) {
      const held = [...down.values()][Math.floor(random() * down.size)];
      if (!held) continue;
      held.x = Math.round((held.x + between(-40, 40)) * 1000) / 1000;
      held.y = Math.round((held.y + between(-40, 40)) * 1000) / 1000;
      steps.push({ do: 'move', pointer: { ...held } });
    } else if (roll < 0.88) {
      const held = [...down.values()][Math.floor(random() * down.size)];
      if (!held) continue;
      down.delete(held.id);
      steps.push({ do: random() < 0.2 ? 'cancel' : 'up', pointer: { ...held, buttons: 0 } });
    } else if (roll < 0.94) {
      steps.push({ do: 'wheel', deltaY: between(-300, 300), byLine: random() < 0.2, ctrl: random() < 0.15, x: between(40, 1240), y: between(60, 760) });
    } else if (roll < 0.955) steps.push({ do: 'look', position: place(), target: place(), animate: random() < 0.7 });
    else if (roll < 0.965) steps.push({ do: 'update', delta: 0 }, { do: 'orbit', point: place() });
    else if (roll < 0.975) steps.push({ do: 'orbitWhenAsleep', point: place() });
    else if (roll < 0.985) steps.push({ do: 'forward', distance: between(-3, 3), animate: random() < 0.3 });
    else steps.push({ do: 'truck', x: between(-3, 3), y: between(-3, 3), animate: random() < 0.3 });
  }
  return steps;
}

const wheel = (deltaY: number, x = 900, y = 200, ctrl = false, byLine = false): Step => ({ do: 'wheel', deltaY, byLine, ctrl, x, y });

function project(aspect: number, offset: [number, number, number, number, number, number] | null, position: Triple, target: Triple, points: Triple[]): unknown {
  const camera = new PerspectiveCamera(45, aspect, 0.1, 4000);
  if (offset) camera.setViewOffset(...offset);
  camera.position.set(...position);
  camera.lookAt(...target);
  camera.updateMatrixWorld();
  const raycaster = new Raycaster();
  raycaster.setFromCamera(new Vector2(0.3, -0.4), camera);
  return {
    points: points.map((point) => triple(new Vector3(...point).project(camera))),
    direction: triple(camera.getWorldDirection(new Vector3())),
    ray: [triple(raycaster.ray.origin), triple(raycaster.ray.direction)],
  };
}

function pick(positions: number[], position: Triple, at: [number, number], threshold: number): number[] {
  const geometry = new BufferGeometry();
  geometry.setAttribute('position', new BufferAttribute(new Float32Array(positions), 3));
  const camera = new PerspectiveCamera(45, 1.5, 0.1, 4000);
  camera.position.set(...position);
  camera.lookAt(0, 0, 0);
  camera.updateMatrixWorld();
  const raycaster = new Raycaster();
  raycaster.params.Points.threshold = threshold;
  raycaster.setFromCamera(new Vector2(...at), camera);
  return raycaster.intersectObject(new Points(geometry), false).map((hit) => hit.index ?? -1);
}

const cloud = Array.from({ length: 600 }, (_, index) => Math.round(Math.sin(index * 12.9898) * 43758.5453 % 1 * 50000) / 1000);
const rounded = ({ r, g, b }: Color): Triple => [round(r), round(g), round(b)];

export default {
  controls: {
    call: play,
    inputs: [
      [SETTING, drag(1)], [SETTING, drag(2)], [SETTING, drag(4)], [SETTING, drag(1, 'touch')], [SETTING, drag(3, 'pen')],
      [{ ...SETTING, dollyToCursor: false }, [START, ...frames(2), wheel(-240), ...frames(40), ...drag(4)]],
      // Toward the pointer, against both limits, by lines and as a pinch on a touch pad.
      [SETTING, [START, ...frames(3), wheel(-300), ...frames(4), wheel(-300), ...frames(40), wheel(500, 100, 700), ...frames(40)]],
      [SETTING, [START, ...Array.from({ length: 12 }, () => [wheel(-900), ...frames(6)]).flat(), ...frames(60)]],
      [SETTING, [START, ...Array.from({ length: 12 }, () => [wheel(900, 300, 500), ...frames(6)]).flat(), ...frames(60)]],
      [SETTING, [START, wheel(3, 900, 200, false, true), ...frames(30), wheel(-90, 500, 300, true), ...frames(50), wheel(60, 500, 300, true, true), ...frames(50)]],
      // Two fingers, a third, and one after the other goes.
      [SETTING, [
        START, ...frames(2),
        { do: 'down', pointer: pointer(300, 300, 1, 'touch', 1) }, ...frames(1), { do: 'down', pointer: pointer(700, 500, 1, 'touch', 2) }, ...frames(1),
        { do: 'move', pointer: pointer(280, 290, 1, 'touch', 1) }, ...frames(1), { do: 'move', pointer: pointer(760, 540, 1, 'touch', 2) }, ...frames(2),
        { do: 'down', pointer: pointer(500, 200, 1, 'touch', 3) }, ...frames(1), { do: 'move', pointer: pointer(540, 220, 1, 'touch', 3) }, ...frames(2),
        { do: 'down', pointer: pointer(510, 210, 1, 'touch', 4) }, { do: 'move', pointer: pointer(540, 220, 1, 'touch', 4) }, ...frames(2),
        { do: 'up', pointer: pointer(540, 220, 0, 'touch', 4) }, { do: 'up', pointer: pointer(540, 220, 0, 'touch', 3) }, ...frames(1),
        { do: 'move', pointer: pointer(300, 330, 1, 'touch', 1) }, ...frames(2), { do: 'up', pointer: pointer(300, 330, 0, 'touch', 1) }, ...frames(1),
        { do: 'move', pointer: pointer(700, 510, 1, 'touch', 2) }, ...frames(2), { do: 'cancel', pointer: pointer(700, 510, 0, 'touch', 2) }, ...frames(50),
      ]],
      // A button whose release never came, and a second button beside the first.
      [SETTING, [
        START, ...frames(2), { do: 'down', pointer: pointer(300, 300) }, ...frames(1), { do: 'down', pointer: pointer(500, 300) }, ...frames(1),
        { do: 'move', pointer: pointer(520, 300, 3) }, ...frames(2), { do: 'up', pointer: pointer(520, 300, 0) }, ...frames(10),
      ]],
      // A fly, a drag into it, and a second fly before the first is over.
      [SETTING, [START, ...frames(3), { do: 'look', position: [-40, 30, 60], target: [10, 0, 0], animate: true }, ...frames(20), ...drag(1).slice(7)]],
      [SETTING, [START, { do: 'look', position: [-40, 30, 60], target: [10, 0, 0], animate: true }, ...frames(10), { do: 'look', position: [80, 5, 9], target: [0, 9, 0], animate: true }, ...frames(120)]],
      [SETTING, [START, ...frames(3), { do: 'look', position: [60, 45, 110], target: [2, -3, 5], animate: true }, ...frames(3)]],
      // Another center: at rest, then turned around it, and one that waits for a fly.
      [SETTING, [START, { do: 'update', delta: 0 }, { do: 'orbit', point: [20, 10, -15] }, ...frames(3), ...drag(1).slice(7), { do: 'orbit', point: [-9, 4, 30] }, ...frames(3)]],
      [SETTING, [START, ...frames(3), { do: 'look', position: [-40, 30, 60], target: [10, 0, 0], animate: true }, { do: 'orbitWhenAsleep', point: [20, 10, -15] }, ...frames(130), wheel(-200), ...frames(60)]],
      // Beyond the farthest distance the picture does move.
      [{ ...SETTING, maxDistance: 40 }, [START, ...frames(3), { do: 'orbit', point: [2, -3, 5] }, ...frames(4)]],
      [SETTING, [START, ...frames(3), ...Array.from({ length: 10 }, (): Step[] => [{ do: 'forward', distance: 0.9, animate: false }, { do: 'truck', x: 0.9, y: -0.9, animate: false }, ...frames(1)]).flat(), ...frames(5)]],
      [SETTING, [START, ...frames(3), { do: 'truck', x: 5, y: 7, animate: true }, ...frames(50), { do: 'forward', distance: -8, animate: true }, ...frames(50)]],
      // Straight from above, and a canvas that got smaller and moved.
      [SETTING, [{ do: 'look', position: [0, 90, 0], target: [0, 0, 0], animate: false }, ...frames(2), ...drag(1).slice(7), { do: 'area', area: { x: 0, y: 0, width: 500, height: 900 } }, ...drag(2).slice(7), wheel(-200, 50, 50), ...frames(40)]],
      [SETTING, mixed(11, 500)], [SETTING, mixed(29, 500)], [{ ...SETTING, dollyToCursor: false }, mixed(43, 300)], [{ ...SETTING, maxDistance: 90 }, mixed(71, 500)],
    ],
  },
  project: {
    call: project,
    inputs: [
      [1.6, null, [40, 20, 90], [0, 0, 0], [[0, 0, 0], [10, -4, 30], [40, 20, 120], [-300, 0, 0]]],
      [1, [1600, 1000, 120, -40, 1600, 1000], [40, 20, 90], [3, 1, -8], [[0, 0, 0], [10, -4, 30], [5, 5, 5]]],
      [1, null, [0, 80, 0], [0, 0, 0], [[1, 0, 2], [0, 0, 0]]],
      [1, null, [5, 5, 5], [5, 5, 5], [[1, 0, 2]]],
      [0.5, null, [-50, -30, -10], [9, 9, 9], [[1, 0, 2], [9, 9, 9]]],
      [2, null, [50, -1, -90], [0, 0, 0], [[1, 0, 2], [9, 9, 9]]],
    ],
  },
  pick: {
    call: pick,
    inputs: [
      [cloud, [30, 40, 120], [0, 0], 2.2], [cloud, [30, 40, 120], [0.2, -0.1], 2.2], [cloud, [30, 40, 120], [0.2, -0.1], 8],
      [cloud, [3, 4, 5], [0.5, 0.5], 4], [cloud, [30, 40, 120], [0.98, 0.98], 2.2], [[], [30, 40, 120], [0, 0], 2.2],
      [[0, 0, 0], [0, 0, 50], [0, 0], 2.2], [[0, 0, 0], [0, 0, 50], [0.9, 0.9], 2.2],
    ],
  },
  'css-color': {
    call: (css: string): Triple | null => {
      const color = new Color().setRGB(-1, -1, -1).setStyle(css);
      return color.r === -1 ? null : rounded(color);
    },
    inputs: [['#8b949e'], ['#000000'], ['#ffffff'], ['#0a0b0c'], ['rgba(12, 200, 255, 0.5)'], ['rgba(0, 0, 0, 0)'], ['hsl(200 62% 62%)'], ['color(srgb 1 0 0)'], ['#12345'], ['']],
  },
  hsl: {
    call: (hue: number, saturation: number, lightness: number): Triple => rounded(new Color().setHSL(hue, saturation, lightness)),
    inputs: [[0, 0.62, 0.62], [0.13, 0.62, 0.62], [0.4, 0.62, 0.3], [0.55, 1, 0.5], [0.71, 0.62, 0.62], [0.95, 0.62, 0.62], [1.2, 0.5, 0.5], [-0.3, 0.5, 0.5], [0.3, 0, 0.4], [0.3, 2, 2]],
  },
};
