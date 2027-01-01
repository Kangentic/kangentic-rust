// Pictures that nobody draws. The world says what came of one.
import { servedAt } from '../../../../../../../../../src/main/artifacts/local/artifact-server';
import { MotionStepMiss } from '../../../../../../../../../src/main/artifacts/local/motion-steps';

export class PictureSelectorMiss extends Error {
  constructor(readonly reason: 'invalid' | 'missing') {
    super(reason === 'invalid' ? 'That is not a CSS selector.' : 'Nothing on the board matches that selector.');
    this.name = 'PictureSelectorMiss';
  }
}
export class PictureCaptureFailed extends Error {
  /** The word after 0.74.0. The two apps read other texts of Chromium, and both know none of this world's. */
  readonly reason = 'other';
  constructor(cause: unknown) {
    super('The picture could not be drawn.', { cause });
    this.name = 'PictureCaptureFailed';
  }
}
const image = (width: number, height: number) => ({ getSize: () => ({ width, height }) });
function drawn() {
  const { picture = { width: 100, height: 50 } } = globalThis.recordedWorld;
  if (!picture) return null;
  const { width, height, failedFrames = [], frames, fails } = picture;
  if (fails) {
    if ('selector' in fails) throw new PictureSelectorMiss(fails.selector);
    if ('step' in fails) throw new MotionStepMiss(fails.step, fails.reason);
    if ('capture' in fails) throw new PictureCaptureFailed(new Error(fails.capture));
    throw new Error(fails.other);
  }
  return { image: image(width, height), failedFrames, ...(frames ? { frames: frames.map((frame) => ({ label: frame.label, image: image(frame.width, frame.height), ...(frame.lateMs ? { lateMs: frame.lateMs } : {}) })) } : {}) };
}
export async function artifactPicture(_artifact: unknown, viewerUrl: () => Promise<(query: object) => string>, version: unknown, board: number, _for: string, target?: unknown, steps?: unknown) {
  globalThis.recordedCalls.note('picture', (await viewerUrl())({}), version, board, target ?? null, steps ?? null);
  return drawn();
}
export async function draftPicture(urlFor: (query: object) => string, board: number, target?: unknown, steps?: unknown) {
  const read = servedAt(urlFor({}));
  const files: Array<[string, string | null]> = [];
  for (const file of globalThis.recordedWorld.picture?.reads ?? []) files.push([file, (await read?.(1, file))?.toString('utf8').slice(0, 400) ?? null]);
  globalThis.recordedCalls.note('draft', board, target ?? null, steps ?? null, files);
  return drawn();
}
export const motionStrip = (frames: Array<{ label: string }>) => ({ strip: frames.map((frame) => frame.label) });

// Other modules name these as they load.
export const [keptStillCache, CAPTURE_QUEUE_RELEASE_MS, inCaptureOrder, artifactStill] = [] as undefined[];
