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

type Round = (value: number) => number;
const round: Round = (value) => Math.round(value * 1e6) / 1e6 + 0;
const triple = ({ x, y, z }: Vector3, keep: Round = round): Triple => [keep(x), keep(y), keep(z)];
/** For what the test compares with a little room. */
const exact: Round = (value) => value;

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

interface After { events: string[]; moved: boolean | null; active: boolean; position: Triple; target: Triple; camera: Triple; rotation: number[]; zoom: number }

function install(library: typeof CameraControls = CameraControls): void {
  class Rect { constructor(public x = 0, public y = 0, public width = 0, public height = 0) {} get left(): number { return this.x; } get top(): number { return this.y; } }
  (globalThis as unknown as { DOMRect: unknown }).DOMRect = Rect;
  library.install({ THREE: { Vector2, Vector3, Vector4, Quaternion, Matrix4, Spherical, Box3, Sphere, Raycaster } });
}

function play(setting: Setting, steps: Step[], keep: Round = round, Library: typeof CameraControls = CameraControls): After[] {
  install(Library);
  const canvas = new Canvas(setting.area);
  const camera = new PerspectiveCamera(45, setting.area.width / setting.area.height, 0.1, 4000);
  const controls = new Library(camera, canvas as unknown as HTMLElement);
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
      position: triple(controls.getPosition(new Vector3()), keep),
      target: triple(controls.getTarget(new Vector3()), keep),
      camera: triple(camera.position, keep),
      rotation: [keep(x), keep(y), keep(z), keep(w)],
      zoom: keep(camera.zoom),
    };
  });
}

/** The same play with all that was told and every seventh place, so that a long one stays short to keep. */
function playShortly(setting: Setting, steps: Step[]): unknown {
  const all = play(setting, steps, exact);
  return {
    told: all.map(({ events, moved, active }) => `${events.join(' ')}|${moved}|${active}`),
    places: all.filter((_, index) => index % 7 === 6 || index === all.length - 1)
      .map(({ position, target, camera, rotation, zoom }) => [...position, ...target, ...camera, ...rotation, zoom]),
  };
}

/** The library asks once, when it loads, whether it runs on a Mac. So this is a second copy of it. */
async function playOnMac(setting: Setting, steps: Step[]): Promise<After[]> {
  Object.defineProperty(globalThis.navigator, 'platform', { value: 'MacIntel', configurable: true });
  const { default: Mac } = await import('../../../../node_modules/camera-controls/dist/camera-controls.module.js?mac') as { default: typeof CameraControls };
  return play(setting, steps, round, Mac);
}

function defaults(): unknown {
  install();
  const controls = new CameraControls(new PerspectiveCamera(45, 1, 0.1, 4000));
  const { minDistance, smoothTime, draggingSmoothTime, dollyToCursor } = controls;
  return { minDistance, hasFarthest: Number.isFinite(controls.maxDistance), smoothTime, draggingSmoothTime, dollyToCursor };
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

/** Input of its own for what is made at random. PORT_SAMPLES makes a long run of it. */
const SAMPLES = Number(process.env.PORT_SAMPLES ?? 12);
let state = 20261228;
const random = (): number => { state = (state * 1664525 + 1013904223) >>> 0; return state / 4294967296; };
const between = (low: number, high: number): number => Math.round((low + random() * (high - low)) * 1000) / 1000;
const whole = (low: number, high: number): number => Math.floor(low + random() * (high - low + 1));
const oneOf = <Item>(items: Item[]): Item => items[whole(0, items.length - 1)];
const place = (reach = 90): Triple => [between(-reach, reach), between(-reach, reach), between(-reach, reach)];
const list = <Item>(count: number, make: (index: number) => Item): Item[] => Array.from({ length: count }, (_, index) => make(index));
const someArea = (): Area => ({ x: between(-200, 300), y: between(-200, 300), width: between(20, 2400), height: between(20, 1500) });

/** Steps in any order, on a canvas that gets another size on the way. */
function changing(): [Setting, Step[]] {
  const steps = mixed(whole(1, 1e9), whole(20, 140));
  for (let count = whole(0, 3); count > 0; count -= 1) steps.splice(whole(1, steps.length), 0, { do: 'area', area: someArea() });
  return [{ area: someArea(), dollyToCursor: random() < 0.8, maxDistance: oneOf([600, 600, 150, 30]) }, steps];
}

type Offset = [number, number, number, number, number, number];
interface Shape { fov: number; aspect: number; near: number; far: number; zoom: number }

/** A camera whose part of a larger picture is set, and taken away again. */
function camera(shape: Shape, offset: Offset | null, clears: boolean, position: Triple, target: Triple, points: Triple[], at: [number, number]): unknown {
  const made = new PerspectiveCamera(shape.fov, shape.aspect, shape.near, shape.far);
  made.zoom = shape.zoom;
  made.updateProjectionMatrix();
  if (offset) made.setViewOffset(...offset);
  if (clears) made.clearViewOffset();
  made.position.set(...position);
  made.lookAt(...target);
  made.updateMatrixWorld();
  const raycaster = new Raycaster();
  raycaster.setFromCamera(new Vector2(...at), made);
  const clip = new Matrix4().multiplyMatrices(made.projectionMatrix, made.matrixWorldInverse);
  return {
    aspect: made.aspect,
    fov: made.getEffectiveFOV(),
    projection: made.projectionMatrix.elements,
    inverse: made.projectionMatrixInverse.elements,
    view: made.matrixWorldInverse.elements,
    clip: clip.elements,
    short: [...new Float32Array(clip.elements)],
    points: points.map((point) => triple(new Vector3(...point).project(made), exact)),
    direction: triple(made.getWorldDirection(new Vector3()), exact),
    ray: [triple(raycaster.ray.origin, exact), triple(raycaster.ray.direction, exact)],
  };
}

function someCamera(): Parameters<typeof camera> {
  const full: [number, number] = [between(50, 3000), between(50, 2000)];
  const offset: Offset = [...full, between(-300, 300), between(-300, 300), oneOf([full[0], between(20, 3000)]), oneOf([full[1], between(20, 2000)])];
  const position = place();
  return [
    { fov: between(5, 120), aspect: between(0.1, 6), near: between(0.01, 3), far: between(10, 5000), zoom: oneOf([1, 1, between(0.01, 9)]) },
    random() < 0.7 ? offset : null, random() < 0.3, position,
    // Straight from above and below, from where it is, and else any place.
    oneOf([place(), place(), place(), [position[0], between(-90, 90), position[2]], position]), list(4, () => place(200)), [between(-1, 1), between(-1, 1)],
  ];
}

/** From a turn to its matrix and back. */
function turned(turn: [number, number, number, number]): number[] {
  const matrix = new Matrix4().makeRotationFromQuaternion(new Quaternion(...turn));
  return new Quaternion().setFromRotationMatrix(matrix).toArray();
}

function someTurn(): [number, number, number, number] {
  const turn = new Quaternion(between(-1, 1), between(-1, 1), between(-1, 1), oneOf([0, between(-1, 1), between(-0.1, 0.1)])).normalize();
  return [turn.x, turn.y, turn.z, turn.w];
}

const NUMBERS = [0, 1, -1, 5.5, 70, -90, 1e6, Number.NaN, Number.POSITIVE_INFINITY];
function somePick(): Parameters<typeof pick> {
  const flat = random() < 0.2;
  const points = list(whole(0, 60), () => (flat ? [between(-60, 60), 0, 0] : place(60))).flat();
  // One that is no place at all.
  if (random() < 0.15 && points.length > 0) points[whole(0, points.length - 1)] = oneOf(NUMBERS);
  // Two in one place come in their own order.
  if (points.length > 6) points.splice(3, 3, ...points.slice(0, 3));
  return [points, place(130), [between(-1, 1), between(-1, 1)], oneOf([2.2, 2.2, 0, 15, 60])];
}

const DIGITS = '0123456789abcdefABCDEF';
const hex = (count: number): string => list(count, () => DIGITS[whole(0, DIGITS.length - 1)]).join('');
/** One of the two forms a canvas writes, and what is nearly one. The forms three.js reads besides them are not made here. */
function someColor(): [string] {
  if (random() < 0.4) return [`${oneOf(['#', '#', '#', '', ' #', '##'])}${oneOf([hex(6), hex(6), hex(6), hex(5), hex(7), hex(8), hex(1), '', `+${hex(5)}`, `-${hex(5)}`, `${hex(5)}g`, `${hex(5)} `, `${hex(4)}é`])}`];
  const part = (): string => `${oneOf(['', '', ' ', '  '])}${oneOf([`${whole(0, 255)}`, `${whole(0, 255)}`, `${whole(0, 255)}`, `${whole(0, 255)}`, '256', '0007', '99999999999999999999', '+7', '-7', '1.5', '', 'x'].slice(0, oneOf([4, 4, 7, 12])))}${oneOf(['', '', ' '])}`;
  const alpha = oneOf(['', '', ',0.5', ', 1', ', .25 ', ', 0.', ', .', ', 1e-7', ', -1', ', x', ',', ', 1, 1', ', 5.', ', 0.5.5']);
  return [`${oneOf(['rgb', 'rgba', 'rgba', 'rgba', 'RGBA', 'rgbaa', 'xrgb', ''])}${oneOf(['(', '(', '(', '(', ' (', ''])}${list(oneOf([3, 3, 3, 3, 2, 4]), part).join(',')}${alpha}${oneOf([')', ')', ')', '', ')x', '))'])}`];
}

const cloud = Array.from({ length: 600 }, (_, index) => Math.round(Math.sin(index * 12.9898) * 43758.5453 % 1 * 50000) / 1000);
const rounded = ({ r, g, b }: Color): Triple => [round(r), round(g), round(b)];

export default {
  'controls-defaults': { call: defaults, inputs: [[]] },
  'controls-mac': {
    call: playOnMac,
    inputs: [
      [SETTING, [START, wheel(-240), ...frames(4), wheel(3, 900, 200, false, true), ...frames(4), wheel(-90, 500, 300, true), ...frames(4), wheel(2, 500, 300, true, true), ...frames(4)]],
    ],
  },
  'controls-random': {
    call: playShortly,
    inputs: [
      // A pointer that is not down moves and goes, straight from above with no frame in between, and a fly that gets a nearer end at full speed.
      [SETTING, [START, { do: 'down', pointer: pointer(300, 300) }, { do: 'move', pointer: pointer(420, 300, 1, 'mouse', 9) }, ...frames(1), { do: 'up', pointer: pointer(420, 300, 0, 'mouse', 9) }, { do: 'move', pointer: pointer(420, 320) }, ...frames(3), { do: 'up', pointer: pointer(420, 320, 0) }, ...frames(2)]],
      [SETTING, [{ do: 'look', position: [0, 90, 0], target: [0, 0, 0], animate: false }, wheel(-300, 900, 200), ...frames(9)]],
      [SETTING, [START, { do: 'look', position: [160, 45, 110], target: [102, -3, 5], animate: true }, ...frames(8), { do: 'look', position: [90, 45, 110], target: [32, -3, 5], animate: true }, ...frames(9)]],
      ...list(17, (count): [Setting, Step[]] => [SETTING, [
        START, { do: 'look', position: [160, 45, 110], target: [102, -3, 5], animate: true }, ...frames(4),
        { do: 'look', position: [60 + count * 2, 45, 110], target: [2 + count * 2, -3, 5], animate: true }, ...frames(2, 0.05),
      ]]),
      // A canvas of one pixel. One without any size nobody can press on.
      [SETTING, [START, { do: 'area', area: { x: 0, y: 0, width: 1, height: 1 } }, { do: 'down', pointer: pointer(0, 0) }, { do: 'move', pointer: pointer(3, 4) }, ...frames(3), { do: 'up', pointer: pointer(30, 40, 0) }, wheel(-100), ...frames(3)]],
      ...list(SAMPLES, changing),
    ],
  },
  camera: { call: camera, inputs: list(SAMPLES * 3, someCamera) },
  turns: { call: turned, inputs: [[[1, 0, 0, 0]], [[0, 1, 0, 0]], [[0, 0, 1, 0]], [[0, 0, 0, 1]], [[1, 1, 0, 0]], [[1, 0, 1, 0]], [[0, 1, 1, 0]], [[1, -1, 0, 0]], [[1, 0, -1, 0]], [[0, 1, -1, 0]], ...list(SAMPLES * 5, () => [someTurn()])] },
  'looking-at': {
    call: (eye: Triple, target: Triple, up: Triple): number[] => new Matrix4().lookAt(new Vector3(...eye), new Vector3(...target), new Vector3(...up)).elements,
    inputs: [
      [[0, 0, 9], [0, 0, 0], [0, 0, 1]], [[0, 0, -9], [0, 0, 0], [0, 0, -1]], [[0, 9, 0], [0, 0, 0], [0, 1, 0]], [[9, 0, 0], [0, 0, 0], [1, 0, 0]],
      [[1, 2, 3], [1, 2, 3], [0, 1, 0]], ...list(SAMPLES, () => [place(), place(), oneOf([[0, 1, 0], place(1)])]),
    ],
  },
  inverse: {
    call: (elements: number[]): number[] => new Matrix4().fromArray(elements).invert().elements,
    inputs: [[list(16, () => 0)], [list(16, (index) => index)], [list(16, () => 1)], ...list(SAMPLES, () => [list(16, () => between(-9, 9))])],
  },
  transformed: {
    call: (place: Triple, elements: number[]): Triple => new Vector3(...place).applyMatrix4(new Matrix4().fromArray(elements)).toArray() as Triple,
    inputs: list(SAMPLES, () => [place(9), list(16, () => between(-9, 9))]),
  },
  'pick-random': { call: pick, inputs: list(SAMPLES * 5, somePick) },
  'css-color-random': {
    call: (css: string): Triple | null => {
      const color = new Color().setRGB(-1, -1, -1).setStyle(css);
      return color.r === -1 ? null : rounded(color);
    },
    inputs: [
      ['#+12345'], ['#12345g'], ['rgba(+1, 2, 3, 1)'], ['rgb(1,2,3)'], ['rgb(300, 256, 255)'], ['rgba(1, 2, 3, 0.5) and more'], ['rgba(1, 2, 3'], ['rgb(1, 2)'], ['rgba(1, 2, 3, 4, 5)'],
      ['rgba(99999999999, 0, 0, 1)'], ['rgba(1, 2, 3, 1e-7)'], ['\u05d0\u05d1'], [`#${'0'.repeat(5000)}`], ...list(SAMPLES * 20, someColor),
    ],
  },
  'hsl-random': {
    call: (hue: number, saturation: number, lightness: number): Triple => new Color().setHSL(hue, saturation, lightness).toArray() as Triple,
    inputs: list(SAMPLES * 5, () => [between(-3, 3), between(-0.2, 1.2), between(-0.2, 1.2)]),
  },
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
      // The release that never came was of another button, so the library goes on holding both.
      ...([[2, 4], [4, 2], [1, 2], [2, 2]] as [number, number][]).map(([first, second]): [Setting, Step[]] => [SETTING, [
        START, ...frames(2), { do: 'down', pointer: pointer(300, 300, first) }, ...frames(1), { do: 'down', pointer: pointer(500, 300, second) }, ...frames(1),
        { do: 'up', pointer: pointer(500, 300, 0) }, ...frames(1), { do: 'move', pointer: pointer(540, 330, second) }, ...frames(2), { do: 'up', pointer: pointer(540, 330, 0) }, ...frames(2),
      ]]),
      // It turns round a point beside the middle of the picture, above it, and before it.
      ...([[10, 0, 0], [0, 10, 0], [0, 0, 10], [0.01, 0, 0]] as Triple[]).map((point): [Setting, Step[]] => [SETTING, [
        { do: 'look', position: [0, 0, 50], target: [0, 0, 0], animate: false }, ...frames(2), { do: 'orbit', point }, ...frames(3), ...drag(1).slice(4),
      ]]),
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
      // Exactly as far from its end as counts as there, and exactly as far as it still glides.
      ...[0.01, 0.00001].map((x): [Setting, Step[]] => [SETTING, [
        { do: 'look', position: [0, 0, 50], target: [0, 0, 0], animate: false }, ...frames(1), { do: 'look', position: [x, 0, 50], target: [x, 0, 0], animate: true }, ...frames(3),
      ]]),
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
      // Beside a single point, and a point exactly as far from the ray as is still too far.
      [[0, 0, 0], [0, 0, 50], [0, 0.07], 2.2], [[3, 0, 0, 0, 0, 0], [0, 0, 50], [0, 0], 3],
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
